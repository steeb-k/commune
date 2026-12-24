//! Fetching media into files the UI can display.
//!
//! The SDK's media API hands back bytes (cached in the store); the UIs want
//! files — Compose decodes a path, and so will any other front end. This
//! writes each fetched media to a stable file under the cache directory,
//! keyed by the request's own unique key, and returns the path. A file that
//! is already there is returned without a fetch.
//!
//! Every write goes to a file beside the final one that is renamed into place
//! once it is whole ([`PartialFile`]), because the "already there" check trusts
//! whatever it finds: a process killed halfway through a write must not leave
//! half a file under the name the next caller looks for.
//!
//! [`fetch_media_file_streamed()`] is the path that does not hold the whole
//! media in memory first: it reads the homeserver's answer a piece at a time
//! and says how far it has got. Its partial file ([`ResumablePartial`]) is
//! the one kind that is meant to outlive a fetch that stopped short, so that
//! the next fetch of the same media asks for the rest only.
//! [`fetch_media_for_export()`] goes the same way into another directory.

use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{Stream, StreamExt};
use matrix_sdk::{
    Client,
    media::{MediaEventContent, MediaFormat, MediaRequestParameters, MediaThumbnailSettings},
};
use ruma::{
    MxcUri, UInt,
    events::{
        room::{
            MediaSource,
            message::{
                AudioMessageEventContent, FileMessageEventContent, FormattedBody,
                ImageMessageEventContent, MessageType, VideoMessageEventContent,
            },
        },
        sticker::StickerEventContent,
    },
};
use tokio::io::AsyncWriteExt;
use tracing::{debug, error, warn};

use crate::{matrix::ext_traits::FormattedBodyExt, paths::DataType, spawn_tokio, utils::StrMutExt};

/// A media message: a message whose content is a file to fetch.
///
/// The application's `MediaMessage` (`src/utils/matrix/media_message.rs`)
/// since Phase 4's module 8: the variants, the caption and the fetch, as
/// bytes or as a file. What stayed behind, as an extension trait over
/// this, is every method that renders a name — "Voice Message", the
/// generated filename of a voice message — because they are sentences, and
/// the save dialog, because it is a widget.
#[derive(Debug, Clone)]
pub enum MediaMessage {
    /// An audio.
    Audio(AudioMessageEventContent),
    /// A file.
    File(FileMessageEventContent),
    /// An image.
    Image(ImageMessageEventContent),
    /// A video.
    Video(VideoMessageEventContent),
    /// A sticker.
    Sticker(Box<StickerEventContent>),
}

impl MediaMessage {
    /// Construct a `MediaMessage` from the given message.
    #[must_use]
    pub fn from_message(msgtype: &MessageType) -> Option<Self> {
        match msgtype {
            MessageType::Audio(c) => Some(Self::Audio(c.clone())),
            MessageType::File(c) => Some(Self::File(c.clone())),
            MessageType::Image(c) => Some(Self::Image(c.clone())),
            MessageType::Video(c) => Some(Self::Video(c.clone())),
            _ => None,
        }
    }

    /// The source of the file of this media.
    ///
    /// An encrypted source carries its keys, which is why a media message
    /// is taken from the event rather than rebuilt from a URI.
    #[must_use]
    pub fn source(&self) -> Option<MediaSource> {
        match self {
            Self::Audio(c) => c.source(),
            Self::File(c) => c.source(),
            Self::Image(c) => c.source(),
            Self::Video(c) => c.source(),
            Self::Sticker(c) => c.source(),
        }
    }

    /// The caption of the media, if any.
    ///
    /// Returns `Some((body, formatted_body))` if the media includes a
    /// caption: a body that is not only whitespace, and its formatted
    /// counterpart with the same rule.
    #[must_use]
    pub fn caption(&self) -> Option<(String, Option<FormattedBody>)> {
        let mut caption = match self {
            Self::Audio(c) => c
                .caption()
                .map(|caption| (caption.to_owned(), c.formatted.clone())),
            Self::File(c) => c
                .caption()
                .map(|caption| (caption.to_owned(), c.formatted.clone())),
            Self::Image(c) => c
                .caption()
                .map(|caption| (caption.to_owned(), c.formatted.clone())),
            Self::Video(c) => c
                .caption()
                .map(|caption| (caption.to_owned(), c.formatted.clone())),
            Self::Sticker(_) => None,
        };

        caption.take_if(|(caption, formatted)| {
            caption.clean_string();
            formatted.clean_string();

            caption.is_empty()
        });

        caption
    }

    /// Fetch the content of this media with the given client.
    ///
    /// Returns an error if something occurred while fetching the content.
    pub async fn into_content(self, client: &Client) -> Result<Vec<u8>, matrix_sdk::Error> {
        let media = client.media();

        macro_rules! content {
            ($event_content:expr) => {{
                Ok(
                    spawn_tokio!(async move { media.get_file(&$event_content, true).await })
                        .await
                        .expect("task was not aborted")?
                        .expect("All media message types have a file"),
                )
            }};
        }

        match self {
            Self::Audio(c) => content!(c),
            Self::File(c) => content!(c),
            Self::Image(c) => content!(c),
            Self::Video(c) => content!(c),
            Self::Sticker(c) => content!(*c),
        }
    }

    /// Fetch the content of this media with the given client into a file,
    /// returning its path.
    ///
    /// Returns `None` if the fetch failed, as [`get_media_file()`] does.
    pub async fn into_file(self, client: &Client) -> Option<PathBuf> {
        let source = self.source()?;
        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };

        get_media_file(client, request).await
    }

    /// Fetch the content of this media into a file for saving elsewhere;
    /// see [`fetch_media_for_export()`].
    pub async fn into_export_file(
        self,
        client: &Client,
    ) -> Result<(PathBuf, bool), MediaExportError> {
        let Some(source) = self.source() else {
            return Err(MediaExportError::Gone(
                "The message carries no file".to_owned(),
            ));
        };
        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };

        fetch_media_for_export(client, request).await
    }

    /// The source of the still picture the sender attached to this media,
    /// if any: the `thumbnail_source` of its info.
    ///
    /// This is what the application's history viewer draws for a video
    /// (`VisualMediaMessage::thumbnail`): the picture the event carries,
    /// never a frame of the video, which would mean fetching the video.
    #[must_use]
    pub fn thumbnail_source(&self) -> Option<MediaSource> {
        match self {
            Self::Image(c) => c.info.as_deref()?.thumbnail_source.clone(),
            Self::Video(c) => c.info.as_deref()?.thumbnail_source.clone(),
            Self::Sticker(c) => c.info.thumbnail_source.clone(),
            Self::Audio(_) | Self::File(_) => None,
        }
    }

    /// Fetch the picture the sender attached to this media into a file,
    /// scaled by the media repo to fit `size` when it can, returning the
    /// path.
    ///
    /// The application's `ThumbnailDownloader` asks the media repo for a
    /// scaled copy of a plain source, since it cannot scale an encrypted
    /// one, and falls back to the whole source; so does this. A media
    /// without an attached picture yields `None`, as the application
    /// leaves its placeholder.
    pub async fn into_thumbnail_file(self, client: &Client, size: u32) -> Option<PathBuf> {
        let source = self.thumbnail_source()?;

        if !matches!(source, MediaSource::Encrypted(_)) {
            let request = MediaRequestParameters {
                source: source.clone(),
                format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(
                    UInt::from(size),
                    UInt::from(size),
                )),
            };
            if let Some(path) = get_media_file(client, request).await {
                return Some(path);
            }
        }

        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };
        get_media_file(client, request).await
    }

    /// Fetch a picture of this media that is cheap to show inline into a
    /// file, scaled to fit `size` when the media repo can do that,
    /// returning the path.
    ///
    /// In order: the picture the sender attached, as
    /// [`into_thumbnail_file()`](Self::into_thumbnail_file) fetches it; a
    /// copy of the media itself scaled by the media repo, which it can
    /// only make of a plain image; and last the media itself, which is all
    /// there is for an encrypted image that came without a thumbnail. Only
    /// an image or a sticker falls through to the last two: a video, an
    /// audio or a file without an attached picture yields `None` rather
    /// than being fetched whole.
    pub async fn into_preview_file(self, client: &Client, size: u32) -> Option<PathBuf> {
        if let Some(path) = self.clone().into_thumbnail_file(client, size).await {
            return Some(path);
        }
        if !matches!(self, Self::Image(_) | Self::Sticker(_)) {
            return None;
        }

        let source = self.source()?;
        if !matches!(source, MediaSource::Encrypted(_)) {
            let request = MediaRequestParameters {
                source: source.clone(),
                format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(
                    UInt::from(size),
                    UInt::from(size),
                )),
            };
            if let Some(path) = get_media_file(client, request).await {
                return Some(path);
            }
        }

        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };
        get_media_file(client, request).await
    }

    /// Fetch the content of this media into a file, saying why when it
    /// cannot be; see [`fetch_media_file()`], whose rules about where this
    /// may be awaited apply.
    pub async fn into_checked_file(self, client: &Client) -> Result<PathBuf, MediaExportError> {
        let Some(source) = self.source() else {
            return Err(MediaExportError::Gone(
                "The message carries no file".to_owned(),
            ));
        };
        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };

        fetch_media_file(client, request).await
    }

    /// Fetch the content of this media into a file without holding it in
    /// memory, telling `progress` how far it has got; see
    /// [`fetch_media_file_streamed()`], whose rules about where this may be
    /// awaited apply.
    pub async fn into_streamed_file(
        self,
        client: &Client,
        progress: Option<&dyn MediaProgress>,
    ) -> Result<PathBuf, MediaExportError> {
        let Some(source) = self.source() else {
            return Err(MediaExportError::Gone(
                "The message carries no file".to_owned(),
            ));
        };
        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };

        fetch_media_file_streamed(client, request, progress).await
    }
}

impl From<AudioMessageEventContent> for MediaMessage {
    fn from(value: AudioMessageEventContent) -> Self {
        Self::Audio(value)
    }
}

impl From<FileMessageEventContent> for MediaMessage {
    fn from(value: FileMessageEventContent) -> Self {
        Self::File(value)
    }
}

impl From<StickerEventContent> for MediaMessage {
    fn from(value: StickerEventContent) -> Self {
        Self::Sticker(value.into())
    }
}

/// Fetch the media for the given request, returning the path of a file
/// holding it.
///
/// Returns `None` if the fetch failed.
pub async fn get_media_file(client: &Client, request: MediaRequestParameters) -> Option<PathBuf> {
    let dir = DataType::Cache.dir_path().join("media");
    let file_name = media_file_name(&request);
    let path = dir.join(&file_name);

    if path.exists() {
        return Some(path);
    }

    let client = client.clone();
    let bytes = spawn_tokio!(async move { client.media().get_media_content(&request, true).await })
        .await
        .expect("task was not aborted")
        .inspect_err(|fetch_error| {
            error!("Could not fetch media: {fetch_error}");
        })
        .ok()?;

    // Under another name and renamed into place: this used to write straight
    // to `path`, and a process killed during the write left a truncated file
    // that the `exists()` above then took for the whole media forever.
    let written = spawn_tokio!(async move { write_whole_file(&dir, &file_name, bytes).await })
        .await
        .expect("task was not aborted");

    match written {
        Ok(path) => Some(path),
        Err(write_error) => {
            error!("Could not write media file: {write_error}");
            None
        }
    }
}

/// Fetch the media for the given request into the same file
/// [`get_media_file()`] would, saying why when it cannot be.
///
/// Two things set it apart from that function, and both are why the
/// full-screen viewers of the Kotlin application call this one:
///
/// * It runs where it is awaited instead of on tasks of its own, so dropping
///   the future — or aborting the task it is awaited on — stops the fetch. It
///   therefore **must be awaited on the Tokio runtime**.
/// * The file is written under another name and renamed into place, so a fetch
///   cut short never leaves half a file where the next caller's `exists()`
///   would take it for the whole one.
///
/// The media still arrives in memory before it is written: the SDK's
/// `get_media_content()` hands back a `Vec<u8>` and offers no stream, so
/// there is no progress to report from here.
/// [`fetch_media_file_streamed()`] is the one that has some.
pub async fn fetch_media_file(
    client: &Client,
    request: MediaRequestParameters,
) -> Result<PathBuf, MediaExportError> {
    let dir = DataType::Cache.dir_path().join("media");
    let file_name = media_file_name(&request);
    let path = dir.join(&file_name);

    if path.exists() {
        return Ok(path);
    }

    let bytes = client
        .media()
        .get_media_content(&request, true)
        .await
        .map_err(|fetch_error| {
            error!("Could not fetch media: {fetch_error}");
            MediaExportError::from_sdk(&fetch_error)
        })?;

    write_whole_file(&dir, &file_name, bytes)
        .await
        .map_err(|write_error| {
            error!("Could not write media file: {write_error}");
            MediaExportError::Unreachable(write_error.to_string())
        })
}

/// What sets the name of a file that is still being written apart from the
/// name it will have. A cache file name is alphanumerics and underscores, so
/// no finished file can carry it.
const PARTIAL_MARKER: &str = ".partial-";

/// A file on its way into the cache: written beside the name it is meant for
/// and renamed onto it once it is whole.
///
/// Dropping one that was never committed removes the file, which is what makes
/// a fetch that failed, or whose future was dropped, leave nothing behind.
struct PartialFile {
    /// Where the file is while it is being written.
    path: PathBuf,
    /// Whether the file was renamed into place.
    committed: bool,
}

impl PartialFile {
    /// A name for a partial file of `file_name` in `dir`, which no other
    /// write of this process or another shares. Nothing is created.
    fn new(dir: &Path, file_name: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};

        static COUNTER: AtomicU64 = AtomicU64::new(0);

        Self {
            path: dir.join(format!(
                "{file_name}{PARTIAL_MARKER}{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed),
            )),
            committed: false,
        }
    }

    /// Where to write.
    fn path(&self) -> &Path {
        &self.path
    }

    /// Rename the file onto `destination`. If that fails the file is removed.
    async fn commit(mut self, destination: &Path) -> std::io::Result<()> {
        tokio::fs::rename(&self.path, destination).await?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if !self.committed {
            // It may never have been created, which is as good as removed.
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Write `bytes` to `file_name` in `dir` so that the name only ever holds
/// the whole of them, returning the path.
async fn write_whole_file(dir: &Path, file_name: &str, bytes: Vec<u8>) -> std::io::Result<PathBuf> {
    let path = dir.join(file_name);
    let partial = PartialFile::new(dir, file_name);

    tokio::fs::create_dir_all(dir).await?;
    tokio::fs::write(partial.path(), bytes).await?;
    partial.commit(&path).await?;

    Ok(path)
}

/// What ends the name of a partial file that a later fetch may pick up where
/// an earlier one stopped; see [`ResumablePartial`].
const RESUME_SUFFIX: &str = ".partial-resume";

/// What ends the name of the file beside a resumable partial file that says
/// what the partial file is a part of; see [`ResumeMeta`].
const RESUME_META_SUFFIX: &str = ".partial-resume.meta";

/// What the homeserver said about a media when the fetch of it began, kept
/// beside the partial file so that a later fetch can tell whether what it is
/// offered now is the rest of the same bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ResumeMeta {
    /// How many bytes the whole is, if the homeserver said.
    total: Option<u64>,
    /// The `ETag` of the answer.
    etag: Option<String>,
    /// The `Last-Modified` of the answer.
    last_modified: Option<String>,
}

impl ResumeMeta {
    /// What to send as `If-Range`, so that a homeserver whose file changed
    /// answers with the whole of the new one rather than a part of it.
    ///
    /// Only a strong entity tag or a date may go there. Synapse's `ETag: 1`
    /// is neither, and a homeserver that sends nothing usable is checked by
    /// the total alone — and by the hash, for an encrypted media.
    fn if_range(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .filter(|etag| etag.len() >= 2 && etag.starts_with('"') && etag.ends_with('"'))
            .or(self.last_modified.as_deref())
    }
}

/// The parts of a `Content-Range` header of the form `bytes 5-9/10`: the
/// first byte, the last byte, and the size of the whole unless it is `*`.
fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let (range, whole) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.trim().split_once('-')?;
    let first = first.trim().parse().ok()?;
    let last = last.trim().parse().ok()?;
    let whole = match whole.trim() {
        "*" => None,
        size => Some(size.parse().ok()?),
    };

    (first <= last && whole.is_none_or(|whole| last < whole)).then_some((first, last, whole))
}

/// Whether a `206 Partial Content` answer is the rest of the media that
/// `have` bytes of are on the disk, described by `meta`. If it is, the
/// description to go on with, which has the size of the whole when the
/// answer is the first to say it.
///
/// Anything that does not add up — a range that starts elsewhere, another
/// total, another entity tag — is a reason to start again from nothing
/// rather than to stitch two things together.
fn check_range_answer(
    have: u64,
    meta: &ResumeMeta,
    content_range: Option<&str>,
    etag: Option<&str>,
) -> Option<ResumeMeta> {
    let (first, _, whole) = parse_content_range(content_range?)?;

    if first != have {
        return None;
    }
    if let (Some(before), Some(now)) = (meta.total, whole)
        && before != now
    {
        return None;
    }
    if let (Some(before), Some(now)) = (meta.etag.as_deref(), etag)
        && before != now
    {
        return None;
    }

    Some(ResumeMeta {
        total: whole.or(meta.total),
        ..meta.clone()
    })
}

/// The resumable partial files that fetches of this process are writing.
fn claimed_partials() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<PathBuf>> {
    static CLAIMED: Mutex<std::collections::BTreeSet<PathBuf>> =
        Mutex::new(std::collections::BTreeSet::new());

    CLAIMED.lock().expect("mutex is not poisoned")
}

/// What becomes of a [`ResumablePartial`] when it is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartialFate {
    /// It stays, for a later fetch to go on from, unless it is empty.
    Keep,
    /// It is removed.
    Remove,
    /// It is not this fetch's to touch anymore.
    Leave,
}

/// What a streamed fetch writes the homeserver's answer to, as it came —
/// still encrypted, for an encrypted media — before the result is moved
/// under the name the media is looked for by.
///
/// Unlike a [`PartialFile`] it has a name a later fetch of the same media
/// finds again, and it outlives a fetch that failed or was dropped: that is
/// what a download resumes from. [`ResumeMeta`] is kept in a file beside it.
///
/// Only one fetch may write one at a time. Within the process that is a
/// registry; across processes it is an advisory lock on the file, on the
/// platforms where the standard library has one (not Android, where the
/// application is a single process). A fetch that finds the file taken gets
/// a file of its own that resumes nothing and is removed when it is dropped.
struct ResumablePartial {
    /// Where the answer is written.
    path: PathBuf,
    /// Where what is known about the answer is written.
    meta_path: PathBuf,
    /// The handle that holds the lock on the file.
    lock: Option<std::fs::File>,
    /// Whether this is the file a later fetch finds, rather than one of this
    /// fetch's own.
    resumable: bool,
    /// What happens to the file when this is dropped.
    fate: PartialFate,
}

impl ResumablePartial {
    /// The partial file of `file_name` in `dir`, with whatever an earlier
    /// fetch left in it — or a new one of this fetch's own when another
    /// fetch is writing that one.
    ///
    /// This touches the disk without yielding; call it where blocking is
    /// allowed.
    fn claim(dir: &Path, file_name: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;

        let path = dir.join(format!("{file_name}{RESUME_SUFFIX}"));
        let meta_path = dir.join(format!("{file_name}{RESUME_META_SUFFIX}"));

        if !claimed_partials().insert(path.clone()) {
            return Ok(Self::unshared(dir, file_name));
        }
        // From here on dropping `this` gives the claim back.
        let mut this = Self {
            path,
            meta_path,
            lock: None,
            resumable: true,
            fate: PartialFate::Leave,
        };

        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&this.path)?;
        if matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            // Another process is writing it. It is theirs.
            return Ok(Self::unshared(dir, file_name));
        }

        this.lock = Some(file);
        this.fate = PartialFate::Keep;
        Ok(this)
    }

    /// A partial file no other fetch shares and no later fetch finds.
    fn unshared(dir: &Path, file_name: &str) -> Self {
        let path = PartialFile::new(dir, file_name).path().to_owned();

        Self {
            meta_path: path.clone(),
            path,
            lock: None,
            resumable: false,
            fate: PartialFate::Remove,
        }
    }

    /// Where the answer is written.
    fn path(&self) -> &Path {
        &self.path
    }

    /// How much of the media an earlier fetch left here, and what the
    /// homeserver had said about it then.
    ///
    /// `None` when there is nothing to go on from: no bytes, no readable
    /// description of them, or more bytes than the whole was said to be.
    fn stored(&self) -> Option<(u64, ResumeMeta)> {
        if !self.resumable {
            return None;
        }

        let have = std::fs::metadata(&self.path).ok()?.len();
        if have == 0 {
            return None;
        }
        let meta: ResumeMeta =
            serde_json::from_slice(&std::fs::read(&self.meta_path).ok()?).ok()?;
        if meta.total.is_some_and(|total| have > total) {
            return None;
        }

        Some((have, meta))
    }

    /// Whether what is written is kept when a fetch stops short. A file
    /// that resumes nothing never is.
    fn keep_unfinished(&mut self, keep: bool) {
        if !keep || !self.resumable {
            self.fate = PartialFate::Remove;
        } else {
            self.fate = PartialFate::Keep;
        }
    }

    /// Open the file for writing the answer described by `meta` from
    /// `offset` on, which is either what [`stored()`](Self::stored) said is
    /// there or zero.
    ///
    /// Starting from zero starts a new file rather than emptying the old
    /// one: a write of a fetch that was dropped a moment ago may still be
    /// on its way to the disk, and it must not land in what replaces it.
    fn begin(&mut self, offset: u64, meta: &ResumeMeta) -> std::io::Result<tokio::fs::File> {
        use std::io::Seek;

        if offset == 0 || self.lock.is_none() {
            self.lock = None;
            let _ = std::fs::remove_file(&self.path);
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&self.path)?;
            // Nobody else can hold the lock of a file that did not exist.
            let _ = file.try_lock();
            self.lock = Some(file);
        }
        self.write_meta(meta)?;

        let mut file = self
            .lock
            .as_ref()
            .expect("the file was opened above")
            .try_clone()?;
        file.seek(std::io::SeekFrom::Start(offset))?;

        Ok(tokio::fs::File::from_std(file))
    }

    /// Write down what is known about the answer.
    fn write_meta(&self, meta: &ResumeMeta) -> std::io::Result<()> {
        if !self.resumable {
            return Ok(());
        }

        std::fs::write(&self.meta_path, serde_json::to_vec(meta)?)
    }

    /// Remove the file, which is of no use to a later fetch.
    fn discard(mut self) {
        self.fate = PartialFate::Remove;
    }

    /// Rename the file onto `destination`. If that fails the file is removed.
    async fn commit(mut self, destination: &Path) -> std::io::Result<()> {
        self.fate = PartialFate::Remove;
        // Not every platform renames a file that is open.
        self.lock = None;
        tokio::fs::rename(&self.path, destination).await?;
        Ok(())
    }
}

impl Drop for ResumablePartial {
    fn drop(&mut self) {
        self.lock = None;

        let keep = match self.fate {
            PartialFate::Keep => {
                std::fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > 0)
            }
            PartialFate::Remove => false,
            PartialFate::Leave => true,
        };
        if !keep {
            // Either may not be there, which is as good as removed.
            let _ = std::fs::remove_file(&self.path);
            if self.resumable {
                let _ = std::fs::remove_file(&self.meta_path);
            }
        }

        if !self.resumable {
            return;
        }
        claimed_partials().remove(&self.path);

        if keep
            && self.fate == PartialFate::Keep
            && let Some(dir) = self.path.parent()
        {
            // One more partial file is kept than before: see that they are
            // still within their bounds.
            let dir = dir.to_owned();
            let tidy = move || {
                tidy_partials(&dir, STALE_PARTIAL_AGE, PARTIAL_STORE_LIMIT);
            };
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn_blocking(tidy);
            } else {
                tidy();
            }
        }
    }
}

/// Remove the partial file at `path`, and the file beside it if it is a
/// resumable one, unless a fetch is writing it. Returns whether it went.
fn remove_partial(path: &Path) -> bool {
    let is_resumable = path.to_string_lossy().ends_with(RESUME_SUFFIX);

    // Held across the removal, so that no fetch of this process claims the
    // file between the look and the removal.
    let claimed = claimed_partials();
    if claimed.contains(path) {
        return false;
    }
    if is_resumable
        && let Ok(file) = std::fs::File::open(path)
        && matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        // A fetch of another process is writing it.
        return false;
    }

    let removed = std::fs::remove_file(path).is_ok();
    if is_resumable {
        let mut meta_path = path.as_os_str().to_owned();
        meta_path.push(".meta");
        let _ = std::fs::remove_file(meta_path);
    }

    removed
}

/// Keep the partial files in `dir` within their bounds, returning how many
/// were removed:
///
/// * One that was last written longer ago than `max_age` goes. A
///   [`PartialFile`] removes itself, except when the process is killed first,
///   and a [`ResumablePartial`] is only worth keeping for as long as somebody
///   may still ask for the media again.
/// * The resumable ones together take no more than `max_total` bytes: the ones
///   written longest ago go first. The newest always stays, whatever its size,
///   because it is the one most likely to be asked for again.
///
/// One that a fetch is writing right now is left alone — by its age if it
/// is a [`PartialFile`], and because it is claimed if it is resumable.
fn tidy_partials(dir: &Path, max_age: Duration, max_total: u64) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    // The path, the size and the age of each partial file.
    let partials: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(PARTIAL_MARKER))
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            let age = metadata.modified().ok()?.elapsed().unwrap_or_default();
            Some((entry.path(), metadata.len(), age))
        })
        .collect();

    let mut removed = 0;
    let mut resumable = Vec::new();

    for (path, len, age) in partials {
        let name = path.to_string_lossy();

        if let Some(data_path) = name.strip_suffix(".meta")
            && data_path.ends_with(RESUME_SUFFIX)
            && Path::new(data_path).exists()
        {
            // It shares the fate of the file it describes.
            continue;
        }

        if age >= max_age {
            if remove_partial(&path) {
                removed += 1;
            }
        } else if name.ends_with(RESUME_SUFFIX) {
            resumable.push((age, len, path.clone()));
        }
    }

    // The newest first.
    resumable.sort();
    let mut kept = None::<u64>;
    for (_, len, path) in resumable {
        if claimed_partials().contains(&path) {
            // Being written: neither counted nor removed.
            continue;
        }
        match kept {
            Some(bytes) if bytes.saturating_add(len) > max_total => {
                if remove_partial(&path) {
                    removed += 1;
                }
            }
            _ => kept = Some(kept.unwrap_or_default().saturating_add(len)),
        }
    }

    removed
}

/// Something that wants to know how far a streamed fetch has got.
pub trait MediaProgress: Send + Sync {
    /// `received` bytes have arrived, out of `total` when the homeserver said
    /// how many there would be.
    ///
    /// Called from the task doing the fetch, between two pieces: it must
    /// not block. The first call says what an earlier fetch of the same
    /// media had already brought in — zero, unless this one resumes it —
    /// and the last says the whole.
    fn progress(&self, received: u64, total: Option<u64>);
}

/// Decides which steps of a fetch are worth telling a [`MediaProgress`]
/// about: a homeserver sends a large file in thousands of pieces, and a
/// listener on the far side of an FFI wants about a hundred calls.
#[derive(Debug)]
struct ProgressMeter {
    /// The bytes that have arrived.
    received: u64,
    /// The bytes that are expected, if that is known.
    total: Option<u64>,
    /// The count that was last reported.
    reported: u64,
    /// How many bytes must arrive between two reports.
    step: u64,
}

impl ProgressMeter {
    /// The least there is between two reports.
    const MIN_STEP: u64 = 64 * 1024;
    /// The most there is between two reports, so that a very large file
    /// still moves its bar visibly on a slow connection.
    const MAX_STEP: u64 = 1024 * 1024;
    /// The step when the size is not known.
    const UNKNOWN_STEP: u64 = 256 * 1024;

    #[cfg(test)]
    fn new(total: Option<u64>) -> Self {
        Self::resumed(0, total)
    }

    /// A meter for a fetch that begins with `offset` bytes already there
    /// from an earlier one, out of `total`.
    fn resumed(offset: u64, total: Option<u64>) -> Self {
        Self {
            received: offset,
            total,
            reported: offset,
            step: total.map_or(Self::UNKNOWN_STEP, |total| {
                (total / 100).clamp(Self::MIN_STEP, Self::MAX_STEP)
            }),
        }
    }

    /// The total to tell a listener: the announced one for as long as it has
    /// not been proven wrong by more bytes than it promised.
    fn total(&self) -> Option<u64> {
        self.total.filter(|total| self.received <= *total)
    }

    /// The first report: what was already there, out of the total.
    fn start(&self) -> (u64, Option<u64>) {
        (self.received, self.total())
    }

    /// Count `bytes` more, returning what to report if it is time to.
    fn advance(&mut self, bytes: u64) -> Option<(u64, Option<u64>)> {
        self.received = self.received.saturating_add(bytes);

        let due = self.received - self.reported >= self.step || Some(self.received) == self.total;
        if !due {
            return None;
        }

        self.reported = self.received;
        Some((self.received, self.total()))
    }

    /// The last report: everything that arrived, which is now the total
    /// whatever was announced.
    fn finish(&self) -> (u64, Option<u64>) {
        (self.received, Some(self.received))
    }
}

/// The pieces of ciphertext an [`AttachmentDecryptor`] is given to read, one
/// at a time as they arrive.
///
/// The decryptor wraps a blocking reader and takes an empty read for the end
/// of the attachment, checking the hash there and then. So this must only be
/// read while it holds something, until the stream really has ended — which
/// is what `is_empty()` is for.
///
/// [`AttachmentDecryptor`]: matrix_sdk_base::crypto::AttachmentDecryptor
#[derive(Debug, Clone, Default)]
struct ChunkFeed(Arc<Mutex<(Vec<u8>, usize)>>);

impl ChunkFeed {
    /// Replace what is held, all of which has been read, with `bytes`.
    fn refill(&self, bytes: &[u8]) {
        let mut held = self.0.lock().expect("mutex is not poisoned");
        held.0.clear();
        held.0.extend_from_slice(bytes);
        held.1 = 0;
    }

    /// Whether everything held has been read.
    fn is_empty(&self) -> bool {
        let held = self.0.lock().expect("mutex is not poisoned");
        held.1 >= held.0.len()
    }
}

impl Read for ChunkFeed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut held = self.0.lock().expect("mutex is not poisoned");
        let (bytes, position) = &mut *held;
        let count = buf.len().min(bytes.len() - *position);

        buf[..count].copy_from_slice(&bytes[*position..*position + count]);
        *position += count;

        Ok(count)
    }
}

/// How long a streamed fetch waits for the homeserver's answer to begin, and
/// then for each next piece of it, before it gives up. There is no limit on
/// the whole: nobody knows the size of the file or the speed of the network.
const STREAM_STALL: Duration = Duration::from_mins(1);

/// How much is gathered before it is handed to the file.
const WRITE_BUFFER: usize = 256 * 1024;

/// How old a partial file must be before a later fetch clears it away. For
/// a resumable one this is how long a download that stopped can still be
/// picked up.
const STALE_PARTIAL_AGE: Duration = Duration::from_hours(24);

/// How many bytes the resumable partial files of one directory may take
/// together; see [`tidy_partials()`].
const PARTIAL_STORE_LIMIT: u64 = 1024 * 1024 * 1024;

/// An answer of the homeserver to write to a [`ResumablePartial`].
struct StreamedAnswer<S> {
    /// The pieces of the body.
    chunks: S,
    /// Where in the media the body begins: zero, or what the partial file
    /// already holds when the homeserver agreed to send the rest.
    offset: u64,
    /// What the homeserver said about the media. Its total is passed on to
    /// the progress, and a body that ends short of it is an error.
    meta: ResumeMeta,
    /// Whether a later fetch can go on from what this one wrote, which is
    /// whether the homeserver serves ranges.
    resumable: bool,
}

/// Write the given answer to `partial` and move the media it completes to
/// `file_name` in `dir`, decrypted when `encryption` is given, returning the
/// path.
///
/// The file only appears under its name once every piece has been written
/// and — for an encrypted media — the hash of the whole ciphertext has
/// matched. What the partial file holds is the answer as it came, so an
/// encrypted media is decrypted from it in a second pass, and it is that
/// pass that checks the hash: over every byte, whichever fetch wrote it.
///
/// If the body fails, stalls or ends short, or this future is dropped, what
/// has arrived stays in the partial file when the answer is resumable, and
/// nothing is left when it is not. What does not decrypt is never kept.
async fn write_answer_to_file<S, B>(
    answer: StreamedAnswer<S>,
    mut partial: ResumablePartial,
    dir: &Path,
    file_name: &str,
    encryption: Option<matrix_sdk::encryption::MediaEncryptionInfo>,
    progress: Option<&dyn MediaProgress>,
    stall: Duration,
) -> Result<PathBuf, MediaExportError>
where
    S: Stream<Item = Result<B, String>>,
    B: AsRef<[u8]>,
{
    let StreamedAnswer {
        chunks,
        offset,
        mut meta,
        resumable,
    } = answer;
    let report = |(received, total): (u64, Option<u64>)| {
        if let Some(progress) = progress {
            progress.progress(received, total);
        }
    };

    partial.keep_unfinished(resumable);
    let file = partial.begin(offset, &meta).map_err(write_failed)?;

    let mut meter = ProgressMeter::resumed(offset, meta.total);
    report(meter.start());

    let file = match write_body(chunks, file, &mut meter, &report, stall).await {
        Ok(file) => file,
        // What arrived is on its way to the disk, for the next fetch to go
        // on from.
        Err(BodyError::Network(network_error)) => return Err(network_error),
        Err(BodyError::Local(write_error)) => {
            // Nobody can say anymore what the file holds: see
            // `write_body()`. No later fetch may build on it.
            partial.discard();
            return Err(write_failed(write_error));
        }
    };

    if let Some(total) = meta.total
        && meter.received < total
    {
        return Err(MediaExportError::Unreachable(format!(
            "The download ended after {} of {total} bytes",
            meter.received,
        )));
    }

    // A file this path is worth taking for is worth having on the disk
    // before its name says it is whole.
    if let Err(sync_error) = file.sync_data().await {
        partial.discard();
        return Err(write_failed(sync_error));
    }
    drop(file);

    // The partial file is whole now. Say so beside it, so that a fetch that
    // finds it — this one may yet be dropped while it decrypts — asks the
    // homeserver for nothing.
    meta.total = Some(meter.received);
    partial.write_meta(&meta).map_err(write_failed)?;

    let path = dir.join(file_name);
    match encryption {
        None => partial.commit(&path).await.map_err(write_failed)?,
        Some(info) => match decrypt_file(partial.path(), dir, file_name, info).await {
            Ok(()) => partial.discard(),
            // The ciphertext is whole and on the disk; the next fetch goes
            // straight to decrypting it.
            Err(DecryptError::Local(write_error)) => return Err(write_failed(write_error)),
            Err(DecryptError::Mismatch(reason)) => {
                // Not what the sender encrypted. No later fetch may build
                // on it.
                partial.discard();
                return Err(if offset > 0 {
                    // Put together from more than one fetch, so what is
                    // wrong may be the putting together — a part that went
                    // bad on the disk, a homeserver that sent the rest of
                    // something else — and not the media. The next fetch
                    // starts from nothing, in one piece, and its verdict
                    // is the one that counts.
                    error!("A resumed media file does not match its hash: {reason}");
                    MediaExportError::Unreachable(format!(
                        "The file did not match its hash after the download was resumed, \
                         and will be downloaded again: {reason}"
                    ))
                } else {
                    undecryptable(&reason)
                });
            }
        },
    }

    report(meter.finish());

    Ok(path)
}

/// Why the body of an answer did not all get to the file.
#[derive(Debug)]
enum BodyError {
    /// The body failed, or stopped moving. What had arrived before that
    /// was written, in order and without a gap.
    Network(MediaExportError),
    /// The file could not be written. What it holds now is not known.
    Local(std::io::Error),
}

/// Write the pieces of a body to `file` as they come, counting them on
/// `meter` and telling `report`, and hand the file back once everything
/// that arrived has been given to it.
///
/// When the *body* fails or stalls, what had arrived is still flushed: it
/// is what the next fetch goes on from. When a *write* fails, nothing more
/// is written, and the caller must not keep the file. The reason is how the
/// two layers here report an error. A [`tokio::fs::File`] takes a buffer,
/// says it is written, and writes it on another thread; if that write
/// fails, possibly after a part of the buffer reached the disk, the error
/// is what the *next* write is answered with, and it is reported once. A
/// [`tokio::io::BufWriter`] keeps what it was not able to hand over. A
/// flush after the error would therefore put the pieces that came later
/// right behind a piece that is only partly there, and the file would have
/// its full length with a part missing in the middle — which a `Range`
/// request counting from that length would never repair, and which nothing
/// checks in a media that is not encrypted.
async fn write_body<S, B, W>(
    chunks: S,
    file: W,
    meter: &mut ProgressMeter,
    report: &(dyn Fn((u64, Option<u64>)) + Sync),
    stall: Duration,
) -> Result<W, BodyError>
where
    S: Stream<Item = Result<B, String>>,
    B: AsRef<[u8]>,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut writer = tokio::io::BufWriter::with_capacity(WRITE_BUFFER, file);

    let received = async {
        let mut chunks = std::pin::pin!(chunks);
        loop {
            let Ok(next) = tokio::time::timeout(stall, chunks.next()).await else {
                return Err(BodyError::Network(MediaExportError::Unreachable(
                    "The download stopped moving".to_owned(),
                )));
            };
            let Some(chunk) = next else {
                break;
            };
            let chunk = chunk.map_err(|read_error| {
                BodyError::Network(MediaExportError::Unreachable(read_error))
            })?;
            let bytes = chunk.as_ref();
            if bytes.is_empty() {
                continue;
            }

            writer.write_all(bytes).await.map_err(BodyError::Local)?;

            if let Some(step) = meter.advance(bytes.len() as u64) {
                report(step);
            }
        }

        Ok(())
    }
    .await;

    if let Err(BodyError::Local(write_error)) = received {
        // Not flushed, and what the writer still holds goes with it.
        return Err(BodyError::Local(write_error));
    }

    // The writes all went through so far, so what is left goes after them.
    // A failure here is one of the file again, and outranks the body's.
    writer.flush().await.map_err(BodyError::Local)?;
    received?;

    Ok(writer.into_inner())
}

/// The error for a file that could not be written.
#[allow(
    clippy::needless_pass_by_value,
    reason = "it is what `map_err` hands over"
)]
fn write_failed(write_error: std::io::Error) -> MediaExportError {
    error!("Could not write media file: {write_error}");
    MediaExportError::Unreachable(write_error.to_string())
}

/// The error for a media that does not decrypt.
fn undecryptable(reason: &dyn std::fmt::Display) -> MediaExportError {
    MediaExportError::Gone(format!("The file could not be decrypted: {reason}"))
}

/// Why [`decrypt_file()`] did not produce a file.
#[derive(Debug)]
enum DecryptError {
    /// A file could not be read or written. The ciphertext is as it was.
    Local(std::io::Error),
    /// The ciphertext is not what the sender encrypted: its hash is
    /// another, or the description of the attachment cannot be used.
    Mismatch(String),
}

/// Decrypt the attachment in the file at `source` to `file_name` in `dir`.
///
/// The file only appears under its name once the hash of the whole of
/// `source` has matched; until then it is a [`PartialFile`], which is gone
/// if this fails or is dropped. Nothing is held in memory but one piece.
async fn decrypt_file(
    source: &Path,
    dir: &Path,
    file_name: &str,
    info: matrix_sdk::encryption::MediaEncryptionInfo,
) -> Result<(), DecryptError> {
    use matrix_sdk_base::crypto::AttachmentDecryptor;
    use tokio::io::AsyncReadExt;

    let mut reader = ChunkFeed::default();
    let feed = reader.clone();
    let mut decryptor = AttachmentDecryptor::new(&mut reader, info)
        .map_err(|decryptor_error| DecryptError::Mismatch(decryptor_error.to_string()))?;

    let mut source = tokio::fs::File::open(source)
        .await
        .map_err(DecryptError::Local)?;
    let partial = PartialFile::new(dir, file_name);
    let file = tokio::fs::File::create(partial.path())
        .await
        .map_err(DecryptError::Local)?;
    let mut writer = tokio::io::BufWriter::with_capacity(WRITE_BUFFER, file);

    let mut ciphertext = vec![0; WRITE_BUFFER];
    let mut plaintext = vec![0; WRITE_BUFFER];
    loop {
        let count = source
            .read(&mut ciphertext)
            .await
            .map_err(DecryptError::Local)?;
        if count == 0 {
            break;
        }
        feed.refill(&ciphertext[..count]);

        while !feed.is_empty() {
            // The feed never fails, so an error here is the decryptor's.
            let count = decryptor
                .read(&mut plaintext)
                .map_err(|read_error| DecryptError::Mismatch(read_error.to_string()))?;
            writer
                .write_all(&plaintext[..count])
                .await
                .map_err(DecryptError::Local)?;
        }
    }

    // The feed is empty, so this read is the end of the attachment: the
    // decryptor answers it with the verdict on the hash.
    decryptor
        .read(&mut [0])
        .map_err(|hash_error| DecryptError::Mismatch(hash_error.to_string()))?;
    drop(decryptor);

    // Whatever fails from here on, the partial file is removed as it is
    // dropped, so a write that went wrong leaves nothing to trust.
    writer.flush().await.map_err(DecryptError::Local)?;
    let file = writer.into_inner();
    file.sync_data().await.map_err(DecryptError::Local)?;
    drop(file);

    partial
        .commit(&dir.join(file_name))
        .await
        .map_err(DecryptError::Local)
}

/// Where a fetch puts the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    /// The directory the viewers read, where a file that is there is the
    /// media and is never fetched again.
    Cache,
    /// The directory of the files that are fetched to be saved elsewhere
    /// and removed by whoever asked for them.
    Export,
}

impl Destination {
    /// The directory of this destination.
    fn dir(self) -> PathBuf {
        DataType::Cache.dir_path().join(match self {
            Self::Cache => "media",
            Self::Export => "media-export",
        })
    }

    /// The name the finished file of the media kept under `file_name` gets
    /// in this destination.
    ///
    /// In the cache that is the name itself, which is how the next fetch
    /// finds it. An export gets a name of its own every time, see
    /// [`export_file_name()`]. A partial file is named after `file_name` in
    /// both, which is what lets an export that stopped be resumed.
    fn final_name(self, file_name: &str) -> String {
        match self {
            Self::Cache => file_name.to_owned(),
            Self::Export => export_file_name(file_name),
        }
    }
}

/// What sets the name of a finished export apart from the name of the media
/// it is a copy of. Like [`PARTIAL_MARKER`], no name in the cache carries it.
const EXPORT_MARKER: &str = ".export-";

/// A name for one export of the media kept under `file_name`, which no
/// other export of this process or another shares.
///
/// Whoever asks for an export is handed a file to copy and then remove. Two
/// who ask for the same media at once — a save of a room fetches three
/// files at a time, and a room can hold one file twice — used to be handed
/// the same path, and the one who was slower found that the other had
/// removed it. So every export is a file of its own.
fn export_file_name(file_name: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    format!(
        "{file_name}{EXPORT_MARKER}{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
    )
}

/// Remove the finished files in the directory of exports `dir` that were
/// last written longer ago than `max_age`, returning how many went.
///
/// An export is removed by whoever asked for it, once it is copied. One
/// whose asker went away first — the future was dropped between the fetch
/// and the removal, or the process was killed — would stay forever. Nothing
/// says which files are still being copied, so the age is what protects
/// them, as it protects a [`PartialFile`]: a copy does not take a day.
///
/// Partial files are not touched; [`tidy_partials()`] has rules of its own
/// for them. Everything else in the directory is an export, including the
/// ones earlier builds wrote under the bare name of the media.
fn tidy_exports(dir: &Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().contains(PARTIAL_MARKER))
        .filter(|entry| {
            entry.metadata().is_ok_and(|metadata| {
                metadata.is_file()
                    && metadata
                        .modified()
                        .is_ok_and(|modified| modified.elapsed().unwrap_or_default() >= max_age)
            })
        })
        .filter(|entry| std::fs::remove_file(entry.path()).is_ok())
        .count()
}

/// How long there is at least between two sweeps of the exports by
/// [`tidy_exports_sometimes()`].
const EXPORT_SWEEP_INTERVAL: Duration = Duration::from_hours(1);

/// Sweep the directory of exports with [`tidy_exports()`] if that has not
/// been done for a while: on the first export of the process, which is what
/// clears away what a killed process left, and then now and again, for the
/// ones a long-lived process leaves itself.
fn tidy_exports_sometimes() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);

    {
        let mut last = LAST.lock().expect("mutex is not poisoned");
        if last.is_some_and(|last| last.elapsed() < EXPORT_SWEEP_INTERVAL) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }

    tokio::task::spawn_blocking(|| {
        let removed = tidy_exports(&Destination::Export.dir(), STALE_PARTIAL_AGE);
        if removed > 0 {
            warn!("Removed {removed} exported media files that nobody took");
        }
    });
}

/// The name of the file the media for the given request is kept under, in
/// the cache and — with something added, for a partial file or an export —
/// beside it. Every writer of the cache names its file with this.
///
/// The SDK's key for a request is the `mxc:` URI and the format, whether
/// the source is encrypted or not. That is not enough for a file: a plain
/// request for the URI of an encrypted attachment is answered with the
/// ciphertext, and under one name that ciphertext would be handed to
/// whoever asks for the attachment, or the attachment's plaintext to whoever
/// asks for the bytes at the URI — and a partial file of the one would be
/// continued by the other. So the name also says which it is, and for an
/// encrypted source it carries a digest of what decrypts it — the key, the
/// IV and the hash of the ciphertext — so that two descriptions of one URI
/// that disagree do not share a file either.
///
/// A plain thumbnail keeps the name it always had, which is every avatar:
/// nothing encrypted is ever asked for in that format through a plain
/// source and found under the same key.
fn media_file_name(request: &MediaRequestParameters) -> String {
    use matrix_sdk::media::UniqueKey;
    use sha2::{Digest, Sha256};

    let mut name: String = request
        .unique_key()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();

    match &request.source {
        MediaSource::Plain(_) => {
            if matches!(request.format, MediaFormat::File) {
                name.push_str("_plain");
            }
        }
        MediaSource::Encrypted(file) => {
            // A description that cannot be written down still gets a name
            // of its own kind; it will not decrypt either.
            let described = serde_json::to_vec(file).unwrap_or_default();
            let digest = Sha256::digest(&described);
            name.push_str("_enc_");
            name.push_str(&hex::encode(&digest[..8]));
        }
    }

    name
}

/// Fetch the media for the given request into the same file
/// [`fetch_media_file()`] would, without holding it in memory, telling
/// `progress` how far it has got.
///
/// The homeserver's answer is read a piece at a time and written as it
/// comes to a file beside the final one, the partial file. Once it is whole
/// it is renamed into place — or, for an encrypted media, decrypted into
/// place, which is when its hash is checked. Like [`fetch_media_file()`] it
/// runs where it is awaited, so dropping the future stops the fetch; it
/// **must be awaited on the Tokio runtime**.
///
/// # Resuming
///
/// A fetch that stops short — the connection failed, the body stalled, the
/// future was dropped — leaves its partial file where the next fetch of the
/// same media finds it, if the homeserver said it serves ranges
/// (`Accept-Ranges: bytes`). That next fetch asks for the rest only, with a
/// `Range` header, and `progress` begins at what was already there.
///
/// Dropping the future is how a user cancels, and it is treated like any
/// other stop on purpose: this function cannot tell a user who pressed
/// Cancel from one who swiped to the next picture or left the room, and the
/// one who cancels four fifths into a video over a bad connection is the
/// one who is glad of them an hour later. What bounds the cost is
/// [`tidy_partials()`]: a partial file lives for [`STALE_PARTIAL_AGE`], and
/// together they take no more than [`PARTIAL_STORE_LIMIT`].
///
/// The rest is only appended if the answer is `206 Partial Content` for
/// the range that was asked for, of a whole with the same size and — when
/// the homeserver names one — the same entity tag as before; the request
/// carries `If-Range` when there is a validator to put in it. A `200`
/// instead is the whole media again and is written from the start; anything
/// that does not add up, or a `416`, discards the partial file and asks
/// again for everything. For an encrypted media the partial file holds
/// ciphertext, and the hash that is checked before the file takes its name
/// is computed over all of it in one pass at the end, so a part that an
/// earlier fetch wrote is covered exactly like one this fetch wrote.
///
/// Synapse (as of 1.163) ignores `Range` on its media endpoints and does
/// not send `Accept-Ranges`, so against it nothing is kept and every fetch
/// starts from zero, as it did before there was resuming.
///
/// # What it shares with the SDK
///
/// The request is the SDK's in everything but how the body is read: its HTTP
/// client (and so its proxy and TLS settings), its access token, and the
/// endpoint it would pick — the authenticated one where the homeserver has
/// it, the legacy one where it does not.
///
/// It steps aside for [`fetch_media_file()`], which fetches through the SDK
/// into memory, in three cases: a thumbnail, which is small; a session with
/// no access token; and a homeserver that answers with anything but success,
/// because the SDK's own request is the one that knows how to refresh a
/// token, wait out a rate limit and name the error.
///
/// What is streamed is not put in the SDK's media store: the file is the
/// cache. A media the store already holds — one this session sent — is
/// written out from there instead of being fetched.
pub async fn fetch_media_file_streamed(
    client: &Client,
    request: MediaRequestParameters,
    progress: Option<&dyn MediaProgress>,
) -> Result<PathBuf, MediaExportError> {
    fetch_streamed(client, request, Destination::Cache, progress).await
}

/// Fetch the media for the given request into memory and write it to
/// `destination`: what a streamed fetch falls back to.
async fn fetch_whole(
    client: &Client,
    request: MediaRequestParameters,
    destination: Destination,
) -> Result<PathBuf, MediaExportError> {
    if destination == Destination::Cache {
        return fetch_media_file(client, request).await;
    }

    // Not through the SDK's media store: what is fetched to be saved
    // elsewhere is not kept here.
    let bytes = client
        .media()
        .get_media_content(&request, false)
        .await
        .map_err(|fetch_error| {
            error!("Could not fetch media: {fetch_error}");
            MediaExportError::from_sdk(&fetch_error)
        })?;

    let final_name = destination.final_name(&media_file_name(&request));
    write_whole_file(&destination.dir(), &final_name, bytes)
        .await
        .map_err(write_failed)
}

/// What [`fetch_media_file_streamed()`] does, into the directory of
/// `destination`.
#[allow(
    clippy::too_many_lines,
    reason = "the steps of one request, which share its state"
)]
async fn fetch_streamed(
    client: &Client,
    request: MediaRequestParameters,
    destination: Destination,
    progress: Option<&dyn MediaProgress>,
) -> Result<PathBuf, MediaExportError> {
    use matrix_sdk::reqwest::{StatusCode, header};

    if !matches!(request.format, MediaFormat::File) {
        return fetch_whole(client, request, destination).await;
    }

    let dir = destination.dir();
    // What the partial file is named after, so that the next fetch of the
    // same media finds it, and what the finished file is called, which for
    // an export is a name nobody else has.
    let file_name = media_file_name(&request);
    let final_name = destination.final_name(&file_name);
    let path = dir.join(&final_name);
    // A file in the cache is the media. An export is always made anew.
    let is_there = || destination == Destination::Cache && path.exists();

    if is_there() {
        return Ok(path);
    }

    tidy_partials_once(&dir);
    if destination == Destination::Export {
        tidy_exports_sometimes();
    }

    // What the SDK already holds needs no request. An error here only means
    // that the store cannot say, which the request below settles.
    let stored = match client.media_store().lock().await {
        Ok(store) => store.get_media_content(&request).await.ok().flatten(),
        Err(_) => None,
    };
    if let Some(bytes) = stored {
        let size = bytes.len() as u64;
        if let Some(progress) = progress {
            progress.progress(0, Some(size));
        }
        let path = write_whole_file(&dir, &final_name, bytes)
            .await
            .map_err(write_failed)?;
        if let Some(progress) = progress {
            progress.progress(size, Some(size));
        }
        return Ok(path);
    }

    let (uri, encrypted) = match &request.source {
        MediaSource::Plain(uri) => (uri.clone(), None),
        MediaSource::Encrypted(file) => (file.url.clone(), Some((**file).clone())),
    };
    // What decrypts the media, made anew each time it is asked for: it
    // cannot be cloned.
    let encryption = || -> Option<matrix_sdk::encryption::MediaEncryptionInfo> {
        encrypted.clone().map(Into::into)
    };
    if let Some(info) = encryption() {
        // Find out now, not after the download, that it cannot be decrypted.
        matrix_sdk_base::crypto::AttachmentDecryptor::new(&mut std::io::empty(), info)
            .map_err(|decryptor_error| undecryptable(&decryptor_error))?;
    }

    let Some(download) = media_download_request(client, &uri).await? else {
        return fetch_whole(client, request, destination).await;
    };

    let partial = {
        let dir = dir.clone();
        let file_name = file_name.clone();
        tokio::task::spawn_blocking(move || ResumablePartial::claim(&dir, &file_name))
            .await
            .expect("task was not aborted")
            .map_err(write_failed)?
    };
    if is_there() {
        // Another fetch of it finished while this one was getting ready.
        partial.discard();
        return Ok(path);
    }

    let mut stored = partial.stored();

    if let Some((have, meta)) = &stored
        && meta.total == Some(*have)
    {
        // Everything arrived, and the fetch stopped before the file took
        // its name. There is nothing left to ask for.
        let answer = StreamedAnswer {
            chunks: futures_util::stream::empty::<Result<Vec<u8>, String>>(),
            offset: *have,
            meta: meta.clone(),
            resumable: true,
        };
        return write_answer_to_file(
            answer,
            partial,
            &dir,
            &final_name,
            encryption(),
            progress,
            STREAM_STALL,
        )
        .await;
    }

    let (response, offset, meta, resumable) = loop {
        let Some(mut attempt) = download.try_clone() else {
            return fetch_whole(client, request, destination).await;
        };
        // Ranges count the bytes of the media, not of a compressed copy.
        attempt = attempt.header(header::ACCEPT_ENCODING, "identity");
        if let Some((have, meta)) = &stored {
            attempt = attempt.header(header::RANGE, format!("bytes={have}-"));
            if let Some(validator) = meta.if_range() {
                attempt = attempt.header(header::IF_RANGE, validator);
            }
        }

        let response = match tokio::time::timeout(STREAM_STALL, attempt.send()).await {
            Ok(Ok(response)) => response,
            Ok(Err(send_error)) => {
                error!("Could not fetch media: {send_error}");
                return Err(MediaExportError::Unreachable(send_error.to_string()));
            }
            Err(_) => {
                return Err(MediaExportError::Unreachable(
                    "The homeserver did not answer".to_owned(),
                ));
            }
        };

        let status = response.status();
        let header_value = |name: header::HeaderName| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };

        if let Some((have, meta)) = stored.take() {
            if status == StatusCode::PARTIAL_CONTENT {
                let checked = check_range_answer(
                    have,
                    &meta,
                    header_value(header::CONTENT_RANGE).as_deref(),
                    header_value(header::ETAG).as_deref(),
                );
                if let Some(meta) = checked {
                    debug!("Resuming a media fetch at {have} of {:?} bytes", meta.total);
                    break (response, have, meta, true);
                }

                warn!("The rest of a media is not the rest of what is on the disk, starting again");
                continue;
            }
            if status == StatusCode::RANGE_NOT_SATISFIABLE {
                warn!("The homeserver has no rest of a media to send, starting again");
                continue;
            }
            // Anything else is not about the range: a `200` is the whole
            // media, from a homeserver that ignores ranges or whose file
            // changed, and an error is an error.
        }

        if !status.is_success() || status == StatusCode::PARTIAL_CONTENT {
            debug!("Streamed media fetch was answered with {status}, asking through the SDK");
            drop(response);
            let fetched = fetch_whole(client, request, destination).await;
            if fetched.is_ok() {
                partial.discard();
            }
            return fetched;
        }

        let meta = ResumeMeta {
            total: response.content_length(),
            etag: header_value(header::ETAG),
            last_modified: header_value(header::LAST_MODIFIED),
        };
        let serves_ranges = header_value(header::ACCEPT_RANGES)
            .is_some_and(|ranges| ranges.eq_ignore_ascii_case("bytes"));
        break (response, 0, meta, serves_ranges);
    };

    let chunks = futures_util::stream::unfold(response, |mut response| async move {
        match response.chunk().await {
            Ok(Some(chunk)) => Some((Ok(chunk), response)),
            Ok(None) => None,
            Err(read_error) => Some((Err(read_error.to_string()), response)),
        }
    });

    write_answer_to_file(
        StreamedAnswer {
            chunks,
            offset,
            meta,
            resumable,
        },
        partial,
        &dir,
        &final_name,
        encryption(),
        progress,
        STREAM_STALL,
    )
    .await
}

/// The request for the content of the media at `uri`, as the SDK would make
/// it: on the authenticated endpoint when the homeserver supports it, else
/// on the legacy one.
///
/// `None` when the session has no access token, which leaves the fetch to
/// the SDK.
async fn media_download_request(
    client: &Client,
    uri: &MxcUri,
) -> Result<Option<matrix_sdk::reqwest::RequestBuilder>, MediaExportError> {
    use std::borrow::Cow;

    use ruma::api::{
        Metadata, OutgoingRequestExt,
        auth_scheme::SendAccessToken,
        client::{authenticated_media, media},
    };

    let Some(access_token) = client.access_token() else {
        return Ok(None);
    };

    let supported_versions = client
        .supported_versions()
        .await
        .map_err(|versions_error| {
            error!("Could not fetch media: {versions_error}");
            MediaExportError::Unreachable(versions_error.to_string())
        })?;
    let homeserver = client.homeserver();
    let invalid = |reason: &dyn std::fmt::Display| {
        MediaExportError::Gone(format!("The address of the file is not valid: {reason}"))
    };

    // The same test as the SDK's `DefaultMediaFetcher`.
    let use_auth = authenticated_media::get_content::v1::Request::PATH_BUILDER
        .is_supported(&supported_versions);

    let (parts, _) = if use_auth {
        authenticated_media::get_content::v1::Request::from_uri(uri)
            .map_err(|uri_error| invalid(&uri_error))?
            .try_into_http_request::<Vec<u8>>(
                homeserver.as_str(),
                SendAccessToken::IfRequired(&access_token),
                Cow::Borrowed(&supported_versions),
            )
    } else {
        #[allow(deprecated)]
        media::get_content::v3::Request::from_url(uri)
            .map_err(|uri_error| invalid(&uri_error))?
            .try_into_http_request::<Vec<u8>>(
                homeserver.as_str(),
                SendAccessToken::IfRequired(&access_token),
                Cow::Borrowed(&supported_versions),
            )
    }
    .map_err(|request_error| invalid(&request_error))?
    .into_parts();

    Ok(Some(
        client
            .http_client()
            .raw()
            .get(parts.uri.to_string())
            .headers(parts.headers),
    ))
}

/// Bring the partial files in `dir` within their bounds, the first time a
/// streamed fetch into it runs in this process: that is what clears away
/// what a killed process left. After that it happens whenever a fetch
/// leaves a partial file behind.
fn tidy_partials_once(dir: &Path) {
    static DONE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    {
        let mut done = DONE.lock().expect("mutex is not poisoned");
        if done.iter().any(|done| done == dir) {
            return;
        }
        done.push(dir.to_owned());
    }

    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        let removed = tidy_partials(&dir, STALE_PARTIAL_AGE, PARTIAL_STORE_LIMIT);
        if removed > 0 {
            warn!("Removed {removed} unfinished media files");
        }
    });
}

/// Why a media could not be fetched for an export.
///
/// The split is the one a long-running save needs: whether trying again
/// later can help.
#[derive(Debug, Clone)]
pub enum MediaExportError {
    /// The media is not there to fetch and will not be: the homeserver
    /// answered and refused, or what came back could not be decrypted.
    Gone(String),
    /// The homeserver could not be reached, or asked to be left alone for
    /// a while, or the file could not be written. Worth another try.
    Unreachable(String),
}

impl MediaExportError {
    /// Sort the given SDK error into the two kinds.
    #[must_use]
    pub fn from_sdk(error: &matrix_sdk::Error) -> Self {
        let message = error.to_string();

        if let Some(api_error) = error.as_client_api_error() {
            let status = api_error.status_code;
            return if status.is_server_error() || status.as_u16() == 429 {
                Self::Unreachable(message)
            } else {
                Self::Gone(message)
            };
        }

        // Any other HTTP failure never got an answer in the Matrix format:
        // no connection, a timeout, a proxy's error page.
        if matches!(error, matrix_sdk::Error::Http(_)) {
            Self::Unreachable(message)
        } else {
            Self::Gone(message)
        }
    }
}

/// Fetch the media for the given request into a file for saving
/// elsewhere, returning its path and whether the file is the caller's to
/// delete.
///
/// Unlike [`get_media_file()`] this says why a fetch failed, and it keeps
/// nothing: the SDK's media cache is not written to and the file is written
/// outside the directory the viewers read, so saving ten thousand pictures
/// does not leave two more copies of each on the device. A media the
/// viewers already fetched is handed back as it is, and is not the
/// caller's to delete.
///
/// The fetch is the streamed one, [`fetch_media_file_streamed()`], so a
/// room's worth of large videos passes through a piece at a time instead of
/// each being held in memory whole, and one that stopped short is resumed
/// by the next try where the homeserver allows it. It runs on a task of its
/// own, so this may be awaited anywhere and dropping it stops nothing.
///
/// A file that is the caller's to delete is the caller's alone: every call
/// gets one under a name of its own ([`export_file_name()`]), so two saves
/// of the same media at once cannot remove each other's. One that is never
/// removed — the caller was dropped before it got that far — is swept away
/// a day later by [`tidy_exports()`].
pub async fn fetch_media_for_export(
    client: &Client,
    request: MediaRequestParameters,
) -> Result<(PathBuf, bool), MediaExportError> {
    let cached = Destination::Cache.dir().join(media_file_name(&request));
    if cached.exists() {
        return Ok((cached, false));
    }

    let client = client.clone();
    let path =
        spawn_tokio!(
            async move { fetch_streamed(&client, request, Destination::Export, None).await }
        )
        .await
        .expect("task was not aborted")?;

    Ok((path, true))
}

/// Fetch a square thumbnail of the media at the given `mxc:` URI — an
/// avatar — returning the path of a file holding it.
pub async fn get_avatar_file(client: &Client, uri: &MxcUri, size: u32) -> Option<PathBuf> {
    let request = MediaRequestParameters {
        source: MediaSource::Plain(uri.to_owned()),
        format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(
            UInt::from(size),
            UInt::from(size),
        )),
    };

    get_media_file(client, request).await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use futures_util::stream;
    use matrix_sdk::encryption::MediaEncryptionInfo;
    use matrix_sdk_base::crypto::AttachmentEncryptor;

    use super::*;

    /// A directory of this test's own, removed when it is dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);

            let path = std::env::temp_dir().join(format!(
                "commune-media-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed),
            ));
            std::fs::create_dir_all(&path).unwrap();

            Self(path)
        }

        /// The names of the files in the directory, sorted.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Remembers every report.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(u64, Option<u64>)>>);

    impl MediaProgress for Recorder {
        fn progress(&self, received: u64, total: Option<u64>) {
            self.0.lock().unwrap().push((received, total));
        }
    }

    /// Some bytes that are not all alike.
    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    /// `bytes` as a stream of pieces of `size`.
    fn pieces(bytes: &[u8], size: usize) -> impl Stream<Item = Result<Vec<u8>, String>> + use<> {
        stream::iter(
            bytes
                .chunks(size)
                .map(|piece| Ok(piece.to_vec()))
                .collect::<Vec<_>>(),
        )
    }

    /// `plaintext` encrypted as an attachment, with what decrypts it.
    fn encrypt(plaintext: &[u8]) -> (Vec<u8>, MediaEncryptionInfo) {
        let mut cursor = std::io::Cursor::new(plaintext.to_vec());
        let mut encryptor = AttachmentEncryptor::new(&mut cursor);
        let mut ciphertext = Vec::new();
        encryptor.read_to_end(&mut ciphertext).unwrap();

        (ciphertext, encryptor.finish())
    }

    /// Another of `info`, which cannot be cloned.
    fn copy(info: &MediaEncryptionInfo) -> MediaEncryptionInfo {
        serde_json::from_value(serde_json::to_value(info).unwrap()).unwrap()
    }

    const STALL: Duration = Duration::from_secs(30);

    /// What a fetch does with the answer of a homeserver that serves no
    /// ranges: nothing is resumed and nothing is kept.
    async fn write_stream_to_file<S, B>(
        chunks: S,
        dir: &Path,
        file_name: &str,
        total: Option<u64>,
        encryption: Option<MediaEncryptionInfo>,
        progress: Option<&dyn MediaProgress>,
        stall: Duration,
    ) -> Result<PathBuf, MediaExportError>
    where
        S: Stream<Item = Result<B, String>>,
        B: AsRef<[u8]>,
    {
        let answer = StreamedAnswer {
            chunks,
            offset: 0,
            meta: ResumeMeta {
                total,
                ..Default::default()
            },
            resumable: false,
        };
        let partial = ResumablePartial::claim(dir, file_name).unwrap();

        write_answer_to_file(answer, partial, dir, file_name, encryption, progress, stall).await
    }

    /// What a fetch does with the answer of a homeserver that serves
    /// ranges: `rest` is asked for the body from wherever an earlier fetch
    /// stopped, which is zero when there was none.
    async fn resume_stream_to_file<S, B>(
        rest: impl FnOnce(u64) -> S,
        dir: &Path,
        file_name: &str,
        total: Option<u64>,
        encryption: Option<MediaEncryptionInfo>,
        progress: Option<&dyn MediaProgress>,
        stall: Duration,
    ) -> Result<PathBuf, MediaExportError>
    where
        S: Stream<Item = Result<B, String>>,
        B: AsRef<[u8]>,
    {
        let partial = ResumablePartial::claim(dir, file_name).unwrap();
        let (offset, meta) = partial.stored().unwrap_or((
            0,
            ResumeMeta {
                total,
                ..Default::default()
            },
        ));
        let answer = StreamedAnswer {
            chunks: rest(offset),
            offset,
            meta,
            resumable: true,
        };

        write_answer_to_file(answer, partial, dir, file_name, encryption, progress, stall).await
    }

    /// The first `count` bytes of `bytes` in pieces, and then a failure.
    fn cut_short(
        bytes: &[u8],
        count: usize,
    ) -> impl Stream<Item = Result<Vec<u8>, String>> + use<> {
        pieces(&bytes[..count], 7_001).chain(stream::iter(vec![Err("connection reset".to_owned())]))
    }

    const RESUME_NAMES: [&str; 2] = ["abc.partial-resume", "abc.partial-resume.meta"];

    #[tokio::test]
    async fn whole_file_is_renamed_into_place() {
        let dir = TestDir::new();
        // The directory is made on the way, as the cache's is.
        let nested = dir.0.join("media");

        let path = write_whole_file(&nested, "abc", sample(1000))
            .await
            .unwrap();

        assert_eq!(path, nested.join("abc"));
        assert_eq!(std::fs::read(&path).unwrap(), sample(1000));
        assert_eq!(std::fs::read_dir(&nested).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn failed_rename_leaves_no_partial_file() {
        let dir = TestDir::new();
        // A directory that is not empty cannot be renamed onto.
        std::fs::create_dir_all(dir.0.join("abc").join("inside")).unwrap();

        write_whole_file(&dir.0, "abc", sample(10))
            .await
            .unwrap_err();

        assert_eq!(dir.names(), ["abc"]);
        assert!(dir.0.join("abc").is_dir());
    }

    #[test]
    fn partial_file_is_removed_unless_committed() {
        let dir = TestDir::new();

        let partial = PartialFile::new(&dir.0, "abc");
        let other = PartialFile::new(&dir.0, "abc");
        assert_ne!(partial.path(), other.path());
        assert!(partial.path().to_string_lossy().contains(PARTIAL_MARKER));

        std::fs::write(partial.path(), b"half").unwrap();
        assert_eq!(dir.names().len(), 1);
        drop(partial);
        // Dropping one that was never created is not an error.
        drop(other);

        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn stream_is_written_and_reported() {
        let dir = TestDir::new();
        let data = sample(300_000);
        let recorder = Recorder::default();

        let path = write_stream_to_file(
            pieces(&data, 7_001),
            &dir.0,
            "abc",
            Some(data.len() as u64),
            None,
            Some(&recorder),
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);

        let reports = recorder.0.lock().unwrap().clone();
        assert_eq!(reports.first(), Some(&(0, Some(300_000))));
        assert_eq!(reports.last(), Some(&(300_000, Some(300_000))));
        assert!(reports.is_sorted_by_key(|(received, _)| *received));
        // 43 pieces, far fewer reports: one per 64 KiB, the start and the end.
        assert!(reports.len() <= 8, "{reports:?}");
    }

    #[tokio::test]
    async fn stream_without_a_total_is_written() {
        let dir = TestDir::new();
        let data = sample(10_000);
        let recorder = Recorder::default();

        write_stream_to_file(
            pieces(&data, 999),
            &dir.0,
            "abc",
            None,
            None,
            Some(&recorder),
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(dir.0.join("abc")).unwrap(), data);
        let reports = recorder.0.lock().unwrap().clone();
        assert_eq!(reports.first(), Some(&(0, None)));
        assert_eq!(reports.last(), Some(&(10_000, Some(10_000))));
    }

    #[tokio::test]
    async fn failed_stream_leaves_nothing() {
        let dir = TestDir::new();
        let chunks = stream::iter(vec![Ok(sample(5_000)), Err("connection reset".to_owned())]);

        let error = write_stream_to_file(chunks, &dir.0, "abc", Some(9_000), None, None, STALL)
            .await
            .unwrap_err();

        assert!(
            matches!(error, MediaExportError::Unreachable(reason) if reason == "connection reset")
        );
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn short_stream_leaves_nothing() {
        let dir = TestDir::new();

        let error = write_stream_to_file(
            pieces(&sample(5_000), 1_000),
            &dir.0,
            "abc",
            Some(9_000),
            None,
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, MediaExportError::Unreachable(_)));
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn stalled_stream_gives_up_and_leaves_nothing() {
        let dir = TestDir::new();
        let chunks = stream::iter(vec![Ok::<_, String>(sample(5_000))]).chain(stream::pending());

        let error = write_stream_to_file(
            chunks,
            &dir.0,
            "abc",
            None,
            None,
            None,
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, MediaExportError::Unreachable(_)));
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn dropped_fetch_leaves_nothing() {
        let dir = TestDir::new();
        let recorder = Recorder::default();
        // More than the write buffer, so that some of it is in the file
        // when the stream stops coming.
        let chunks = pieces(&sample(600_000), 50_000).chain(stream::pending());

        let fetch = write_stream_to_file(
            chunks,
            &dir.0,
            "abc",
            Some(1_000_000),
            None,
            Some(&recorder),
            STALL,
        );
        // Canceling is dropping the future.
        tokio::time::timeout(Duration::from_millis(200), fetch)
            .await
            .unwrap_err();

        // The fetch had got somewhere, and the partial file is gone anyway:
        // the homeserver serves no ranges, so it is of no use.
        assert_eq!(
            recorder.0.lock().unwrap().last(),
            Some(&(600_000, Some(1_000_000)))
        );
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn failed_stream_is_kept_and_resumed() {
        let dir = TestDir::new();
        let data = sample(900_000);
        let total = Some(data.len() as u64);

        let error = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, 0);
                cut_short(&data, 500_000)
            },
            &dir.0,
            "abc",
            total,
            None,
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(
            matches!(error, MediaExportError::Unreachable(reason) if reason == "connection reset")
        );
        // Everything that arrived is on the disk, not only whole buffers.
        assert_eq!(dir.names(), RESUME_NAMES);
        assert_eq!(
            std::fs::read(dir.0.join(RESUME_NAMES[0])).unwrap(),
            data[..500_000]
        );

        let recorder = Recorder::default();
        let path = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, 500_000);
                pieces(&data[500_000..], 7_001)
            },
            &dir.0,
            "abc",
            total,
            None,
            Some(&recorder),
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);

        // The progress begins where the first fetch stopped.
        let reports = recorder.0.lock().unwrap().clone();
        assert_eq!(reports.first(), Some(&(500_000, Some(900_000))));
        assert_eq!(reports.last(), Some(&(900_000, Some(900_000))));
        assert!(reports.is_sorted_by_key(|(received, _)| *received));
    }

    #[tokio::test]
    async fn short_and_stalled_streams_are_kept() {
        let dir = TestDir::new();
        let data = sample(9_000);

        resume_stream_to_file(
            |_| pieces(&data[..5_000], 1_000),
            &dir.0,
            "abc",
            Some(9_000),
            None,
            None,
            STALL,
        )
        .await
        .unwrap_err();
        assert_eq!(
            std::fs::metadata(dir.0.join(RESUME_NAMES[0]))
                .unwrap()
                .len(),
            5_000
        );

        resume_stream_to_file(
            |offset| pieces(&data[offset as usize..7_000], 1_000).chain(stream::pending()),
            &dir.0,
            "abc",
            Some(9_000),
            None,
            None,
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        assert_eq!(
            std::fs::metadata(dir.0.join(RESUME_NAMES[0]))
                .unwrap()
                .len(),
            7_000
        );

        let path = resume_stream_to_file(
            |offset| pieces(&data[offset as usize..], 1_000),
            &dir.0,
            "abc",
            Some(9_000),
            None,
            None,
            STALL,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);
    }

    #[tokio::test]
    async fn dropped_fetch_is_kept_and_resumed() {
        let dir = TestDir::new();
        let data = sample(1_000_000);
        let total = Some(data.len() as u64);

        let fetch = resume_stream_to_file(
            |_| pieces(&data[..600_000], 50_000).chain(stream::pending()),
            &dir.0,
            "abc",
            total,
            None,
            None,
            STALL,
        );
        // Canceling is dropping the future.
        tokio::time::timeout(Duration::from_millis(200), fetch)
            .await
            .unwrap_err();

        // What had left the write buffer is there. What had not is lost,
        // which costs nothing but fetching it again.
        assert_eq!(dir.names(), RESUME_NAMES);
        let kept = std::fs::read(dir.0.join(RESUME_NAMES[0])).unwrap();
        assert!(!kept.is_empty() && kept.len() <= 600_000, "{}", kept.len());
        assert_eq!(kept, data[..kept.len()]);

        let path = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, kept.len() as u64);
                pieces(&data[kept.len()..], 50_000)
            },
            &dir.0,
            "abc",
            total,
            None,
            None,
            STALL,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);
    }

    #[tokio::test]
    async fn fetch_that_wrote_nothing_keeps_nothing() {
        let dir = TestDir::new();
        let chunks = stream::iter(vec![Err::<Vec<u8>, _>("connection reset".to_owned())]);

        resume_stream_to_file(|_| chunks, &dir.0, "abc", Some(9_000), None, None, STALL)
            .await
            .unwrap_err();

        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn encrypted_stream_is_resumed_and_checked_whole() {
        let dir = TestDir::new();
        let data = sample(700_003);
        let (ciphertext, info) = encrypt(&data);
        let total = Some(ciphertext.len() as u64);

        // A cut that does not line up with the cipher's blocks.
        resume_stream_to_file(
            |_| cut_short(&ciphertext, 300_001),
            &dir.0,
            "abc",
            total,
            Some(copy(&info)),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        // What is kept is what came: ciphertext.
        assert_eq!(dir.names(), RESUME_NAMES);
        assert_eq!(
            std::fs::read(dir.0.join(RESUME_NAMES[0])).unwrap(),
            ciphertext[..300_001]
        );

        let recorder = Recorder::default();
        let path = resume_stream_to_file(
            |offset| pieces(&ciphertext[offset as usize..], 4_099),
            &dir.0,
            "abc",
            total,
            Some(info),
            Some(&recorder),
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);
        assert_eq!(
            recorder.0.lock().unwrap().first(),
            Some(&(300_001, Some(700_003)))
        );
    }

    #[tokio::test]
    async fn damaged_partial_fails_the_hash_and_is_not_kept() {
        let dir = TestDir::new();
        let (ciphertext, info) = encrypt(&sample(700_003));
        let total = Some(ciphertext.len() as u64);

        resume_stream_to_file(
            |_| cut_short(&ciphertext, 300_001),
            &dir.0,
            "abc",
            total,
            Some(copy(&info)),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        // One bit of the part the first fetch wrote goes wrong on the disk.
        let partial_path = dir.0.join(RESUME_NAMES[0]);
        let mut kept = std::fs::read(&partial_path).unwrap();
        kept[1_234] ^= 1;
        std::fs::write(&partial_path, kept).unwrap();

        // The second fetch brings the rest unharmed, and the hash over the
        // whole still says no.
        let error = resume_stream_to_file(
            |offset| pieces(&ciphertext[offset as usize..], 4_099),
            &dir.0,
            "abc",
            total,
            Some(copy(&info)),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        // What failed was put together from two fetches, so it is not the
        // media that is known to be bad: the caller is told to try again,
        // not that the file is gone.
        assert!(
            matches!(error, MediaExportError::Unreachable(_)),
            "{error:?}"
        );
        assert!(dir.names().is_empty());

        // And trying again starts from nothing and gets it.
        let path = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, 0);
                pieces(&ciphertext, 4_099)
            },
            &dir.0,
            "abc",
            total,
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), sample(700_003));
        assert_eq!(dir.names(), ["abc"]);
    }

    #[tokio::test]
    async fn damaged_whole_partial_is_worth_another_try() {
        let dir = TestDir::new();
        let (mut ciphertext, info) = encrypt(&sample(100_000));
        ciphertext[70_000] ^= 1;

        // Everything arrived, an earlier fetch says, and it is not what
        // the sender encrypted.
        std::fs::write(dir.0.join(RESUME_NAMES[0]), &ciphertext).unwrap();
        let meta = ResumeMeta {
            total: Some(ciphertext.len() as u64),
            ..Default::default()
        };
        std::fs::write(
            dir.0.join(RESUME_NAMES[1]),
            serde_json::to_vec(&meta).unwrap(),
        )
        .unwrap();

        let error = resume_stream_to_file(
            |_| stream::empty::<Result<Vec<u8>, String>>(),
            &dir.0,
            "abc",
            None,
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(
            matches!(error, MediaExportError::Unreachable(_)),
            "{error:?}"
        );
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn hash_mismatch_in_one_piece_is_final() {
        let dir = TestDir::new();
        let (mut ciphertext, info) = encrypt(&sample(100_000));
        ciphertext[70_000] ^= 1;

        // From a homeserver that serves ranges, but in one fetch from
        // byte zero: there is nothing a second try would do differently.
        let error = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, 0);
                pieces(&ciphertext, 8_192)
            },
            &dir.0,
            "abc",
            Some(ciphertext.len() as u64),
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, MediaExportError::Gone(_)), "{error:?}");
        assert!(dir.names().is_empty());
    }

    /// A file that takes what it is given and says so, except for one
    /// write, the way a [`tokio::fs::File`] reports the failure of the
    /// write before.
    struct FlakyFile {
        /// Which call of `poll_write` fails, counted from one.
        fails_on: usize,
        /// The sizes of what the calls so far were given.
        calls: Arc<Mutex<Vec<usize>>>,
    }

    impl tokio::io::AsyncWrite for FlakyFile {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            let mut calls = self.calls.lock().unwrap();
            calls.push(buf.len());

            std::task::Poll::Ready(if calls.len() == self.fails_on {
                Err(std::io::Error::other("no space left on device"))
            } else {
                Ok(buf.len())
            })
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn nothing_is_written_after_a_write_failed() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let file = FlakyFile {
            fails_on: 2,
            calls: calls.clone(),
        };
        let mut meter = ProgressMeter::new(None);

        // Pieces smaller than the buffer, so that the write that fails is
        // of gathered pieces and leaves others gathered behind it.
        let result = write_body(
            pieces(&sample(800_000), 100_000),
            file,
            &mut meter,
            &|_| {},
            STALL,
        )
        .await;

        assert!(matches!(result, Err(BodyError::Local(_))));
        // The write that failed was the last thing the file was asked
        // for. A flush here would be a third call, of the pieces that came
        // after the ones that may or may not be on the disk.
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "{calls:?}");
    }

    #[tokio::test]
    async fn failed_body_is_still_flushed() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let file = FlakyFile {
            fails_on: usize::MAX,
            calls: calls.clone(),
        };
        let mut meter = ProgressMeter::new(None);

        let result = write_body(
            cut_short(&sample(100_000), 50_000),
            file,
            &mut meter,
            &|_| {},
            STALL,
        )
        .await;

        assert!(matches!(
            result,
            Err(BodyError::Network(MediaExportError::Unreachable(_)))
        ));
        // Less than one buffer arrived, so only a flush can have written.
        assert_eq!(calls.lock().unwrap().iter().sum::<usize>(), 50_000);
    }

    #[tokio::test]
    async fn failed_write_discards_what_was_kept() {
        let dir = TestDir::new();
        let data = sample(700_003);
        let path = dir.0.join(RESUME_NAMES[0]);
        let meta_path = dir.0.join(RESUME_NAMES[1]);
        let meta = ResumeMeta {
            total: Some(data.len() as u64),
            ..Default::default()
        };

        // What an earlier fetch left, and a handle on it that cannot be
        // written through: every write of this fetch fails.
        std::fs::write(&path, &data[..300_001]).unwrap();
        std::fs::write(&meta_path, serde_json::to_vec(&meta).unwrap()).unwrap();
        assert!(claimed_partials().insert(path.clone()));
        let partial = ResumablePartial {
            lock: Some(std::fs::File::open(&path).unwrap()),
            path,
            meta_path,
            resumable: true,
            fate: PartialFate::Keep,
        };
        let answer = StreamedAnswer {
            chunks: pieces(&data[300_001..], 4_099),
            offset: 300_001,
            meta,
            resumable: true,
        };

        let error = write_answer_to_file(answer, partial, &dir.0, "abc", None, None, STALL)
            .await
            .unwrap_err();

        // Worth another try, which must start from nothing: what the file
        // holds after a write that failed is anybody's guess.
        assert!(
            matches!(error, MediaExportError::Unreachable(_)),
            "{error:?}"
        );
        assert!(dir.names().is_empty(), "{:?}", dir.names());
    }

    /// A request for the file at `uri`, encrypted as `info` says when it
    /// is given.
    fn file_request(uri: &str, info: Option<&MediaEncryptionInfo>) -> MediaRequestParameters {
        let source = match info {
            None => MediaSource::Plain(uri.into()),
            Some(info) => {
                let mut file = serde_json::to_value(info).unwrap();
                file["url"] = uri.into();
                MediaSource::Encrypted(serde_json::from_value(file).unwrap())
            }
        };

        MediaRequestParameters {
            source,
            format: MediaFormat::File,
        }
    }

    #[test]
    fn plain_and_encrypted_requests_do_not_share_a_file() {
        use matrix_sdk::media::UniqueKey;

        let uri = "mxc://example.org/AbCdEf123";
        let (_, info) = encrypt(&sample(100));
        let (_, other_info) = encrypt(&sample(100));

        let plain = file_request(uri, None);
        let encrypted = file_request(uri, Some(&info));
        let other = file_request(uri, Some(&other_info));
        // The SDK cannot tell them apart, which is the whole trouble.
        assert_eq!(plain.unique_key(), encrypted.unique_key());

        let names = [
            media_file_name(&plain),
            media_file_name(&encrypted),
            media_file_name(&other),
        ];
        assert_ne!(names[0], names[1]);
        assert_ne!(names[0], names[2]);
        assert_ne!(names[1], names[2]);

        // The same request always has the same name.
        assert_eq!(media_file_name(&file_request(uri, Some(&info))), names[1]);

        // None is the name an earlier build used for either, and none can
        // be taken for a partial file or an export.
        let old_name = "mxc___example_org_AbCdEf123_file";
        for name in &names {
            assert!(name.starts_with(old_name), "{name}");
            assert_ne!(name, old_name);
            assert!(
                name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "{name}"
            );
        }

        // An avatar is found where it always was.
        let thumbnail = MediaRequestParameters {
            source: MediaSource::Plain(uri.into()),
            format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(
                UInt::from(64_u32),
                UInt::from(64_u32),
            )),
        };
        let sanitized: String = thumbnail
            .unique_key()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        assert_eq!(media_file_name(&thumbnail), sanitized);
    }

    #[test]
    fn every_export_has_a_name_of_its_own() {
        let first = Destination::Export.final_name("abc");
        let second = Destination::Export.final_name("abc");

        assert_ne!(first, second);
        for name in [&first, &second] {
            assert!(name.starts_with(&format!("abc{EXPORT_MARKER}")), "{name}");
            assert!(!name.contains(PARTIAL_MARKER), "{name}");
        }

        // The cache has one name for one media: that is how it is found.
        assert_eq!(Destination::Cache.final_name("abc"), "abc");
    }

    #[tokio::test]
    async fn two_exports_of_the_same_media_do_not_share_a_file() {
        let dir = TestDir::new();
        let data = sample(300_000);

        // What `fetch_streamed()` does for an export, twice at once: the
        // partial file is named after the media, the finished file is not.
        let export = |data: Vec<u8>| {
            let dir = dir.0.clone();
            async move {
                let partial = ResumablePartial::claim(&dir, "abc").unwrap();
                let answer = StreamedAnswer {
                    chunks: pieces(&data, 4_099),
                    offset: 0,
                    meta: ResumeMeta {
                        total: Some(data.len() as u64),
                        ..Default::default()
                    },
                    resumable: true,
                };
                let final_name = Destination::Export.final_name("abc");

                write_answer_to_file(answer, partial, &dir, &final_name, None, None, STALL).await
            }
        };
        let (first, second) = tokio::join!(export(data.clone()), export(data.clone()));
        let (first, second) = (first.unwrap(), second.unwrap());

        assert_ne!(first, second);
        assert_eq!(dir.names().len(), 2, "{:?}", dir.names());

        // The one who is done first removes their file, as a save does,
        // and the other's is still there to copy.
        std::fs::remove_file(&first).unwrap();
        assert_eq!(std::fs::read(&second).unwrap(), data);
    }

    #[test]
    fn exports_nobody_took_are_swept_by_age() {
        let dir = TestDir::new();
        // One of this build, one of an earlier build, and the partial
        // files of a fetch and of a decryption, which are not its to judge.
        std::fs::write(dir.0.join(format!("abc{EXPORT_MARKER}1-2")), b"whole").unwrap();
        std::fs::write(dir.0.join("def"), b"whole").unwrap();
        kept_partial(&dir, "ghi", 4);
        std::fs::write(
            dir.0
                .join(format!("abc{EXPORT_MARKER}1-3{PARTIAL_MARKER}1-4")),
            b"half",
        )
        .unwrap();

        // Too young not to be in somebody's hands.
        assert_eq!(tidy_exports(&dir.0, STALE_PARTIAL_AGE), 0);
        assert_eq!(dir.names().len(), 5);

        assert_eq!(tidy_exports(&dir.0, Duration::ZERO), 2);
        assert_eq!(
            dir.names(),
            [
                "abc.export-1-3.partial-1-4",
                "ghi.partial-resume",
                "ghi.partial-resume.meta"
            ]
        );

        // A directory that is not there is not an error.
        assert_eq!(tidy_exports(&dir.0.join("missing"), Duration::ZERO), 0);
    }

    #[tokio::test]
    async fn whole_partial_is_finished_without_a_body() {
        let dir = TestDir::new();
        let data = sample(100_000);
        let (ciphertext, info) = encrypt(&data);

        // A fetch that got everything and was stopped before the file took
        // its name leaves this.
        std::fs::write(dir.0.join(RESUME_NAMES[0]), &ciphertext).unwrap();
        let meta = ResumeMeta {
            total: Some(ciphertext.len() as u64),
            ..Default::default()
        };
        std::fs::write(
            dir.0.join(RESUME_NAMES[1]),
            serde_json::to_vec(&meta).unwrap(),
        )
        .unwrap();

        let recorder = Recorder::default();
        let path = resume_stream_to_file(
            |offset| {
                assert_eq!(offset, 100_000);
                stream::empty::<Result<Vec<u8>, String>>()
            },
            &dir.0,
            "abc",
            None,
            Some(info),
            Some(&recorder),
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);
        assert_eq!(
            *recorder.0.lock().unwrap(),
            [(100_000, Some(100_000)), (100_000, Some(100_000))]
        );
    }

    #[test]
    fn partial_without_a_usable_description_resumes_nothing() {
        let dir = TestDir::new();
        let data_path = dir.0.join(RESUME_NAMES[0]);
        let meta_path = dir.0.join(RESUME_NAMES[1]);
        let stored = || ResumablePartial::claim(&dir.0, "abc").unwrap().stored();

        // Nothing at all. The claim made an empty file and took it away.
        assert_eq!(stored(), None);
        assert!(dir.names().is_empty());

        // Bytes that nothing describes.
        std::fs::write(&data_path, b"half").unwrap();
        assert_eq!(stored(), None);

        // A description that was cut off.
        std::fs::write(&meta_path, b"{\"total\":1").unwrap();
        assert_eq!(stored(), None);

        // More bytes than the whole.
        std::fs::write(
            &meta_path,
            b"{\"total\":3,\"etag\":null,\"last_modified\":null}",
        )
        .unwrap();
        assert_eq!(stored(), None);

        std::fs::write(
            &meta_path,
            b"{\"total\":9,\"etag\":\"\\\"a\\\"\",\"last_modified\":null}",
        )
        .unwrap();
        assert_eq!(
            stored(),
            Some((
                4,
                ResumeMeta {
                    total: Some(9),
                    etag: Some("\"a\"".to_owned()),
                    last_modified: None,
                }
            ))
        );
        // Looking keeps what is there.
        assert_eq!(dir.names(), RESUME_NAMES);
    }

    #[tokio::test]
    async fn answer_from_zero_replaces_what_was_kept() {
        let dir = TestDir::new();
        let old = sample(9_000);
        let new: Vec<u8> = old.iter().map(|byte| byte ^ 0x55).collect();

        resume_stream_to_file(
            |_| cut_short(&old, 5_000),
            &dir.0,
            "abc",
            Some(9_000),
            None,
            None,
            STALL,
        )
        .await
        .unwrap_err();

        // The homeserver answered `200`: the whole of whatever it has now.
        let partial = ResumablePartial::claim(&dir.0, "abc").unwrap();
        assert!(partial.stored().is_some());
        let answer = StreamedAnswer {
            chunks: pieces(&new, 1_000),
            offset: 0,
            meta: ResumeMeta {
                total: Some(9_000),
                ..Default::default()
            },
            resumable: true,
        };
        let path = write_answer_to_file(answer, partial, &dir.0, "abc", None, None, STALL)
            .await
            .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), new);
        assert_eq!(dir.names(), ["abc"]);
    }

    #[tokio::test]
    async fn second_fetch_of_the_same_media_does_not_share_the_partial() {
        let dir = TestDir::new();
        let data = sample(9_000);

        let first = ResumablePartial::claim(&dir.0, "abc").unwrap();
        let second = ResumablePartial::claim(&dir.0, "abc").unwrap();
        assert!(first.resumable);
        assert!(!second.resumable);
        assert_ne!(first.path(), second.path());

        // The second one works, resumes nothing and leaves nothing.
        let answer = |chunks| StreamedAnswer {
            chunks,
            offset: 0,
            meta: ResumeMeta {
                total: Some(9_000),
                ..Default::default()
            },
            resumable: true,
        };
        write_answer_to_file(
            answer(cut_short(&data, 5_000)),
            second,
            &dir.0,
            "abc",
            None,
            None,
            STALL,
        )
        .await
        .unwrap_err();
        // Only the file the first one claimed, which is empty.
        assert_eq!(dir.names(), [RESUME_NAMES[0]]);

        drop(first);
        assert!(dir.names().is_empty());
        // And the claim is free again.
        assert!(ResumablePartial::claim(&dir.0, "abc").unwrap().resumable);
    }

    #[test]
    fn content_range_is_parsed() {
        assert_eq!(parse_content_range("bytes 5-9/10"), Some((5, 9, Some(10))));
        assert_eq!(parse_content_range(" bytes 0-0/* "), Some((0, 0, None)));
        assert_eq!(parse_content_range("bytes 5-9/9"), None);
        assert_eq!(parse_content_range("bytes 9-5/10"), None);
        assert_eq!(parse_content_range("bytes */10"), None);
        assert_eq!(parse_content_range("items 5-9/10"), None);
        assert_eq!(parse_content_range("bytes 5-9"), None);
        assert_eq!(parse_content_range(""), None);
    }

    #[test]
    fn range_answer_is_only_taken_when_it_adds_up() {
        let meta = ResumeMeta {
            total: Some(10),
            etag: Some("\"a\"".to_owned()),
            last_modified: None,
        };
        let check = |range, etag| check_range_answer(5, &meta, range, etag).map(|meta| meta.total);

        assert_eq!(check(Some("bytes 5-9/10"), Some("\"a\"")), Some(Some(10)));
        // A homeserver need not repeat the tag, nor know the size.
        assert_eq!(check(Some("bytes 5-9/10"), None), Some(Some(10)));
        assert_eq!(check(Some("bytes 5-9/*"), None), Some(Some(10)));
        // It may send less than was asked for.
        assert_eq!(check(Some("bytes 5-7/10"), None), Some(Some(10)));

        // No range, another start, another size, another file.
        assert_eq!(check(None, Some("\"a\"")), None);
        assert_eq!(check(Some("bytes 0-9/10"), None), None);
        assert_eq!(check(Some("bytes 4-9/10"), None), None);
        assert_eq!(check(Some("bytes 5-11/12"), None), None);
        assert_eq!(check(Some("bytes 5-9/10"), Some("\"b\"")), None);

        // What was not known before is learned from the answer.
        let unknown = ResumeMeta::default();
        assert_eq!(
            check_range_answer(5, &unknown, Some("bytes 5-9/10"), Some("\"b\""))
                .map(|meta| meta.total),
            Some(Some(10))
        );
        assert_eq!(
            check_range_answer(5, &unknown, Some("bytes 5-9/*"), None).map(|meta| meta.total),
            Some(None)
        );
    }

    #[test]
    fn if_range_is_a_strong_tag_or_a_date() {
        let meta = |etag: Option<&str>, last_modified: Option<&str>| ResumeMeta {
            total: None,
            etag: etag.map(str::to_owned),
            last_modified: last_modified.map(str::to_owned),
        };
        let date = "Tue, 22 Dec 2026 10:00:00 GMT";

        assert_eq!(meta(Some("\"a\""), Some(date)).if_range(), Some("\"a\""));
        // A weak tag, and Synapse's, which is not a tag at all.
        assert_eq!(meta(Some("W/\"a\""), Some(date)).if_range(), Some(date));
        assert_eq!(meta(Some("1"), None).if_range(), None);
        assert_eq!(meta(None, None).if_range(), None);
    }

    #[test]
    fn progress_meter_resumes() {
        let mut meter = ProgressMeter::resumed(150_000, Some(200_000));
        assert_eq!(meter.start(), (150_000, Some(200_000)));

        // The step is counted from the offset.
        assert_eq!(meter.advance(40_000), None);
        assert_eq!(meter.advance(10_000), Some((200_000, Some(200_000))));
        assert_eq!(meter.finish(), (200_000, Some(200_000)));
    }

    /// Write a resumable partial file of `len` bytes for `name`.
    fn kept_partial(dir: &TestDir, name: &str, len: usize) -> PathBuf {
        let path = dir.0.join(format!("{name}{RESUME_SUFFIX}"));
        std::fs::write(&path, vec![0; len]).unwrap();
        std::fs::write(dir.0.join(format!("{name}{RESUME_META_SUFFIX}")), b"{}").unwrap();
        // So that the order they were written in is the order of their
        // ages on any filesystem.
        std::thread::sleep(Duration::from_millis(20));
        path
    }

    #[test]
    fn partials_are_kept_within_a_total_size() {
        let dir = TestDir::new();
        std::fs::write(dir.0.join("whole"), vec![0; 5_000]).unwrap();
        let oldest = kept_partial(&dir, "a", 400);
        let middle = kept_partial(&dir, "b", 400);
        let newest = kept_partial(&dir, "c", 400);

        // Room for all three.
        assert_eq!(tidy_partials(&dir.0, STALE_PARTIAL_AGE, 1_200), 0);
        // Room for two: the oldest goes, with its description.
        assert_eq!(tidy_partials(&dir.0, STALE_PARTIAL_AGE, 1_000), 1);
        assert!(!oldest.exists() && middle.exists() && newest.exists());
        assert_eq!(dir.names().len(), 5);

        // Room for none: the newest stays all the same.
        assert_eq!(tidy_partials(&dir.0, STALE_PARTIAL_AGE, 100), 1);
        assert_eq!(
            dir.names(),
            ["c.partial-resume", "c.partial-resume.meta", "whole"]
        );
    }

    #[test]
    fn partial_being_written_is_not_tidied_away() {
        let dir = TestDir::new();
        let written = kept_partial(&dir, "abc", 400);
        let claim = ResumablePartial::claim(&dir.0, "abc").unwrap();
        assert!(claim.resumable);
        let newer = kept_partial(&dir, "b", 400);
        let newest = kept_partial(&dir, "c", 400);

        // Neither its age nor the size bound touches it, and it is not
        // what "the newest" means.
        assert_eq!(tidy_partials(&dir.0, Duration::ZERO, 0), 2);
        assert!(written.exists() && !newer.exists() && !newest.exists());
        assert_eq!(dir.names(), RESUME_NAMES);

        // Once the fetch lets go of it, it is like any other. Dropping the
        // claim tidies with the real bounds, which it is well within.
        drop(claim);
        assert_eq!(dir.names(), RESUME_NAMES);
        assert_eq!(tidy_partials(&dir.0, Duration::ZERO, 0), 1);
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn encrypted_stream_is_decrypted() {
        let dir = TestDir::new();
        let data = sample(200_003);
        let (ciphertext, info) = encrypt(&data);
        assert_ne!(ciphertext, data);

        // Pieces that do not line up with the cipher's blocks.
        let path = write_stream_to_file(
            pieces(&ciphertext, 4_099),
            &dir.0,
            "abc",
            Some(ciphertext.len() as u64),
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(dir.names(), ["abc"]);
    }

    #[tokio::test]
    async fn empty_encrypted_stream_is_decrypted() {
        let dir = TestDir::new();
        let (ciphertext, info) = encrypt(&[]);
        assert!(ciphertext.is_empty());

        let path = write_stream_to_file(
            pieces(&ciphertext, 10),
            &dir.0,
            "abc",
            Some(0),
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap();

        assert!(std::fs::read(&path).unwrap().is_empty());
    }

    #[tokio::test]
    async fn hash_mismatch_leaves_nothing() {
        let dir = TestDir::new();
        let (mut ciphertext, info) = encrypt(&sample(100_000));
        ciphertext[70_000] ^= 1;

        let error = write_stream_to_file(
            pieces(&ciphertext, 8_192),
            &dir.0,
            "abc",
            Some(ciphertext.len() as u64),
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, MediaExportError::Gone(_)), "{error:?}");
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn truncated_encrypted_stream_leaves_nothing() {
        let dir = TestDir::new();
        let (ciphertext, info) = encrypt(&sample(100_000));

        // No total announced, so only the hash can tell.
        let error = write_stream_to_file(
            pieces(&ciphertext[..60_000], 8_192),
            &dir.0,
            "abc",
            None,
            Some(info),
            None,
            STALL,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, MediaExportError::Gone(_)), "{error:?}");
        assert!(dir.names().is_empty());
    }

    #[test]
    fn progress_meter_steps() {
        // 1 % of the total, within the bounds.
        assert_eq!(ProgressMeter::new(Some(20_000_000)).step, 200_000);
        assert_eq!(
            ProgressMeter::new(Some(1_000)).step,
            ProgressMeter::MIN_STEP
        );
        assert_eq!(
            ProgressMeter::new(Some(10_000_000_000)).step,
            ProgressMeter::MAX_STEP
        );
        assert_eq!(ProgressMeter::new(None).step, ProgressMeter::UNKNOWN_STEP);
    }

    #[test]
    fn progress_meter_reports_each_step_and_the_end() {
        let mut meter = ProgressMeter::new(Some(200_000));
        assert_eq!(meter.start(), (0, Some(200_000)));

        // Below the 64 KiB step.
        assert_eq!(meter.advance(60_000), None);
        // Past it.
        assert_eq!(meter.advance(10_000), Some((70_000, Some(200_000))));
        // Counted from the last report, not from zero.
        assert_eq!(meter.advance(60_000), None);
        assert_eq!(meter.advance(10_000), Some((140_000, Some(200_000))));
        // The last byte is reported whatever the step.
        assert_eq!(meter.advance(59_999), None);
        assert_eq!(meter.advance(1), Some((200_000, Some(200_000))));
        assert_eq!(meter.finish(), (200_000, Some(200_000)));
    }

    #[test]
    fn progress_meter_drops_a_total_that_was_wrong() {
        let mut meter = ProgressMeter::new(Some(100_000));

        assert_eq!(meter.advance(100_000), Some((100_000, Some(100_000))));
        // More than was announced: the total is no longer a total.
        assert_eq!(meter.advance(70_000), Some((170_000, None)));
        assert_eq!(meter.finish(), (170_000, Some(170_000)));
    }

    #[test]
    fn progress_meter_without_a_total() {
        let mut meter = ProgressMeter::new(None);

        assert_eq!(meter.start(), (0, None));
        assert_eq!(meter.advance(200_000), None);
        assert_eq!(meter.advance(100_000), Some((300_000, None)));
        assert_eq!(meter.advance(u64::MAX), Some((u64::MAX, None)));
        assert_eq!(meter.finish(), (u64::MAX, Some(u64::MAX)));
    }

    #[test]
    fn chunk_feed_is_read_in_pieces() {
        let mut reader = ChunkFeed::default();
        let feed = reader.clone();
        assert!(feed.is_empty());

        feed.refill(b"abcde");
        assert!(!feed.is_empty());

        let mut buf = [0; 3];
        assert_eq!(reader.read(&mut buf).unwrap(), 3);
        assert_eq!(&buf, b"abc");
        assert!(!feed.is_empty());
        assert_eq!(reader.read(&mut buf).unwrap(), 2);
        assert_eq!(&buf[..2], b"de");
        assert!(feed.is_empty());
        assert_eq!(reader.read(&mut buf).unwrap(), 0);

        feed.refill(b"f");
        assert_eq!(reader.read(&mut buf).unwrap(), 1);
        assert_eq!(buf[0], b'f');
    }

    #[test]
    fn stale_partials_are_swept_and_nothing_else() {
        let dir = TestDir::new();
        let partial = dir.0.join(format!("abc{PARTIAL_MARKER}1-2"));
        std::fs::write(&partial, b"half").unwrap();
        std::fs::write(dir.0.join("abc"), b"whole").unwrap();
        kept_partial(&dir, "def", 4);
        // A description of nothing.
        std::fs::write(dir.0.join(format!("ghi{RESUME_META_SUFFIX}")), b"{}").unwrap();

        // Too young to be anything but a fetch in progress, or one that may
        // yet be resumed.
        assert_eq!(tidy_partials(&dir.0, STALE_PARTIAL_AGE, u64::MAX), 0);
        assert_eq!(dir.names().len(), 5);

        // A resumable one and its description count as one.
        assert_eq!(tidy_partials(&dir.0, Duration::ZERO, u64::MAX), 3);
        assert_eq!(dir.names(), ["abc"]);

        // A directory that is not there is not an error.
        assert_eq!(
            tidy_partials(&dir.0.join("missing"), Duration::ZERO, u64::MAX),
            0
        );
    }

    /// The streamed fetch against a homeserver, which no unit test can
    /// stand in for: the endpoint, the token, the length it announces.
    ///
    /// Reads only. It expects a homeserver that serves no ranges, as
    /// Synapse does not: the fetch it stops is meant to leave nothing
    /// behind. [`resumed_fetch_against_a_homeserver()`] is the one for a
    /// homeserver that does. Ignored unless asked for, with a session to
    /// borrow:
    ///
    /// ```sh
    /// COMMUNE_TEST_HOMESERVER=http://localhost:8008 \
    /// COMMUNE_TEST_USER=@bob:localhost COMMUNE_TEST_DEVICE=… \
    /// COMMUNE_TEST_TOKEN=… COMMUNE_TEST_MXC=mxc://localhost/… \
    /// COMMUNE_TEST_MISSING_MXC=mxc://localhost/doesnotexist \
    ///   cargo test --features ffi --lib streamed_fetch_against_a_homeserver \
    ///   -- --ignored --nocapture
    /// ```
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a homeserver and a session; see the comment"]
    #[allow(
        clippy::too_many_lines,
        reason = "one session, so one test: the steps share the login"
    )]
    async fn streamed_fetch_against_a_homeserver() {
        use matrix_sdk::{SessionMeta, SessionTokens, authentication::matrix::MatrixSession};
        use sha2::{Digest, Sha256};

        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));

        crate::config::init_test_config();

        let client = Client::builder()
            .homeserver_url(var("COMMUNE_TEST_HOMESERVER"))
            .http_client(crate::tls::matrix_client())
            .build()
            .await
            .unwrap();
        client
            .restore_session(MatrixSession {
                meta: SessionMeta {
                    user_id: var("COMMUNE_TEST_USER").try_into().unwrap(),
                    device_id: var("COMMUNE_TEST_DEVICE").into(),
                },
                tokens: SessionTokens {
                    access_token: var("COMMUNE_TEST_TOKEN"),
                    refresh_token: None,
                },
            })
            .await
            .unwrap();

        let request = |uri: String| MediaRequestParameters {
            source: MediaSource::Plain(uri.into()),
            format: MediaFormat::File,
        };
        let cache_path = |request: &MediaRequestParameters| {
            DataType::Cache
                .dir_path()
                .join("media")
                .join(media_file_name(request))
        };
        let partials = |path: &Path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            std::fs::read_dir(path.parent().unwrap())
                .map(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .filter(|entry| {
                            let entry_name = entry.file_name().to_string_lossy().into_owned();
                            entry_name.starts_with(&name) && entry_name.contains(PARTIAL_MARKER)
                        })
                        .count()
                })
                .unwrap_or_default()
        };

        let media = request(var("COMMUNE_TEST_MXC"));
        let expected = cache_path(&media);
        let _ = std::fs::remove_file(&expected);

        // The whole file, with progress.
        let recorder = Recorder::default();
        let started = std::time::Instant::now();
        let path = fetch_media_file_streamed(&client, media.clone(), Some(&recorder))
            .await
            .unwrap();
        let elapsed = started.elapsed();
        assert_eq!(path, expected);

        let size = std::fs::metadata(&path).unwrap().len();
        let reports = recorder.0.lock().unwrap().clone();
        println!(
            "streamed {size} bytes in {elapsed:?}, {} reports, first {:?}, last {:?}",
            reports.len(),
            reports.first(),
            reports.last()
        );
        assert_eq!(reports.first(), Some(&(0, Some(size))));
        assert_eq!(reports.last(), Some(&(size, Some(size))));
        assert!(reports.is_sorted_by_key(|(received, _)| *received));
        assert!(reports.iter().all(|(_, total)| *total == Some(size)));
        assert_eq!(partials(&path), 0);

        // The same bytes the SDK's own fetch hands back.
        let through_sdk = client
            .media()
            .get_media_content(&media, false)
            .await
            .unwrap();
        assert_eq!(through_sdk.len() as u64, size);
        let streamed_digest = Sha256::digest(std::fs::read(&path).unwrap());
        assert_eq!(streamed_digest, Sha256::digest(&through_sdk));
        drop(through_sdk);

        // A file that is there is answered without a request or a report.
        let recorder = Recorder::default();
        fetch_media_file_streamed(&client, media.clone(), Some(&recorder))
            .await
            .unwrap();
        assert!(recorder.0.lock().unwrap().is_empty());

        // Stopped once it has begun: nothing under the name, nothing beside.
        std::fs::remove_file(&path).unwrap();
        let recorder = Arc::new(Recorder::default());
        let task = tokio::spawn({
            let client = client.clone();
            let media = media.clone();
            let recorder = recorder.clone();
            async move { fetch_media_file_streamed(&client, media, Some(&*recorder)).await }
        });
        loop {
            let begun = recorder
                .0
                .lock()
                .unwrap()
                .last()
                .is_some_and(|(received, _)| *received > 0);
            if begun || task.is_finished() {
                break;
            }
            tokio::task::yield_now().await;
        }
        task.abort();
        let stopped = task.await;
        let last = recorder.0.lock().unwrap().last().copied();
        println!("stopped at {last:?}: cancelled = {}", stopped.is_err());
        if stopped.is_err() {
            assert!(!path.exists());
            assert_eq!(partials(&path), 0);
        } else {
            println!("the file arrived before it could be stopped; use a larger one");
        }

        // A media the homeserver does not have.
        if let Ok(missing) = std::env::var("COMMUNE_TEST_MISSING_MXC") {
            let missing = request(missing);
            let missing_path = cache_path(&missing);
            let error = fetch_media_file_streamed(&client, missing, None)
                .await
                .unwrap_err();
            println!("missing media: {error:?}");
            assert!(matches!(error, MediaExportError::Gone(_)));
            assert!(!missing_path.exists());
            assert_eq!(partials(&missing_path), 0);
        }
    }

    /// Encrypt the file named by `COMMUNE_TEST_PLAIN_FILE` as an attachment,
    /// writing the ciphertext beside it as `….enc` and what decrypts it as
    /// `….info.json`: what [`resumed_fetch_against_a_homeserver()`] needs
    /// to fetch an encrypted media, once the ciphertext has been uploaded.
    #[test]
    #[ignore = "makes a fixture for the test below; see its comment"]
    fn make_encrypted_fixture() {
        let plain = std::env::var("COMMUNE_TEST_PLAIN_FILE").expect("a file to encrypt");
        let (ciphertext, info) = encrypt(&std::fs::read(&plain).unwrap());

        std::fs::write(format!("{plain}.enc"), ciphertext).unwrap();
        std::fs::write(
            format!("{plain}.info.json"),
            serde_json::to_vec(&info).unwrap(),
        )
        .unwrap();
    }

    /// One streamed fetch against a homeserver, to be run several times
    /// with the network cut in between: resuming is about what one process
    /// leaves for the next, and about what a real server answers to a
    /// `Range`.
    ///
    /// The variables of [`streamed_fetch_against_a_homeserver()`], and:
    ///
    /// * `COMMUNE_TEST_ENCRYPTED_INFO`: the `….info.json` that
    ///   [`make_encrypted_fixture()`] wrote, when the media at
    ///   `COMMUNE_TEST_MXC` is its `….enc`.
    /// * `COMMUNE_TEST_EXPECT`: `ok`, or `fail` for a fetch that is meant to be
    ///   cut off.
    /// * `COMMUNE_TEST_FRESH`: set, to remove the file and its partial file
    ///   first.
    /// * `COMMUNE_TEST_EXPORT`: set, to fetch as a save of a room does.
    ///
    /// It prints where the progress began and ended, what was left beside
    /// the file, and the SHA-256 of the file.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a homeserver and a session; see the comment"]
    #[allow(
        clippy::too_many_lines,
        reason = "one session, so one test: the steps share the login"
    )]
    async fn resumed_fetch_against_a_homeserver() {
        use matrix_sdk::{SessionMeta, SessionTokens, authentication::matrix::MatrixSession};
        use sha2::{Digest, Sha256};

        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let is_set = |name: &str| std::env::var_os(name).is_some();

        crate::config::init_test_config();

        let client = Client::builder()
            .homeserver_url(var("COMMUNE_TEST_HOMESERVER"))
            .http_client(crate::tls::matrix_client())
            .build()
            .await
            .unwrap();
        client
            .restore_session(MatrixSession {
                meta: SessionMeta {
                    user_id: var("COMMUNE_TEST_USER").try_into().unwrap(),
                    device_id: var("COMMUNE_TEST_DEVICE").into(),
                },
                tokens: SessionTokens {
                    access_token: var("COMMUNE_TEST_TOKEN"),
                    refresh_token: None,
                },
            })
            .await
            .unwrap();

        let source = if let Ok(info_path) = std::env::var("COMMUNE_TEST_ENCRYPTED_INFO") {
            let mut file: serde_json::Value =
                serde_json::from_slice(&std::fs::read(info_path).unwrap()).unwrap();
            file["url"] = var("COMMUNE_TEST_MXC").into();
            MediaSource::Encrypted(serde_json::from_value(file).unwrap())
        } else {
            MediaSource::Plain(var("COMMUNE_TEST_MXC").into())
        };
        let request = MediaRequestParameters {
            source,
            format: MediaFormat::File,
        };
        let export = is_set("COMMUNE_TEST_EXPORT");
        let destination = if export {
            Destination::Export
        } else {
            Destination::Cache
        };
        let dir = destination.dir();
        let file_name = media_file_name(&request);
        let beside = || {
            let mut beside: Vec<_> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().starts_with(&file_name))
                .map(|entry| {
                    let name = entry.file_name().to_string_lossy()[file_name.len()..].to_owned();
                    (name, entry.metadata().unwrap().len())
                })
                .collect();
            beside.sort();
            beside
        };

        if is_set("COMMUNE_TEST_FRESH") {
            for (suffix, _) in beside() {
                std::fs::remove_file(dir.join(format!("{file_name}{suffix}"))).unwrap();
            }
            // A save hands back the viewers' copy when there is one.
            let _ = std::fs::remove_file(Destination::Cache.dir().join(&file_name));
        }
        println!("before: {:?}", beside());

        let recorder = Recorder::default();
        let started = std::time::Instant::now();
        let fetched = if export {
            fetch_media_for_export(&client, request)
                .await
                .map(|(path, temporary)| {
                    assert!(temporary);
                    path
                })
        } else {
            fetch_media_file_streamed(&client, request, Some(&recorder)).await
        };
        let reports = recorder.0.lock().unwrap().clone();
        println!(
            "after {:?}: {} reports, first {:?}, last {:?}",
            started.elapsed(),
            reports.len(),
            reports.first(),
            reports.last()
        );
        assert!(reports.is_sorted_by_key(|(received, _)| *received));
        // The tidying that a kept partial file sets off runs on a thread
        // of its own.
        tokio::time::sleep(Duration::from_millis(200)).await;
        println!("beside: {:?}", beside());

        match (var("COMMUNE_TEST_EXPECT").as_str(), fetched) {
            ("ok", Ok(path)) => {
                if export {
                    // A file of this export's own, and nothing else.
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    assert!(name.starts_with(&format!("{file_name}{EXPORT_MARKER}")));
                    assert_eq!(path.parent(), Some(dir.as_path()));
                } else {
                    assert_eq!(path, dir.join(&file_name));
                }
                assert_eq!(beside().len(), 1);
                // A piece at a time, so that the memory this process is
                // seen to take is the fetch's and not the check's.
                let mut hasher = Sha256::new();
                let mut file = std::fs::File::open(&path).unwrap();
                let mut piece = vec![0; WRITE_BUFFER];
                loop {
                    let count = file.read(&mut piece).unwrap();
                    if count == 0 {
                        break;
                    }
                    hasher.update(&piece[..count]);
                }
                println!("sha256 {}", hex::encode(hasher.finalize()));
            }
            ("fail", Err(error)) => {
                println!("failed as expected: {error:?}");
                assert!(matches!(error, MediaExportError::Unreachable(_)));
                assert!(!dir.join(&file_name).exists());
            }
            (expected, fetched) => panic!("expected {expected}, got {fetched:?}"),
        }
    }
}
