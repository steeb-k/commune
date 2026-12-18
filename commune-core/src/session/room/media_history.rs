//! The media history of a room: its images, videos, files and audio,
//! newest first.
//!
//! The headless counterpart of the application's `HistoryViewerTimeline`
//! and `HistoryViewerEvent` (`src/session_view/room_details/history_viewer/`):
//! the same request with the same filter, and the same rule for which
//! messages are on which page. The pagination token and the "reached the
//! start" flag stay with the caller, because the application's timeline
//! object keeps them beside its `GListModel` and the FFI hands the token
//! across as a value.

use matrix_sdk::room::MessagesOptions;
use ruma::{
    MilliSecondsSinceUnixEpoch, OwnedEventId, UInt,
    api::client::filter::{RoomEventFilter, UrlFilter},
    assign,
    events::{
        MessageLikeEventType,
        room::message::{MessageType, OriginalSyncRoomMessageEvent},
    },
};

use crate::{
    UserFacingError,
    matrix::{
        media::{MediaExportError, MediaMessage},
        original_message_event_from_raw,
    },
    spawn_tokio,
};

/// The number of events requested per page, as the application requests
/// them.
const PAGE_SIZE: u32 = 20;

/// What can go wrong while loading the media history.
#[derive(Debug, thiserror::Error)]
pub enum MediaHistoryError {
    /// The homeserver could not load the events.
    ///
    /// Boxed because `matrix_sdk::Error` is large enough that carrying it
    /// by value makes every `Result` in this module expensive.
    #[error(transparent)]
    Server(#[from] Box<matrix_sdk::Error>),
}

impl UserFacingError for MediaHistoryError {
    fn to_user_facing(&self) -> String {
        match self {
            // The embedder has its own rendering of an SDK error — the GTK
            // application's is translated — so this is only the fallback.
            Self::Server(error) => error.to_string(),
        }
    }
}

/// The types of events that can be displayed in the history viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaHistoryKind {
    /// A file.
    File,
    /// An image or a video.
    Media,
    /// An audio file.
    Audio,
}

impl MediaHistoryKind {
    /// The kind for the given message, if it belongs in a history viewer.
    #[must_use]
    pub fn with_msgtype(msgtype: &MessageType) -> Option<Self> {
        let kind = match msgtype {
            MessageType::Audio(_) => Self::Audio,
            MessageType::File(_) => Self::File,
            MessageType::Image(_) | MessageType::Video(_) => Self::Media,
            _ => return None,
        };

        Some(kind)
    }
}

/// An event in the media history.
#[derive(Debug, Clone)]
pub struct MediaHistoryEvent {
    event: OriginalSyncRoomMessageEvent,
    kind: MediaHistoryKind,
}

impl MediaHistoryEvent {
    /// Construct a `MediaHistoryEvent` for the given raw event, if it is
    /// viewable in one of the history viewers.
    fn try_new(raw: &ruma::serde::Raw<ruma::events::AnySyncTimelineEvent>) -> Option<Self> {
        let event = original_message_event_from_raw(raw)?;
        let kind = MediaHistoryKind::with_msgtype(&event.content.msgtype)?;

        Some(Self { event, kind })
    }

    /// The Matrix event.
    #[must_use]
    pub fn event(&self) -> &OriginalSyncRoomMessageEvent {
        &self.event
    }

    /// The ID of the event.
    #[must_use]
    pub fn event_id(&self) -> OwnedEventId {
        self.event.event_id.clone()
    }

    /// The page this event belongs on.
    #[must_use]
    pub fn kind(&self) -> MediaHistoryKind {
        self.kind
    }

    /// The name of the file this event carries: its `filename`, or its
    /// body when no filename travelled.
    #[must_use]
    pub fn file_name(&self) -> &str {
        match &self.event.content.msgtype {
            MessageType::Image(c) => c.filename(),
            MessageType::Video(c) => c.filename(),
            MessageType::Audio(c) => c.filename(),
            MessageType::File(c) => c.filename(),
            // Only the four kinds above make a history event.
            _ => self.event.content.body(),
        }
    }

    /// The time the sender's homeserver gave this event, in milliseconds
    /// since the Unix epoch.
    #[must_use]
    pub fn timestamp(&self) -> u64 {
        self.event.origin_server_ts.0.into()
    }
}

/// Load one page of the room's media history, asking the homeserver for
/// `limit` events — what [`super::Room::media_history_page_sized`] does,
/// for a caller that holds the SDK's room rather than ours.
pub async fn page_of(
    matrix_room: &matrix_sdk::room::Room,
    from: Option<&str>,
    limit: u32,
) -> Result<MediaHistoryPage, MediaHistoryError> {
    let is_encrypted = matrix_room.encryption_state().is_encrypted();
    load_page(matrix_room, is_encrypted, from, Some(limit)).await
}

/// The room's media sent at or after the given time — what
/// [`super::Room::media_history_since`] does, for a caller that holds the
/// SDK's room rather than ours.
pub async fn since_of(
    matrix_room: &matrix_sdk::room::Room,
    since: MilliSecondsSinceUnixEpoch,
) -> Result<Vec<MediaHistoryEvent>, MediaHistoryError> {
    let is_encrypted = matrix_room.encryption_state().is_encrypted();
    load_since(matrix_room, is_encrypted, since).await
}

/// Fetch the media of the given event of the room into a file for saving
/// elsewhere; see [`crate::matrix::media::fetch_media_for_export`] for
/// what the two halves of the answer are.
///
/// The event is fetched again by its ID — from the store when it is
/// there — because a save of a whole room keeps a list of IDs on disk,
/// not events in memory.
pub async fn fetch_for_export(
    matrix_room: &matrix_sdk::room::Room,
    event_id: &ruma::EventId,
) -> Result<(std::path::PathBuf, bool), MediaExportError> {
    let room = matrix_room.clone();
    let owned_id = event_id.to_owned();
    let event = spawn_tokio!(async move { room.event(&owned_id, None).await })
        .await
        .expect("task was not aborted")
        .map_err(|fetch_error| MediaExportError::from_sdk(&fetch_error))?;

    let Some(message) = original_message_event_from_raw(event.raw()) else {
        return Err(MediaExportError::Gone(
            "The message could not be read".to_owned(),
        ));
    };
    let Some(media) = MediaMessage::from_message(&message.content.msgtype) else {
        return Err(MediaExportError::Gone(
            "The message carries no file".to_owned(),
        ));
    };

    media.into_export_file(&matrix_room.client()).await
}

/// One page of the media history.
#[derive(Debug, Clone)]
pub struct MediaHistoryPage {
    /// The media events of this page, newest first.
    pub events: Vec<MediaHistoryEvent>,
    /// The token to request the next page with.
    ///
    /// The homeserver omits it when no further events are available.
    pub end: Option<String>,
}

/// Load one page of the media history of the given room, going backwards
/// from the given token, or from the end of the room without one.
///
/// `limit` is how many events to ask the homeserver for; without one it
/// is the application's viewer page.
pub(super) async fn load_page(
    matrix_room: &matrix_sdk::room::Room,
    is_encrypted: bool,
    from: Option<&str>,
    limit: Option<u32>,
) -> Result<MediaHistoryPage, MediaHistoryError> {
    let limit = limit.unwrap_or(PAGE_SIZE);
    let response = request(matrix_room, is_encrypted, from, limit).await?;

    let events = response
        .chunk
        .iter()
        .filter_map(|event| MediaHistoryEvent::try_new(event.raw()))
        .collect();

    Ok(MediaHistoryPage {
        events,
        end: response.end,
    })
}

/// The number of events requested per page while looking for what is new.
///
/// Larger than a viewer's page: nothing is drawn from this, and in an
/// encrypted room every message counts against it, not only the media.
const SINCE_PAGE_SIZE: u32 = 50;

/// How many pages [`load_since`] reads before it gives up on reaching the
/// given time, so a room that was busy for months costs a bounded number
/// of requests.
const SINCE_MAX_PAGES: usize = 20;

/// Load the media events of the given room that were sent at or after the
/// given time, newest first.
///
/// Walks backward from the end of the room and stops at the first page
/// that reaches past `since` — judged on every event the homeserver
/// returned, not only the media, so a quiet stretch costs one request.
/// This has no counterpart in the application: it is what saving new
/// media automatically asks for, and a viewer never does.
pub(super) async fn load_since(
    matrix_room: &matrix_sdk::room::Room,
    is_encrypted: bool,
    since: MilliSecondsSinceUnixEpoch,
) -> Result<Vec<MediaHistoryEvent>, MediaHistoryError> {
    let mut events = Vec::new();
    let mut from = None;

    for _ in 0..SINCE_MAX_PAGES {
        let response = request(matrix_room, is_encrypted, from.as_deref(), SINCE_PAGE_SIZE).await?;

        let mut reached_past = false;
        for event in &response.chunk {
            let raw = event.raw();
            let is_older = raw
                .get_field::<MilliSecondsSinceUnixEpoch>("origin_server_ts")
                .ok()
                .flatten()
                .is_some_and(|timestamp| timestamp < since);

            if is_older {
                reached_past = true;
            } else if let Some(event) = MediaHistoryEvent::try_new(raw) {
                events.push(event);
            }
        }

        if reached_past || response.end.is_none() {
            break;
        }
        from = response.end;
    }

    Ok(events)
}

/// Request one page of the room's messages that can carry media, going
/// backwards from the given token, or from the end of the room without
/// one.
async fn request(
    matrix_room: &matrix_sdk::room::Room,
    is_encrypted: bool,
    from: Option<&str>,
    limit: u32,
) -> Result<matrix_sdk::room::Messages, MediaHistoryError> {
    let matrix_room = matrix_room.clone();
    let from = from.map(ToOwned::to_owned);

    let handle = spawn_tokio!(async move {
        // If the room is encrypted, the messages content cannot be filtered
        // with URLs.
        let filter = if is_encrypted {
            let filter_types = vec![
                MessageLikeEventType::RoomEncrypted.to_string(),
                MessageLikeEventType::RoomMessage.to_string(),
            ];
            assign!(RoomEventFilter::default(), {
                types: Some(filter_types),
            })
        } else {
            let filter_types = vec![MessageLikeEventType::RoomMessage.to_string()];
            assign!(RoomEventFilter::default(), {
                types: Some(filter_types),
                url_filter: Some(UrlFilter::EventsWithUrl),
            })
        };
        let options = assign!(MessagesOptions::backward().from(from.as_deref()), {
            limit: UInt::from(limit),
            filter,
        });

        matrix_room.messages(options).await
    });

    Ok(handle
        .await
        .expect("task was not aborted")
        .map_err(Box::new)?)
}
