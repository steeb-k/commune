//! The timeline of a room, headless.
//!
//! The application's `Timeline` as a thin orchestration of
//! [`matrix_sdk_ui::timeline::Timeline`] whose items and diffs pass straight
//! through to the subscriber — the application's `GListModel` splicing, and
//! therefore the diff minimizer, have nothing to translate for and are not
//! needed here. The event filter is the application's `show_in_timeline`,
//! verbatim; the live, pinned and thread focuses, back-pagination and
//! receipts are the application's; and what the message toolbar sends
//! through the timeline — messages, replies, edits, attachments, voice
//! messages, locations, stickers — is sent from here, with the upload-size
//! preflight the toolbar makes. Since Phase 4's module 8 the timeline
//! focused on a single event is here too, with the forward pagination only
//! it can do, and the application's `Timeline` is a view over this one.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use eyeball::{SharedObservable, Subscriber};
use eyeball_im::{Vector, VectorDiff};
use futures_util::{Stream, StreamExt};
use matrix_sdk::{
    attachment::{
        AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail,
    },
    room::edit::EditedContent,
};
use matrix_sdk_ui::timeline::{
    AttachmentConfig, AttachmentSource, EventTimelineItem, RoomExt, Timeline as SdkTimeline,
    TimelineEventFocusThreadMode, TimelineEventItemId, TimelineFocus,
    TimelineItem as SdkTimelineItem, default_event_filter,
};
use ruma::{
    EventId, OwnedEventId, RoomId, UInt, UserId,
    api::client::receipt::create_receipt::v3::ReceiptType as ApiReceiptType,
    events::{
        AnyMessageLikeEventContent, AnySyncMessageLikeEvent, AnySyncStateEvent,
        AnySyncTimelineEvent, Mentions, SyncMessageLikeEvent, SyncStateEvent,
        receipt::ReceiptThread,
        room::message::{
            LocationMessageEventContent, MessageType, RoomMessageEventContent,
            RoomMessageEventContentWithoutRelation,
        },
        sticker::StickerEventContent,
        tag::TagName,
    },
    room_version_rules::RoomVersionRules,
};
use tracing::{debug, error, warn};

use super::{
    RoomCategory, WeakSession,
    poll::{NewPoll, Poll, PollError, PollForm, StablePolls, polls_in_timelines},
    thread_receipts::{ReceiptTarget, thread_receipt_target},
};
use crate::{
    RUNTIME, UserFacingError,
    klipy::SelectedGif,
    matrix::{ext_traits::TimelineItemContentExt, media::MediaMessage},
    spawn_tokio,
    utils::{LoadingState, OptionStringExt, format_size},
};

/// The number of events to request when loading more history.
pub const MAX_BATCH_SIZE: u16 = 20;

/// An error encountered while acting on a timeline.
#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    /// The timeline could not be built.
    #[error("the timeline is not available")]
    NoTimeline,
    /// The event is not in this timeline.
    #[error("the event is not in the timeline")]
    UnknownEvent,
    /// The file is larger than the homeserver accepts.
    ///
    /// The value is the limit, for the embedder to name in its own words
    /// and units: the application formats it with `glib::format_size`
    /// inside a translated sentence.
    #[error("the file is larger than the {max_bytes} bytes the homeserver accepts")]
    UploadTooLarge {
        /// The homeserver's upload limit, in bytes.
        max_bytes: u64,
    },
    /// The file to send could not be read.
    #[error(transparent)]
    Read(#[from] std::io::Error),
    /// The SDK refused or failed to send.
    ///
    /// Boxed because the SDK's error is large enough that carrying it by
    /// value makes every `Result` here expensive.
    #[error(transparent)]
    Send(Box<matrix_sdk_ui::timeline::Error>),
}

impl From<matrix_sdk_ui::timeline::Error> for TimelineError {
    fn from(error: matrix_sdk_ui::timeline::Error) -> Self {
        Self::Send(Box::new(error))
    }
}

impl UserFacingError for TimelineError {
    fn to_user_facing(&self) -> String {
        match self {
            Self::UploadTooLarge { max_bytes } => format!(
                "This file is too large, the homeserver takes up to {}",
                format_size(*max_bytes)
            ),
            Self::UnknownEvent => "The event is not in the timeline".to_owned(),
            Self::Read(_) => "Could not read the file".to_owned(),
            // The application's toasts name the action; an embedder that
            // knows which one it took says so itself.
            Self::NoTimeline | Self::Send(_) => "Could not send the message".to_owned(),
        }
    }
}

/// The maximum size of a GIF that is downloaded to be sent, in bytes.
///
/// `SelectedGif` prefers a variant under a smaller limit but can fall back
/// to a larger one, so this is a guard rather than the preferred size.
pub const MAX_GIF_SIZE: u64 = 16 * 1024 * 1024;

/// An error encountered while sending a GIF.
#[derive(Debug, thiserror::Error)]
pub enum SendGifError {
    /// The timeline could not be built.
    #[error("the timeline is not available")]
    NoTimeline,
    /// The GIF could not be downloaded from the service.
    #[error(transparent)]
    Download(#[from] crate::http::HttpError),
    /// The GIF could not be uploaded to the homeserver.
    ///
    /// Boxed because `matrix_sdk::Error` is large enough that carrying it
    /// by value makes every `Result` here expensive.
    #[error(transparent)]
    Upload(Box<matrix_sdk::Error>),
    /// The sticker carrying the GIF could not be sent.
    #[error(transparent)]
    Send(Box<matrix_sdk_ui::timeline::Error>),
}

impl UserFacingError for SendGifError {
    fn to_user_facing(&self) -> String {
        // The application says the same thing for every step.
        "Could not send GIF".to_owned()
    }
}

/// Upload the given GIF to the homeserver and return the source to refer to it.
///
/// The GIF is encrypted first if it is going to an encrypted room, so a GIF is
/// no less private than any other image sent there.
async fn upload_gif(
    client: &matrix_sdk::Client,
    is_encrypted: bool,
    data: Vec<u8>,
) -> Result<ruma::events::sticker::StickerMediaSource, SendGifError> {
    use ruma::events::sticker::StickerMediaSource;

    if is_encrypted {
        let mut cursor = std::io::Cursor::new(data);
        let file = client
            .upload_encrypted_file(&mut cursor)
            .await
            .map_err(|upload_error| SendGifError::Upload(Box::new(upload_error)))?;

        Ok(StickerMediaSource::Encrypted(Box::new(file)))
    } else {
        let response = client
            .media()
            .upload(&mime::IMAGE_GIF, data, None)
            .await
            .map_err(|upload_error| SendGifError::Upload(Box::new(upload_error)))?;

        Ok(StickerMediaSource::Plain(response.content_uri))
    }
}

/// One version of a message: what it said and when that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditRevision {
    /// When this version was sent, in milliseconds since the epoch.
    pub timestamp_ms: Option<u64>,
    /// What this version said.
    pub content: EditRevisionContent,
}

/// What one version of a message said, as far as a list of versions has
/// to tell them apart. Not a sentence: the embedder words the last three.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditRevisionContent {
    /// Its text: the body of a message, or the caption or the file name
    /// of one that carries a file.
    Text(String),
    /// This version could not be decrypted.
    UnableToDecrypt,
    /// This version was removed.
    Removed,
    /// Something that has no text to show: a sticker, a poll, a call.
    Other,
}

impl EditRevisionContent {
    fn from_content(content: &matrix_sdk_ui::timeline::TimelineItemContent) -> Self {
        use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};

        let TimelineItemContent::MsgLike(msg_like) = content else {
            return Self::Other;
        };
        match &msg_like.kind {
            MsgLikeKind::Message(message) => Self::Text(message.body().to_owned()),
            MsgLikeKind::UnableToDecrypt(_) => Self::UnableToDecrypt,
            MsgLikeKind::Redacted => Self::Removed,
            _ => Self::Other,
        }
    }
}

/// The timeline of a room.
///
/// Cheap to clone; every clone shares the same state.
#[derive(Debug, Clone)]
pub struct Timeline {
    inner: Arc<TimelineInner>,
}

/// What a timeline shows.
#[derive(Debug, Clone)]
pub enum TimelineFocusKind {
    /// The room's live timeline.
    Live,
    /// The thread rooted at the given event.
    Thread {
        /// The thread's root event.
        root: ruma::OwnedEventId,
    },
    /// The room's pinned events.
    Pinned,
    /// The given event and its surroundings.
    ///
    /// Such a timeline is centered on a single event — a search result or
    /// a permalink — and can be paginated in both directions, but it never
    /// receives new events from sync, so it cannot replace the live
    /// timeline of the room.
    Event {
        /// The event the timeline is centered on.
        target: ruma::OwnedEventId,
    },
}

#[derive(Debug)]
struct TimelineInner {
    /// The task of [`Timeline::watch_category()`], ended with the timeline.
    category_watch: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
    /// The room API of the SDK.
    matrix_room: matrix_sdk::room::Room,
    /// The session the room belongs to, for what a reaction records.
    session: WeakSession,
    /// What this timeline shows.
    focus: TimelineFocusKind,
    /// What the unique ID of every item of this timeline starts with;
    /// `None` for the live timeline. See [`Timeline::owns_item()`].
    id_prefix: Option<String>,
    /// The underlying SDK timeline.
    matrix_timeline: tokio::sync::OnceCell<Arc<SdkTimeline>>,
    /// Whether this is the timeline of the server notices room.
    ///
    /// Read by the event filter, which runs off the runtime's main task,
    /// so it cannot ask the room for its category; the room's category
    /// keeps it current instead.
    is_server_notice_room: Arc<AtomicBool>,
    /// The loading state of the timeline.
    state: SharedObservable<LoadingState>,
    /// Whether the start of the room's history has been reached.
    has_reached_start: SharedObservable<bool>,
    /// Whether the end of the room's history has been reached.
    ///
    /// Always true once built, except for a timeline focused on an event,
    /// which is the only one that can be paginated forwards.
    has_reached_end: SharedObservable<bool>,
    /// Whether events are being loaded at the start of the timeline.
    is_loading_start: SharedObservable<bool>,
    /// Whether events are being loaded at the end of the timeline.
    is_loading_end: SharedObservable<bool>,
    /// The event of our own that a receipt for this thread was last sent
    /// on. See [`Timeline::send_thread_receipt_on_own()`].
    own_thread_receipt: std::sync::Mutex<Option<OwnedEventId>>,
}

impl TimelineInner {
    /// Forget what was known about the ends of the history.
    ///
    /// The SDK clears or resets its items when the timeline starts over —
    /// after a gap it could not fill, or a focus it rebuilt — and what was
    /// loaded before says nothing about what is loaded now. The pinned
    /// events are still the whole of their timeline, and every timeline
    /// but the one focused on an event is still at the end.
    fn reset_reach(&self) {
        if !matches!(self.focus, TimelineFocusKind::Pinned) {
            self.has_reached_start.set_if_not_eq(false);
        }
        if matches!(self.focus, TimelineFocusKind::Event { .. }) {
            self.has_reached_end.set_if_not_eq(false);
        }
    }
}

impl Drop for TimelineInner {
    fn drop(&mut self) {
        if let Some(handle) = self
            .category_watch
            .get_mut()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }
    }
}

/// What the embedder measured about a media file before sending it: the
/// message toolbar's `load_image_info` and `load_video_info` results, as
/// far as the embedder's media stack can produce them. Every field is
/// optional, and a missing one is simply absent from the event's info.
#[derive(Debug, Default)]
pub struct MediaMeasure {
    /// The width of a picture or a video, in pixels.
    pub width: Option<u32>,
    /// The height of a picture or a video, in pixels.
    pub height: Option<u32>,
    /// The duration of a video or an audio file.
    pub duration: Option<Duration>,
    /// The Blurhash of a picture or a video's first frame.
    pub blurhash: Option<String>,
    /// The thumbnail of a picture or a video, uploaded alongside it.
    pub thumbnail: Option<Thumbnail>,
}

impl Timeline {
    /// Create the live timeline of the given room.
    pub(crate) fn new(matrix_room: matrix_sdk::room::Room, session: WeakSession) -> Self {
        Self::with_focus(matrix_room, TimelineFocusKind::Live, session)
    }

    /// Create a timeline of the given room with the given focus.
    pub(crate) fn with_focus(
        matrix_room: matrix_sdk::room::Room,
        focus: TimelineFocusKind,
        session: WeakSession,
    ) -> Self {
        // The SDK numbers the items of each timeline from zero, so the
        // third item of a thread and the third of the room would carry the
        // same unique ID. Every timeline but the live one gets a prefix of
        // its own — a letter for the kind and a number for the instance —
        // which makes an ID say which timeline it came from, and keeps the
        // items of a timeline that replaced another from being taken for
        // the ones before.
        static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(0);
        let id_prefix = match &focus {
            TimelineFocusKind::Live => None,
            TimelineFocusKind::Thread { .. } => Some('t'),
            TimelineFocusKind::Pinned => Some('p'),
            TimelineFocusKind::Event { .. } => Some('f'),
        }
        .map(|kind| format!("{kind}{}-", NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed)));

        Self {
            inner: Arc::new(TimelineInner {
                category_watch: std::sync::Mutex::new(None),
                matrix_room,
                focus,
                id_prefix,
                session,
                matrix_timeline: tokio::sync::OnceCell::new(),
                is_server_notice_room: Arc::new(AtomicBool::new(false)),
                state: SharedObservable::new(LoadingState::Initial),
                has_reached_start: SharedObservable::new(false),
                has_reached_end: SharedObservable::new(false),
                is_loading_start: SharedObservable::new(false),
                is_loading_end: SharedObservable::new(false),
                own_thread_receipt: std::sync::Mutex::new(None),
            }),
        }
    }

    /// A timeline of the given room that belongs to no session, for the
    /// drivers under `examples/`: everything works but the record of a
    /// reaction's emoji, which is the session's.
    #[doc(hidden)]
    #[must_use]
    pub fn detached(matrix_room: matrix_sdk::room::Room, focus: TimelineFocusKind) -> Self {
        Self::with_focus(matrix_room, focus, WeakSession::dead())
    }

    /// Follow the category of the room, for the event filter.
    ///
    /// The filter hides `m.server_notice` messages outside the server
    /// notices room; the room's tags at build time say whether this is
    /// that room, and the category says so from then on, as the
    /// application's filter followed the room's category.
    pub(crate) fn watch_category(
        &self,
        current: RoomCategory,
        mut categories: Subscriber<RoomCategory>,
    ) {
        self.inner
            .is_server_notice_room
            .store(current == RoomCategory::ServerNotice, Ordering::Relaxed);

        let weak = Arc::downgrade(&self.inner);
        let handle = RUNTIME
            .spawn(async move {
                while let Some(category) = categories.next().await {
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    inner
                        .is_server_notice_room
                        .store(category == RoomCategory::ServerNotice, Ordering::Relaxed);
                }
            })
            .abort_handle();

        // The task only looks at its weak reference when the category
        // changes, which for most rooms is never: a thread, the pinned
        // events or a focused timeline that was closed left it parked for
        // as long as the room lived. Dropping the timeline ends it.
        if let Some(previous) = self
            .inner
            .category_watch
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// What this timeline shows.
    #[must_use]
    pub fn focus(&self) -> &TimelineFocusKind {
        &self.inner.focus
    }

    /// Whether an item with the given unique ID can only be this
    /// timeline's.
    ///
    /// The unique IDs of a thread, of the pinned events and of a timeline
    /// focused on an event start with a prefix no other timeline has; the
    /// live timeline's are the SDK's bare numbers. So an ID that crossed
    /// the FFI on its own can be taken back to the timeline that drew it,
    /// rather than looked up in the live one, where the same number is
    /// some other message.
    #[must_use]
    pub fn owns_item(&self, unique_id: &str) -> bool {
        match &self.inner.id_prefix {
            Some(prefix) => unique_id.starts_with(prefix.as_str()),
            None => unique_id.bytes().all(|byte| byte.is_ascii_digit()),
        }
    }

    /// Whether the event with the given ID is among the loaded items of
    /// this timeline.
    ///
    /// A timeline that was never built holds nothing, and is not built to
    /// answer.
    pub async fn holds_event(&self, event_id: &EventId) -> bool {
        let Some(matrix_timeline) = self.inner.matrix_timeline.get().cloned() else {
            return false;
        };
        let event_id = event_id.to_owned();

        spawn_tokio!(async move {
            matrix_timeline
                .items()
                .await
                .iter()
                .filter_map(|item| item.as_event())
                .any(|event| event.event_id() == Some(&*event_id))
        })
        .await
        .expect("task was not aborted")
    }

    /// The loading state of the timeline.
    #[must_use]
    pub fn state(&self) -> LoadingState {
        self.inner.state.get()
    }

    /// Subscribe to the loading state of the timeline.
    pub fn subscribe_state(&self) -> Subscriber<LoadingState> {
        self.inner.state.subscribe()
    }

    /// Whether the start of the room's history has been reached.
    #[must_use]
    pub fn has_reached_start(&self) -> bool {
        self.inner.has_reached_start.get()
    }

    /// Subscribe to whether the start of the room's history has been
    /// reached.
    pub fn subscribe_has_reached_start(&self) -> Subscriber<bool> {
        self.inner.has_reached_start.subscribe()
    }

    /// Whether the end of the room's history has been reached.
    ///
    /// This is always `true` for the live timeline, which is by definition
    /// at the end of the room's history.
    #[must_use]
    pub fn has_reached_end(&self) -> bool {
        self.inner.has_reached_end.get()
    }

    /// Subscribe to whether the end of the room's history has been
    /// reached.
    pub fn subscribe_has_reached_end(&self) -> Subscriber<bool> {
        self.inner.has_reached_end.subscribe()
    }

    /// Whether events are being loaded at the end of the timeline.
    #[must_use]
    pub fn is_loading_end(&self) -> bool {
        self.inner.is_loading_end.get()
    }

    /// Subscribe to whether events are being loaded at the end of the
    /// timeline.
    pub fn subscribe_is_loading_end(&self) -> Subscriber<bool> {
        self.inner.is_loading_end.subscribe()
    }

    /// The media message of the item with the given unique ID, if it is
    /// one.
    ///
    /// The item is looked up in this timeline so that an encrypted source
    /// comes with its keys — the application's `Event::media_message()`,
    /// reached by ID because that is what crosses the FFI.
    pub async fn media_message(&self, unique_id: &str) -> Option<MediaMessage> {
        use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};

        let matrix_timeline = self.matrix_timeline().await?;
        let items = matrix_timeline.items().await;
        let item = items.iter().find(|item| item.unique_id().0 == unique_id)?;
        let event = item.as_event()?;

        let TimelineItemContent::MsgLike(msg_like) = event.content() else {
            return None;
        };
        match &msg_like.kind {
            MsgLikeKind::Message(message) => MediaMessage::from_message(message.msgtype()),
            MsgLikeKind::Sticker(sticker) => Some(sticker.content().clone().into()),
            _ => None,
        }
    }

    /// Every version of the given message, oldest first: what was sent,
    /// then each edit in the order it was made. From the event cache, or
    /// from the homeserver for what the cache does not hold. Empty when
    /// the message cannot be found.
    ///
    /// It does not matter which timeline of the room is asked: the lookup
    /// is by event ID and works from a thread or the pinned list as well.
    pub async fn edit_revisions(
        &self,
        event_id: OwnedEventId,
    ) -> Result<Vec<EditRevision>, TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let revisions = RUNTIME
            .spawn(async move { matrix_timeline.edit_revisions(&event_id).await })
            .await
            .expect("task was not aborted")?;

        Ok(revisions
            .into_iter()
            .map(|revision| EditRevision {
                timestamp_ms: revision.timestamp.map(|timestamp| timestamp.get().into()),
                content: EditRevisionContent::from_content(&revision.content),
            })
            .collect())
    }

    /// The underlying SDK timeline, built on first use.
    ///
    /// Returns `None` if it could not be built; the state observable says
    /// so too.
    pub async fn matrix_timeline(&self) -> Option<Arc<SdkTimeline>> {
        let inner = &self.inner;

        inner
            .matrix_timeline
            .get_or_try_init(|| async {
                inner.state.set_if_not_eq(LoadingState::Loading);

                match build_sdk_timeline(
                    inner.matrix_room.clone(),
                    inner.focus.clone(),
                    inner.id_prefix.clone(),
                    inner.is_server_notice_room.clone(),
                )
                .await
                {
                    Ok(timeline) => {
                        if matches!(inner.focus, TimelineFocusKind::Pinned) {
                            // The pinned events are the whole of this
                            // timeline. The SDK refuses to paginate it, so
                            // never ask.
                            inner.has_reached_start.set_if_not_eq(true);
                        }
                        if !matches!(inner.focus, TimelineFocusKind::Event { .. }) {
                            // Every other timeline is at the end of the
                            // room's history.
                            inner.has_reached_end.set_if_not_eq(true);
                        }
                        inner.state.set_if_not_eq(LoadingState::Ready);
                        Ok(Arc::new(timeline))
                    }
                    Err(build_error) => {
                        error!("Could not create timeline: {build_error}");
                        inner.state.set_if_not_eq(LoadingState::Error);
                        Err(())
                    }
                }
            })
            .await
            .ok()
            .cloned()
    }

    /// The current items, and the stream of the changes that follow them.
    ///
    /// The items and diffs are the SDK's own, passed through.
    pub async fn subscribe_items(
        &self,
    ) -> Option<(
        Vector<Arc<SdkTimelineItem>>,
        impl Stream<Item = Vec<VectorDiff<Arc<SdkTimelineItem>>>> + use<>,
    )> {
        let matrix_timeline = self.matrix_timeline().await?;

        let timeline = matrix_timeline.clone();
        let handle = spawn_tokio!(async move { timeline.subscribe().await });
        let (values, stream) = handle.await.expect("task was not aborted");

        // A clear or a reset is the SDK starting over, and the ends of the
        // history are unknown again.
        let weak = Arc::downgrade(&self.inner);
        let stream = stream.inspect(move |diffs| {
            if diffs
                .iter()
                .any(|diff| matches!(diff, VectorDiff::Clear | VectorDiff::Reset { .. }))
                && let Some(inner) = weak.upgrade()
            {
                inner.reset_reach();
            }
        });

        Some((values, stream))
    }

    /// Ask the SDK for the event the given one replies to, when the
    /// timeline does not hold its details.
    ///
    /// The application's `Event::fetch_missing_details()`: the reply row
    /// asks for the replied-to event when it is not loaded, and the SDK
    /// republishes the item once it has it, so the answer arrives through
    /// the items stream. A failure leaves the item as it was.
    pub async fn fetch_reply_details(&self, event_id: OwnedEventId) {
        let Some(matrix_timeline) = self.matrix_timeline().await else {
            return;
        };

        let handle =
            spawn_tokio!(async move { matrix_timeline.fetch_details_for_event(&event_id).await });

        if let Err(fetch_error) = handle.await.expect("task was not aborted") {
            tracing::debug!("Could not fetch the details of a reply: {fetch_error}");
        }
    }

    /// Whether events are being loaded at the start of the timeline.
    #[must_use]
    pub fn is_loading_start(&self) -> bool {
        self.inner.is_loading_start.get()
    }

    /// Subscribe to whether events are being loaded at the start of the
    /// timeline.
    pub fn subscribe_is_loading_start(&self) -> Subscriber<bool> {
        self.inner.is_loading_start.subscribe()
    }

    /// Whether more events can be loaded at the start of the timeline with
    /// the current state.
    ///
    /// We do not want to load twice at the same time, and it is useless to
    /// try to load more history before the timeline is ready or if we have
    /// reached the start of the timeline.
    #[must_use]
    pub fn can_paginate_backwards(&self) -> bool {
        self.state() != LoadingState::Initial
            && !self.is_loading_start()
            && !self.has_reached_start()
    }

    /// Load one batch of events at the start of the timeline, if the
    /// current state allows it.
    ///
    /// One batch is what one request for older history is; the
    /// application loads batches until its caller says stop, which is
    /// [`Self::paginate_backwards_while()`]. A failure puts the timeline in
    /// the error state, which the state observable reports.
    ///
    /// Returns `false` when the request failed: the state is shared with
    /// the other direction, so it cannot say which of the two did.
    pub async fn paginate_backwards(&self) -> bool {
        self.paginate_backwards_while(|| false).await
    }

    /// Load events at the start of the timeline, batch after batch, until
    /// the given function says to stop or the start is reached.
    ///
    /// Nothing is loaded when the current state does not allow it. The
    /// timeline is loading at its start for the whole of the walk, not
    /// for each batch of it.
    ///
    /// Returns `false` when a request of this walk failed, and `true`
    /// otherwise, including when nothing was loaded.
    pub async fn paginate_backwards_while(&self, mut continue_fn: impl FnMut() -> bool) -> bool {
        if !self.can_paginate_backwards() {
            return true;
        }
        let Some(matrix_timeline) = self.matrix_timeline().await else {
            return true;
        };
        let mut succeeded = true;

        let inner = &self.inner;
        inner.is_loading_start.set_if_not_eq(true);
        inner.state.set_if_not_eq(LoadingState::Loading);

        loop {
            let timeline = matrix_timeline.clone();
            let handle =
                spawn_tokio!(async move { timeline.paginate_backwards(MAX_BATCH_SIZE).await });

            match handle.await.expect("task was not aborted") {
                Ok(reached_start) => {
                    if reached_start {
                        inner.has_reached_start.set_if_not_eq(true);
                        break;
                    }
                }
                Err(paginate_error) => {
                    error!("Could not load timeline: {paginate_error}");
                    inner.state.set_if_not_eq(LoadingState::Error);
                    succeeded = false;
                    break;
                }
            }

            if !continue_fn() {
                break;
            }
        }

        inner.is_loading_start.set_if_not_eq(false);
        if inner.state.get() != LoadingState::Error {
            inner.state.set_if_not_eq(LoadingState::Ready);
        }

        succeeded
    }

    /// Whether more events can be loaded at the end of the timeline with
    /// the current state.
    ///
    /// Only a timeline focused on an event can load events forwards: every
    /// other one is already at the end of the room's history.
    #[must_use]
    pub fn can_paginate_forwards(&self) -> bool {
        matches!(self.inner.focus, TimelineFocusKind::Event { .. })
            && self.state() != LoadingState::Initial
            && !self.is_loading_end()
            && !self.has_reached_end()
    }

    /// Load one batch of events at the end of the timeline, if the current
    /// state allows it; what [`Self::paginate_backwards()`] is to the
    /// start.
    pub async fn paginate_forwards(&self) -> bool {
        self.paginate_forwards_while(|| false).await
    }

    /// Load events at the end of the timeline, batch after batch, until
    /// the given function says to stop or the end is reached.
    ///
    /// Nothing is loaded when the current state does not allow it.
    ///
    /// Returns `false` when a request of this walk failed, and `true`
    /// otherwise, including when nothing was loaded.
    pub async fn paginate_forwards_while(&self, mut continue_fn: impl FnMut() -> bool) -> bool {
        if !self.can_paginate_forwards() {
            return true;
        }
        let Some(matrix_timeline) = self.matrix_timeline().await else {
            return true;
        };
        let mut succeeded = true;

        let inner = &self.inner;
        inner.is_loading_end.set_if_not_eq(true);
        inner.state.set_if_not_eq(LoadingState::Loading);

        loop {
            let timeline = matrix_timeline.clone();
            let handle =
                spawn_tokio!(async move { timeline.paginate_forwards(MAX_BATCH_SIZE).await });

            match handle.await.expect("task was not aborted") {
                Ok(reached_end) => {
                    if reached_end {
                        inner.has_reached_end.set_if_not_eq(true);
                        break;
                    }
                }
                Err(paginate_error) => {
                    error!("Could not load timeline: {paginate_error}");
                    inner.state.set_if_not_eq(LoadingState::Error);
                    succeeded = false;
                    break;
                }
            }

            if !continue_fn() {
                break;
            }
        }

        inner.is_loading_end.set_if_not_eq(false);
        if inner.state.get() != LoadingState::Error {
            inner.state.set_if_not_eq(LoadingState::Ready);
        }

        succeeded
    }

    /// Send the given receipt through this timeline, its type already
    /// resolved against the public-read-receipts setting (the room does
    /// that resolution).
    ///
    /// The SDK scopes the receipt to what the timeline shows: sent through
    /// a thread timeline, it is a receipt for that thread, not for the
    /// room.
    pub async fn send_receipt_resolved(
        &self,
        receipt_type: ApiReceiptType,
        position: ReceiptPosition,
    ) {
        let Some(matrix_timeline) = self.matrix_timeline().await else {
            return;
        };

        // In a thread the newest event is not always one the homeserver
        // takes a receipt on, and the SDK does not look.
        let position = if let Some(root) = self.thread_root() {
            let up_to = match &position {
                ReceiptPosition::End => None,
                ReceiptPosition::Event(event_id) => Some(event_id),
            };
            let Some(target) = self.thread_receipt_target(root, up_to).await else {
                debug!("Nothing in the thread to send a read receipt on");
                return;
            };
            if target.is_own {
                self.send_thread_receipt_on_own(receipt_type, root, target.event_id)
                    .await;
                return;
            }
            ReceiptPosition::Event(target.event_id)
        } else {
            position
        };

        let handle = spawn_tokio!(async move {
            match position {
                ReceiptPosition::End => matrix_timeline.mark_as_read(receipt_type).await,
                ReceiptPosition::Event(event_id) => {
                    matrix_timeline
                        .send_single_receipt(receipt_type, event_id)
                        .await
                }
            }
        });

        if let Err(receipt_error) = handle.await.expect("task was not aborted") {
            error!("Could not send read receipt: {receipt_error}");
        }
    }

    /// The event a receipt for the thread this timeline shows is to name.
    async fn thread_receipt_target(
        &self,
        root: &EventId,
        up_to: Option<&OwnedEventId>,
    ) -> Option<ReceiptTarget> {
        let matrix_room = self.inner.matrix_room.clone();
        let root = root.to_owned();
        let up_to = up_to.cloned();

        spawn_tokio!(
            async move { thread_receipt_target(&matrix_room, &root, up_to.as_deref()).await }
        )
        .await
        .expect("task was not aborted")
    }

    /// Send a receipt for the thread this timeline shows on an event of our
    /// own, which is all there is to name when nobody else has one in it.
    ///
    /// The SDK's timeline refuses such a receipt, or points it at whatever
    /// of somebody else's comes before, be it a removal. It still says
    /// something: replies this device does not hold yet may lie before ours.
    /// Once for each event, since nothing here is told that it was sent.
    async fn send_thread_receipt_on_own(
        &self,
        receipt_type: ApiReceiptType,
        root: &EventId,
        event_id: OwnedEventId,
    ) {
        let previous = self
            .inner
            .own_thread_receipt
            .lock()
            .expect("mutex is not poisoned")
            .replace(event_id.clone());
        if previous.as_ref() == Some(&event_id) {
            return;
        }

        let matrix_room = self.inner.matrix_room.clone();
        let thread = ReceiptThread::Thread(root.to_owned());
        let handle = spawn_tokio!(async move {
            matrix_room
                .send_single_receipt(receipt_type, thread, event_id)
                .await
        });

        if let Err(receipt_error) = handle.await.expect("task was not aborted") {
            error!("Could not send read receipt: {receipt_error}");
            self.inner
                .own_thread_receipt
                .lock()
                .expect("mutex is not poisoned")
                .take();
        }
    }

    /// Whether this timeline has unread messages.
    ///
    /// Returns `None` if it is not possible to know, for example if there
    /// are no events in the timeline.
    pub(crate) async fn has_unread_messages(&self) -> Option<bool> {
        let matrix_timeline = self.matrix_timeline().await?;
        let own_user_id = self.inner.matrix_room.own_user_id().to_owned();

        let timeline = matrix_timeline.clone();
        let own_user_id_clone = own_user_id.clone();
        let user_receipt_item = spawn_tokio!(async move {
            timeline
                .latest_user_read_receipt_timeline_event_id(&own_user_id_clone)
                .await
        })
        .await
        .expect("task was not aborted");

        let timeline = matrix_timeline.clone();
        let items = spawn_tokio!(async move { timeline.items().await })
            .await
            .expect("task was not aborted");

        for item in items.iter().rev() {
            let Some(event) = item.as_event() else {
                continue;
            };
            if !event.is_remote_event() {
                continue;
            }

            if user_receipt_item.is_some()
                && event.event_id().map(ToOwned::to_owned) == user_receipt_item
            {
                // The event is the oldest one, we have read it all.
                return Some(false);
            }
            if event.content().counts_as_unread() {
                // There is at least one unread event.
                return Some(true);
            }
        }

        // This should only happen if we do not have a read receipt item in
        // the timeline, and there are not enough events in the timeline to
        // know if there are unread messages.
        None
    }

    /// A stream that fires when our own user's read receipt moves in this
    /// timeline.
    pub async fn subscribe_own_read_receipts(&self) -> Option<impl Stream<Item = ()> + use<>> {
        let matrix_timeline = self.matrix_timeline().await?;

        let handle = spawn_tokio!(async move {
            matrix_timeline
                .subscribe_own_user_read_receipts_changed()
                .await
        });

        Some(handle.await.expect("task was not aborted"))
    }

    /// The latest activity among this timeline's current items, per the
    /// application's `counts_as_activity` rules.
    pub(crate) async fn latest_activity(&self) -> Option<u64> {
        let matrix_timeline = self.matrix_timeline().await?;
        let own_user_id = self.inner.matrix_room.own_user_id().to_owned();

        let items = spawn_tokio!(async move { matrix_timeline.items().await })
            .await
            .expect("task was not aborted");

        for item in items.iter().rev() {
            let Some(event) = item.as_event() else {
                continue;
            };
            if event.is_remote_event() && event.content().counts_as_activity(&own_user_id) {
                return Some(event.timestamp().get().into());
            }
        }

        None
    }

    /// Send the given message through this timeline: the composer's
    /// content, with no relation.
    ///
    /// Sent through a thread timeline, the message carries the thread
    /// relation, which is made here: see `thread_relation()`.
    pub async fn send_message(
        &self,
        content: RoomMessageEventContentWithoutRelation,
    ) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let relation = self.thread_relation(&matrix_timeline).await;
        let handle = spawn_tokio!(async move {
            matrix_timeline
                .send(content.with_relation(relation).into())
                .await
        });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not send message: {send_error}");
                TimelineError::from(send_error)
            })
    }

    /// Send the given message as a reply to the given event.
    pub async fn send_reply(
        &self,
        content: RoomMessageEventContentWithoutRelation,
        in_reply_to: OwnedEventId,
    ) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let handle =
            spawn_tokio!(async move { matrix_timeline.send_reply(content, in_reply_to).await });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not send reply: {send_error}");
                TimelineError::from(send_error)
            })
    }

    /// Replace the content of the given event with the given message.
    ///
    /// The edit event is made by the room and sent through its send queue,
    /// as the message toolbar sends it: the event being edited does not
    /// have to be among the timeline's loaded items.
    pub async fn edit(
        &self,
        event_id: OwnedEventId,
        content: RoomMessageEventContentWithoutRelation,
    ) -> Result<(), TimelineError> {
        let matrix_room = self.inner.matrix_room.clone();

        let handle = spawn_tokio!(async move {
            let full_content = matrix_room
                .make_edit_event(&event_id, EditedContent::RoomMessage(content))
                .await
                .map_err(matrix_sdk_ui::timeline::EditError::from)?;
            matrix_room.send_queue().send(full_content).await?;
            Ok::<(), matrix_sdk_ui::timeline::Error>(())
        });

        handle
            .await
            .expect("task was not aborted")
            .map_err(|edit_error| {
                error!("Could not send edit: {edit_error}");
                TimelineError::from(edit_error)
            })
    }

    /// Toggle the given reaction key on the given event.
    ///
    /// The SDK can only react to an event it knows about, so the event
    /// has to be in this timeline. The application also records an added
    /// emoji among the recently used ones; the core has no account-data
    /// object to record it in yet.
    pub async fn toggle_reaction(
        &self,
        event_id: OwnedEventId,
        key: &str,
    ) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let key_clone = key.to_owned();
        let handle = spawn_tokio!(async move {
            matrix_timeline
                .toggle_reaction(&TimelineEventItemId::EventId(event_id), &key_clone)
                .await
        });

        let was_added = handle
            .await
            .expect("task was not aborted")
            .map_err(|toggle_error| {
                error!("Could not toggle reaction: {toggle_error}");
                TimelineError::from(toggle_error)
            })?;

        // Adding a reaction is a use of the emoji; taking one back is not.
        if was_added && let Some(session) = self.inner.session.upgrade() {
            session.global_account_data().record_emoji_use(key).await;
        }

        Ok(())
    }

    /// Send the file at the given path as an attachment.
    ///
    /// The kind of message follows the MIME type, as the message toolbar
    /// decides it: an image, a video, an audio file or a plain file. The
    /// toolbar also measures images, videos and audio — dimensions,
    /// durations, thumbnails — with the desktop's media stack; the core
    /// measures the size alone, and the embedder that has such a stack
    /// hands the rest over as the `measure`, which goes on the wire as the
    /// toolbar's `load_image_info` and `load_video_info` results do.
    pub async fn send_attachment(
        &self,
        path: PathBuf,
        mime: mime::Mime,
        measure: MediaMeasure,
    ) -> Result<(), TimelineError> {
        self.send_attachment_captioned(path, mime, measure, None)
            .await
    }

    /// Send the file at the given path as an attachment, with the given
    /// caption.
    ///
    /// The caption goes out the way the specification writes one: it is the
    /// body of the message, and the name of the file moves to `filename`.
    /// A blank caption is no caption.
    pub async fn send_attachment_captioned(
        &self,
        path: PathBuf,
        mime: mime::Mime,
        measure: MediaMeasure,
        caption: Option<String>,
    ) -> Result<(), TimelineError> {
        // Markdown, as `send_composed()` reads the composer's text: the
        // Kotlin composer has no switch for it.
        let caption = caption_content(caption.as_deref(), true);
        let (info, thumbnail) = measured_info(&path, &mime, measure);

        self.send_attachment_with(AttachmentSource::File(path), mime, info, thumbnail, caption)
            .await
    }

    /// Replace the file of the given message, which this account sent,
    /// with the one at the given path: an edit that carries a new
    /// attachment, through the send queue.
    ///
    /// The caption is the whole new text of the message. Nothing of the
    /// old content is carried over, so a caption that is to stay has to be
    /// handed back in.
    pub async fn replace_attachment(
        &self,
        event_id: OwnedEventId,
        path: PathBuf,
        mime: mime::Mime,
        measure: MediaMeasure,
        caption: Option<String>,
    ) -> Result<(), TimelineError> {
        let caption = caption_content(caption.as_deref(), true);
        let (info, thumbnail) = measured_info(&path, &mime, measure);

        self.replace_attachment_with(
            event_id,
            AttachmentSource::File(path),
            mime,
            info,
            thumbnail,
            caption,
        )
        .await
    }

    /// Replace the file of the given message with the given attachment,
    /// after asking the homeserver's upload limit.
    ///
    /// The old file is not deleted: it stays on the homeserver, and in
    /// the message's edit history. A replacement carries no relation but
    /// its own, so a message in a thread stays where it is.
    pub async fn replace_attachment_with(
        &self,
        event_id: OwnedEventId,
        source: AttachmentSource,
        mime: mime::Mime,
        info: AttachmentInfo,
        thumbnail: Option<Thumbnail>,
        caption: Option<ruma::events::room::message::TextMessageEventContent>,
    ) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let size = match &source {
            AttachmentSource::Data { bytes, .. } => u64::try_from(bytes.len()).ok(),
            AttachmentSource::File(path) => {
                std::fs::metadata(path).ok().map(|metadata| metadata.len())
            }
        };
        check_upload_size(&self.inner.matrix_room.client(), size).await?;

        let config = AttachmentConfig {
            info: Some(info),
            thumbnail,
            caption,
            ..Default::default()
        };

        spawn_tokio!(async move {
            matrix_timeline
                .edit_with_attachment(&event_id, source, mime, config)
                .await
        })
        .await
        .expect("task was not aborted")
        .map_err(|error| {
            error!("Could not replace the file: {error}");
            TimelineError::from(error)
        })
    }
}

/// The info and the thumbnail of the file at the given path, from what the
/// embedder measured: the kind follows the MIME type, and the core adds
/// the size.
fn measured_info(
    path: &std::path::Path,
    mime: &mime::Mime,
    measure: MediaMeasure,
) -> (AttachmentInfo, Option<Thumbnail>) {
    {
        let size = std::fs::metadata(path)
            .ok()
            .and_then(|metadata| UInt::new(metadata.len()));
        let MediaMeasure {
            width,
            height,
            duration,
            blurhash,
            thumbnail,
        } = measure;
        let width = width.map(UInt::from);
        let height = height.map(UInt::from);
        let info = match mime.type_() {
            mime::IMAGE => AttachmentInfo::Image(BaseImageInfo {
                width,
                height,
                size,
                blurhash,
                ..Default::default()
            }),
            mime::VIDEO => AttachmentInfo::Video(BaseVideoInfo {
                duration,
                width,
                height,
                size,
                blurhash,
            }),
            mime::AUDIO => AttachmentInfo::Audio(BaseAudioInfo {
                duration,
                size,
                ..Default::default()
            }),
            _ => AttachmentInfo::File(BaseFileInfo { size }),
        };
        // A thumbnail belongs to a picture or a video alone: the toolbar
        // generates one for nothing else, and the SDK would put it on a
        // file message's info where nothing reads it.
        let thumbnail = match mime.type_() {
            mime::IMAGE | mime::VIDEO => thumbnail,
            _ => None,
        };

        (info, thumbnail)
    }
}

impl Timeline {
    /// Send the recording at the given path as a voice message, under the
    /// given file name.
    ///
    /// The recording is read and its file removed, as the message toolbar
    /// does with its own recorder's file; the bytes are sent under the
    /// given name — the application's translated "Voice message" — since
    /// that is what other clients show. The waveform the toolbar measures
    /// with the desktop's media stack is the embedder's to measure and hand
    /// over: samples between 0 and 1, which the SDK writes as the
    /// `org.matrix.msc1767.audio` block's `waveform`.
    pub async fn send_voice(
        &self,
        path: PathBuf,
        mime: mime::Mime,
        duration_ms: u64,
        filename: String,
        waveform: Option<Vec<f32>>,
    ) -> Result<(), TimelineError> {
        let bytes = std::fs::read(&path);
        if let Err(remove_error) = std::fs::remove_file(&path) {
            warn!("Could not remove the voice recording file: {remove_error}");
        }
        let bytes = bytes.inspect_err(|read_error| {
            error!("Could not read the voice recording: {read_error}");
        })?;

        let info = AttachmentInfo::Voice(BaseAudioInfo {
            duration: Some(Duration::from_millis(duration_ms)),
            size: u64::try_from(bytes.len()).ok().and_then(UInt::new),
            waveform: waveform.filter(|samples| !samples.is_empty()),
        });

        self.send_attachment_with(
            AttachmentSource::Data { bytes, filename },
            mime,
            info,
            None,
            None,
        )
        .await
    }

    /// Send the given attachment, after asking the homeserver's upload
    /// limit.
    pub async fn send_attachment_with(
        &self,
        source: AttachmentSource,
        mime: mime::Mime,
        info: AttachmentInfo,
        thumbnail: Option<Thumbnail>,
        caption: Option<ruma::events::room::message::TextMessageEventContent>,
    ) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let size = match &source {
            AttachmentSource::Data { bytes, .. } => u64::try_from(bytes.len()).ok(),
            AttachmentSource::File(path) => {
                std::fs::metadata(path).ok().map(|metadata| metadata.len())
            }
        };
        check_upload_size(&self.inner.matrix_room.client(), size).await?;

        if let Some(reply_to) = self.thread_reply_target(&matrix_timeline).await {
            return self
                .send_thread_attachment(source, mime, info, thumbnail, caption, reply_to)
                .await;
        }

        let config = AttachmentConfig {
            info: Some(info),
            thumbnail,
            caption,
            ..Default::default()
        };

        let handle = spawn_tokio!(async move {
            matrix_timeline
                .send_attachment(source, mime, config)
                .use_send_queue()
                .await
        });

        handle
            .await
            .expect("task was not aborted")
            .map_err(|send_error| {
                error!("Could not send file: {send_error}");
                TimelineError::from(send_error)
            })
    }

    /// The root of the thread this timeline shows, when it shows one.
    fn thread_root(&self) -> Option<&OwnedEventId> {
        match &self.inner.focus {
            TimelineFocusKind::Thread { root } => Some(root),
            _ => None,
        }
    }

    /// The thread relation of a message sent through this timeline, when
    /// it shows a thread: the root, and for clients without threads a
    /// fallback reply to the latest event on screen, or to the root while
    /// nothing has loaded.
    ///
    /// The SDK would add the same relation by itself, but it reads the
    /// thread's root off the latest event's own relation, and
    /// `AnyMessageLikeEventContent::relation()` knows of none on a
    /// sticker, a poll or a removed message. With one of those the newest
    /// thing in the thread, the SDK took *it* for the root: the homeserver
    /// refused the message ("Cannot start threads from an event with a
    /// relation"), and the local echo, belonging to no thread on screen,
    /// was drawn nowhere. The root is known here, so it is written here.
    async fn thread_relation(
        &self,
        matrix_timeline: &SdkTimeline,
    ) -> Option<ruma::events::room::message::Relation<RoomMessageEventContentWithoutRelation>> {
        use ruma::events::room::message::Relation;

        self.thread(matrix_timeline).await.map(Relation::Thread)
    }

    /// The thread a message sent through this timeline belongs to, when it
    /// shows one: the root off the focus, and the latest event on screen —
    /// or the root while nothing has loaded — for the fallback reply.
    async fn thread(
        &self,
        matrix_timeline: &SdkTimeline,
    ) -> Option<ruma::events::relation::Thread> {
        let root = self.thread_root()?;
        let latest = matrix_timeline
            .items()
            .await
            .iter()
            .rev()
            .find_map(|item| item.as_event()?.event_id().map(ToOwned::to_owned))
            .unwrap_or_else(|| root.clone());

        Some(ruma::events::relation::Thread::plain(root.clone(), latest))
    }

    /// The event an attachment sent through this timeline names in its
    /// fallback reply, when the timeline shows a thread.
    ///
    /// An attachment's relation is made by the SDK's send queue from the
    /// event it is told to reply to, with the flaw `thread_relation()`
    /// describes. So it is pointed at the latest event whose relation the
    /// SDK does read — a message — or at the root, which has none to
    /// misread. The fallback may then skip a sticker; the thread is right.
    pub async fn thread_reply_target(&self, matrix_timeline: &SdkTimeline) -> Option<OwnedEventId> {
        let root = self.thread_root()?;

        Some(
            matrix_timeline
                .items()
                .await
                .iter()
                .rev()
                .find_map(|item| {
                    let event = item.as_event()?;
                    event.content().as_message()?;
                    event.event_id().map(ToOwned::to_owned)
                })
                .unwrap_or_else(|| root.clone()),
        )
    }

    /// Send the given attachment into the thread this timeline shows,
    /// with the given event as the target of the fallback reply.
    ///
    /// What the SDK's timeline does for an attachment — read the file,
    /// hand it to the room's send queue — with the reply chosen here.
    async fn send_thread_attachment(
        &self,
        source: AttachmentSource,
        mime: mime::Mime,
        info: AttachmentInfo,
        thumbnail: Option<Thumbnail>,
        caption: Option<ruma::events::room::message::TextMessageEventContent>,
        reply_to: OwnedEventId,
    ) -> Result<(), TimelineError> {
        use matrix_sdk::room::reply::{EnforceThread, Reply};
        use matrix_sdk_ui::timeline::Error as SdkError;
        use ruma::events::room::message::{AddMentions, ReplyWithinThread};

        let (data, filename) = match source {
            AttachmentSource::Data { bytes, filename } => (bytes, filename),
            AttachmentSource::File(path) => {
                let filename = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or(SdkError::InvalidAttachmentFileName)?
                    .to_owned();
                (std::fs::read(&path)?, filename)
            }
        };

        let mut config = matrix_sdk::attachment::AttachmentConfig::new();
        config.info = Some(info);
        config.thumbnail = thumbnail;
        config.caption = caption;
        config.reply = Some(Reply {
            event_id: reply_to,
            enforce_thread: EnforceThread::Threaded(ReplyWithinThread::No),
            add_mentions: AddMentions::Yes,
        });

        let matrix_room = self.inner.matrix_room.clone();
        let handle = spawn_tokio!(async move {
            matrix_room
                .send_queue()
                .send_attachment(filename, mime, data, config)
                .await
        });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not send file: {send_error}");
                TimelineError::from(SdkError::FailedSendingAttachment)
            })
    }

    /// Send the given sticker, through the timeline so it gets a local
    /// echo and the send queue like every other message.
    pub async fn send_sticker(&self, content: StickerEventContent) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let handle = spawn_tokio!(async move {
            matrix_timeline
                .send(AnyMessageLikeEventContent::Sticker(content))
                .await
        });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not send sticker: {send_error}");
                TimelineError::from(send_error)
            })
    }

    /// Send the given GIF as a sticker, then tell the service it was shared.
    ///
    /// The GIF is downloaded from the service and uploaded to the
    /// homeserver, rather than linked: a link would leak the IP address of
    /// everyone in the room to the service, would rot when the service
    /// drops the file, and could not be end-to-end encrypted. The service
    /// is told afterwards because that is how it counts, and it is why the
    /// API is free to use.
    pub async fn send_gif(&self, gif: SelectedGif, is_encrypted: bool) -> Result<(), SendGifError> {
        use ruma::events::{
            AnyMessageLikeEventContent, room::ImageInfo, sticker::StickerEventContent,
        };

        let Some(matrix_timeline) = self.matrix_timeline().await else {
            return Err(SendGifError::NoTimeline);
        };
        let client = self.inner.matrix_room.client();

        let SelectedGif {
            url,
            width,
            height,
            size,
            slug,
            title,
        } = gif;

        let source = spawn_tokio!(async move {
            let data = crate::http::fetch(&url, MAX_GIF_SIZE).await?;
            upload_gif(&client, is_encrypted, data).await
        })
        .await
        .expect("task was not aborted")
        .inspect_err(|send_error| error!("Could not send GIF: {send_error}"))?;

        let mut info = ImageInfo::new();
        info.width = Some(width.into());
        info.height = Some(height.into());
        info.size = size.try_into().ok();
        info.mimetype = Some(mime::IMAGE_GIF.to_string());
        // Without this the receiving client asks its homeserver for a
        // thumbnail, which is a still frame.
        info.is_animated = Some(true);

        let content = StickerEventContent::with_source(title, info, source);

        let handle = spawn_tokio!(async move {
            matrix_timeline
                .send(AnyMessageLikeEventContent::Sticker(content))
                .await
        });

        if let Err(send_error) = handle.await.expect("task was not aborted") {
            error!("Could not send GIF: {send_error}");
            return Err(SendGifError::Send(Box::new(send_error)));
        }

        spawn_tokio!(async move { crate::klipy::report_share(&slug).await });

        Ok(())
    }

    /// Send the user's location: the application's exact `m.location`
    /// content, the geo URI with the given body naming it and the
    /// always-present mentions.
    ///
    /// The body is the embedder's: the application's is a translated
    /// sentence naming the URI and a local timestamp.
    pub async fn send_location(&self, geo_uri: String, body: String) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let mut content = RoomMessageEventContent::new(MessageType::Location(
            LocationMessageEventContent::new(body, geo_uri),
        ))
        // To avoid triggering legacy pushrules, we must always include the
        // mentions, even if they are empty.
        .add_mentions(Mentions::default());
        content.relates_to = self.thread_relation(&matrix_timeline).await;

        let handle = spawn_tokio!(async move { matrix_timeline.send(content.into()).await });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not send location: {send_error}");
                TimelineError::from(send_error)
            })
    }

    /// Discard the local echo with the given unique ID: redact it through
    /// the timeline, which for an unsent message aborts the send, as the
    /// application's cancel-send action does.
    pub async fn discard_local_echo(&self, unique_id: &str) -> Result<(), TimelineError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let unique_id = unique_id.to_owned();
        let handle = spawn_tokio!(async move {
            let identifier = matrix_timeline
                .items()
                .await
                .iter()
                .find(|item| item.unique_id().0 == unique_id)
                .and_then(|item| item.as_event())
                .map(EventTimelineItem::identifier)
                .ok_or(TimelineError::UnknownEvent)?;

            matrix_timeline
                .redact(&identifier, None)
                .await
                .map_err(TimelineError::from)
        });

        handle
            .await
            .expect("task was not aborted")
            .inspect_err(|discard_error| error!("Could not discard local event: {discard_error}"))
    }

    /// The stable polls among the given items of this timeline, with the
    /// items that are part of one rather than messages.
    ///
    /// The SDK aggregates the unstable form of a poll and not the stable
    /// one, whose responses, ends and edits it holds as items of their own;
    /// see [`StablePolls`]. The room's power levels are read only when one
    /// of the items ends a poll, since they are what says whether somebody
    /// other than its author may.
    pub async fn stable_polls(&self, items: &Vector<Arc<SdkTimelineItem>>) -> StablePolls {
        let matrix_room = &self.inner.matrix_room;

        let power_levels = if StablePolls::has_end(items.iter()) {
            let matrix_room = matrix_room.clone();
            spawn_tokio!(async move { matrix_room.power_levels().await })
                .await
                .expect("task was not aborted")
                .ok()
        } else {
            None
        };

        StablePolls::collect(items.iter(), Some(matrix_room.own_user_id()), &|user| {
            power_levels
                .as_ref()
                .is_some_and(|power_levels| power_levels.user_can_redact_event_of_other(user))
        })
    }

    /// The poll the given event starts, and who sent it, when this timeline
    /// holds it.
    pub async fn poll(&self, event_id: &EventId) -> Option<(Poll, ruma::OwnedUserId)> {
        let matrix_timeline = self.matrix_timeline().await?;
        let items = spawn_tokio!(async move { matrix_timeline.items().await })
            .await
            .expect("task was not aborted");

        let event = items
            .iter()
            .filter_map(|item| item.as_event())
            .find(|event| event.event_id() == Some(event_id))?;
        if let Some(state) = event.content().as_poll() {
            return Some((
                Poll::from_state(state, Some(self.inner.matrix_room.own_user_id())),
                event.sender().to_owned(),
            ));
        }

        let stable = self.stable_polls(&items).await;
        stable
            .stable_poll(event_id)
            .map(|(poll, sender)| (poll.clone(), sender.to_owned()))
    }

    /// Send the given content through this timeline, for the poll calls.
    async fn send_poll_content(
        &self,
        content: AnyMessageLikeEventContent,
        action: &'static str,
    ) -> Result<(), PollError> {
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        let handle = spawn_tokio!(async move { matrix_timeline.send(content).await });

        handle
            .await
            .expect("task was not aborted")
            .map(|_send_handle| ())
            .map_err(|send_error| {
                error!("Could not {action}: {send_error}");
                PollError::from(TimelineError::from(send_error))
            })
    }

    /// Send a poll: the unstable `org.matrix.msc3381.poll.start`, which is
    /// the form every client that draws polls reads, with the question and
    /// its numbered answers as the text for those that do not.
    ///
    /// Sent through a thread timeline, the poll carries the thread
    /// relation, made here as `thread_relation()` makes a message's.
    pub async fn send_poll(&self, poll: NewPoll) -> Result<(), PollError> {
        use ruma::events::{
            poll::unstable_start::{
                NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
                UnstablePollStartContentBlock, UnstablePollStartEventContent,
            },
            room::message::RelationWithoutReplacement,
        };

        let poll = poll.validated()?;
        let matrix_timeline = self
            .matrix_timeline()
            .await
            .ok_or(TimelineError::NoTimeline)?;

        // The ID of an answer only has to be unique within its poll, and
        // must not say which answer it is to anything but the poll.
        let answers = poll
            .answers
            .iter()
            .map(|text| UnstablePollAnswer::new(ruma::TransactionId::new().to_string(), text))
            .collect::<Vec<_>>();
        let answers =
            UnstablePollAnswers::try_from(answers).map_err(|_invalid| PollError::TooManyAnswers)?;

        let mut block = UnstablePollStartContentBlock::new(poll.question.clone(), answers);
        block.kind = poll.kind.into();
        block.max_selections = UInt::new(poll.max_selections).unwrap_or_else(|| UInt::from(1u32));

        let mut content = NewUnstablePollStartEventContent::plain_text(poll.fallback_text(), block);
        content.relates_to = self
            .thread(&matrix_timeline)
            .await
            .map(RelationWithoutReplacement::Thread);

        self.send_poll_content(
            AnyMessageLikeEventContent::UnstablePollStart(UnstablePollStartEventContent::New(
                content,
            )),
            "send poll",
        )
        .await
    }

    /// Set our own user's vote in the poll the given event starts: the
    /// given answers, and none to take the vote back.
    ///
    /// A response replaces the one before it, so this is the whole of the
    /// vote, not a change to it. It is checked against the poll first —
    /// [`Poll::valid_selections()`] — and answered in the form the poll
    /// came in, since a client that counts one form does not count the
    /// other.
    pub async fn vote_poll(
        &self,
        event_id: OwnedEventId,
        selections: Vec<String>,
    ) -> Result<(), PollError> {
        use ruma::events::poll::{
            response::PollResponseEventContent, unstable_response::UnstablePollResponseEventContent,
        };

        let (poll, _sender) = self.poll(&event_id).await.ok_or(PollError::NotAPoll)?;
        let selections = poll.valid_selections(&selections)?;

        let content = match poll.form {
            PollForm::Unstable => AnyMessageLikeEventContent::UnstablePollResponse(
                UnstablePollResponseEventContent::new(selections, event_id),
            ),
            PollForm::Stable => AnyMessageLikeEventContent::PollResponse(
                PollResponseEventContent::new(selections.into(), event_id),
            ),
        };

        self.send_poll_content(content, "send poll response").await
    }

    /// End the poll the given event starts.
    ///
    /// The specification lets a poll be ended by whoever started it and by
    /// whoever may remove other people's messages, and has every client
    /// ignore an end from anybody else — so one is not sent.
    pub async fn end_poll(&self, event_id: OwnedEventId) -> Result<(), PollError> {
        use ruma::events::poll::{
            end::PollEndEventContent, unstable_end::UnstablePollEndEventContent,
        };

        let (poll, sender) = self.poll(&event_id).await.ok_or(PollError::NotAPoll)?;
        if poll.is_ended {
            return Err(PollError::Ended);
        }

        let matrix_room = self.inner.matrix_room.clone();
        if sender != matrix_room.own_user_id() {
            let allowed = spawn_tokio!(async move {
                matrix_room.power_levels().await.is_ok_and(|power_levels| {
                    power_levels.user_can_redact_event_of_other(matrix_room.own_user_id())
                })
            })
            .await
            .expect("task was not aborted");

            if !allowed {
                return Err(PollError::NotAllowed);
            }
        }

        let text = poll.end_text();
        let content = match poll.form {
            PollForm::Unstable => AnyMessageLikeEventContent::UnstablePollEnd(
                UnstablePollEndEventContent::new(text, event_id),
            ),
            PollForm::Stable => AnyMessageLikeEventContent::PollEnd(
                PollEndEventContent::with_plain_text(text, event_id),
            ),
        };

        self.send_poll_content(content, "end poll").await
    }

    /// The pretty-printed JSON source of the given event, if it is in
    /// this timeline and the server echoed it back.
    ///
    /// The application's `Event::source()`: what the properties dialog
    /// shows, read from the loaded item rather than fetched.
    pub async fn event_source(&self, event_id: &EventId) -> Option<String> {
        let matrix_timeline = self.matrix_timeline().await?;

        let items = spawn_tokio!(async move { matrix_timeline.items().await })
            .await
            .expect("task was not aborted");

        let raw = items
            .iter()
            .filter_map(|item| item.as_event())
            .find(|event| event.event_id() == Some(event_id))
            .and_then(|event| event.original_json().cloned())?;

        // The raw value has to become a `Value`, because a `RawValue`
        // cannot be pretty-printed.
        let json = serde_json::to_value(&raw).ok()?;
        serde_json::to_string_pretty(&json).ok().into_clean_string()
    }
}

/// Refuse a file of the given size that the homeserver would not take.
///
/// The message toolbar asks the homeserver's upload limit before sending,
/// rather than uploading the whole file to be told no at the end. The SDK
/// caches the answer after the first ask; when it cannot be had, the
/// upload proceeds and the server stays the judge. A size that is not
/// known is not checked.
pub async fn check_upload_size(
    client: &matrix_sdk::Client,
    size: Option<u64>,
) -> Result<(), TimelineError> {
    let Some(size) = size else {
        return Ok(());
    };

    let client = client.clone();
    let handle = spawn_tokio!(async move { client.load_or_fetch_max_upload_size().await });
    if let Ok(max_upload_size) = handle.await.expect("task was not aborted")
        && size > u64::from(max_upload_size)
    {
        return Err(TimelineError::UploadTooLarge {
            max_bytes: u64::from(max_upload_size),
        });
    }

    Ok(())
}

/// Build the SDK timeline for the given room, with the application's
/// event filter and the given focus.
async fn build_sdk_timeline(
    matrix_room: matrix_sdk::room::Room,
    focus: TimelineFocusKind,
    id_prefix: Option<String>,
    is_server_notice_room: Arc<AtomicBool>,
) -> Result<SdkTimeline, matrix_sdk_ui::timeline::Error> {
    let own_user_id = matrix_room.own_user_id().to_owned();

    // The category of the room might not have been loaded yet, and the
    // filter cannot wait for it, so ask the store directly. The
    // `m.server_notice` tag is what identifies the room.
    {
        let matrix_room = matrix_room.clone();
        let is_server_notice_room = is_server_notice_room.clone();
        let handle = spawn_tokio!(async move { matrix_room.tags().await });

        if let Ok(Some(tags)) = handle.await.expect("task was not aborted") {
            is_server_notice_room
                .store(tags.contains_key(&TagName::ServerNotice), Ordering::Relaxed);
        }
    }

    let filter = move |any: &AnySyncTimelineEvent, rules: &RoomVersionRules| -> bool {
        show_in_timeline(
            any,
            rules,
            &own_user_id,
            is_server_notice_room.load(Ordering::Relaxed),
        )
    };

    let handle = spawn_tokio!(async move {
        // Unparsable events are requested from the SDK because one of them
        // means something: an invalid or empty `m.room.policy` content
        // unsets the room's policy server, per the spec, and deserves its
        // sentence. The UI-side filter hides the rest.
        let sdk_focus = match focus {
            // Threaded events are hidden from the live timeline: since a
            // thread can be opened from its root, they have somewhere
            // better to be read.
            TimelineFocusKind::Live => TimelineFocus::Live {
                hide_threaded_events: true,
            },
            TimelineFocusKind::Pinned => TimelineFocus::PinnedEvents,
            TimelineFocusKind::Thread { root } => TimelineFocus::Thread { thread_id: root },
            TimelineFocusKind::Event { target } => TimelineFocus::Event {
                target,
                num_context_events: MAX_BATCH_SIZE,
                thread_mode: TimelineEventFocusThreadMode::Automatic {
                    hide_threaded_events: true,
                },
            },
        };

        let mut builder = matrix_room
            .timeline_builder()
            .event_filter(filter)
            .add_failed_to_parse(true)
            .with_focus(sdk_focus);
        if let Some(id_prefix) = id_prefix {
            builder = builder.with_internal_id_prefix(id_prefix);
        }

        builder.build().await
    });

    handle.await.expect("task was not aborted")
}

/// The content a caption typed beside an attachment goes out as.
///
/// A blank caption is no caption. With `markdown`, the caption is read as
/// the composer's text is: `**bold**` gets a `formatted_body`, and a caption
/// with no markup in it stays plain. A caption has no mentions, since the
/// field it is typed in completes none.
pub fn caption_content(
    caption: Option<&str>,
    markdown: bool,
) -> Option<ruma::events::room::message::TextMessageEventContent> {
    use ruma::events::room::message::TextMessageEventContent;

    let caption = caption
        .map(str::trim)
        .filter(|caption| !caption.is_empty())?;

    Some(if markdown {
        TextMessageEventContent::markdown(caption)
    } else {
        TextMessageEventContent::plain(caption)
    })
}

/// Whether the given event should be shown in the timeline.
///
/// The application's `show_in_timeline`, verbatim.
fn show_in_timeline(
    any: &AnySyncTimelineEvent,
    rules: &RoomVersionRules,
    own_user_id: &UserId,
    is_server_notice_room: bool,
) -> bool {
    let show_polls = polls_in_timelines();

    // The SDK's filter has no place for the stable form of a poll, which it
    // does not aggregate; `StablePolls` does, from the items these become.
    // The responses, ends and edits are let in with the poll because the
    // timeline's own items are the only place they can be read from, and
    // are folded into the poll and hidden there.
    if show_polls
        && matches!(
            any,
            AnySyncTimelineEvent::MessageLike(
                AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(_))
                    | AnySyncMessageLikeEvent::PollResponse(SyncMessageLikeEvent::Original(_))
                    | AnySyncMessageLikeEvent::PollEnd(SyncMessageLikeEvent::Original(_))
            )
        )
    {
        return true;
    }

    // Make sure we do not show events that cannot be shown.
    if !default_event_filter(any, rules) {
        return false;
    }

    // Only show events we want.
    match any {
        AnySyncTimelineEvent::MessageLike(msg) => match msg {
            AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(ev)) => {
                match ev.content.msgtype {
                    // "Events with a `m.server_notice` `msgtype` outside of the
                    // server notice room must be ignored by clients." Anybody
                    // can send one, and we present them as coming from the
                    // homeserver, so this is the whole of the protection.
                    MessageType::ServerNotice(_) => is_server_notice_room,
                    MessageType::Audio(_)
                    | MessageType::Emote(_)
                    | MessageType::File(_)
                    | MessageType::Image(_)
                    | MessageType::Location(_)
                    | MessageType::Notice(_)
                    | MessageType::Text(_)
                    | MessageType::Video(_) => true,
                    _ => false,
                }
            }
            // The unstable form of a poll: the SDK's filter has already
            // let the start through and kept its edits out, and aggregates
            // the responses and the end whether or not they are shown.
            AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Original(_)) => {
                show_polls
            }
            AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Original(_))
            | AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Original(_))
            // A call leaves a row where it happened. The rest of the module's
            // events are signalling and would be a dozen rows for one call;
            // the invite is the one that says a call took place, and the row
            // it draws says what became of it.
            //
            // Shown whether or not it rang: "when clients suppress ringing for
            // an incoming call invite, they SHOULD still display the call
            // invite in the room and annotate that it was ignored".
            | AnySyncMessageLikeEvent::CallInvite(SyncMessageLikeEvent::Original(_)) => true,
            // A removed message leaves a row where it was, saying that it
            // was removed and why if a reason was given. This list used to
            // name the original form of each event alone, so a removal took
            // the row away — at once, and for good after the next start —
            // and the sentence the rows have for it was only ever read in a
            // quote. Decided on 25 December 2026: a conversation with a
            // hole in it should show the hole. A removed reaction is still
            // nothing, which the SDK's filter above has seen to.
            AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Redacted(_))
            | AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Redacted(_))
            | AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Redacted(_)) => true,
            AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Redacted(_)) => {
                show_polls
            }
            AnySyncMessageLikeEvent::RtcNotification(SyncMessageLikeEvent::Original(ev)) => {
                ev.sender == own_user_id
                    || ev.content.mentions.as_ref().is_some_and(|mentions| {
                        mentions.room || mentions.user_ids.contains(own_user_id)
                    })
            }
            _ => false,
        },
        AnySyncTimelineEvent::State(AnySyncStateEvent::RoomMember(SyncStateEvent::Original(
            member_event,
        ))) => {
            // Do not show member events if the content that we support has not
            // changed. This avoids duplicate "user has joined" events in the
            // timeline which are confusing and wrong.
            !member_event
                .unsigned
                .prev_content
                .as_ref()
                .is_some_and(|prev_content| {
                    prev_content.membership == member_event.content.membership
                        && prev_content.displayname == member_event.content.displayname
                        && prev_content.avatar_url == member_event.content.avatar_url
                })
        }
        AnySyncTimelineEvent::State(state) => matches!(
            state,
            AnySyncStateEvent::RoomMember(_)
                | AnySyncStateEvent::RoomCreate(_)
                | AnySyncStateEvent::RoomEncryption(_)
                | AnySyncStateEvent::RoomThirdPartyInvite(_)
                // Pinning is an act of moderation and the pinned messages view
                // does not say who did it, so the room says so instead.
                | AnySyncStateEvent::RoomPinnedEvents(_)
                // `update_with_other_state` has written the sentence for this
                // one since the ACL editor landed, and this list is what kept
                // it from ever being drawn.
                | AnySyncStateEvent::RoomServerAcl(_)
                // Which server checks this room's messages is an act of
                // moderation too, and one worth a sentence.
                | AnySyncStateEvent::RoomPolicy(_)
                // The moderation policy rules: who wrote which rule, about
                // whom, and why, is the whole history of a policy room.
                | AnySyncStateEvent::PolicyRuleUser(_)
                | AnySyncStateEvent::PolicyRuleRoom(_)
                | AnySyncStateEvent::PolicyRuleServer(_)
        ),
    }
}

/// The position of the receipt to send.
#[derive(Debug, Clone)]
pub enum ReceiptPosition {
    /// We are at the end of the timeline (bottom of the view).
    End,
    /// We are at the event with the given ID.
    Event(ruma::OwnedEventId),
}

/// The positions of the items that another item in the same list supersedes,
/// in ascending order.
///
/// Each item is its event ID, if it has one, and whether it is a remote
/// event rather than a local echo. Of the items that share an event ID, one
/// stays: the last remote one, or the last of them when none is remote. The
/// SDK applies whatever happens to an event to the last item it holds under
/// the event's ID, so the earlier copies are the stale ones; and a local echo
/// is only ever a stand-in for the event the server sent back. Items without
/// an event ID — the dividers, the read marker, an echo the server has not
/// answered — are never superseded.
///
/// One pass and one map, and nothing is allocated for the answer unless
/// there is a duplicate.
pub fn superseded_positions<'a>(
    items: impl IntoIterator<Item = (Option<&'a EventId>, bool)>,
) -> Vec<usize> {
    let items = items.into_iter();
    // Event ID → where the copy that stays is, and whether it is remote.
    let mut kept: HashMap<&EventId, (usize, bool)> = HashMap::with_capacity(items.size_hint().0);
    let mut superseded = Vec::new();

    for (position, (event_id, is_remote)) in items.enumerate() {
        let Some(event_id) = event_id else {
            continue;
        };

        match kept.entry(event_id) {
            Entry::Vacant(entry) => {
                entry.insert((position, is_remote));
            }
            Entry::Occupied(mut entry) => {
                let (kept_position, kept_is_remote) = *entry.get();
                if is_remote || !kept_is_remote {
                    // The later copy stays, unless it is an echo and the
                    // earlier one is the event itself.
                    superseded.push(kept_position);
                    entry.insert((position, is_remote));
                } else {
                    superseded.push(position);
                }
            }
        }
    }

    superseded.sort_unstable();
    superseded
}

/// Hides the older copies of an event that a timeline holds twice, and says
/// so in the log.
///
/// `matrix-sdk-ui` is meant to hold an event once. Before 0.20 it did not
/// always: building a timeline while a sync delivered an event appended the
/// event a second time, as an item of its own that nothing updated again
/// (fixed upstream in `e3a21fd`, which the pinned SDK has). This is the net
/// under that and under whatever does the same next; see `doc/guardrails.md`.
/// The desktop has its own in its `Timeline` object, because its rows are
/// objects it keeps; this one is for whoever turns the SDK's items into
/// something else every time they change, which is what the facade does.
///
/// One guard belongs to one subscription to a timeline's items, and
/// remembers what it last reported so that a duplicate is one line in the
/// log rather than one line an update.
#[derive(Debug, Default)]
pub struct DuplicateGuard {
    /// The event IDs that were held twice at the last look.
    reported: Vec<OwnedEventId>,
}

impl DuplicateGuard {
    /// The unique IDs of the items among the given ones that must not be
    /// shown, because a newer copy of the same event is in the list.
    ///
    /// Empty, and without an allocation of its own, whenever the timeline
    /// is as it should be.
    pub fn superseded(
        &mut self,
        room_id: &RoomId,
        items: &Vector<Arc<SdkTimelineItem>>,
    ) -> HashSet<String> {
        let positions = superseded_positions(items.iter().map(|item| match item.as_event() {
            Some(event) => (event.event_id(), event.is_remote_event()),
            None => (None, false),
        }));

        if positions.is_empty() {
            self.reported.clear();
            return HashSet::new();
        }

        let mut unique_ids = HashSet::with_capacity(positions.len());
        let mut event_ids = Vec::with_capacity(positions.len());
        for position in positions {
            let item = &items[position];
            unique_ids.insert(item.unique_id().0.clone());
            if let Some(event_id) = item.as_event().and_then(|event| event.event_id()) {
                event_ids.push(event_id.to_owned());
            }
        }
        event_ids.sort_unstable();
        event_ids.dedup();

        if event_ids != self.reported {
            warn!(
                "The timeline of {room_id} holds events twice, hiding the older copies: \
                 {event_ids:?}",
            );
            self.reported = event_ids;
        }

        unique_ids
    }
}

#[cfg(test)]
mod duplicate_tests {
    use ruma::{EventId, event_id};

    use super::superseded_positions;

    fn remote(event_id: &EventId) -> (Option<&EventId>, bool) {
        (Some(event_id), true)
    }

    fn echo(event_id: &EventId) -> (Option<&EventId>, bool) {
        (Some(event_id), false)
    }

    const VIRTUAL: (Option<&EventId>, bool) = (None, false);

    #[test]
    fn a_sound_timeline_hides_nothing() {
        let a = event_id!("$a");
        let b = event_id!("$b");
        let c = event_id!("$c");

        assert!(superseded_positions([]).is_empty());
        assert!(
            superseded_positions([VIRTUAL, remote(a), remote(b), VIRTUAL, remote(c)]).is_empty()
        );
    }

    #[test]
    fn the_older_copy_of_an_event_is_hidden() {
        let a = event_id!("$a");
        let b = event_id!("$b");

        // What the builder's race left: the event read from the cache, and
        // the same event replayed after it.
        assert_eq!(superseded_positions([remote(a), remote(b), remote(a)]), [0]);
        // Three copies leave the last one.
        assert_eq!(
            superseded_positions([remote(a), remote(a), remote(b), remote(a)]),
            [0, 1]
        );
        // Two events twice each.
        assert_eq!(
            superseded_positions([remote(a), remote(b), remote(a), remote(b)]),
            [0, 1]
        );
    }

    #[test]
    fn items_without_an_event_id_are_never_hidden() {
        let a = event_id!("$a");

        // Dividers, the read marker and echoes the server has not answered
        // have no event ID, however many of them there are.
        assert!(
            superseded_positions([VIRTUAL, VIRTUAL, (None, false), remote(a), (None, false)])
                .is_empty()
        );
    }

    #[test]
    fn a_sent_echo_alone_stays() {
        let a = event_id!("$a");
        let b = event_id!("$b");

        // An echo the server answered has its event ID until the event
        // itself arrives and replaces it; it is the only copy until then.
        assert!(superseded_positions([remote(a), echo(b)]).is_empty());
    }

    #[test]
    fn the_event_wins_over_its_echo_wherever_each_is() {
        let a = event_id!("$a");
        let b = event_id!("$b");

        // Echoes sit at the end of a timeline, so the echo is the later of
        // the two; it is still the one to go.
        assert_eq!(superseded_positions([remote(a), remote(b), echo(a)]), [2]);
        assert_eq!(superseded_positions([echo(a), remote(b), remote(a)]), [0]);
        // Two echoes of one event: the later stays.
        assert_eq!(superseded_positions([echo(a), echo(a)]), [0]);
        // An echo between two copies of the event.
        assert_eq!(
            superseded_positions([remote(a), echo(a), remote(a)]),
            [0, 1]
        );
    }
}

#[cfg(test)]
mod caption_tests {
    use super::caption_content;

    #[test]
    fn a_blank_caption_is_no_caption() {
        assert!(caption_content(None, true).is_none());
        assert!(caption_content(Some(""), true).is_none());
        assert!(caption_content(Some("  \n "), false).is_none());
    }

    #[test]
    fn markdown_in_a_caption_is_formatted() {
        let content = caption_content(Some("  a **bold** caption "), true).unwrap();

        assert_eq!(content.body, "a **bold** caption");
        assert_eq!(
            content.formatted.unwrap().body,
            "a <strong>bold</strong> caption"
        );
    }

    #[test]
    fn a_caption_without_markup_stays_plain() {
        let content = caption_content(Some("just words"), true).unwrap();

        assert_eq!(content.body, "just words");
        assert!(content.formatted.is_none());
    }

    #[test]
    fn markdown_turned_off_is_left_alone() {
        let content = caption_content(Some("a **bold** caption"), false).unwrap();

        assert_eq!(content.body, "a **bold** caption");
        assert!(content.formatted.is_none());
    }
}
