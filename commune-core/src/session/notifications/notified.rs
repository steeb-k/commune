//! What became of an event a notification is showing.
//!
//! A notification is made once, from the event as it arrived. The event may
//! be edited or removed while the notification is still in the shade.

use matrix_sdk::{deserialized_responses::TimelineEvent, room::Room as MatrixRoom};
use matrix_sdk_base::check_validity_of_replacement_events;
use ruma::{EventId, UserId, events::relation::RelationType, serde::Raw};
use serde_json::Value;
use tracing::warn;

use super::body::NotificationBody;
use crate::matrix::AnySyncOrStrippedTimelineEvent;

/// What became of an event that was announced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifiedEvent {
    /// It says what it said, or nothing here knows better.
    Unchanged,
    /// It was edited, and now says this.
    Edited(NotificationBody),
    /// It was removed.
    Removed,
}

/// What became of the given event, from what is stored on the device.
pub async fn notified_event(matrix_room: &MatrixRoom, event_id: &EventId) -> NotifiedEvent {
    let client = matrix_room.client();
    let Some(event_cache) = client.event_cache() else {
        return NotifiedEvent::Unchanged;
    };
    let found = match event_cache.room(matrix_room.room_id()).await {
        Ok((room, _drop_handles)) => {
            room.find_event_with_relations(event_id, Some(vec![RelationType::Replacement]))
                .await
        }
        Err(cache_error) => Err(cache_error),
    };

    match found {
        Ok(Some((event, edits))) => judge(&event, &edits, matrix_room.own_user_id()),
        Ok(None) => NotifiedEvent::Unchanged,
        Err(cache_error) => {
            warn!("Could not look an announced event up: {cache_error}");
            NotifiedEvent::Unchanged
        }
    }
}

/// What became of the given event, given its edits, oldest first.
fn judge(event: &TimelineEvent, edits: &[TimelineEvent], own_user_id: &UserId) -> NotifiedEvent {
    let Ok(mut value) = event.raw().deserialize_as::<Value>() else {
        return NotifiedEvent::Unchanged;
    };
    if value.pointer("/unsigned/redacted_because").is_some() {
        return NotifiedEvent::Removed;
    }

    let new_content = edits
        .iter()
        .rev()
        .filter(|edit| {
            check_validity_of_replacement_events(
                event.raw(),
                event.encryption_info().map(|info| &**info),
                edit.raw(),
                edit.encryption_info().map(|info| &**info),
            )
            .is_ok()
        })
        .find_map(|edit| {
            edit.raw()
                .deserialize_as::<Value>()
                .ok()?
                .pointer_mut("/content/m.new_content")
                .map(Value::take)
        });
    let Some(new_content) = new_content else {
        return NotifiedEvent::Unchanged;
    };

    // Worded as the event itself would be, had it said this from the start.
    value["content"] = new_content;
    serde_json::value::to_raw_value(&value)
        .ok()
        .and_then(|json| Raw::from_json(json).deserialize().ok())
        .and_then(|event| {
            NotificationBody::of(
                &AnySyncOrStrippedTimelineEvent::Sync(Box::new(event)),
                own_user_id,
            )
        })
        .map_or(NotifiedEvent::Unchanged, NotifiedEvent::Edited)
}

#[cfg(test)]
mod tests {
    use ruma::{events::AnySyncTimelineEvent, user_id};
    use serde_json::json;

    use super::*;

    const BOB: &str = "@bob:example.org";

    fn event(id: &str, sender: &str, content: &Value) -> TimelineEvent {
        let value = json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1,
            "content": content,
        });
        TimelineEvent::from_plaintext(Raw::<AnySyncTimelineEvent>::from_json(
            serde_json::value::to_raw_value(&value).unwrap(),
        ))
    }

    fn message() -> TimelineEvent {
        event(
            "$message",
            BOB,
            &json!({ "msgtype": "m.text", "body": "first" }),
        )
    }

    fn edit(id: &str, sender: &str, body: &str) -> TimelineEvent {
        event(
            id,
            sender,
            &json!({
                "msgtype": "m.text",
                "body": format!("* {body}"),
                "m.new_content": { "msgtype": "m.text", "body": body },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$message" },
            }),
        )
    }

    fn judged(event: &TimelineEvent, edits: &[TimelineEvent]) -> NotifiedEvent {
        judge(event, edits, user_id!("@me:example.org"))
    }

    #[test]
    fn a_message_left_alone_is_unchanged() {
        assert_eq!(judged(&message(), &[]), NotifiedEvent::Unchanged);
    }

    #[test]
    fn the_last_edit_by_the_sender_is_what_it_says() {
        let edits = [
            edit("$one", BOB, "second"),
            edit("$two", BOB, "third"),
            edit("$three", "@mallory:example.org", "not bob's words"),
        ];
        assert_eq!(
            judged(&message(), &edits),
            NotifiedEvent::Edited(NotificationBody::Text("third".to_owned()))
        );
    }

    #[test]
    fn a_removed_message_is_removed_whatever_its_edits() {
        let value = json!({
            "type": "m.room.message",
            "event_id": "$message",
            "sender": BOB,
            "origin_server_ts": 1,
            "content": {},
            "unsigned": { "redacted_because": { "type": "m.room.redaction" } },
        });
        let removed = TimelineEvent::from_plaintext(Raw::<AnySyncTimelineEvent>::from_json(
            serde_json::value::to_raw_value(&value).unwrap(),
        ));
        assert_eq!(
            judged(&removed, &[edit("$one", BOB, "second")]),
            NotifiedEvent::Removed
        );
    }
}
