//! Which event of a thread a read receipt for the thread may name.
//!
//! A homeserver takes a receipt for a thread only on an event it can tell is
//! in the thread, and it tells by the relations it holds. A removal has none,
//! and neither has the message it removed: the homeserver drops the relation
//! with the words. Both are still in the SDK's thread, where the removal is
//! as a rule the newest event of all, and the SDK's `mark_as_read()` names
//! the newest event whatever it is. The answer was 400, "is not related to
//! thread", and the thread stayed unread for good.

use std::collections::HashSet;

use matrix_sdk::{deserialized_responses::TimelineEvent, room::Room as MatrixRoom};
use ruma::{
    EventId, OwnedEventId, OwnedUserId, UserId,
    events::{AnySyncTimelineEvent, relation::RelationType},
    serde::Raw,
};
use serde::Deserialize;
use tracing::warn;

/// What is read of an event to tell whether a receipt may name it.
#[derive(Debug, Deserialize)]
struct Candidate {
    /// The event.
    event_id: OwnedEventId,
    /// Who sent it.
    sender: OwnedUserId,
    /// Its content, for the relation.
    #[serde(default)]
    content: CandidateContent,
    /// What the homeserver, or the SDK, added.
    #[serde(default)]
    unsigned: CandidateUnsigned,
}

#[derive(Debug, Default, Deserialize)]
struct CandidateContent {
    #[serde(rename = "m.relates_to")]
    relates_to: Option<CandidateRelation>,
}

#[derive(Debug, Default, Deserialize)]
struct CandidateRelation {
    rel_type: Option<String>,
    event_id: Option<OwnedEventId>,
}

#[derive(Debug, Default, Deserialize)]
struct CandidateUnsigned {
    redacted_because: Option<serde::de::IgnoredAny>,
}

impl Candidate {
    /// The type of the relation of this event and what it relates to, when
    /// it has one and was not removed.
    fn relation(&self) -> Option<(&str, &OwnedEventId)> {
        if self.unsigned.redacted_because.is_some() {
            return None;
        }
        let relation = self.content.relates_to.as_ref()?;
        Some((relation.rel_type.as_deref()?, relation.event_id.as_ref()?))
    }
}

/// The newest of the given events of a thread, oldest first, that a receipt
/// for the thread may name.
///
/// That is a reply that is still there, or something about one — a reaction,
/// an edit, a vote. With `up_to`, nothing newer than that event is taken when
/// it is among them.
///
/// Somebody else's event comes before our own: the receipt says how far we
/// have read of what the others wrote, and the SDK never points one at an
/// event of ours while there is another.
fn receipt_target<'a>(
    events: impl IntoIterator<Item = &'a Raw<AnySyncTimelineEvent>>,
    root: &EventId,
    own_user_id: &UserId,
    up_to: Option<&EventId>,
) -> Option<ReceiptTarget> {
    let mut events: Vec<Candidate> = events
        .into_iter()
        .filter_map(|raw| raw.deserialize_as_unchecked().ok())
        .collect();

    if let Some(position) =
        up_to.and_then(|up_to| events.iter().position(|event| event.event_id == up_to))
    {
        events.truncate(position + 1);
    }

    let replies: HashSet<&OwnedEventId> = events
        .iter()
        .filter(|event| {
            event
                .relation()
                .is_some_and(|(rel_type, target)| rel_type == "m.thread" && target == root)
        })
        .map(|event| &event.event_id)
        .collect();

    let mut own = None;
    for event in events.iter().rev() {
        let in_thread = replies.contains(&event.event_id)
            || event
                .relation()
                .is_some_and(|(_, target)| replies.contains(target));
        if !in_thread {
            continue;
        }
        if event.sender != own_user_id {
            return Some(ReceiptTarget {
                event_id: event.event_id.clone(),
                is_own: false,
            });
        }
        own.get_or_insert_with(|| event.event_id.clone());
    }

    own.map(|event_id| ReceiptTarget {
        event_id,
        is_own: true,
    })
}

/// The event a receipt for a thread is to name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReceiptTarget {
    /// The event.
    pub(super) event_id: OwnedEventId,
    /// Whether we sent it ourselves, which it only is when nobody else has
    /// an event in the thread.
    pub(super) is_own: bool,
}

/// The newest event a receipt for the given thread may name, no newer than
/// `up_to` when that is given and known.
///
/// `None` when nothing of the thread that is held here can be named, which
/// is what a thread whose replies were all removed looks like: there is
/// nothing left in it to be unread.
pub(super) async fn thread_receipt_target(
    matrix_room: &MatrixRoom,
    root: &EventId,
    up_to: Option<&EventId>,
) -> Option<ReceiptTarget> {
    let own_user_id = matrix_room.own_user_id();
    let client = matrix_room.client();
    let event_cache = client.event_cache()?;

    // What is loaded of the thread, in the thread's own order.
    let loaded: Vec<TimelineEvent> = match event_cache.thread(matrix_room.room_id(), root).await {
        Ok((thread, _drop_handles)) => match thread.subscribe().await {
            Ok((events, _subscriber)) => events,
            Err(cache_error) => {
                warn!("Could not read the events of a thread: {cache_error}");
                Vec::new()
            }
        },
        Err(cache_error) => {
            warn!("Could not read a thread: {cache_error}");
            Vec::new()
        }
    };
    let holds = |events: &[TimelineEvent]| {
        up_to.is_none_or(|up_to| events.iter().any(|event| event.event_id() == Some(up_to)))
    };
    let target = holds(&loaded)
        .then(|| {
            receipt_target(
                loaded.iter().map(TimelineEvent::raw),
                root,
                own_user_id,
                up_to,
            )
        })
        .flatten();
    if target.as_ref().is_some_and(|target| !target.is_own) {
        return target;
    }

    // A thread is stored in pieces, and the last one, which is all that is
    // loaded at first, may hold nothing but the removal: the rest of the
    // replies are read from the store then.
    let mut stored = match event_cache.room(matrix_room.room_id()).await {
        Ok((room, _drop_handles)) => room
            .find_event_relations(root, Some(vec![RelationType::Thread]))
            .await
            .unwrap_or_default(),
        Err(cache_error) => {
            warn!("Could not read a room's events: {cache_error}");
            Vec::new()
        }
    };

    if !holds(&loaded) && !holds(&stored) {
        // An event nothing here knows: whoever named it knows better.
        return up_to.map(|up_to| ReceiptTarget {
            event_id: up_to.to_owned(),
            is_own: false,
        });
    }

    // The store orders them by the room, where a reply that was only ever
    // loaded with the thread has no place. What was asked for may be among
    // the loaded events alone, being removed: it bounds these by its time.
    stored.sort_by_key(TimelineEvent::timestamp);
    if let Some(bound) = up_to.and_then(|up_to| {
        loaded
            .iter()
            .find(|event| event.event_id() == Some(up_to))
            .and_then(TimelineEvent::timestamp)
    }) {
        stored.retain(|event| event.timestamp() <= Some(bound));
    }

    receipt_target(
        stored.iter().map(TimelineEvent::raw),
        root,
        own_user_id,
        up_to,
    )
    .filter(|stored| !stored.is_own || target.is_none())
    .or(target)
}

#[cfg(test)]
mod tests {
    use ruma::{event_id, user_id};
    use serde_json::{Value, json};

    use super::*;

    const ME: &str = "@me:example.org";
    const BOB: &str = "@bob:example.org";

    fn event(id: &str, sender: &str, content: Value) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1,
            "content": content,
        })
    }

    fn reply(id: &str, sender: &str) -> Value {
        event(
            id,
            sender,
            json!({
                "msgtype": "m.text",
                "body": "a reply",
                "m.relates_to": { "rel_type": "m.thread", "event_id": "$root" },
            }),
        )
    }

    fn removed(id: &str, sender: &str) -> Value {
        let mut event = event(id, sender, json!({}));
        event["unsigned"] = json!({ "redacted_because": { "type": "m.room.redaction" } });
        event
    }

    fn removal(id: &str, sender: &str, of: &str) -> Value {
        let mut event = event(id, sender, json!({ "redacts": of }));
        event["type"] = json!("m.room.redaction");
        event
    }

    fn reaction(id: &str, sender: &str, to: &str) -> Value {
        let mut event = event(
            id,
            sender,
            json!({
                "m.relates_to": { "rel_type": "m.annotation", "event_id": to, "key": "👍" },
            }),
        );
        event["type"] = json!("m.reaction");
        event
    }

    fn target(events: &[Value], up_to: Option<&EventId>) -> Option<(String, bool)> {
        let events: Vec<Raw<AnySyncTimelineEvent>> = events
            .iter()
            .map(|event| Raw::from_json(serde_json::value::to_raw_value(event).unwrap()))
            .collect();
        receipt_target(
            &events,
            event_id!("$root"),
            user_id!("@me:example.org"),
            up_to,
        )
        .map(|target| (target.event_id.to_string(), target.is_own))
    }

    fn named(id: &str) -> Option<(String, bool)> {
        Some((id.to_owned(), false))
    }

    #[test]
    fn the_newest_reply_is_named() {
        let events = [
            event("$root", BOB, json!({ "msgtype": "m.text", "body": "root" })),
            reply("$one", BOB),
            reply("$two", BOB),
        ];
        assert_eq!(target(&events, None), named("$two"));
    }

    #[test]
    fn a_removal_and_what_it_removed_are_passed_over() {
        let events = [
            reply("$one", BOB),
            removed("$two", BOB),
            removal("$removal", BOB, "$two"),
        ];
        assert_eq!(target(&events, None), named("$one"));
    }

    #[test]
    fn a_reaction_counts_as_long_as_its_reply_is_there() {
        let there = [reply("$one", BOB), reaction("$like", BOB, "$one")];
        assert_eq!(target(&there, None), named("$like"));

        let gone = [
            reply("$one", BOB),
            removed("$two", BOB),
            reaction("$like", BOB, "$two"),
        ];
        assert_eq!(target(&gone, None), named("$one"));

        // A reaction to the root belongs to the room's own timeline.
        let to_root = [reply("$one", BOB), reaction("$like", BOB, "$root")];
        assert_eq!(target(&to_root, None), named("$one"));
    }

    #[test]
    fn somebody_elses_event_comes_before_our_own() {
        let events = [
            reply("$one", BOB),
            removed("$two", BOB),
            removal("$removal", BOB, "$two"),
            reply("$mine", ME),
        ];
        assert_eq!(target(&events, None), named("$one"));

        let mine = [reply("$mine", ME)];
        assert_eq!(target(&mine, None), Some(("$mine".to_owned(), true)));
    }

    #[test]
    fn nothing_newer_than_asked_for_is_named() {
        let events = [
            reply("$one", BOB),
            removed("$two", BOB),
            reply("$three", BOB),
        ];
        assert_eq!(target(&events, Some(event_id!("$one"))), named("$one"));
        // The announced reply was removed since: the one before it.
        assert_eq!(target(&events, Some(event_id!("$two"))), named("$one"));
        // Not among them: it says nothing about where to stop.
        assert_eq!(target(&events, Some(event_id!("$gone"))), named("$three"));
    }

    #[test]
    fn a_thread_with_nothing_left_names_nothing() {
        let events = [
            event("$root", BOB, json!({ "msgtype": "m.text", "body": "root" })),
            removed("$one", BOB),
            removal("$removal", BOB, "$one"),
        ];
        assert_eq!(target(&events, None), None);
    }
}
