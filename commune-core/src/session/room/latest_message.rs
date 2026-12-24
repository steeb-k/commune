//! The newest message of a room, as a list of rooms names it.
//!
//! The SDK keeps the newest event it takes for a message and is asked for it
//! first. Two things about it are made good here. When the message was
//! edited, what the SDK gives is the edit, an event with a time and an ID of
//! its own; the line in the list is the message's, in its new words. And the
//! SDK looks past a poll in its stable form, so the newest of those is read
//! from the store beside it.

use matrix_sdk::{latest_events::LatestEventValue, room::Room as MatrixRoom};
use matrix_sdk_base::event_cache::store::{EventCacheStoreLockGuard, EventCacheStoreLockState};
use ruma::{
    OwnedEventId, OwnedUserId,
    events::{
        AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
        room::message::Relation,
    },
    serde::Raw,
};
use serde_json::Value;
use tracing::warn;

use super::{Room, poll_preview, poll_question};
use crate::{matrix::original_message_event_from_raw, spawn_tokio};

/// The type of the event that starts a poll in its stable form.
const STABLE_POLL_START: &str = "m.poll.start";

/// The root of the thread the given event is a reply in.
fn thread_root(raw: &Raw<AnySyncTimelineEvent>) -> Option<OwnedEventId> {
    let value = raw.deserialize_as::<Value>().ok()?;
    let relation = value.pointer("/content/m.relates_to")?;

    (relation.get("rel_type")?.as_str()? == "m.thread")
        .then(|| relation.get("event_id")?.as_str()?.try_into().ok())
        .flatten()
}

/// What the store says of a message that was edited.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EditedMessage {
    /// The message.
    event_id: OwnedEventId,
    /// When it was sent.
    timestamp: u64,
    /// The root of the thread it is a reply in.
    thread_root: Option<OwnedEventId>,
}

/// The newest message of a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestMessage {
    /// Who sent it.
    pub sender: OwnedUserId,
    /// Its body: the text, the name of the file, what the sticker shows or
    /// the question of the poll. The words it was last edited to.
    pub body: String,
    /// Its event ID; that of the message, not of an edit.
    pub event_id: OwnedEventId,
    /// When it was sent, in milliseconds since the Unix epoch. The time of
    /// the edit until the message itself was looked up.
    pub timestamp: u64,
    /// The root of the thread it is a reply in. For an edited message, known
    /// once the message itself was looked up.
    pub thread_root: Option<OwnedEventId>,
    /// Whether this was read off an edit.
    from_edit: bool,
}

impl LatestMessage {
    /// Read the given event as a message, or as the edit of one.
    fn from_raw(raw: &Raw<AnySyncTimelineEvent>) -> Option<Self> {
        if let Some(message) = original_message_event_from_raw(raw) {
            return Some(Self {
                sender: message.sender,
                body: message.content.msgtype.body().to_owned(),
                event_id: message.event_id,
                timestamp: message.origin_server_ts.0.into(),
                thread_root: thread_root(raw),
                from_edit: false,
            });
        }

        Self::from_edit(raw).or_else(|| Self::from_sticker_or_poll(raw))
    }

    /// Read the given event as the edit of a message.
    ///
    /// That the edit is a valid one, by the sender of the message, is for
    /// whoever hands it over to have checked; the SDK has.
    fn from_edit(raw: &Raw<AnySyncTimelineEvent>) -> Option<Self> {
        let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(edit),
        )) = raw.deserialize().ok()?
        else {
            return None;
        };
        let Some(Relation::Replacement(replacement)) = edit.content.relates_to else {
            return None;
        };

        Some(Self {
            sender: edit.sender,
            body: replacement.new_content.msgtype.body().to_owned(),
            event_id: replacement.event_id,
            timestamp: edit.origin_server_ts.0.into(),
            thread_root: None,
            from_edit: true,
        })
    }

    /// Read the given event as a sticker — "Sticker" and what it says it
    /// shows, when it says — or as the start of a poll in either form.
    fn from_sticker_or_poll(raw: &Raw<AnySyncTimelineEvent>) -> Option<Self> {
        let value = raw.deserialize_as::<Value>().ok()?;
        let content = value.get("content")?;

        let body = match value.get("type")?.as_str()? {
            "m.sticker" => {
                let description = content
                    .get("body")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|body| !body.is_empty());
                match description {
                    Some(description) => format!("Sticker: {description}"),
                    None => "Sticker".to_owned(),
                }
            }
            event_type => poll_preview(&poll_question(event_type, content)?),
        };

        Some(Self {
            sender: value.get("sender")?.as_str()?.try_into().ok()?,
            body,
            event_id: value.get("event_id")?.as_str()?.try_into().ok()?,
            timestamp: value.get("origin_server_ts")?.as_u64()?,
            thread_root: thread_root(raw),
            from_edit: false,
        })
    }

    /// Read the given event as a stable poll of the room's own timeline.
    fn from_stable_poll(raw: &Raw<AnySyncTimelineEvent>) -> Option<Self> {
        let value = raw.deserialize_as::<Value>().ok()?;
        // Neither a poll inside a thread, which the room's timeline does
        // not show, nor the edit of one.
        if value
            .pointer("/content/m.relates_to/rel_type")
            .and_then(Value::as_str)
            .is_some()
        {
            return None;
        }

        Self::from_sticker_or_poll(raw)
    }
}

/// What the store knows about the newest message of a room that the SDK's
/// answer does not say. Kept with the room because the list of rooms is put
/// together without waiting for anything.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct LatestMessageDetails {
    /// The newest stable poll of the room.
    poll: Option<LatestMessage>,
    /// The message the SDK's answer is an edit of.
    edited: Option<EditedMessage>,
}

impl LatestMessageDetails {
    /// The newest message of the room, given the SDK's answer.
    fn complete(&self, latest: Option<LatestMessage>) -> Option<LatestMessage> {
        let latest = latest.map(|mut latest| {
            if let Some(edited) = &self.edited
                && latest.from_edit
                && latest.event_id == edited.event_id
            {
                latest.timestamp = edited.timestamp;
                latest.thread_root.clone_from(&edited.thread_root);
            }
            latest
        });

        match (latest, &self.poll) {
            (Some(latest), Some(poll)) if poll.timestamp > latest.timestamp => Some(poll.clone()),
            (None, Some(poll)) => Some(poll.clone()),
            (latest, _) => latest,
        }
    }

    /// Look the details up in the store.
    async fn load(matrix_room: &MatrixRoom) -> Option<Self> {
        let client = matrix_room.client();
        let store: EventCacheStoreLockGuard = match client.event_cache_store().lock().await {
            Ok(EventCacheStoreLockState::Clean(store) | EventCacheStoreLockState::Dirty(store)) => {
                store
            }
            Err(lock_error) => {
                warn!("Could not open the event cache: {lock_error}");
                return None;
            }
        };
        let room_id = matrix_room.room_id();

        let poll = store
            .get_room_events(room_id, Some(STABLE_POLL_START), None)
            .await
            .unwrap_or_else(|store_error| {
                warn!("Could not read the polls of a room: {store_error}");
                Vec::new()
            })
            .iter()
            .filter_map(|event| LatestMessage::from_stable_poll(event.raw()))
            .max_by_key(|poll| poll.timestamp);

        let mut edited = None;
        if let LatestEventValue::Remote(event) = matrix_room.latest_event()
            && let Some(latest) = LatestMessage::from_raw(event.raw())
            && latest.from_edit
            && let Ok(Some(original)) = store.find_event(room_id, &latest.event_id).await
            && let Some(timestamp) = original.timestamp()
        {
            edited = Some(EditedMessage {
                event_id: latest.event_id,
                timestamp: timestamp.get().into(),
                thread_root: thread_root(original.raw()),
            });
        }

        Some(Self { poll, edited })
    }
}

impl Room {
    /// The newest message of the room, when there is one that can be read.
    ///
    /// Nothing while a message of our own is on its way: the SDK's answer
    /// is then that message, which has no event ID yet.
    #[must_use]
    pub fn latest_message(&self) -> Option<LatestMessage> {
        let latest = match self.inner.matrix_room.latest_event() {
            LatestEventValue::Remote(event) => LatestMessage::from_raw(event.raw()),
            LatestEventValue::None => None,
            _ => return None,
        };

        self.inner
            .latest_message_details
            .lock()
            .expect("mutex is not poisoned")
            .complete(latest)
    }

    /// Look up what [`Self::latest_message()`] cannot see by itself, and
    /// say whether that changed anything.
    ///
    /// For whoever shows it to call when the room's events change.
    pub async fn refresh_latest_message(&self) -> bool {
        let matrix_room = self.inner.matrix_room.clone();
        let handle = spawn_tokio!(async move { LatestMessageDetails::load(&matrix_room).await });
        let Some(details) = handle.await.expect("task was not aborted") else {
            return false;
        };

        let mut current = self
            .inner
            .latest_message_details
            .lock()
            .expect("mutex is not poisoned");
        let changed = *current != details;
        *current = details;
        changed
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn raw(value: &Value) -> Raw<AnySyncTimelineEvent> {
        Raw::from_json(serde_json::value::to_raw_value(value).unwrap())
    }

    fn event(event_type: &str, id: &str, timestamp: u64, content: Value) -> Value {
        json!({
            "type": event_type,
            "event_id": id,
            "sender": "@bob:example.org",
            "origin_server_ts": timestamp,
            "content": content,
        })
    }

    fn edit() -> LatestMessage {
        LatestMessage::from_raw(&raw(&event(
            "m.room.message",
            "$edit",
            50,
            json!({
                "msgtype": "m.text",
                "body": "* new words",
                "m.new_content": { "msgtype": "m.text", "body": "new words" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$message" },
            }),
        )))
        .unwrap()
    }

    fn poll(id: &str, timestamp: u64) -> Value {
        event(
            STABLE_POLL_START,
            id,
            timestamp,
            json!({
                "m.text": [{ "body": "Lunch?" }],
                "m.poll": {
                    "kind": "m.disclosed",
                    "max_selections": 1,
                    "question": { "m.text": [{ "body": "Lunch?" }] },
                    "answers": [
                        { "m.id": "a", "m.text": [{ "body": "Pizza" }] },
                        { "m.id": "b", "m.text": [{ "body": "Soup" }] },
                    ],
                },
            }),
        )
    }

    #[test]
    fn an_edit_is_the_message_in_its_new_words() {
        let latest = edit();
        assert_eq!(latest.body, "new words");
        assert_eq!(latest.event_id, "$message");
        assert_eq!(latest.sender, "@bob:example.org");
    }

    #[test]
    fn a_reply_in_a_thread_names_the_thread() {
        let message = |relation: Value| {
            LatestMessage::from_raw(&raw(&event(
                "m.room.message",
                "$message",
                10,
                json!({ "msgtype": "m.text", "body": "hi", "m.relates_to": relation }),
            )))
            .unwrap()
        };

        let reply = message(json!({
            "rel_type": "m.thread",
            "event_id": "$root",
            "is_falling_back": true,
            "m.in_reply_to": { "event_id": "$root" },
        }));
        assert_eq!(reply.thread_root.unwrap(), "$root");

        let quote = message(json!({ "m.in_reply_to": { "event_id": "$other" } }));
        assert_eq!(quote.thread_root, None);
    }

    #[test]
    fn an_edited_message_keeps_the_time_it_was_sent() {
        let details = LatestMessageDetails {
            edited: Some(EditedMessage {
                event_id: "$message".try_into().unwrap(),
                timestamp: 20,
                thread_root: Some("$root".try_into().unwrap()),
            }),
            poll: None,
        };
        let latest = details.complete(Some(edit())).unwrap();
        assert_eq!(latest.timestamp, 20);
        assert_eq!(latest.thread_root.unwrap(), "$root");

        // Looked up for another message: not this one's time.
        let details = LatestMessageDetails {
            edited: Some(EditedMessage {
                event_id: "$other".try_into().unwrap(),
                timestamp: 20,
                thread_root: None,
            }),
            poll: None,
        };
        assert_eq!(details.complete(Some(edit())).unwrap().timestamp, 50);
    }

    #[test]
    fn the_newer_of_a_message_and_a_stable_poll_is_the_latest() {
        let message = |timestamp| {
            LatestMessage::from_raw(&raw(&event(
                "m.room.message",
                "$message",
                timestamp,
                json!({ "msgtype": "m.text", "body": "hello" }),
            )))
        };
        let details = LatestMessageDetails {
            poll: LatestMessage::from_stable_poll(&raw(&poll("$poll", 30))),
            edited: None,
        };

        assert_eq!(details.complete(message(20)).unwrap().body, "Poll: Lunch?");
        assert_eq!(details.complete(message(40)).unwrap().body, "hello");
        assert_eq!(details.complete(None).unwrap().event_id, "$poll");

        // The poll came after the message, which was edited after the poll.
        let details = LatestMessageDetails {
            edited: Some(EditedMessage {
                event_id: "$message".try_into().unwrap(),
                timestamp: 20,
                thread_root: None,
            }),
            ..details
        };
        assert_eq!(details.complete(Some(edit())).unwrap().event_id, "$poll");
    }

    #[test]
    fn a_poll_that_is_not_the_rooms_does_not_count() {
        for rel_type in ["m.thread", "m.replace"] {
            let mut poll = poll("$poll", 30);
            poll["content"]["m.relates_to"] = json!({ "rel_type": rel_type, "event_id": "$root" });
            assert_eq!(LatestMessage::from_stable_poll(&raw(&poll)), None);
        }

        // Removed.
        let mut poll = poll("$poll", 30);
        poll["content"] = json!({});
        assert_eq!(LatestMessage::from_stable_poll(&raw(&poll)), None);
    }

    #[test]
    fn a_sticker_says_what_it_shows() {
        let sticker = |content| {
            LatestMessage::from_raw(&raw(&event("m.sticker", "$sticker", 1, content)))
                .map(|latest| latest.body)
        };
        assert_eq!(
            sticker(json!({ "body": "a cat", "url": "mxc://example.org/cat", "info": {} }))
                .as_deref(),
            Some("Sticker: a cat")
        );
        assert_eq!(
            sticker(json!({ "body": " ", "url": "mxc://example.org/cat", "info": {} })).as_deref(),
            Some("Sticker")
        );
    }
}
