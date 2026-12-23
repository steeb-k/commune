//! Saving a room's media to a folder: one file, everything a room holds,
//! and new media as it arrives.
//!
//! This is the desktop's half of `doc/media-saving.md`, written headless so
//! that it is the application's logic and not a widget's. The Kotlin
//! application has the same thing in Kotlin (`MediaSaver.kt`,
//! `MediaSaveJobs.kt`), written first and against Android's storage; the two
//! agree on every rule, and the document says which.
//!
//! Three things live here.
//!
//! **The destination.** A folder the person chose, or the embedder's
//! downloads folder. A name that is taken gets a number rather than
//! replacing what is there.
//!
//! **Jobs.** Saving everything a room holds is hours of work on a connection
//! that will drop, in a process that will be closed. So it is a job with its
//! state on disk: first it lists the room into a manifest, then it works
//! through the manifest a batch at a time, writing down where it is after
//! every page and every batch. A file that is gone from the homeserver is
//! counted and passed over; a homeserver that cannot be reached is waited
//! for, for as long as it takes. One job runs at a time.
//!
//! **New media.** Each room that saves on its own keeps the latest activity
//! it has dealt with; [`MediaSaver::sweep`] is handed the rooms' current
//! activity and fetches what was sent since. It does not listen for events,
//! so whatever arrived while the application was closed is picked up the
//! next time it runs.
//!
//! **A saved file carries its message's date.** Every file written here has
//! its modification time set to the event's `origin_server_ts`
//! ([`set_file_time`]), so that whatever sorts the folder by date sorts it
//! by when a picture was sent and not by when it was fetched.
//!
//! Everything is built on the SDK's `Client` rather than on [`crate::session`],
//! which is what lets the example driver exercise it against a homeserver
//! without a whole session around it.

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eyeball::{SharedObservable, Subscriber};
use futures_util::StreamExt;
use matrix_sdk::Client;
use ruma::{EventId, MilliSecondsSinceUnixEpoch, OwnedRoomId, RoomId, UInt};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tracing::{debug, info, warn};

use crate::{
    matrix::media::MediaExportError,
    session::{MediaHistoryKind, media_history},
    spawn_tokio,
};

/// How many events a listing page asks the homeserver for.
const INDEX_PAGE: u32 = 100;
/// How many files are fetched at once.
const PARALLEL: usize = 3;
/// How many files make a batch — the unit after which progress is written
/// down.
const BATCH: usize = 6;
/// The waits between tries while the homeserver cannot be reached.
const BACKOFF_FIRST: Duration = Duration::from_secs(2);
const BACKOFF_MAX: Duration = Duration::from_mins(1);
/// How far behind the activity already dealt with a sweep still looks: an
/// event carries its sender's server's clock, so one that was slow to
/// federate lands "in the past".
const SLACK_MS: u64 = 10 * 60 * 1000;
/// How long a room waits after a sweep that could not finish.
const RETRY: Duration = Duration::from_mins(5);
/// How old a file that will not download has to be before it stops holding
/// the room's sweep back.
const GIVE_UP_MS: u64 = 24 * 60 * 60 * 1000;

/// What one room says about saving its new media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomSaveMode {
    /// Whatever the every-room switch says.
    #[default]
    Default,
    /// Save, whatever the switch says.
    Always,
    /// Do not save, whatever the switch says.
    Never,
}

/// The phase of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavePhase {
    /// Walking the room and writing the manifest.
    Indexing,
    /// Working through the manifest.
    Saving,
    /// Nothing left to do.
    Done,
}

/// The kind of media a job saves; [`MediaHistoryKind`] in a form that can be
/// written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveKind {
    /// Images and videos.
    Media,
    /// Files.
    File,
    /// Audio.
    Audio,
}

impl From<MediaHistoryKind> for SaveKind {
    fn from(kind: MediaHistoryKind) -> Self {
        match kind {
            MediaHistoryKind::Media => Self::Media,
            MediaHistoryKind::File => Self::File,
            MediaHistoryKind::Audio => Self::Audio,
        }
    }
}

impl From<SaveKind> for MediaHistoryKind {
    fn from(kind: SaveKind) -> Self {
        match kind {
            SaveKind::Media => Self::Media,
            SaveKind::File => Self::File,
            SaveKind::Audio => Self::Audio,
        }
    }
}

/// What a job is waiting for, when it is waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveWait {
    /// The homeserver could not be reached; another try comes after this
    /// many seconds.
    Unreachable {
        /// The seconds until the next try.
        retry_in: u64,
    },
}

/// One job, as it is on disk and as the interface is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveJob {
    /// The ID of the job, which is also the name of its directory.
    pub id: String,
    /// The room whose media is saved.
    pub room_id: OwnedRoomId,
    /// The name the room had when the job was asked for.
    pub room_name: String,
    /// The kind of media saved.
    pub kind: SaveKind,
    /// Whether what the user sent themselves is saved too. Not unless it
    /// was asked for: a save of a room is the saving of new media done for
    /// the past, and that leaves one's own uploads alone.
    #[serde(default)]
    pub include_own: bool,
    /// Whether the job saves a handful of files that were picked, rather
    /// than the room. One that does was never listed from the room: its
    /// manifest was written when it was asked for.
    #[serde(default)]
    pub selection: bool,
    /// The phase the job is in.
    pub phase: SavePhase,
    /// Where the listing got to.
    pub token: Option<String>,
    /// How many events the manifest holds.
    pub total: usize,
    /// The manifest line the next batch starts at.
    pub next: usize,
    /// The lines of the batch in flight that are already settled.
    pub batch_done: Vec<usize>,
    /// How many files were written.
    pub saved: usize,
    /// How many were already saved before.
    pub skipped: usize,
    /// How many are gone from the homeserver.
    pub failed: usize,
    /// Whether the job is paused.
    pub paused: bool,
    /// Why the job paused itself, when it did.
    pub error: Option<String>,
    /// What the job is waiting for right now; not kept on disk.
    #[serde(skip)]
    pub waiting: Option<SaveWait>,
}

impl SaveJob {
    /// How many of the manifest's files are settled one way or another.
    #[must_use]
    pub fn done(&self) -> usize {
        self.next + self.batch_done.len()
    }

    /// Whether there is still work in this job that nothing holds back.
    fn is_runnable(&self) -> bool {
        self.phase != SavePhase::Done && !self.paused
    }
}

/// One line of a manifest.
struct Entry {
    event_id: String,
    name: String,
    /// When the event was sent, in milliseconds since the Unix epoch; zero
    /// in a manifest written before the date was kept.
    timestamp: u64,
}

impl Entry {
    /// One line of the manifest: the event, the name and the time,
    /// separated by tabs. The time is last because it came last — a line
    /// without one is a line from before, and reads as such.
    fn line(event_id: &str, name: &str, timestamp: u64) -> String {
        // A file name is one line of the manifest and one field of it.
        let name = name.replace(['\t', '\n', '\r'], " ");
        format!("{event_id}\t{name}\t{timestamp}\n")
    }

    fn parse(line: &str) -> Option<Self> {
        let (event_id, rest) = line.split_once('\t')?;
        let (name, timestamp) = match rest.rsplit_once('\t') {
            Some((name, timestamp)) => (name, timestamp.parse().unwrap_or(0)),
            None => (rest, 0),
        };
        Some(Self {
            event_id: event_id.to_owned(),
            name: name.to_owned(),
            timestamp,
        })
    }
}

/// What is kept about one room.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RoomConfig {
    #[serde(default)]
    mode: RoomSaveMode,
    /// When the room was set to [`RoomSaveMode::Always`].
    #[serde(default)]
    since: u64,
    /// The latest activity of the room that has been dealt with.
    #[serde(default)]
    seen: u64,
}

/// The settings, as they are on disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Config {
    /// The chosen folder; without one, the embedder's default.
    #[serde(default)]
    folder: Option<PathBuf>,
    /// Whether new media is saved in every room that does not say otherwise.
    #[serde(default)]
    auto_all: bool,
    /// When that switch was last flipped.
    #[serde(default)]
    auto_since: u64,
    #[serde(default)]
    rooms: BTreeMap<OwnedRoomId, RoomConfig>,
}

struct State {
    config: Config,
    jobs: Vec<SaveJob>,
    /// Whether the worker is running.
    working: bool,
    /// The events that were saved, by ID.
    saved: HashSet<String>,
    /// When a room whose sweep could not finish may be tried again.
    retry_at: BTreeMap<OwnedRoomId, SystemTime>,
    /// Whether a sweep is running; a second one would only repeat it.
    sweeping: bool,
}

struct Inner {
    client: Client,
    /// Where the settings, the record of saved events and the jobs live.
    dir: PathBuf,
    /// Where files go when no folder was chosen.
    default_folder: PathBuf,
    state: Mutex<State>,
    jobs: SharedObservable<Vec<SaveJob>>,
    /// Wakes a worker that is waiting, so a pause or a cancel is prompt.
    wake: Notify,
    /// Held while a name is picked and taken. Three files are saved at
    /// once and a room is full of `image.png`: two of them picking the
    /// same free name would be one file replacing the other.
    naming: tokio::sync::Mutex<()>,
    /// Tells the temporary files of this run apart.
    partials: std::sync::atomic::AtomicU64,
}

/// The saving of media to a folder, for one session.
#[derive(Clone)]
pub struct MediaSaver(Arc<Inner>);

impl std::fmt::Debug for MediaSaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaSaver")
            .field("dir", &self.0.dir)
            .finish_non_exhaustive()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The time a saved file should carry for a message sent at the given
/// time, in milliseconds since the Unix epoch — or `None` to leave the file
/// dated now.
///
/// Zero is "not known", which is what a manifest written before the date
/// was kept gives. A time in the future is a homeserver with a wrong clock,
/// and a file dated next year sorts above everything for a year.
#[must_use]
pub fn file_time_for(timestamp_ms: u64) -> Option<SystemTime> {
    file_time_at(timestamp_ms, now_ms())
}

fn file_time_at(timestamp_ms: u64, now_ms: u64) -> Option<SystemTime> {
    if timestamp_ms == 0 || timestamp_ms > now_ms {
        return None;
    }
    UNIX_EPOCH.checked_add(Duration::from_millis(timestamp_ms))
}

/// Give the file at `path` the date of a message sent at `timestamp_ms`.
///
/// Returns whether the file now carries it. A time that is not usable (see
/// [`file_time_for`]) and a file system that will not take one both leave
/// the file as it was: the date is a nicety and never a reason for a save
/// to fail.
pub fn set_file_time(path: &Path, timestamp_ms: u64) -> bool {
    let Some(time) = file_time_for(timestamp_ms) else {
        return false;
    };
    let set = std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(time));
    if let Err(error) = &set {
        warn!("Could not date a saved file: {error}");
    }
    set.is_ok()
}

/// [`set_file_time`] for a file that is only at hand as an open descriptor,
/// which is all Android gives for a document in a folder the person chose.
/// The descriptor stays the caller's and stays open.
#[cfg(unix)]
pub fn set_file_time_of_fd(fd: std::os::fd::RawFd, timestamp_ms: u64) -> bool {
    use std::os::fd::{FromRawFd, IntoRawFd};

    let Some(time) = file_time_for(timestamp_ms) else {
        return false;
    };
    if fd < 0 {
        return false;
    }
    // SAFETY: the descriptor is open for as long as this call lasts, which
    // is the caller's side of the contract, and it is given back with
    // `into_raw_fd` below rather than closed.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let set = file.set_modified(time);
    let _ = file.into_raw_fd();
    // Not a warning: Android refuses this for most files and the caller
    // has another way to try, and says so itself when that fails too.
    if let Err(error) = &set {
        debug!("Could not date a saved file through its descriptor: {error}");
    }
    set.is_ok()
}

impl MediaSaver {
    /// Open the saving of media for the given client, keeping its state in
    /// `dir` and saving to `default_folder` until a folder is chosen.
    ///
    /// Reads what an earlier run left; [`Self::start`] carries the jobs on.
    #[must_use]
    pub fn new(client: Client, dir: PathBuf, default_folder: PathBuf) -> Self {
        let config = std::fs::read(dir.join("config.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
            .unwrap_or_default();

        let saved = std::fs::read_to_string(dir.join("saved.txt"))
            .map(|text| {
                text.lines()
                    .filter(|line| !line.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        let mut jobs = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir.join("jobs")) {
            let mut dirs: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
            dirs.sort();
            for job_dir in dirs {
                if let Some(job) = std::fs::read(job_dir.join("job.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<SaveJob>(&bytes).ok())
                {
                    jobs.push(job);
                } else {
                    warn!("Dropping unreadable save job {}", job_dir.display());
                    let _ = std::fs::remove_dir_all(&job_dir);
                }
            }
        }

        Self(Arc::new(Inner {
            client,
            dir,
            default_folder,
            jobs: SharedObservable::new(jobs.clone()),
            state: Mutex::new(State {
                config,
                jobs,
                working: false,
                saved,
                retry_at: BTreeMap::new(),
                sweeping: false,
            }),
            wake: Notify::new(),
            naming: tokio::sync::Mutex::new(()),
            partials: std::sync::atomic::AtomicU64::new(0),
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .expect("media saver state is not poisoned")
    }

    // The destination.

    /// The folder files are saved to.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.state()
            .config
            .folder
            .clone()
            .unwrap_or_else(|| self.0.default_folder.clone())
    }

    /// Whether a folder was chosen, rather than the default being used.
    #[must_use]
    pub fn has_chosen_folder(&self) -> bool {
        self.state().config.folder.is_some()
    }

    /// Save to the given folder from now on, or to the default with `None`.
    ///
    /// The record of what was saved is emptied: it is a fact about the
    /// folder it was saved to.
    pub fn set_folder(&self, folder: Option<PathBuf>) {
        let mut state = self.state();
        if state.config.folder == folder {
            return;
        }
        state.config.folder = folder;
        state.saved.clear();
        let _ = std::fs::remove_file(self.0.dir.join("saved.txt"));
        self.write_config(&state.config);
    }

    /// Whether new media is saved in every room that does not say otherwise.
    #[must_use]
    pub fn auto_all(&self) -> bool {
        self.state().config.auto_all
    }

    /// Set whether new media is saved in every room that does not say
    /// otherwise. Only what arrives from now on is saved.
    pub fn set_auto_all(&self, enabled: bool) {
        let mut state = self.state();
        if state.config.auto_all == enabled {
            return;
        }
        state.config.auto_all = enabled;
        state.config.auto_since = now_ms();
        self.write_config(&state.config);
    }

    /// What the given room says about saving its new media.
    #[must_use]
    pub fn room_mode(&self, room_id: &RoomId) -> RoomSaveMode {
        self.state()
            .config
            .rooms
            .get(room_id)
            .map(|room| room.mode)
            .unwrap_or_default()
    }

    /// Set what the given room says about saving its new media. With
    /// [`RoomSaveMode::Always`], only what arrives from now on is saved.
    pub fn set_room_mode(&self, room_id: &RoomId, mode: RoomSaveMode) {
        let mut state = self.state();
        let room = state.config.rooms.entry(room_id.to_owned()).or_default();
        if room.mode == mode {
            return;
        }
        room.mode = mode;
        if mode == RoomSaveMode::Always {
            room.since = now_ms();
        }
        self.write_config(&state.config);
    }

    /// Whether new media in the given room is saved on its own.
    #[must_use]
    pub fn is_auto(&self, room_id: &RoomId) -> bool {
        Self::is_auto_in(&self.state().config, room_id)
    }

    fn is_auto_in(config: &Config, room_id: &RoomId) -> bool {
        match config.rooms.get(room_id).map(|room| room.mode) {
            Some(RoomSaveMode::Always) => true,
            Some(RoomSaveMode::Never) => false,
            Some(RoomSaveMode::Default) | None => config.auto_all,
        }
    }

    fn write_config(&self, config: &Config) {
        write_atomically(&self.0.dir.join("config.json"), config);
    }

    /// Whether the given event was saved before.
    #[must_use]
    pub fn was_saved(&self, event_id: &str) -> bool {
        self.state().saved.contains(event_id)
    }

    fn record_saved(&self, event_id: &str) {
        use std::io::Write;

        if !self.state().saved.insert(event_id.to_owned()) {
            return;
        }
        let appended = std::fs::create_dir_all(&self.0.dir).and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.0.dir.join("saved.txt"))
                .and_then(|mut file| writeln!(file, "{event_id}"))
        });
        if let Err(error) = appended {
            warn!("Could not record a saved event: {error}");
        }
    }

    /// Copy the given fetched file into the folder under the given name,
    /// returning where it landed. When an event ID is given, the event is
    /// recorded as saved.
    ///
    /// `timestamp` is when the message was sent, in milliseconds since the
    /// Unix epoch, and becomes the file's modification time; zero leaves the
    /// file dated now.
    pub async fn save_file(
        &self,
        path: &Path,
        name: &str,
        event_id: Option<&str>,
        timestamp: u64,
    ) -> std::io::Result<PathBuf> {
        let folder = self.folder();
        let source = path.to_owned();
        let name = file_name_for(name);

        let number = self
            .0
            .partials
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let this = self.clone();

        let target = spawn_tokio!(async move {
            tokio::fs::create_dir_all(&folder).await?;
            // Through a temporary name, so that whatever watches the folder
            // never sees half a file under its real name.
            let partial = folder.join(format!(".commune-{}-{number}.part", std::process::id()));
            if let Err(error) = tokio::fs::copy(&source, &partial).await {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(error);
            }
            // Before the rename, so that the file appears under its name
            // already dated.
            set_file_time(&partial, timestamp);
            let _naming = this.0.naming.lock().await;
            let target = unique_path(&folder, &name);
            tokio::fs::rename(&partial, &target).await?;
            Ok::<_, std::io::Error>(target)
        })
        .await
        .expect("task was not aborted")?;

        if let Some(event_id) = event_id {
            self.record_saved(event_id);
        }
        Ok(target)
    }

    // Jobs.

    /// The jobs, in the order they run.
    #[must_use]
    pub fn jobs(&self) -> Vec<SaveJob> {
        self.0.jobs.get()
    }

    /// Subscribe to the jobs.
    pub fn subscribe_jobs(&self) -> Subscriber<Vec<SaveJob>> {
        self.0.jobs.subscribe()
    }

    /// Save everything of the given kind the room holds. Asking again for a
    /// room that is already queued wakes that job rather than adding a
    /// second one; a finished one is replaced.
    pub fn enqueue(
        &self,
        room_id: &RoomId,
        room_name: &str,
        kind: MediaHistoryKind,
        include_own: bool,
    ) {
        let kind = SaveKind::from(kind);
        {
            let mut state = self.state();
            let existing = state
                .jobs
                .iter()
                .position(|job| job.room_id == room_id && job.kind == kind && !job.selection);

            match existing {
                Some(index) if state.jobs[index].phase != SavePhase::Done => {
                    state.jobs[index].paused = false;
                    state.jobs[index].error = None;
                    let job = state.jobs[index].clone();
                    self.write_job(&job);
                }
                existing => {
                    if let Some(index) = existing {
                        let old = state.jobs.remove(index);
                        let _ = std::fs::remove_dir_all(self.job_dir(&old.id));
                    }
                    let job = SaveJob {
                        id: format!("{:x}", now_ms()),
                        room_id: room_id.to_owned(),
                        room_name: room_name.to_owned(),
                        kind,
                        include_own,
                        selection: false,
                        phase: SavePhase::Indexing,
                        token: None,
                        total: 0,
                        next: 0,
                        batch_done: Vec::new(),
                        saved: 0,
                        skipped: 0,
                        failed: 0,
                        paused: false,
                        error: None,
                        waiting: None,
                    };
                    self.write_job(&job);
                    state.jobs.push(job);
                }
            }
            self.0.jobs.set(state.jobs.clone());
        }
        self.start();
    }

    /// Queue a save of the given events of a room, each with the name its
    /// file is saved under and the time it was sent, in milliseconds since
    /// the Unix epoch. It is a job like the save of a room, with the
    /// same waiting and carrying on, that starts with its list made.
    pub fn enqueue_selection(
        &self,
        room_id: &RoomId,
        room_name: &str,
        kind: MediaHistoryKind,
        events: &[(ruma::OwnedEventId, String, u64)],
    ) {
        if events.is_empty() {
            return;
        }
        let job = SaveJob {
            id: format!("{:x}", now_ms()),
            room_id: room_id.to_owned(),
            room_name: room_name.to_owned(),
            kind: SaveKind::from(kind),
            include_own: true,
            selection: true,
            phase: SavePhase::Saving,
            token: None,
            total: events.len(),
            next: 0,
            batch_done: Vec::new(),
            saved: 0,
            skipped: 0,
            failed: 0,
            paused: false,
            error: None,
            waiting: None,
        };

        let mut lines = String::new();
        for (event_id, name, timestamp) in events {
            lines.push_str(&Entry::line(event_id.as_str(), name, *timestamp));
        }
        let dir = self.job_dir(&job.id);
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join("manifest.tsv"), lines));
        if let Err(error) = written {
            warn!("Could not write the list of a selection to save: {error}");
            return;
        }

        {
            let mut state = self.state();
            self.write_job(&job);
            state.jobs.push(job);
            self.0.jobs.set(state.jobs.clone());
        }
        self.start();
    }

    /// Pause the given job.
    pub fn pause(&self, id: &str) {
        self.update(id, |job| {
            job.paused = true;
            job.waiting = None;
        });
        self.0.wake.notify_waiters();
    }

    /// Carry on with the given job.
    pub fn resume(&self, id: &str) {
        self.update(id, |job| {
            job.paused = false;
            job.error = None;
        });
        self.start();
    }

    /// Drop the given job. What it already saved stays where it is.
    pub fn cancel(&self, id: &str) {
        {
            let mut state = self.state();
            state.jobs.retain(|job| job.id != id);
            let _ = std::fs::remove_dir_all(self.job_dir(id));
            self.0.jobs.set(state.jobs.clone());
        }
        self.0.wake.notify_waiters();
    }

    /// Drop every job, as when the session is logged out: what they name
    /// is no longer there to be fetched.
    pub fn cancel_all(&self) {
        {
            let mut state = self.state();
            for job in state.jobs.drain(..) {
                let _ = std::fs::remove_dir_all(self.0.dir.join("jobs").join(&job.id));
            }
            self.0.jobs.set(Vec::new());
        }
        self.0.wake.notify_waiters();
    }

    /// Start the worker if there is work and none is running. Called when
    /// the session is ready, so that a job the last run was closed over
    /// carries on.
    pub fn start(&self) {
        {
            let mut state = self.state();
            if state.working || !state.jobs.iter().any(SaveJob::is_runnable) {
                return;
            }
            state.working = true;
        }
        self.0.wake.notify_waiters();

        let this = self.clone();
        spawn_tokio!(async move { this.work().await });
    }

    fn job_dir(&self, id: &str) -> PathBuf {
        self.0.dir.join("jobs").join(id)
    }

    fn write_job(&self, job: &SaveJob) {
        write_atomically(&self.job_dir(&job.id).join("job.json"), job);
    }

    /// Apply a change to the job, if it is still there, and return it.
    fn update(&self, id: &str, change: impl FnOnce(&mut SaveJob)) -> Option<SaveJob> {
        let mut state = self.state();
        let job = state.jobs.iter_mut().find(|job| job.id == id)?;

        let mut before = job.clone();
        change(job);
        let after = job.clone();

        // `waiting` changes every few seconds and is not kept; the file is
        // not rewritten for it.
        before.waiting.clone_from(&after.waiting);
        if before != after {
            self.write_job(&after);
        }
        self.0.jobs.set(state.jobs.clone());
        Some(after)
    }

    async fn work(&self) {
        // How many tries in a row found the homeserver unreachable.
        let mut unreachable = 0u32;
        let mut manifest: Option<(String, Vec<Entry>)> = None;

        loop {
            let job = {
                let mut state = self.state();
                let next = state.jobs.iter().find(|job| job.is_runnable()).cloned();
                if next.is_none() {
                    state.working = false;
                }
                next
            };
            let Some(job) = job else { break };

            let reached = match job.phase {
                SavePhase::Indexing => self.index(&job).await,
                SavePhase::Saving => {
                    if manifest.as_ref().is_none_or(|(id, _)| *id != job.id) {
                        manifest = Some((job.id.clone(), self.read_manifest(&job.id)));
                    }
                    let entries = &manifest.as_ref().expect("manifest was just read").1;
                    self.save_batch(&job, entries).await
                }
                SavePhase::Done => Ok(()),
            };

            match reached {
                Ok(()) => unreachable = 0,
                Err(reason) => {
                    let delay = BACKOFF_MAX.min(BACKOFF_FIRST * 2u32.pow(unreachable.min(5)));
                    unreachable += 1;
                    // The reason is the SDK's own sentence, URL and all: for
                    // the log, not for a row in a window.
                    info!("Save job {} waits {} s: {reason}", job.id, delay.as_secs());
                    self.update(&job.id, |job| {
                        job.waiting = Some(SaveWait::Unreachable {
                            retry_in: delay.as_secs(),
                        });
                    });
                    // A pause or a cancel ends the wait at once.
                    let _ = tokio::time::timeout(delay, self.0.wake.notified()).await;
                }
            }
        }
    }

    /// List one more page of the room into the manifest. An error is a
    /// homeserver that could not be asked.
    async fn index(&self, job: &SaveJob) -> Result<(), String> {
        use std::io::Write;

        let Some(room) = self.0.client.get_room(&job.room_id) else {
            // Not a room this session knows — yet, right after a start, or
            // any more. Nothing tells the two apart, so wait.
            return Err("The room is not known".to_owned());
        };
        let page = media_history::page_of(&room, job.token.as_deref(), INDEX_PAGE)
            .await
            .map_err(|error| error.to_string())?;

        let kind = MediaHistoryKind::from(job.kind);
        // What other people sent, as the saving of new media has it,
        // unless the job was asked for one's own as well.
        let own = self.0.client.user_id().filter(|_| !job.include_own);
        let mut lines = String::new();
        let mut found = 0;
        for event in page.events.iter().filter(|event| {
            event.kind() == kind && own.is_none_or(|own| event.event().sender != *own)
        }) {
            found += 1;
            lines.push_str(&Entry::line(
                event.event_id().as_str(),
                event.file_name(),
                event.timestamp(),
            ));
        }

        // The manifest before the token: a stop between the two lists a
        // page twice, which reading the manifest undoes; the other order
        // would lose the page.
        if !lines.is_empty() {
            let dir = self.job_dir(&job.id);
            let appended = std::fs::create_dir_all(&dir).and_then(|()| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("manifest.tsv"))
                    .and_then(|mut file| file.write_all(lines.as_bytes()))
            });
            if let Err(error) = appended {
                self.stall(&job.id, &format!("Could not write the list: {error}"));
                return Ok(());
            }
        }

        self.update(&job.id, |job| {
            job.total += found;
            job.waiting = None;
            if page.end.is_some() {
                job.token = page.end;
            } else {
                job.token = None;
                job.phase = if job.total == 0 {
                    SavePhase::Done
                } else {
                    SavePhase::Saving
                };
            }
        });
        Ok(())
    }

    /// Save one more batch of the manifest. An error is a homeserver that
    /// could not be reached for at least one file of it.
    async fn save_batch(&self, job: &SaveJob, manifest: &[Entry]) -> Result<(), String> {
        enum Outcome {
            Saved,
            Skipped,
            Failed,
            Retry(String),
            Stall(String),
        }

        let Some(room) = self.0.client.get_room(&job.room_id) else {
            return Err("The room is not known".to_owned());
        };

        // The manifest is the truth about how many there are: a page
        // listed twice across a stop made the count too high.
        let total = manifest.len();
        let end = (job.next + BATCH).min(total);
        let pending: Vec<usize> = (job.next..end)
            .filter(|index| !job.batch_done.contains(index))
            .collect();

        let results: Vec<(usize, Outcome)> = futures_util::stream::iter(pending)
            .map(|index| {
                let entry = &manifest[index];
                let room = &room;
                async move {
                    if self.was_saved(&entry.event_id) {
                        return (index, Outcome::Skipped);
                    }
                    let Ok(event_id) = EventId::parse(&entry.event_id) else {
                        return (index, Outcome::Failed);
                    };
                    let outcome = match media_history::fetch_for_export(room, &event_id).await {
                        Err(MediaExportError::Gone(_)) => Outcome::Failed,
                        Err(MediaExportError::Unreachable(reason)) => Outcome::Retry(reason),
                        Ok((path, temporary)) => {
                            let saved = self
                                .save_file(
                                    &path,
                                    &entry.name,
                                    Some(&entry.event_id),
                                    entry.timestamp,
                                )
                                .await;
                            if temporary {
                                let _ = tokio::fs::remove_file(&path).await;
                            }
                            match saved {
                                Ok(_) => Outcome::Saved,
                                Err(error) => Outcome::Stall(error.to_string()),
                            }
                        }
                    };
                    (index, outcome)
                }
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;

        let mut retry = None;
        let mut stall = None;
        let mut failed_ids = String::new();
        for (index, outcome) in &results {
            match outcome {
                Outcome::Retry(reason) => retry = Some(reason.clone()),
                Outcome::Stall(reason) => stall = Some(reason.clone()),
                Outcome::Failed => {
                    failed_ids.push_str(&manifest[*index].event_id);
                    failed_ids.push('\n');
                }
                Outcome::Saved | Outcome::Skipped => {}
            }
        }
        if !failed_ids.is_empty() {
            use std::io::Write;

            // What to look at when the count at the end is not zero.
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.job_dir(&job.id).join("failed.txt"))
                .and_then(|mut file| file.write_all(failed_ids.as_bytes()));
        }

        self.update(&job.id, |job| {
            job.total = total;
            job.waiting = None;
            for (index, outcome) in &results {
                match outcome {
                    Outcome::Saved => job.saved += 1,
                    Outcome::Skipped => job.skipped += 1,
                    Outcome::Failed => job.failed += 1,
                    Outcome::Retry(_) | Outcome::Stall(_) => continue,
                }
                job.batch_done.push(*index);
            }
            if job.batch_done.len() == end - job.next {
                job.next = end;
                job.batch_done.clear();
                if end >= total {
                    job.phase = SavePhase::Done;
                }
            }
        });

        if let Some(reason) = stall {
            // A folder that cannot be written to is not something to try
            // again in a loop.
            self.stall(
                &job.id,
                &format!("Could not write to {}: {reason}", self.folder().display()),
            );
            return Ok(());
        }
        retry.map_or(Ok(()), Err)
    }

    /// Pause the job with the reason it cannot go on.
    fn stall(&self, id: &str, reason: &str) {
        self.update(id, |job| {
            job.paused = true;
            job.error = Some(reason.to_owned());
        });
    }

    fn read_manifest(&self, id: &str) -> Vec<Entry> {
        let mut seen = HashSet::new();
        std::fs::read_to_string(self.job_dir(id).join("manifest.tsv"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let entry = Entry::parse(line)?;
                seen.insert(entry.event_id.clone()).then_some(entry)
            })
            .collect()
    }

    // New media.

    /// Save the new media of the rooms that save on their own.
    ///
    /// `rooms` is every joined room with the time of its latest activity,
    /// in milliseconds since the Unix epoch. A room whose activity is no
    /// newer than what was dealt with costs nothing; one that is costs a
    /// request, or as many as the room was busy.
    pub async fn sweep(&self, rooms: &[(OwnedRoomId, u64)]) {
        let due: Vec<(OwnedRoomId, u64, u64)> = {
            let mut state = self.state();
            if state.sweeping {
                return;
            }
            let now = SystemTime::now();
            let due: Vec<_> = rooms
                .iter()
                .filter(|(room_id, _)| Self::is_auto_in(&state.config, room_id))
                .filter(|(room_id, _)| state.retry_at.get(room_id).is_none_or(|at| *at <= now))
                .filter_map(|(room_id, activity)| {
                    let (seen, since) = Self::marks(&state.config, room_id);
                    (*activity > seen).then(|| {
                        (
                            room_id.clone(),
                            *activity,
                            since.max(seen.saturating_sub(SLACK_MS)),
                        )
                    })
                })
                .collect();
            if due.is_empty() {
                return;
            }
            state.sweeping = true;
            due
        };

        for (room_id, activity, since) in due {
            let outcome = self.sweep_room(&room_id, since).await;
            let mut state = self.state();
            match outcome {
                Ok(None) => {
                    state.config.rooms.entry(room_id).or_default().seen = activity;
                }
                Ok(Some(held_back)) => {
                    // Stay behind the file that would not come, and leave
                    // the room alone for a while.
                    state.config.rooms.entry(room_id.clone()).or_default().seen =
                        activity.min(held_back).saturating_sub(1);
                    state.retry_at.insert(room_id, SystemTime::now() + RETRY);
                }
                Err(reason) => {
                    info!("Could not look for new media in {room_id}: {reason}");
                    state.retry_at.insert(room_id, SystemTime::now() + RETRY);
                }
            }
            self.write_config(&state.config);
        }

        self.state().sweeping = false;
    }

    /// The latest activity dealt with and the time saving was turned on,
    /// for the given room.
    fn marks(config: &Config, room_id: &RoomId) -> (u64, u64) {
        let room = config.rooms.get(room_id);
        let since = match room {
            Some(room) if room.mode == RoomSaveMode::Always => room.since,
            _ => config.auto_since,
        };
        (room.map_or(0, |room| room.seen).max(since), since)
    }

    /// Save the room's media sent since the given time. Returns the
    /// timestamp of the oldest file that could not be saved and is still
    /// worth waiting for, if any.
    async fn sweep_room(&self, room_id: &RoomId, since: u64) -> Result<Option<u64>, String> {
        let Some(room) = self.0.client.get_room(room_id) else {
            return Err("The room is not known".to_owned());
        };
        let since = UInt::try_from(since)
            .map(MilliSecondsSinceUnixEpoch)
            .map_err(|_| "The time is out of range".to_owned())?;
        let own = self.0.client.user_id();

        // Newest first; saved oldest first so the folder fills in order.
        let mut events = media_history::since_of(&room, since)
            .await
            .map_err(|error| error.to_string())?;
        events.reverse();

        let mut held_back: Option<u64> = None;
        for event in events {
            let event_id = event.event_id();
            if event.kind() != MediaHistoryKind::Media
                || own.is_some_and(|own| event.event().sender == *own)
                || self.was_saved(event_id.as_str())
            {
                continue;
            }
            // Turned off while this was running.
            if !self.is_auto(room_id) {
                return Ok(None);
            }

            let saved = match media_history::fetch_for_export(&room, &event_id).await {
                // Gone for good: nothing to wait for.
                Err(MediaExportError::Gone(_)) => true,
                Err(MediaExportError::Unreachable(_)) => false,
                Ok((path, temporary)) => {
                    let saved = self
                        .save_file(
                            &path,
                            event.file_name(),
                            Some(event_id.as_str()),
                            event.timestamp(),
                        )
                        .await
                        .is_ok();
                    if temporary {
                        let _ = tokio::fs::remove_file(&path).await;
                    }
                    saved
                }
            };

            if !saved && now_ms().saturating_sub(event.timestamp()) < GIVE_UP_MS {
                held_back = Some(held_back.map_or(event.timestamp(), |t| t.min(event.timestamp())));
            }
        }

        Ok(held_back)
    }
}

/// The folder the embedder said files go to when none was chosen.
static DEFAULT_FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Say where files go when no folder was chosen: the platform's downloads
/// folder, which only the embedder knows how to ask for. The first call
/// wins.
pub fn set_default_folder(folder: PathBuf) {
    let _ = DEFAULT_FOLDER.set(folder);
}

/// Where files go when no folder was chosen: what the embedder said, or
/// `Downloads` in the home directory when it said nothing.
#[must_use]
pub fn default_folder() -> PathBuf {
    DEFAULT_FOLDER.get().cloned().unwrap_or_else(|| {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("Downloads")
    })
}

/// How often the rooms are looked over for activity that was not dealt
/// with. Looking is a walk over what is in memory; only a room that has
/// something new costs a request.
const SWEEP_EVERY: Duration = Duration::from_secs(20);

/// Look for new media in the session's rooms for as long as the session
/// lives.
pub(crate) fn spawn_sweeps(saver: &MediaSaver, session: crate::session::WeakSession) {
    use crate::session::RoomCategory;

    let saver = saver.clone();
    spawn_tokio!(async move {
        loop {
            tokio::time::sleep(SWEEP_EVERY).await;
            let Some(session) = session.upgrade() else {
                break;
            };
            if session.state() == crate::session::SessionState::LoggedOut {
                break;
            }

            let rooms: Vec<_> = session
                .room_list()
                .snapshot()
                .into_iter()
                .filter(|room| {
                    matches!(
                        room.category(),
                        RoomCategory::Favorite | RoomCategory::Normal | RoomCategory::LowPriority
                    )
                })
                .map(|room| (room.room_id().to_owned(), room.latest_activity()))
                .collect();
            // Not held across the sweep: a session that is logged out
            // meanwhile should be free to go.
            drop(session);

            saver.sweep(&rooms).await;
        }
    });
}

/// Write the value as JSON through a temporary file, so that a stop in the
/// middle leaves the old file rather than half of the new one.
fn write_atomically<T: Serialize>(path: &Path, value: &T) {
    let written = (|| {
        let parent = path.parent().expect("state files have a parent");
        std::fs::create_dir_all(parent)?;
        let partial = path.with_extension("tmp");
        std::fs::write(
            &partial,
            serde_json::to_vec(value).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&partial, path)
    })();

    if let Err(error) = written {
        warn!("Could not write {}: {error}", path.display());
    }
}

/// The name to save a file under: the name the sender gave it, made into
/// one that names a file in a folder and nothing else.
fn file_name_for(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_owned();

    if cleaned.is_empty() {
        "commune-media".to_owned()
    } else {
        cleaned
    }
}

/// A path in the folder for the given name that nothing has yet: the name
/// itself, or the name with a number before its extension.
fn unique_path(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    if !path.exists() {
        return path;
    }

    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (1..=u32::MAX)
        .map(|number| folder.join(format!("{stem} ({number}){extension}")))
        .find(|candidate| !candidate.exists())
        .expect("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        assert_eq!(file_name_for("photo.jpg"), "photo.jpg");
        assert_eq!(file_name_for("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(file_name_for("a\tb\n.png"), "a_b_.png");
        assert_eq!(file_name_for(".hidden"), "hidden");
        assert_eq!(file_name_for("   "), "commune-media");
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("commune-media-save-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(unique_path(&dir, "a.png"), dir.join("a.png"));
        std::fs::write(dir.join("a.png"), b"").unwrap();
        assert_eq!(unique_path(&dir, "a.png"), dir.join("a (1).png"));
        std::fs::write(dir.join("a (1).png"), b"").unwrap();
        assert_eq!(unique_path(&dir, "a.png"), dir.join("a (2).png"));
        std::fs::write(dir.join("noext"), b"").unwrap();
        assert_eq!(unique_path(&dir, "noext"), dir.join("noext (1)"));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_time_that_is_unknown_or_ahead_is_not_used() {
        let now = 1_800_000_000_000;
        assert_eq!(file_time_at(0, now), None);
        assert_eq!(file_time_at(now + 1, now), None);
        assert_eq!(
            file_time_at(now, now),
            Some(UNIX_EPOCH + Duration::from_millis(now))
        );
        assert_eq!(
            file_time_at(1_500_000_000_123, now),
            Some(UNIX_EPOCH + Duration::from_millis(1_500_000_000_123))
        );
    }

    #[test]
    fn a_saved_file_takes_the_date_of_its_message() {
        let dir = std::env::temp_dir().join(format!("commune-media-date-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, b"picture").unwrap();
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();

        // Two years ago, to the second: not every file system keeps less.
        let sent = (now_ms() / 1000 - 2 * 365 * 24 * 60 * 60) * 1000;
        assert!(set_file_time(&path, sent));
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_millis(sent)
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"picture");

        // Neither of these changes anything.
        assert!(!set_file_time(&path, 0));
        assert!(!set_file_time(&path, now_ms() + 60 * 60 * 1000));
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_millis(sent)
        );
        assert_ne!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            written
        );

        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;

            let earlier = sent - 24 * 60 * 60 * 1000;
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            assert!(set_file_time_of_fd(file.as_raw_fd(), earlier));
            // Still open, and still the caller's to close.
            assert!(file.metadata().is_ok());
            assert_eq!(
                file.metadata().unwrap().modified().unwrap(),
                UNIX_EPOCH + Duration::from_millis(earlier)
            );
            assert!(!set_file_time_of_fd(-1, earlier));
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_manifest_line_reads_with_and_without_its_time() {
        let line = Entry::line("$a:b", "a\tb.png", 1_700_000_000_000);
        assert_eq!(line, "$a:b\ta b.png\t1700000000000\n");
        let entry = Entry::parse(line.trim_end_matches('\n')).unwrap();
        assert_eq!(entry.event_id, "$a:b");
        assert_eq!(entry.name, "a b.png");
        assert_eq!(entry.timestamp, 1_700_000_000_000);

        // As a build before the date was kept wrote it.
        let entry = Entry::parse("$a:b\tphoto.jpg").unwrap();
        assert_eq!(entry.name, "photo.jpg");
        assert_eq!(entry.timestamp, 0);

        assert!(Entry::parse("no tab").is_none());
    }
}
