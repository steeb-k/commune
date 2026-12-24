//! How many replies the homeserver counts in each thread of a room.
//!
//! The SDK's timeline used to say this by itself. Since `matrix-sdk` 0.20 the
//! summary on a thread's root is the SDK's own count of the replies it holds
//! for that thread, and it falls back on the count the homeserver bundles
//! with the root only for an event that just came off the network: the
//! bundle is stripped from an event before it goes in the event cache. So a
//! root read back from the cache, of a thread that was never opened here,
//! has no summary at all, and a thread that received one reply since says
//! "1 reply" whatever came before. See `doc/threads.md`.
//!
//! What is kept here is the homeserver's own number: asked for every thread
//! of the room when the room is opened, and for one thread again whenever
//! the SDK reports a change to it.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use eyeball::{ObservableWriteGuard, SharedObservable, Subscriber};
use matrix_sdk::Room as MatrixRoom;
use ruma::{EventId, OwnedEventId, UInt};
use serde::Deserialize;
use tracing::{debug, warn};

use crate::RUNTIME;

/// The counts of a room, by the event ID of the thread's root.
pub type ThreadCountMap = Arc<HashMap<OwnedEventId, u32>>;

/// How long the counts of a room are taken for current after they were
/// loaded, when the room is opened again.
const FRESH_FOR: Duration = Duration::from_mins(1);

/// How long after the SDK reported a change to a thread the homeserver is
/// asked about it, so that a burst of changes costs one request.
const SETTLE: Duration = Duration::from_millis(400);

/// How many threads are asked for in one request.
const PAGE_SIZE: u32 = 100;

/// How many requests the list of a room's threads may take: its two thousand
/// most recently active threads are counted, and an older one says what the
/// SDK counted.
const MAX_PAGES: usize = 20;

/// The number of replies to show for a thread, given what the homeserver
/// said and what the SDK counted among the replies it holds.
///
/// The larger of the two: the SDK cannot hold replies the homeserver does
/// not have, short of an echo that is still on its way, and the
/// homeserver's number may be a little old.
#[must_use]
fn merged_thread_count(from_server: Option<u32>, held_here: Option<u32>) -> u32 {
    from_server.unwrap_or(0).max(held_here.unwrap_or(0))
}

/// The part of an event that says how many replies its thread has.
#[derive(Debug, Deserialize)]
struct RootWithBundle {
    /// The ID of the event.
    event_id: OwnedEventId,
    /// What the homeserver added to the event.
    #[serde(default)]
    unsigned: UnsignedWithBundle,
}

/// The `unsigned` object of an event.
#[derive(Debug, Default, Deserialize)]
struct UnsignedWithBundle {
    /// The bundled aggregations.
    #[serde(rename = "m.relations", default)]
    relations: RelationsWithBundle,
}

/// The bundled aggregations of an event.
#[derive(Debug, Default, Deserialize)]
struct RelationsWithBundle {
    /// The summary of the thread the event is the root of.
    #[serde(rename = "m.thread")]
    thread: Option<BundledThreadCount>,
}

/// The summary of a thread, as far as it is read here.
#[derive(Debug, Deserialize)]
struct BundledThreadCount {
    /// The number of replies.
    count: u64,
}

/// The ID of the given event and the number of replies the homeserver
/// bundled with it, if it is JSON that has an event ID. An event that is
/// the root of no thread has zero replies.
#[must_use]
fn bundled_thread_count(event_json: &str) -> Option<(OwnedEventId, u32)> {
    let root = serde_json::from_str::<RootWithBundle>(event_json).ok()?;
    let count = root
        .unsigned
        .relations
        .thread
        .map_or(0, |thread| u32::try_from(thread.count).unwrap_or(u32::MAX));

    Some((root.event_id, count))
}

/// How many replies the homeserver counts in each thread of a room.
#[derive(Debug, Clone)]
pub struct ThreadCounts {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// The room API of the SDK.
    matrix_room: MatrixRoom,
    /// The counts, replaced as a whole at every change.
    counts: SharedObservable<ThreadCountMap>,
    /// Whether the task that follows the room was started.
    is_following: AtomicBool,
    /// When the whole list was last asked for.
    last_load: Mutex<Option<Instant>>,
}

impl ThreadCounts {
    /// The counts of the given room: none, until [`Self::keep_fresh()`].
    pub(crate) fn new(matrix_room: MatrixRoom) -> Self {
        Self {
            inner: Arc::new(Inner {
                matrix_room,
                counts: SharedObservable::new(ThreadCountMap::default()),
                is_following: AtomicBool::new(false),
                last_load: Mutex::new(None),
            }),
        }
    }

    /// The counts as they are now.
    #[must_use]
    pub fn get(&self) -> ThreadCountMap {
        self.inner.counts.get()
    }

    /// A subscriber to the counts.
    pub fn subscribe(&self) -> Subscriber<ThreadCountMap> {
        self.inner.counts.subscribe()
    }

    /// The number of replies to show for the thread rooted at the given
    /// event, of which the SDK's timeline says the given number.
    #[must_use]
    pub fn replies(&self, root: Option<&EventId>, held_here: Option<u32>) -> u32 {
        let from_server = root.and_then(|root| self.inner.counts.read().get(root).copied());
        merged_thread_count(from_server, held_here)
    }

    /// Ask the homeserver for the counts unless they were just asked for,
    /// and follow the room from now on. For when the room is opened.
    pub fn keep_fresh(&self) {
        {
            let mut last_load = self.inner.last_load.lock().expect("mutex is not poisoned");
            if last_load.is_some_and(|at| at.elapsed() < FRESH_FOR) {
                return;
            }
            *last_load = Some(Instant::now());
        }

        let inner = self.inner.clone();
        RUNTIME.spawn(async move { inner.load_all().await });

        if !self.inner.is_following.swap(true, Ordering::Relaxed) {
            let weak = Arc::downgrade(&self.inner);
            let matrix_room = self.inner.matrix_room.clone();
            RUNTIME.spawn(async move { Inner::follow(weak, matrix_room).await });
        }
    }
}

impl Inner {
    /// Ask the homeserver for every thread of the room and keep what it
    /// counts in each.
    async fn load_all(&self) {
        use ruma::api::client::threads::get_threads;

        let client = self.matrix_room.client();
        let mut counts = HashMap::new();
        let mut from = None;
        let mut is_whole = false;

        for _ in 0..MAX_PAGES {
            let mut request = get_threads::v1::Request::new(self.matrix_room.room_id().to_owned());
            request.limit = Some(UInt::from(PAGE_SIZE));
            request.from = from;

            let response = match client.send(request).await {
                Ok(response) => response,
                Err(error) => {
                    // A homeserver without the endpoint, or no network: the
                    // timeline says what the SDK counted, as it would
                    // without this.
                    debug!(
                        "Could not list the threads of {}: {error}",
                        self.matrix_room.room_id()
                    );
                    // The next opening of the room tries again.
                    self.last_load.lock().expect("mutex is not poisoned").take();
                    if counts.is_empty() {
                        return;
                    }
                    break;
                }
            };

            counts.extend(
                response
                    .chunk
                    .iter()
                    .filter_map(|root| bundled_thread_count(root.json().get()))
                    .filter(|(_, count)| *count > 0),
            );

            from = response.next_batch;
            if from.is_none() {
                is_whole = true;
                break;
            }
        }

        self.change(|known| {
            // A whole list is the truth, and a thread it does not name has
            // no replies left. A list that was cut short says nothing of
            // the threads beyond its end.
            if is_whole {
                known.clear();
            }
            known.extend(counts);
        });
    }

    /// Ask the homeserver how many replies the given thread has now.
    async fn load_one(&self, root: OwnedEventId) {
        use ruma::api::client::room::get_room_event;

        let request =
            get_room_event::v3::Request::new(self.matrix_room.room_id().to_owned(), root.clone());
        let response = match self.matrix_room.client().send(request).await {
            Ok(response) => response,
            Err(error) => {
                debug!("Could not ask for the replies of thread {root}: {error}");
                return;
            }
        };
        let Some((_, count)) = bundled_thread_count(response.event.json().get()) else {
            return;
        };

        self.change(|known| {
            if count > 0 {
                known.insert(root, count);
            } else {
                known.remove(&root);
            }
        });
    }

    /// Change the counts, telling the subscribers only of a change.
    fn change(&self, change: impl FnOnce(&mut HashMap<OwnedEventId, u32>)) {
        let mut guard = self.counts.write();
        let mut counts = (**guard).clone();
        change(&mut counts);

        if **guard != counts {
            ObservableWriteGuard::set(&mut guard, Arc::new(counts));
        }
    }

    /// Ask for a thread again whenever the SDK says its summary changed:
    /// a reply arrived, or one was removed.
    async fn follow(weak: std::sync::Weak<Self>, matrix_room: MatrixRoom) {
        use matrix_sdk::event_cache::RoomEventCacheUpdate;
        use tokio::sync::broadcast::error::RecvError;

        let (_drop_handles, mut subscriber) = match room_cache_updates(&matrix_room).await {
            Ok(Some(pair)) => pair,
            Ok(None) => return,
            Err(error) => {
                warn!("Could not follow the room for thread replies: {error}");
                return;
            }
        };

        // The roots to ask for, and when: a thread being read into the
        // cache reports itself once a page, and one answer is enough.
        let mut pending = Vec::<OwnedEventId>::new();
        let mut ask_at = tokio::time::Instant::now();

        loop {
            let update = if pending.is_empty() {
                subscriber.recv().await
            } else {
                let Ok(update) = tokio::time::timeout_at(ask_at, subscriber.recv()).await else {
                    let Some(inner) = weak.upgrade() else { break };
                    for root in pending.drain(..) {
                        inner.load_one(root).await;
                    }
                    continue;
                };
                update
            };

            match update {
                Ok(RoomEventCacheUpdate::UpdateThreadSummary { thread_root, .. }) => {
                    if pending.is_empty() {
                        ask_at = tokio::time::Instant::now() + SETTLE;
                    }
                    if !pending.contains(&thread_root) {
                        pending.push(thread_root);
                    }
                }
                Ok(_) => {}
                Err(RecvError::Closed) => break,
                Err(RecvError::Lagged(_)) => {
                    // Whatever was missed may have been a reply.
                    let Some(inner) = weak.upgrade() else { break };
                    pending.clear();
                    inner.load_all().await;
                }
            }
        }
    }
}

/// The updates of a room's event cache, with the handles that keep the
/// cache's tasks alive while they are followed.
///
/// `None` for a client built without its event cache; this application
/// builds none that way.
pub(super) async fn room_cache_updates(
    matrix_room: &MatrixRoom,
) -> matrix_sdk::event_cache::Result<
    Option<(
        Arc<matrix_sdk::event_cache::EventCacheDropHandles>,
        matrix_sdk::event_cache::Subscriber<matrix_sdk::event_cache::RoomEventCacheUpdate>,
    )>,
> {
    let client = matrix_room.client();
    let Some(event_cache) = client.event_cache() else {
        return Ok(None);
    };
    let (room_event_cache, drop_handles) = event_cache.room(matrix_room.room_id()).await?;
    let (_, subscriber) = room_event_cache.subscribe().await?;
    Ok(Some((drop_handles, subscriber)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_larger_count_is_shown() {
        assert_eq!(merged_thread_count(None, None), 0);
        assert_eq!(merged_thread_count(Some(11), None), 11);
        assert_eq!(merged_thread_count(None, Some(3)), 3);
        // A root read back from the cache of a thread that got one reply
        // since: the SDK holds that one, the homeserver counts twelve.
        assert_eq!(merged_thread_count(Some(12), Some(1)), 12);
        // An echo of our own reply that the homeserver did not count yet.
        assert_eq!(merged_thread_count(Some(4), Some(5)), 5);
        // A summary the SDK keeps for a thread whose replies were all
        // removed.
        assert_eq!(merged_thread_count(None, Some(0)), 0);
    }

    #[test]
    fn the_bundled_count_is_read() {
        let root = r#"{
            "type": "m.room.message",
            "event_id": "$root",
            "content": { "msgtype": "m.text", "body": "root" },
            "unsigned": {
                "age": 12,
                "m.relations": {
                    "m.thread": {
                        "count": 11,
                        "current_user_participated": true,
                        "latest_event": { "event_id": "$latest" }
                    }
                }
            }
        }"#;
        let (event_id, count) = bundled_thread_count(root).expect("event has an ID");
        assert_eq!(event_id, "$root");
        assert_eq!(count, 11);
    }

    #[test]
    fn an_event_without_a_thread_has_no_replies() {
        let (_, count) =
            bundled_thread_count(r#"{ "event_id": "$a", "unsigned": { "age": 1 } }"#).unwrap();
        assert_eq!(count, 0);

        let (_, count) = bundled_thread_count(r#"{ "event_id": "$b" }"#).unwrap();
        assert_eq!(count, 0);

        // Other aggregations are not a thread.
        let (_, count) = bundled_thread_count(
            r#"{ "event_id": "$c", "unsigned": { "m.relations": { "m.replace": {} } } }"#,
        )
        .unwrap();
        assert_eq!(count, 0);

        assert!(bundled_thread_count("{}").is_none());
        assert!(bundled_thread_count("not json").is_none());
    }
}
