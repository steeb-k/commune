//! Filling the search index with history this device never loaded.
//!
//! A search in an encrypted room is answered from an index on this device,
//! and the index is fed by the event cache as it stores an event: so it
//! knows what the device has received or scrolled past and nothing else.
//! This pages every encrypted room back — about three months unless the
//! user chose another depth — in the
//! background, so that a search finds what was never read here. See
//! `doc/search.md`, "The sweep that fills the index".
//!
//! The SDK has a sweep of its own, `EventCache::run_search_backfill()`, and
//! this is not it: that one only runs with automatic back-pagination turned
//! on for the whole client, pages unencrypted rooms that are never searched
//! on the device, and reports nothing. What is kept of it is its order —
//! the recent past of every room before the older past of any.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eyeball::{SharedObservable, Subscriber};
use matrix_sdk::{
    Client, EncryptionState, Room,
    deserialized_responses::TimelineEvent,
    event_cache::{EventCache, RoomEventCache},
};
use ruma::{OwnedRoomId, RoomId, room_version_rules::RedactionRules};
use serde::{Deserialize, Serialize};
use tokio::{sync::watch, task::AbortHandle, time::sleep};
use tracing::{debug, info, trace, warn};

use crate::RUNTIME;

/// A week, in milliseconds.
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// How far back the sweep goes unless it is told otherwise, in weeks:
/// about three months.
pub const BACKFILL_WEEKS: u64 = 13;

/// The depth that means the whole of every room.
pub const BACKFILL_EVERYTHING: u64 = 0;

/// The depths a user is offered, in weeks: a month, three, six, a year,
/// and everything. Whatever the depth, a room is covered for at most
/// [`MAX_WALK_EVENTS`] of its newest events.
pub const BACKFILL_DEPTHS: [u64; 5] = [4, BACKFILL_WEEKS, 26, 52, BACKFILL_EVERYTHING];

/// The passes of a run, each as how many weeks back it reaches and the
/// most requests to the homeserver it spends on one room.
///
/// Every room is taken through the first pass before any is taken through
/// the second, so the last week of everything is searchable within
/// minutes of a start and the whole depth of the busiest room does not
/// hold the rest up. A pass begins where the cache begins, so a room is
/// walked up to three times; the walks before the last are over what is
/// already stored and ask the homeserver nothing.
///
/// The last pass is the whole depth, `depth_weeks`, and the ones before it
/// are those that stop short of it. A room the last pass does not finish
/// is carried on with by the next run, from what is stored.
fn passes(depth_weeks: u64) -> Vec<(u64, usize)> {
    let mut passes: Vec<(u64, usize)> = [(1, 10), (4, 40)]
        .into_iter()
        .filter(|(weeks, _)| depth_weeks == BACKFILL_EVERYTHING || *weeks < depth_weeks)
        .collect();
    passes.push((depth_weeks, 150));
    passes
}

/// The time the given depth reaches back to from `now_ms`.
fn depth_floor(depth_weeks: u64, now_ms: u64) -> u64 {
    if depth_weeks == BACKFILL_EVERYTHING {
        0
    } else {
        now_ms.saturating_sub(depth_weeks.saturating_mul(WEEK_MS))
    }
}

/// The events asked for in one request.
const PAGE_SIZE: u16 = 30;

/// How long after its start a run waits before it asks for anything.
const START_DELAY: Duration = Duration::from_secs(20);

/// The pause after a request to the homeserver.
const PAGE_PAUSE: Duration = Duration::from_millis(300);

/// The pause between rooms.
const ROOM_PAUSE: Duration = Duration::from_millis(200);

/// How long a finished run waits before the next. A run over rooms that
/// are complete only closes the gaps since the last one, which a limited
/// sync leaves.
const RERUN_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// How long a run that left a room short of where it was going waits
/// before the next: the room spent what a run gives it, or would not be
/// paged.
const RERUN_INTERVAL_UNFINISHED: Duration = Duration::from_secs(15 * 60);

/// How far before the last complete walk the next one goes, so that what
/// arrived around that moment is not skipped.
const OVERLAP_MS: u64 = 60 * 60 * 1000;

/// The waits after a room could not be paged, in a row.
const FAILURE_DELAYS: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
    Duration::from_secs(1800),
];

/// How many answers from the store with nothing in them, in a row, end a
/// walk. They cost nothing, so nothing else would end it.
const MAX_EMPTY_PAGES: usize = 50;

/// The most events one walk goes through. The event cache keeps every
/// event of a walk in memory until the walk is over — it can only let go
/// of all but its newest chunk, and only when nobody is subscribed — so
/// this is what bounds the memory of the sweep. A room with more than this
/// within the depth is covered this far back and no further.
pub const MAX_WALK_EVENTS: usize = 12_000;

/// How many events read from the store are handed to the index at once.
const HANDOVER_BATCH: usize = 600;

/// What the sweep is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchBackfillState {
    /// It is switched off, or this platform cannot keep an index.
    Off,
    /// It has not begun: the session only just started.
    Starting,
    /// It is paging rooms back.
    Running,
    /// It is waiting for a connection it may use: the embedder said this
    /// one may not be, which on Android is a metered one.
    WaitingForNetwork,
    /// The homeserver did not answer; it will be asked again.
    WaitingForHomeserver,
    /// Every room is covered as far back as the sweep goes.
    Done,
}

/// The sweep as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchBackfillStatus {
    /// What it is doing.
    pub state: SearchBackfillState,
    /// The encrypted rooms it covers.
    pub rooms: u32,
    /// How many of them are covered as far back as it goes.
    pub rooms_done: u32,
}

/// How far back one room has been covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomCoverage {
    /// The time of the oldest message the sweep has reached, in
    /// milliseconds since the epoch, when it has reached any.
    pub reached_ms: Option<u64>,
    /// Whether that is the very first message of the room.
    pub reached_start: bool,
    /// Whether the room is covered as far back as the sweep goes: to its
    /// start, to the depth that is set, or in a room with more messages
    /// than it will hold, as far as it could.
    pub is_complete: bool,
}

/// What is kept about one room between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RoomRecord {
    /// The oldest timestamp reached.
    #[serde(default)]
    reached_ms: Option<u64>,
    /// Whether the start of the room was reached.
    #[serde(default)]
    reached_start: bool,
    /// When the room was last walked as far as it needed to be. The next
    /// run walks back to this and no further.
    #[serde(default)]
    complete_at_ms: Option<u64>,
    /// The time that walk covered the room back to: the floor of the
    /// depth there was then, or zero when the walk ended at the start of
    /// the room or at the most it will hold, which no depth goes past.
    /// Missing in a record from before the depth could be chosen, which
    /// was three months.
    #[serde(default)]
    complete_floor_ms: Option<u64>,
}

impl RoomRecord {
    /// The time the room is covered back to, if it was ever walked as far
    /// as it needed to be.
    fn covered_floor_ms(&self) -> Option<u64> {
        let complete_at_ms = self.complete_at_ms?;
        Some(
            self.complete_floor_ms
                .unwrap_or_else(|| depth_floor(BACKFILL_WEEKS, complete_at_ms)),
        )
    }

    /// Whether the room is covered as far back as `floor_ms`.
    fn covers(&self, floor_ms: u64) -> bool {
        self.covered_floor_ms()
            .is_some_and(|covered| covered <= floor_ms)
    }
}

/// What is kept between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    rooms: BTreeMap<OwnedRoomId, RoomRecord>,
}

/// The settings of the sweep.
#[derive(Debug, Serialize, Deserialize)]
struct Config {
    /// Whether the user wants it.
    enabled: bool,
    /// How far back it goes, in weeks; [`BACKFILL_EVERYTHING`] for all of
    /// every room.
    #[serde(default = "default_depth_weeks")]
    depth_weeks: u64,
}

fn default_depth_weeks() -> u64 {
    BACKFILL_WEEKS
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            depth_weeks: BACKFILL_WEEKS,
        }
    }
}

struct State {
    config: Config,
    record: Record,
    /// Whether the embedder allows the connection there is now.
    allowed: bool,
}

struct Inner {
    client: Client,
    /// Where the record and the settings live. Beside the index, so that
    /// whatever removes the index removes the record of having filled it.
    dir: PathBuf,
    state: Mutex<State>,
    status: SharedObservable<SearchBackfillStatus>,
    /// Whether this device had a key backup to ask when the last run
    /// began. Without one the sweep still indexes what the device has keys
    /// for, and nothing else of what it fetches.
    has_key_backup: AtomicBool,
    /// Told of every change of the settings or of the connection, so that
    /// a run that is waiting acts on it at once. A channel and not a
    /// `Notify`: a change made between a check and the wait that follows
    /// it must not be missed.
    changes: watch::Sender<()>,
}

/// Stops the run when the last handle is gone.
struct Guard(Mutex<Option<AbortHandle>>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(Some(handle)) = self.0.get_mut().map(Option::take) {
            handle.abort();
        }
    }
}

/// The filling of the search index, for one session.
#[derive(Clone)]
pub struct SearchBackfill {
    inner: Arc<Inner>,
    guard: Arc<Guard>,
}

impl std::fmt::Debug for SearchBackfill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchBackfill")
            .field("status", &self.inner.status.get())
            .finish_non_exhaustive()
    }
}

/// The reason a walk of a room stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkEnd {
    /// The time it was walking to.
    Target,
    /// The first event of the room.
    Start,
    /// The most requests a pass spends on one room.
    Budget,
    /// The most events a walk goes through.
    Limit,
    /// The settings or the connection changed.
    Interrupted,
}

/// What a walk of a room did.
#[derive(Debug, Clone, Copy)]
struct Walk {
    end: WalkEnd,
    /// The oldest timestamp seen.
    reached_ms: Option<u64>,
    /// The requests that went to the homeserver.
    network_pages: usize,
    /// The events those requests brought.
    network_events: usize,
}

/// What a run did, for the log and for measuring.
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchBackfillRun {
    /// The encrypted rooms it looked at.
    pub rooms: usize,
    /// How many of them are complete after it.
    pub rooms_done: usize,
    /// The requests that went to the homeserver.
    pub network_pages: usize,
    /// The events those requests brought.
    pub network_events: usize,
    /// How long it took, waits included.
    pub elapsed: Duration,
    /// Whether it ended early because it was switched off.
    pub interrupted: bool,
}

impl SearchBackfill {
    /// Whether this platform keeps a search index that is worth filling.
    ///
    /// On Windows the index is in memory, because the SDK names each
    /// room's directory after the room ID and Windows refuses the colon
    /// (`matrix/mod.rs`). Three months fetched and forgotten at every exit
    /// would be traffic for nothing.
    #[must_use]
    pub const fn is_supported() -> bool {
        cfg!(not(target_os = "windows"))
    }

    /// Open the sweep for the given client, keeping its record in `dir`.
    #[must_use]
    pub fn new(client: Client, dir: PathBuf) -> Self {
        let config = read_json::<Config>(&dir.join("config.json")).unwrap_or_default();
        let record = read_json::<Record>(&dir.join("record.json")).unwrap_or_default();

        let state = if Self::is_supported() && config.enabled {
            SearchBackfillState::Starting
        } else {
            SearchBackfillState::Off
        };

        Self {
            inner: Arc::new(Inner {
                client,
                dir,
                state: Mutex::new(State {
                    config,
                    record,
                    allowed: true,
                }),
                status: SharedObservable::new(SearchBackfillStatus {
                    state,
                    rooms: 0,
                    rooms_done: 0,
                }),
                has_key_backup: AtomicBool::new(true),
                changes: watch::Sender::new(()),
            }),
            guard: Arc::new(Guard(Mutex::new(None))),
        }
    }

    /// Whether the user wants the index filled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.inner.state().config.enabled
    }

    /// Set whether the user wants the index filled. Switching it off stops
    /// a run where it is and keeps what it has reached.
    pub fn set_enabled(&self, enabled: bool) {
        {
            let mut state = self.inner.state();
            if state.config.enabled == enabled {
                return;
            }
            state.config.enabled = enabled;
            write_atomically(&self.inner.dir.join("config.json"), &state.config);
        }

        if enabled {
            self.start();
        } else {
            self.inner.set_state(SearchBackfillState::Off);
        }
        self.inner.changes.send_replace(());
    }

    /// How far back the index is filled, in weeks; [`BACKFILL_EVERYTHING`]
    /// for the whole of every room.
    #[must_use]
    pub fn depth_weeks(&self) -> u64 {
        self.inner.state().config.depth_weeks
    }

    /// Set how far back the index is filled. Going deeper has every room
    /// that is not covered that far walked again, starting now; going
    /// shallower removes nothing that was fetched.
    pub fn set_depth_weeks(&self, depth_weeks: u64) {
        {
            let mut state = self.inner.state();
            if state.config.depth_weeks == depth_weeks {
                return;
            }
            state.config.depth_weeks = depth_weeks;
            write_atomically(&self.inner.dir.join("config.json"), &state.config);
        }
        // Ends the wait for the next run; a run that is under way finishes
        // at the depth it began with and the one after it has the new one.
        self.inner.changes.send_replace(());
    }

    /// Say whether the connection there is now may be used. The Android
    /// application says no on a metered one; nothing else says anything.
    pub fn set_network_allowed(&self, allowed: bool) {
        {
            let mut state = self.inner.state();
            if state.allowed == allowed {
                return;
            }
            state.allowed = allowed;
        }
        self.inner.changes.send_replace(());
    }

    /// The sweep as a whole.
    #[must_use]
    pub fn status(&self) -> SearchBackfillStatus {
        self.inner.status.get()
    }

    /// The sweep as a whole, and its changes.
    #[must_use]
    pub fn subscribe_status(&self) -> Subscriber<SearchBackfillStatus> {
        self.inner.status.subscribe()
    }

    /// How far back the given room has been covered. `None` for a room
    /// the sweep has not reached, which is also every room it does not
    /// cover: one that is not encrypted is searched by the homeserver.
    #[must_use]
    pub fn coverage(&self, room_id: &RoomId) -> Option<RoomCoverage> {
        let state = self.inner.state();
        let record = state.record.rooms.get(room_id)?;
        // The floor moves on with the clock, so a room walked to an older
        // floor is covered to this one.
        let floor_ms = depth_floor(state.config.depth_weeks, now_ms());
        Some(RoomCoverage {
            reached_ms: record.reached_ms,
            reached_start: record.reached_start,
            is_complete: record.covers(floor_ms),
        })
    }

    /// Whether this device had a key backup to ask when the last run began.
    /// `true` before any run. Without one, "covered" only means fetched:
    /// a message the device has no keys for is not in the index.
    #[must_use]
    pub fn has_key_backup(&self) -> bool {
        self.inner.has_key_backup.load(Ordering::Relaxed)
    }

    /// Forget how far every room was covered, so that the next run walks
    /// them all again. For when the index was emptied.
    pub fn forget(&self) {
        let mut state = self.inner.state();
        state.record = Record::default();
        write_atomically(&self.inner.dir.join("record.json"), &state.record);
    }

    /// Start the runs, if they are wanted and not started. They go on for
    /// as long as a handle to this is held.
    pub fn start(&self) {
        if !Self::is_supported() || !self.is_enabled() {
            return;
        }

        let mut slot = self.guard.0.lock().expect("mutex is not poisoned");
        if slot.is_some() {
            return;
        }

        let inner = Arc::downgrade(&self.inner);
        let handle = RUNTIME.spawn(async move {
            sleep(START_DELAY).await;

            loop {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                // Subscribed before the run, so a change made during it
                // is still a change when the run is over.
                let mut changes = inner.changes.subscribe();

                let mut wait = RERUN_INTERVAL;
                if inner.state().config.enabled {
                    let run = inner.run_once().await;
                    info!(?run, "The search index was filled");
                    if run.rooms_done < run.rooms {
                        wait = RERUN_INTERVAL_UNFINISHED;
                    }
                }
                drop(inner);

                // The next run, or sooner if something changes.
                let _ = tokio::time::timeout(wait, changes.changed()).await;
            }
        });

        *slot = Some(handle.abort_handle());
    }

    /// Stop the runs. What they reached is kept.
    pub fn stop(&self) {
        if let Some(handle) = self.guard.0.lock().expect("mutex is not poisoned").take() {
            handle.abort();
        }
    }

    /// One run, from here and now, with no wait before it. For measuring
    /// and for tests; [`Self::start`] is what an application calls.
    pub async fn run_once(&self) -> SearchBackfillRun {
        self.inner.run_once().await
    }
}

impl Inner {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("mutex is not poisoned")
    }

    fn set_state(&self, new: SearchBackfillState) {
        self.status.update_if(|status| {
            if status.state == new {
                false
            } else {
                status.state = new;
                true
            }
        });
    }

    /// Whether the sweep is wanted and the connection may be used.
    fn may_run(&self) -> (bool, bool) {
        let state = self.state();
        (state.config.enabled, state.allowed)
    }

    /// Wait until the connection may be used. Returns `false` when the
    /// sweep was switched off instead.
    async fn wait_until_wanted(&self) -> bool {
        let mut changes = self.changes.subscribe();

        loop {
            match self.may_run() {
                (false, _) => {
                    self.set_state(SearchBackfillState::Off);
                    return false;
                }
                (true, true) => return true,
                (true, false) => {
                    self.set_state(SearchBackfillState::WaitingForNetwork);
                    if changes.changed().await.is_err() {
                        return false;
                    }
                }
            }
        }
    }

    /// The joined encrypted rooms that are not spaces, the one written in
    /// last first.
    async fn rooms(&self) -> Vec<Room> {
        let mut rooms = Vec::new();

        for room in self.client.joined_rooms() {
            if room.is_space() {
                continue;
            }
            let encryption = match room.encryption_state() {
                EncryptionState::Unknown => room
                    .latest_encryption_state()
                    .await
                    .unwrap_or(EncryptionState::Unknown),
                known => known,
            };
            // An unencrypted room is searched by the homeserver, and what
            // would be fetched for it would never be asked of the index.
            if encryption.is_encrypted() {
                rooms.push(room);
            }
        }

        rooms.sort_by_key(|room| std::cmp::Reverse(room.latest_event_timestamp()));
        rooms
    }

    /// One run over every room.
    async fn run_once(&self) -> SearchBackfillRun {
        let started = std::time::Instant::now();
        let mut run = SearchBackfillRun::default();

        let Some(event_cache) = self.client.event_cache().cloned() else {
            warn!("The event cache is disabled, the search index cannot be filled");
            return run;
        };

        self.has_key_backup.store(
            self.client.encryption().backups().are_enabled().await,
            Ordering::Relaxed,
        );

        let now_ms = now_ms();
        let depth_weeks = self.state().config.depth_weeks;
        let floor_ms = depth_floor(depth_weeks, now_ms);
        let rooms = self.rooms().await;
        run.rooms = rooms.len();

        // How far each room has to be walked in this run: to where the
        // last complete walk began, or for a room that never had one, to
        // the floor.
        let mut pending: Vec<(Room, u64)> = {
            let state = self.state();
            rooms
                .into_iter()
                .map(|room| {
                    // A room covered to a shallower depth than there is
                    // now counts as one that was never finished.
                    let complete_at_ms = state
                        .record
                        .rooms
                        .get(room.room_id())
                        .filter(|record| record.covers(floor_ms))
                        .and_then(|record| record.complete_at_ms);
                    (room, walk_target(complete_at_ms, floor_ms))
                })
                .collect()
        };

        let total = u32::try_from(run.rooms).unwrap_or(u32::MAX);
        let mut done: u32 = 0;
        self.status.set(SearchBackfillStatus {
            state: SearchBackfillState::Running,
            rooms: total,
            rooms_done: done,
        });

        'passes: for (weeks, budget) in passes(depth_weeks) {
            let pass_floor_ms = depth_floor(weeks, now_ms);
            let mut still_pending = Vec::new();

            for (room, final_target_ms) in pending {
                if !self.wait_until_wanted().await {
                    run.interrupted = true;
                    break 'passes;
                }
                self.set_state(SearchBackfillState::Running);

                let target_ms = pass_floor_ms.max(final_target_ms);
                let walk = self
                    .walk_with_retries(&event_cache, &room, target_ms, budget)
                    .await;

                let Some(walk) = walk else {
                    // It could not be paged; the next run tries again.
                    continue;
                };
                run.network_pages += walk.network_pages;
                run.network_events += walk.network_events;

                let is_complete = matches!(walk.end, WalkEnd::Start | WalkEnd::Limit)
                    || (walk.end == WalkEnd::Target && target_ms == final_target_ms);
                // What the room is covered back to now: everything there
                // will ever be of it, the floor of this depth, or — after
                // a walk that only caught up with the last one — what it
                // was covered to before.
                let covered_floor_ms = match walk.end {
                    WalkEnd::Start | WalkEnd::Limit => Some(0),
                    _ if final_target_ms == floor_ms => Some(floor_ms),
                    _ => None,
                };
                self.record_walk(
                    room.room_id(),
                    walk,
                    is_complete.then_some((now_ms, covered_floor_ms)),
                );

                if is_complete {
                    done += 1;
                    self.status.update(|status| status.rooms_done = done);
                } else if walk.end == WalkEnd::Interrupted {
                    run.interrupted = true;
                    break 'passes;
                } else {
                    still_pending.push((room, final_target_ms));
                }

                sleep(ROOM_PAUSE).await;
            }

            pending = still_pending;
            if pending.is_empty() {
                break;
            }
        }

        run.rooms_done = done as usize;
        run.elapsed = started.elapsed();

        if !run.interrupted {
            // A room that spent its budget without reaching the depth
            // is not done, but there is nothing more this run will do
            // about it: the next one carries on from what is stored.
            self.set_state(SearchBackfillState::Done);
        }

        run
    }

    /// Walk a room back, waiting and trying again when the homeserver
    /// does not answer. `None` when it would not answer at all.
    async fn walk_with_retries(
        &self,
        event_cache: &EventCache,
        room: &Room,
        target_ms: u64,
        budget: usize,
    ) -> Option<Walk> {
        for delay in FAILURE_DELAYS {
            match self.walk(event_cache, room, target_ms, budget).await {
                Ok(walk) => return Some(walk),
                Err(error) => {
                    debug!(
                        room = %room.room_id(),
                        "Could not page the room back for the search index: {error}"
                    );
                    self.set_state(SearchBackfillState::WaitingForHomeserver);
                    let mut changes = self.changes.subscribe();
                    let _ = tokio::time::timeout(delay, changes.changed()).await;
                    if !self.may_run().0 {
                        return Some(Walk {
                            end: WalkEnd::Interrupted,
                            reached_ms: None,
                            network_pages: 0,
                            network_events: 0,
                        });
                    }
                    self.set_state(SearchBackfillState::Running);
                }
            }
        }

        warn!(
            room = %room.room_id(),
            "Giving the room up for this run, it could not be paged back"
        );
        None
    }

    /// Walk a room back until an event at least as old as `target_ms`,
    /// the start of the room, or `budget` requests to the homeserver.
    async fn walk(
        &self,
        event_cache: &EventCache,
        room: &Room,
        target_ms: u64,
        budget: usize,
    ) -> Result<Walk, String> {
        let room_id = room.room_id();
        let (cache, _drop_handles) = event_cache
            .room(room_id)
            .await
            .map_err(|error| error.to_string())?;

        // Held for the whole walk and dropped at its end. Dropping the
        // last subscriber is what makes the cache let go of everything but
        // its newest chunk; without one, every event fetched here would
        // stay in memory until the application closed. The SDK's own
        // sweep holds one for the same reason.
        let (loaded, _subscriber) = cache.subscribe().await.map_err(|error| error.to_string())?;

        // What the sweep reached in this room before. Everything newer
        // went through it then, or arrived since and was indexed as it
        // was stored; only what is older can be missing from the index
        // while being in the store — stored by a build that had no index.
        let handed_before_ms = self
            .state()
            .record
            .rooms
            .get(room_id)
            .and_then(|record| record.reached_ms);
        let redaction_rules = room.clone_info().room_version_rules_or_default().redaction;
        let needs_handover = |event: &TimelineEvent| {
            handed_before_ms.is_none_or(|before| {
                event
                    .timestamp()
                    .is_none_or(|timestamp| u64::from(timestamp.get()) < before)
            })
        };

        let mut walk = Walk {
            end: WalkEnd::Target,
            reached_ms: oldest_ms(&loaded),
            network_pages: 0,
            network_events: 0,
        };
        let mut walked = loaded.len();
        let mut to_hand_over: Vec<TimelineEvent> = loaded
            .into_iter()
            .filter(|event| needs_handover(event))
            .collect();
        let mut empty_pages = 0;
        let pagination = cache.pagination();

        while walk.reached_ms.is_none_or(|reached| reached > target_ms) {
            if self.may_run() != (true, true) {
                walk.end = WalkEnd::Interrupted;
                break;
            }
            if walk.network_pages >= budget {
                walk.end = WalkEnd::Budget;
                break;
            }
            if walked >= MAX_WALK_EVENTS {
                walk.end = WalkEnd::Limit;
                break;
            }

            let outcome = pagination
                .run_backwards_once(PAGE_SIZE)
                .await
                .map_err(|error| error.to_string())?;

            if let Some(oldest) = oldest_ms(&outcome.events) {
                walk.reached_ms = Some(
                    walk.reached_ms
                        .map_or(oldest, |reached| reached.min(oldest)),
                );
            }
            walked += outcome.events.len();
            let is_empty = outcome.events.is_empty();
            trace!(
                %room_id,
                from_network = outcome.from_network,
                events = outcome.events.len(),
                reached_start = outcome.reached_start,
                "One page back"
            );

            if outcome.from_network {
                // Indexed by the SDK as the cache stored them, and again
                // if they could only be decrypted a moment later.
                walk.network_pages += 1;
                walk.network_events += outcome.events.len();
            } else {
                to_hand_over.extend(
                    outcome
                        .events
                        .into_iter()
                        .filter(|event| needs_handover(event)),
                );
                if to_hand_over.len() >= HANDOVER_BATCH {
                    hand_over(
                        room,
                        &cache,
                        &redaction_rules,
                        std::mem::take(&mut to_hand_over),
                    )
                    .await;
                }
            }

            if outcome.reached_start {
                walk.end = WalkEnd::Start;
                break;
            }

            // A request that brings nothing new is not a stall: it is a gap
            // in what the device already holds being closed, the events
            // on its far side being ones a sync delivered. A device that
            // was online while a room was busy has many, and each costs a
            // request, which the cap of the pass bounds. Only answers
            // from the store that bring nothing could go on forever.
            if is_empty && !outcome.from_network {
                empty_pages += 1;
                if empty_pages >= MAX_EMPTY_PAGES {
                    walk.end = WalkEnd::Budget;
                    break;
                }
            } else {
                empty_pages = 0;
            }

            if outcome.from_network {
                sleep(PAGE_PAUSE).await;
            }
        }

        hand_over(room, &cache, &redaction_rules, to_hand_over).await;

        debug!(%room_id, ?walk, walked, target_ms, budget, "Walked the room back");
        if walk.end == WalkEnd::Budget && walk.network_pages < budget {
            info!(%room_id, ?walk, walked, "The room would not be paged further back");
        }

        Ok(walk)
    }

    /// Keep what a walk reached.
    fn record_walk(&self, room_id: &RoomId, walk: Walk, complete: Option<(u64, Option<u64>)>) {
        let mut state = self.state();
        let record = state.record.rooms.entry(room_id.to_owned()).or_default();

        if let Some(reached) = walk.reached_ms {
            record.reached_ms = Some(record.reached_ms.map_or(reached, |old| old.min(reached)));
        }
        record.reached_start |= walk.end == WalkEnd::Start;
        if let Some((complete_at_ms, covered_floor_ms)) = complete {
            // Worked out before the time is replaced: a record without a
            // floor takes its floor from that time.
            let covered_before = record.covered_floor_ms();
            record.complete_at_ms = Some(complete_at_ms);
            record.complete_floor_ms = covered_floor_ms.or(covered_before);
        }

        write_atomically(&self.dir.join("record.json"), &state.record);
    }
}

/// Hand events that were read from the store to the room's search index.
///
/// The index is fed as the cache stores an event, so what a walk fetches
/// is in it already. What it reads from the store is not necessarily: an
/// event stored before the index was made was never handed over. Adding
/// one that is indexed already does nothing.
async fn hand_over(
    room: &Room,
    cache: &RoomEventCache,
    redaction_rules: &RedactionRules,
    events: Vec<TimelineEvent>,
) {
    if events.is_empty() {
        return;
    }

    if let Err(error) = room
        .client()
        .search_index()
        .lock()
        .await
        .bulk_handle_timeline_event(events.into_iter(), cache, room.room_id(), redaction_rules)
        .await
    {
        debug!(
            room = %room.room_id(),
            "Could not index what was read from the store: {error}"
        );
    }
}

/// The time a room has to be walked back to: where its last complete walk
/// began, less an overlap, and never further than the sweep goes at all.
fn walk_target(complete_at_ms: Option<u64>, floor_ms: u64) -> u64 {
    complete_at_ms.map_or(floor_ms, |at| at.saturating_sub(OVERLAP_MS).max(floor_ms))
}

/// The oldest timestamp among the given events.
fn oldest_ms(events: &[TimelineEvent]) -> Option<u64> {
    events
        .iter()
        .filter_map(|event| event.timestamp())
        .map(|timestamp| u64::from(timestamp.get()))
        .min()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_never_walked_goes_to_the_floor() {
        assert_eq!(walk_target(None, 1_000), 1_000);
    }

    #[test]
    fn a_complete_room_goes_to_its_last_walk_and_an_hour() {
        let floor = 10 * WEEK_MS;
        let complete_at = 22 * WEEK_MS;
        assert_eq!(
            walk_target(Some(complete_at), floor),
            complete_at - OVERLAP_MS
        );
    }

    #[test]
    fn a_walk_older_than_the_floor_goes_to_the_floor() {
        // Not opened for longer than the sweep goes back: the whole of it
        // is walked again, and no further.
        let floor = 10 * WEEK_MS;
        assert_eq!(walk_target(Some(WEEK_MS), floor), floor);
    }

    #[test]
    fn the_passes_end_at_the_whole_depth_and_only_grow() {
        for depth in BACKFILL_DEPTHS {
            let passes = passes(depth);
            assert_eq!(passes.last().map(|pass| pass.0), Some(depth));
            // Everything is written as zero and is the deepest there is.
            let weeks = |pass: &(u64, usize)| {
                if pass.0 == BACKFILL_EVERYTHING {
                    u64::MAX
                } else {
                    pass.0
                }
            };
            assert!(
                passes
                    .windows(2)
                    .all(|pair| weeks(&pair[0]) < weeks(&pair[1]) && pair[0].1 < pair[1].1)
            );
        }
        assert_eq!(passes(4), vec![(1, 10), (4, 150)]);
        assert_eq!(
            passes(BACKFILL_WEEKS),
            vec![(1, 10), (4, 40), (BACKFILL_WEEKS, 150)]
        );
    }

    #[test]
    fn everything_reaches_back_to_the_beginning() {
        assert_eq!(depth_floor(BACKFILL_EVERYTHING, 99 * WEEK_MS), 0);
        assert_eq!(depth_floor(4, 10 * WEEK_MS), 6 * WEEK_MS);
        assert_eq!(depth_floor(52, 10 * WEEK_MS), 0);
    }

    #[test]
    fn the_settings_of_an_older_build_mean_three_months() {
        let config: Config = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
        assert!(!config.enabled);
        assert_eq!(config.depth_weeks, BACKFILL_WEEKS);
    }

    #[test]
    fn a_room_covered_for_three_months_is_not_covered_for_a_year() {
        let now = 100 * WEEK_MS;
        // Finished by a build that knew one depth only.
        let old = RoomRecord {
            complete_at_ms: Some(now),
            ..Default::default()
        };
        assert!(old.covers(depth_floor(BACKFILL_WEEKS, now)));
        assert!(old.covers(depth_floor(4, now)));
        assert!(!old.covers(depth_floor(52, now)));
        assert!(!old.covers(depth_floor(BACKFILL_EVERYTHING, now)));

        // Walked to its first message: no depth asks for more.
        let whole = RoomRecord {
            complete_at_ms: Some(now),
            complete_floor_ms: Some(0),
            ..Default::default()
        };
        assert!(whole.covers(depth_floor(BACKFILL_EVERYTHING, now)));

        // Never finished.
        assert!(!RoomRecord::default().covers(depth_floor(4, now)));
    }

    #[test]
    fn it_is_on_until_switched_off() {
        assert!(Config::default().enabled);
    }

    #[test]
    fn a_record_from_an_older_build_still_reads() {
        let record: Record =
            serde_json::from_str(r#"{"rooms":{"!a:b.c":{"reached_ms":5}}}"#).unwrap();
        let room = &record.rooms[<&RoomId>::try_from("!a:b.c").unwrap()];
        assert_eq!(room.reached_ms, Some(5));
        assert!(!room.reached_start);
        assert_eq!(room.complete_at_ms, None);
    }
}
