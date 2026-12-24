//! The one event a push names, fetched and decrypted on the device.
//!
//! This is the application's `utils::android_push::show_pushed_event` and
//! `fetch_pushed_event` without the GTK around them. A push for an
//! encrypted room carries ciphertext, so what a notification says has to
//! come from the event itself, read back through the SDK's notification
//! client — one `/context` request, decryption retried — and worded by the
//! embedder from the [`NotificationBody`] the core extracts.

use std::time::Duration;

use matrix_sdk_ui::notification_client::{
    NotificationClient, NotificationEvent, NotificationProcessSetup, NotificationStatus,
};
use ruma::{OwnedEventId, OwnedRoomId, OwnedUserId, events::AnyStrippedStateEvent};
use tracing::{debug, warn};

use super::body::NotificationBody;
use crate::{
    matrix::AnySyncOrStrippedTimelineEvent, session::Session, session_list::SessionList,
    utils::LoadingState,
};

/// How long to wait for the sessions to restore in a process the push
/// itself started: sixteen half-seconds, well inside the ten seconds the
/// freezer allows a woken process.
const SESSION_WAIT_ROUNDS: u32 = 16;
/// The pause between two looks at the session list.
const SESSION_WAIT_STEP: Duration = Duration::from_millis(500);
/// The bound on the fetch: a process frozen mid-fetch comes back with its
/// sockets dead, and a request with no timeout of its own hangs forever.
const FETCH_TIMEOUT: Duration = Duration::from_secs(25);

/// What a pushed event says, once fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedNotification {
    /// The account the event was fetched as.
    pub user_id: String,
    /// The name of the room, as the SDK computes it.
    pub room_name: String,
    /// The name of the sender, disambiguated with the user ID when another
    /// member shares it, or the localpart when there is none.
    pub sender_name: String,
    /// The ID of the sender.
    pub sender_id: String,
    /// Whether our own user sent the event.
    pub is_own: bool,
    /// Whether the room is a direct chat.
    pub is_direct: bool,
    /// What the notification says.
    pub body: NotificationBody,
    /// When the event was sent, in milliseconds since the Unix epoch;
    /// zero for an invite, which carries no timestamp.
    pub timestamp: u64,
    /// The root of the thread the event is a reply in, if it is.
    pub thread_root: Option<String>,
}

/// Why a pushed event could not be looked at, as opposed to looked at and
/// found to be nothing to show.
///
/// The two used to be one `None`, and the embedder took both for "stay
/// quiet". A phone in Doze has no network, so the fetch of a perfectly
/// good message failed and the push for it vanished: the embedder's
/// fallback on the push payload only ran for an error it could see, and
/// there was none to see.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PushedFetchError {
    /// The sessions had not finished restoring when the wait ran out.
    #[error("No session was ready to fetch the pushed event")]
    NotReady,
    /// The request, or the setup around it, failed.
    #[error("Could not fetch the pushed event: {0}")]
    Fetch(String),
    /// The request did not answer in time.
    #[error("Fetching the pushed event timed out")]
    TimedOut,
}

/// Fetch, and where needed decrypt, the one event a push names, and say
/// what a notification for it would say.
///
/// `Ok(None)` means the event should not become a notification: no
/// session knows the room, the push rules filtered it out, it was redacted
/// or is gone, it is a call invite (the calls module rings for those), or
/// it is of a kind a notification cannot word. An error means nobody
/// could tell, and the embedder should say what the push itself allows.
///
/// `user_id` is the account the push is for, when the push says. The
/// device has one endpoint and a pusher per account pointing at it, so a
/// room two accounts share is pushed once for each; without the account
/// both pushes would be answered by whichever session comes first in the
/// list, and the second account would never be notified. A push that
/// names no account — one from a pusher registered before they did — is
/// answered by the first session that knows the room, as it always was.
pub async fn fetch_pushed_event(
    session_list: &SessionList,
    room_id: OwnedRoomId,
    event_id: OwnedEventId,
    user_id: Option<OwnedUserId>,
) -> Result<Option<PushedNotification>, PushedFetchError> {
    // Find the session that knows the room. In a process the push itself
    // started — the ordinary case — the sessions are still restoring, so
    // this waits for them, bounded.
    let is_account = |session: &Session| {
        user_id
            .as_ref()
            .is_none_or(|user_id| session.user_id() == user_id)
    };
    let mut found = None;
    for _ in 0..SESSION_WAIT_ROUNDS {
        found = session_list
            .ready_sessions()
            .into_iter()
            .find(|session| is_account(session) && session.client().get_room(&room_id).is_some());
        if found.is_some() {
            break;
        }
        // The stored sessions have been read and the account is not
        // among them: a pusher that outlived its logout. Waiting would
        // only hold the device awake for an answer that cannot change.
        if let Some(user_id) = &user_id
            && session_list.state() == LoadingState::Ready
            && !session_list.has_user(user_id)
        {
            break;
        }
        tokio::time::sleep(SESSION_WAIT_STEP).await;
    }

    let Some(session) = found else {
        // The account's own session is still restoring: that says nothing
        // about the event, whatever the other accounts have finished.
        if let Some(user_id) = &user_id
            && !session_list.ready_sessions().iter().any(is_account)
            && session_list.has_user(user_id)
        {
            warn!("The account's session was not ready in time for a pushed event");
            return Err(PushedFetchError::NotReady);
        }
        // Sessions that exist and are not ready yet are a restore that
        // outlasted the wait, which says nothing about the event. Ready
        // sessions that do not know the room, or no sessions at all — a
        // pusher that outlived its logout — are an answer.
        if session_list.ready_sessions().is_empty() && !session_list.is_empty() {
            warn!("No session was ready in time for a pushed event");
            return Err(PushedFetchError::NotReady);
        }
        if session_list.is_empty() && session_list.state() != LoadingState::Ready {
            warn!("The sessions were not loaded in time for a pushed event");
            return Err(PushedFetchError::NotReady);
        }
        warn!("No session knows the room of a pushed event");
        return Ok(None);
    };
    debug!(
        session = session.session_id(),
        "Fetching a pushed event for a session"
    );

    let fetched =
        tokio::time::timeout(FETCH_TIMEOUT, fetch_item(&session, room_id, event_id)).await;

    let item = match fetched {
        Ok(Ok(Some(item))) => item,
        Ok(Ok(None)) => return Ok(None),
        Ok(Err(error)) => {
            warn!("Could not fetch a pushed event: {error}");
            return Err(PushedFetchError::Fetch(error.to_string()));
        }
        Err(_) => {
            warn!("Fetching a pushed event timed out");
            return Err(PushedFetchError::TimedOut);
        }
    };

    let event = match item.event {
        NotificationEvent::Timeline(event) => AnySyncOrStrippedTimelineEvent::Sync(event),
        NotificationEvent::Invite(event) => AnySyncOrStrippedTimelineEvent::Stripped(Box::new(
            AnyStrippedStateEvent::RoomMember(*event),
        )),
    };

    if NotificationBody::is_call_invite(&event) {
        // The calls module is the one that rings, notifies and withdraws.
        return Ok(None);
    }

    let sender_id = event.sender();
    let sender_name = match &item.sender_display_name {
        Some(name) if item.is_sender_name_ambiguous => format!("{name} ({sender_id})"),
        Some(name) => name.clone(),
        None => sender_id.localpart().to_owned(),
    };

    let Some(body) = NotificationBody::of(&event, session.user_id()) else {
        debug!("Received push for event of unexpected type {event:?}");
        return Ok(None);
    };

    let timestamp = match &event {
        AnySyncOrStrippedTimelineEvent::Sync(ev) => ev.origin_server_ts().0.into(),
        AnySyncOrStrippedTimelineEvent::Stripped(_) => 0,
    };

    Ok(Some(PushedNotification {
        user_id: session.user_id().to_string(),
        room_name: item.room_computed_display_name,
        sender_name,
        sender_id: sender_id.to_string(),
        is_own: sender_id == session.user_id(),
        is_direct: item.is_direct_message_room,
        body,
        timestamp,
        thread_root: item.thread_id.map(|root| root.to_string()),
    }))
}

/// The SDK's item for the event, or `None` if it should not become a
/// notification.
///
/// On the process setup: `SingleProcess` wants the SDK's own sync service,
/// which the core does not run — it has its own sync loop.
/// `MultipleProcesses` is the constructible truth: a cross-process store
/// lock that nothing here ever contends, since the push wake and the
/// application share one process.
async fn fetch_item(
    session: &Session,
    room_id: OwnedRoomId,
    event_id: OwnedEventId,
) -> Result<
    Option<matrix_sdk_ui::notification_client::NotificationItem>,
    matrix_sdk_ui::notification_client::Error,
> {
    let notification_client = NotificationClient::new(
        session.client(),
        NotificationProcessSetup::MultipleProcesses,
    )
    .await?;

    // Not `get_notification()`: that tries a short-lived sliding sync
    // first, which is more requests and more machinery than the freezer's
    // budget likes, and against a homeserver without sliding sync it errors
    // rather than falling through. `/context` is one request, still retries
    // decryption, and is where the full path falls back to anyway.
    let status = notification_client
        .get_notification_with_context(&room_id, &event_id)
        .await?;

    match status {
        NotificationStatus::Event(item) => Ok(Some(*item)),
        NotificationStatus::EventFilteredOut => {
            debug!("The push rules filtered a pushed event out");
            Ok(None)
        }
        NotificationStatus::EventRedacted => {
            debug!("A pushed event was redacted");
            Ok(None)
        }
        NotificationStatus::EventNotFound => {
            warn!("A pushed event could not be found on the homeserver");
            Ok(None)
        }
    }
}
