//! What becomes of a request the homeserver refuses for good.
//!
//! The send queue parks such a request and holds back everything queued
//! after it in the room. A refused message stays where it is: it has a row
//! that says so, with the ways to try again and to give up. A refused
//! reaction, edit or poll answer has no row of its own, so it used to look
//! as if it had worked while nothing written after it was ever sent. Those
//! are taken out of the queue here, which also undoes them on screen, and
//! reported as a [`RefusedSend`] for the interface to say so.

use matrix_sdk::{
    Error as SdkError, QueueWedgeError,
    send_queue::{LocalEcho, LocalEchoContent, SendHandle},
};
use ruma::{OwnedRoomId, api::error::ErrorKind};
use serde::Deserialize;

/// What a refused request was trying to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedAction {
    /// Add a reaction.
    Reaction,
    /// Edit a message.
    Edit,
    /// Remove a message.
    Removal,
    /// Answer or end a poll.
    Poll,
    /// Something else that is not drawn as a row in the timeline.
    Other,
}

/// Why the homeserver, or our own encryption, refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFailureReason {
    /// Our own user may not do this in the room.
    NotAllowed,
    /// The event or the file is too large.
    TooLarge,
    /// The room has unverified sessions or changed identities that the
    /// encryption settings do not allow sending to.
    Untrusted,
    /// The file is gone from this device.
    MissingFile,
    /// None of the above.
    Other,
}

impl SendFailureReason {
    /// The reason behind the given error of the send queue.
    #[must_use]
    pub fn from_error(error: &SdkError) -> Self {
        if let SdkError::SendQueueWedgeError(wedge) = error {
            return Self::from_wedge(wedge);
        }

        match error.client_api_error_kind() {
            Some(ErrorKind::Forbidden) => Self::NotAllowed,
            Some(ErrorKind::TooLarge) => Self::TooLarge,
            _ => Self::from_wedge(&QueueWedgeError::GenericApiError {
                msg: error.to_string(),
            }),
        }
    }

    /// The reason behind the error a parked request was stored with.
    #[must_use]
    pub fn from_wedge(error: &QueueWedgeError) -> Self {
        match error {
            QueueWedgeError::InsecureDevices { .. }
            | QueueWedgeError::IdentityViolations { .. }
            | QueueWedgeError::CrossVerificationRequired => Self::Untrusted,
            QueueWedgeError::MissingMediaContent => Self::MissingFile,
            // Only the text of the error survives a restart.
            QueueWedgeError::GenericApiError { msg } => {
                if msg.contains("M_FORBIDDEN") {
                    Self::NotAllowed
                } else if msg.contains("M_TOO_LARGE") {
                    Self::TooLarge
                } else {
                    Self::Other
                }
            }
            QueueWedgeError::ExpiredAccessToken | QueueWedgeError::InvalidMimeType { .. } => {
                Self::Other
            }
        }
    }
}

/// A request that was refused, and undone because nothing on screen would
/// have shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedSend {
    /// The room it was for.
    pub room_id: OwnedRoomId,
    /// What it was trying to do.
    pub action: RefusedAction,
    /// Why it was refused.
    pub reason: SendFailureReason,
    /// The text of a refused edit, so that it is not lost with it.
    pub text: Option<String>,
}

/// A parked request that has no row in the timeline.
pub(super) struct HiddenRequest {
    /// The handle to take it out of the queue with.
    pub(super) handle: SendHandle,
    /// What it was trying to do.
    pub(super) action: RefusedAction,
    /// Why it is parked.
    pub(super) reason: SendFailureReason,
    /// The text of an edit.
    pub(super) text: Option<String>,
}

/// The given echo, if it is parked and nothing in the timeline says so.
///
/// One that waits for a new access token is left alone: the SDK sends it
/// again by itself.
pub(super) fn hidden_request(echo: LocalEcho) -> Option<HiddenRequest> {
    match echo.content {
        LocalEchoContent::Event {
            serialized_event,
            send_handle,
            send_error: Some(error),
        } if !matches!(error, QueueWedgeError::ExpiredAccessToken) => {
            let (content, event_type) = serialized_event.raw();
            let (action, text) = hidden_action(event_type, content.json().get())?;

            Some(HiddenRequest {
                handle: send_handle,
                action,
                reason: SendFailureReason::from_wedge(&error),
                text,
            })
        }
        LocalEchoContent::Redaction {
            send_handle,
            send_error: Some(error),
            ..
        } if !matches!(error, QueueWedgeError::ExpiredAccessToken) => Some(HiddenRequest {
            handle: send_handle,
            action: RefusedAction::Removal,
            reason: SendFailureReason::from_wedge(&error),
            text: None,
        }),
        _ => None,
    }
}

/// What an event of the given type and content does, with the text of an
/// edit, or `None` if it is drawn as a row of its own.
fn hidden_action(event_type: &str, content: &str) -> Option<(RefusedAction, Option<String>)> {
    #[derive(Deserialize)]
    struct Content {
        #[serde(rename = "m.relates_to")]
        relates_to: Option<Relation>,
        #[serde(rename = "m.new_content")]
        new_content: Option<NewContent>,
    }

    #[derive(Deserialize)]
    struct Relation {
        rel_type: Option<String>,
    }

    #[derive(Deserialize)]
    struct NewContent {
        body: Option<String>,
    }

    let content = serde_json::from_str::<Content>(content).ok();
    let is_edit = content
        .as_ref()
        .and_then(|content| content.relates_to.as_ref()?.rel_type.as_deref())
        == Some("m.replace");

    if is_edit {
        let text = content.and_then(|content| content.new_content?.body);
        return Some((RefusedAction::Edit, text));
    }

    let action = match event_type {
        "m.room.message"
        | "m.sticker"
        | "m.poll.start"
        | "org.matrix.msc3381.poll.start"
        | "m.room.encrypted" => return None,
        "m.reaction" => RefusedAction::Reaction,
        "m.room.redaction" => RefusedAction::Removal,
        "m.poll.response"
        | "org.matrix.msc3381.poll.response"
        | "m.poll.end"
        | "org.matrix.msc3381.poll.end" => RefusedAction::Poll,
        _ => RefusedAction::Other,
    };

    Some((action, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_keeps_its_row() {
        for event_type in [
            "m.room.message",
            "m.sticker",
            "m.poll.start",
            "org.matrix.msc3381.poll.start",
        ] {
            assert_eq!(hidden_action(event_type, r#"{"body":"hi"}"#), None);
        }

        let threaded = r#"{"body":"hi","m.relates_to":{"rel_type":"m.thread","event_id":"$a"}}"#;
        assert_eq!(hidden_action("m.room.message", threaded), None);

        let reply = r#"{"body":"hi","m.relates_to":{"m.in_reply_to":{"event_id":"$a"}}}"#;
        assert_eq!(hidden_action("m.room.message", reply), None);
    }

    #[test]
    fn an_edit_is_hidden_and_keeps_its_text() {
        let edit = r#"{"body":"* new","m.new_content":{"msgtype":"m.text","body":"new"},
            "m.relates_to":{"rel_type":"m.replace","event_id":"$a"}}"#;
        assert_eq!(
            hidden_action("m.room.message", edit),
            Some((RefusedAction::Edit, Some("new".to_owned())))
        );
    }

    #[test]
    fn what_has_no_row_is_hidden() {
        let reaction = r#"{"m.relates_to":{"rel_type":"m.annotation","event_id":"$a","key":"👍"}}"#;
        assert_eq!(
            hidden_action("m.reaction", reaction),
            Some((RefusedAction::Reaction, None))
        );
        assert_eq!(
            hidden_action("org.matrix.msc3381.poll.response", "{}"),
            Some((RefusedAction::Poll, None))
        );
        assert_eq!(
            hidden_action("com.example.unknown", "{}"),
            Some((RefusedAction::Other, None))
        );
    }

    #[test]
    fn the_reason_survives_a_restart() {
        let reason = |msg: &str| {
            SendFailureReason::from_wedge(&QueueWedgeError::GenericApiError {
                msg: msg.to_owned(),
            })
        };

        assert_eq!(
            reason("the server returned an error: [403 / M_FORBIDDEN] no"),
            SendFailureReason::NotAllowed
        );
        assert_eq!(
            reason("the server returned an error: [413 / M_TOO_LARGE] event too large"),
            SendFailureReason::TooLarge
        );
        assert_eq!(reason("[500 / M_UNKNOWN]"), SendFailureReason::Other);
    }
}
