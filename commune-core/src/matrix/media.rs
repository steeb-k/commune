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
//! [`fetch_media_file_streamed()`] is the one path that does not hold the whole
//! media in memory first: it reads the homeserver's answer a piece at a time,
//! decrypting as it goes, and says how far it has got.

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
    use matrix_sdk::media::UniqueKey;

    let dir = DataType::Cache.dir_path().join("media");
    let file_name: String = request
        .unique_key()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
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
    use matrix_sdk::media::UniqueKey;

    let dir = DataType::Cache.dir_path().join("media");
    let file_name: String = request
        .unique_key()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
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

/// Remove the partial files in `dir` that were last written longer ago than
/// `older_than`, returning how many went.
///
/// A [`PartialFile`] removes itself, except when the process is killed
/// first; this is for those. The age is what keeps it away from a file
/// another fetch is writing right now.
fn sweep_stale_partials(dir: &Path, older_than: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(PARTIAL_MARKER))
        .filter(|entry| {
            entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age >= older_than)
        })
        .filter(|entry| std::fs::remove_file(entry.path()).is_ok())
        .count()
}

/// Something that wants to know how far a streamed fetch has got.
pub trait MediaProgress: Send + Sync {
    /// `received` bytes have arrived, out of `total` when the homeserver said
    /// how many there would be.
    ///
    /// Called from the task doing the fetch, between two pieces: it must
    /// not block. The first call says zero and the last says the whole.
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

    fn new(total: Option<u64>) -> Self {
        Self {
            received: 0,
            total,
            reported: 0,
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

    /// The first report: nothing yet, out of the total.
    fn start(&self) -> (u64, Option<u64>) {
        (0, self.total())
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

/// How old a partial file must be before a later fetch clears it away.
const STALE_PARTIAL_AGE: Duration = Duration::from_hours(24);

/// Write the given stream of pieces to `file_name` in `dir`, decrypting them
/// on the way when `encryption` is given, and returning the path.
///
/// The file only appears under its name once every piece has been written
/// and — for an encrypted media — the hash of the ciphertext has matched. If
/// anything fails before that, or this future is dropped, nothing is left.
///
/// `total` is what the homeserver announced, if it did: it is passed on to
/// `progress`, and a stream that ends short of it is an error.
async fn write_stream_to_file<S, B>(
    chunks: S,
    dir: &Path,
    file_name: &str,
    total: Option<u64>,
    encryption: Option<matrix_sdk::encryption::MediaEncryptionInfo>,
    progress: Option<&dyn MediaProgress>,
    stall: Duration,
) -> Result<PathBuf, MediaExportError>
where
    S: Stream<Item = Result<B, String>>,
    B: AsRef<[u8]>,
{
    use matrix_sdk_base::crypto::AttachmentDecryptor;

    let write_failed = |write_error: std::io::Error| {
        error!("Could not write media file: {write_error}");
        MediaExportError::Unreachable(write_error.to_string())
    };
    let undecryptable = |reason: &dyn std::fmt::Display| {
        MediaExportError::Gone(format!("The file could not be decrypted: {reason}"))
    };
    let report = |(received, total): (u64, Option<u64>)| {
        if let Some(progress) = progress {
            progress.progress(received, total);
        }
    };

    let mut reader = ChunkFeed::default();
    let feed = reader.clone();
    let mut decryptor = match encryption {
        Some(info) => Some(
            AttachmentDecryptor::new(&mut reader, info)
                .map_err(|decryptor_error| undecryptable(&decryptor_error))?,
        ),
        None => None,
    };
    let mut plaintext = Vec::new();

    let path = dir.join(file_name);
    let partial = PartialFile::new(dir, file_name);
    tokio::fs::create_dir_all(dir).await.map_err(write_failed)?;
    let file = tokio::fs::File::create(partial.path())
        .await
        .map_err(write_failed)?;
    let mut writer = tokio::io::BufWriter::with_capacity(WRITE_BUFFER, file);

    let mut meter = ProgressMeter::new(total);
    report(meter.start());

    let mut chunks = std::pin::pin!(chunks);
    loop {
        let Ok(next) = tokio::time::timeout(stall, chunks.next()).await else {
            return Err(MediaExportError::Unreachable(
                "The download stopped moving".to_owned(),
            ));
        };
        let Some(chunk) = next else {
            break;
        };
        let chunk = chunk.map_err(MediaExportError::Unreachable)?;
        let bytes = chunk.as_ref();
        if bytes.is_empty() {
            continue;
        }

        if let Some(decryptor) = &mut decryptor {
            feed.refill(bytes);
            plaintext.resize(bytes.len(), 0);

            while !feed.is_empty() {
                let count = decryptor
                    .read(&mut plaintext)
                    .map_err(|read_error| undecryptable(&read_error))?;
                writer
                    .write_all(&plaintext[..count])
                    .await
                    .map_err(write_failed)?;
            }
        } else {
            writer.write_all(bytes).await.map_err(write_failed)?;
        }

        if let Some(step) = meter.advance(bytes.len() as u64) {
            report(step);
        }
    }

    if total.is_some_and(|total| meter.received < total) {
        return Err(MediaExportError::Unreachable(format!(
            "The download ended after {} of {} bytes",
            meter.received,
            total.unwrap_or_default(),
        )));
    }

    if let Some(decryptor) = &mut decryptor {
        // The feed is empty, so this read is the end of the attachment: the
        // decryptor answers it with the verdict on the hash.
        decryptor
            .read(&mut [0])
            .map_err(|hash_error| undecryptable(&hash_error))?;
    }
    drop(decryptor);

    writer.flush().await.map_err(write_failed)?;
    let file = writer.into_inner();
    // A file this path is worth taking for is worth having on the disk
    // before its name says it is whole.
    file.sync_data().await.map_err(write_failed)?;
    drop(file);
    partial.commit(&path).await.map_err(write_failed)?;

    report(meter.finish());

    Ok(path)
}

/// Fetch the media for the given request into the same file
/// [`fetch_media_file()`] would, without holding it in memory, telling
/// `progress` how far it has got.
///
/// The homeserver's answer is read a piece at a time and written — decrypted
/// on the way, for an encrypted media — to a file beside the final one, which
/// is renamed into place only once it is whole and its hash has matched. Like
/// [`fetch_media_file()`] it runs where it is awaited, so dropping the future
/// stops the fetch and removes what was written; it **must be awaited on the
/// Tokio runtime**.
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
/// token, wait out a rate limit and name the error. Nothing has been written
/// by then, so nothing is fetched twice.
///
/// What is streamed is not put in the SDK's media store: the file is the
/// cache. A media the store already holds — one this session sent — is
/// written out from there instead of being fetched.
pub async fn fetch_media_file_streamed(
    client: &Client,
    request: MediaRequestParameters,
    progress: Option<&dyn MediaProgress>,
) -> Result<PathBuf, MediaExportError> {
    use matrix_sdk::media::UniqueKey;

    if !matches!(request.format, MediaFormat::File) {
        return fetch_media_file(client, request).await;
    }

    let dir = DataType::Cache.dir_path().join("media");
    let file_name: String = request
        .unique_key()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(&file_name);

    if path.exists() {
        return Ok(path);
    }

    clear_stale_partials_once(&dir);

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
        let path = write_whole_file(&dir, &file_name, bytes)
            .await
            .map_err(|write_error| {
                error!("Could not write media file: {write_error}");
                MediaExportError::Unreachable(write_error.to_string())
            })?;
        if let Some(progress) = progress {
            progress.progress(size, Some(size));
        }
        return Ok(path);
    }

    let (uri, encryption) = match &request.source {
        MediaSource::Plain(uri) => (uri.clone(), None),
        MediaSource::Encrypted(file) => (file.url.clone(), Some((**file).clone().into())),
    };

    let Some(download) = media_download_request(client, &uri).await? else {
        return fetch_media_file(client, request).await;
    };

    let response = match tokio::time::timeout(STREAM_STALL, download.send()).await {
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

    if !response.status().is_success() {
        debug!(
            "Streamed media fetch was answered with {}, asking through the SDK",
            response.status()
        );
        drop(response);
        return fetch_media_file(client, request).await;
    }

    let total = response.content_length();
    let chunks = futures_util::stream::unfold(response, |mut response| async move {
        match response.chunk().await {
            Ok(Some(chunk)) => Some((Ok(chunk), response)),
            Ok(None) => None,
            Err(read_error) => Some((Err(read_error.to_string()), response)),
        }
    });

    write_stream_to_file(
        chunks,
        &dir,
        &file_name,
        total,
        encryption,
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
            .get(parts.uri.to_string())
            .headers(parts.headers),
    ))
}

/// Clear away the partial files a killed process left in `dir`, the first
/// time a streamed fetch runs in this process.
fn clear_stale_partials_once(dir: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();

    ONCE.call_once(|| {
        let dir = dir.to_owned();
        tokio::task::spawn_blocking(move || {
            let removed = sweep_stale_partials(&dir, STALE_PARTIAL_AGE);
            if removed > 0 {
                warn!("Removed {removed} unfinished media files");
            }
        });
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
/// nothing: the SDK's media cache is bypassed and the file is written
/// outside the directory the viewers read, so saving ten thousand pictures
/// does not leave two more copies of each on the device. A media the
/// viewers already fetched is handed back as it is, and is not the
/// caller's to delete.
pub async fn fetch_media_for_export(
    client: &Client,
    request: MediaRequestParameters,
) -> Result<(PathBuf, bool), MediaExportError> {
    use matrix_sdk::media::UniqueKey;

    let file_name: String = request
        .unique_key()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();

    let cached = DataType::Cache.dir_path().join("media").join(&file_name);
    if cached.exists() {
        return Ok((cached, false));
    }

    let client = client.clone();
    let bytes =
        spawn_tokio!(async move { client.media().get_media_content(&request, false).await })
            .await
            .expect("task was not aborted")
            .map_err(|fetch_error| MediaExportError::from_sdk(&fetch_error))?;

    let path = DataType::Cache
        .dir_path()
        .join("media-export")
        .join(file_name);
    let path_clone = path.clone();
    spawn_tokio!(async move {
        tokio::fs::create_dir_all(path_clone.parent().expect("export dir has a parent")).await?;
        tokio::fs::write(&path_clone, bytes).await
    })
    .await
    .expect("task was not aborted")
    .map_err(|write_error| MediaExportError::Unreachable(write_error.to_string()))?;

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

    const STALL: Duration = Duration::from_secs(30);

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
        // Cancelling is dropping the future.
        tokio::time::timeout(Duration::from_millis(200), fetch)
            .await
            .unwrap_err();

        // The fetch had got somewhere, and the partial file is gone anyway.
        assert_eq!(
            recorder.0.lock().unwrap().last(),
            Some(&(600_000, Some(1_000_000)))
        );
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

        // Too young to be anything but a fetch in progress.
        assert_eq!(sweep_stale_partials(&dir.0, STALE_PARTIAL_AGE), 0);
        assert!(partial.exists());

        assert_eq!(sweep_stale_partials(&dir.0, Duration::ZERO), 1);
        assert_eq!(dir.names(), ["abc"]);

        // A directory that is not there is not an error.
        assert_eq!(
            sweep_stale_partials(&dir.0.join("missing"), Duration::ZERO),
            0
        );
    }

    /// The streamed fetch against a homeserver, which no unit test can
    /// stand in for: the endpoint, the token, the length it announces.
    ///
    /// Reads only. Ignored unless asked for, with a session to borrow:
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
        use matrix_sdk::{
            SessionMeta, SessionTokens, authentication::matrix::MatrixSession, media::UniqueKey,
        };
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
            let file_name: String = request
                .unique_key()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            DataType::Cache.dir_path().join("media").join(file_name)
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
}
