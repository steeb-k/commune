//! Messages the homeserver holds and sends at a chosen time:
//! `doc/scheduled-messages.md`.
//!
//! The homeserver does the waiting (MSC4140, delayed events), so a message
//! goes out with every device of the account switched off. What it holds
//! for an encrypted room is ciphertext, so what each message says is also
//! kept here, in the state store, for the list of what is waiting.

use std::{
    collections::HashMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use matrix_sdk::{Client, Room as MatrixRoom, ruma::api::FeatureFlag};
use ruma::{
    OwnedRoomId,
    api::client::delayed_events::{get_all_delayed_events, update_delayed_event::UpdateAction},
    events::{TimelineEventType, room::message::RoomMessageEventContent},
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::RUNTIME;

/// How far ahead a message may be scheduled. A homeserver sets its own
/// limit and does not say what it is until one is refused; this is the one
/// the application's own homeserver was given.
pub const MAX_SCHEDULE_DAYS: u64 = 30;

/// Where the texts of the waiting messages are kept in the state store.
const RECORD_KEY: &[u8] = b"commune.scheduled_messages";

/// The name a homeserver lists among its unstable features when it holds
/// delayed events.
const DELAYED_EVENTS_FLAG: &str = "org.matrix.msc4140";

/// A message the homeserver is holding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledMessage {
    /// The homeserver's name for it, for cancelling or sending now.
    pub delay_id: String,
    /// The room it goes to.
    pub room_id: OwnedRoomId,
    /// When it is sent, in milliseconds since the epoch.
    pub send_at_ms: u64,
    /// What it says, when that is known: scheduled from this device, or
    /// for a room that is not encrypted.
    pub body: Option<String>,
}

/// Why a message could not be scheduled, or the waiting ones not reached.
#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    /// The homeserver does not hold messages for later.
    #[error("the homeserver does not hold messages for later")]
    Unsupported,
    /// The time has passed.
    #[error("the time is in the past")]
    InPast,
    /// The time is further ahead than is allowed.
    #[error("the time is too far ahead")]
    TooFarAhead,
    /// The SDK failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// The request failed.
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
}

/// What is remembered of a message scheduled from this device.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Recorded {
    body: String,
}

/// Whether the homeserver says it holds delayed events. A homeserver that
/// cannot be asked counts as one that does not.
pub async fn scheduling_supported(client: &Client) -> bool {
    let client = client.clone();
    RUNTIME
        .spawn(async move {
            match client.supported_versions().await {
                Ok(supported) => supported
                    .features
                    .contains(&FeatureFlag::from(DELAYED_EVENTS_FLAG)),
                Err(error) => {
                    warn!("Could not ask what the homeserver supports: {error}");
                    false
                }
            }
        })
        .await
        .expect("task was not aborted")
}

/// Hand the given message to the homeserver to send at the given time.
///
/// In an encrypted room it is encrypted now, with the key the room has
/// now: somebody who joins before it is sent cannot read it.
pub async fn schedule_message(
    room: &MatrixRoom,
    content: RoomMessageEventContent,
    send_at_ms: u64,
) -> Result<ScheduledMessage, ScheduleError> {
    let delay = delay_until(send_at_ms, now_ms())?;
    let body = content.body().to_owned();
    let room = room.clone();

    RUNTIME
        .spawn(async move {
            let raw = serde_json::to_value(&content).map_err(matrix_sdk::Error::from)?;
            let response = room
                .send_raw("m.room.message", raw)
                .into_delayed(delay)
                .await
                .map_err(schedule_failure)?;
            let delay_id = response.delay_id;

            let client = room.client();
            let mut record = load_record(&client).await;
            record.insert(delay_id.clone(), Recorded { body: body.clone() });
            save_record(&client, &record).await;

            info!("A message was scheduled");
            Ok(ScheduledMessage {
                delay_id,
                room_id: room.room_id().to_owned(),
                send_at_ms,
                body: Some(body),
            })
        })
        .await
        .expect("task was not aborted")
}

/// The messages the homeserver is holding for this account, soonest
/// first. What it has sent, cancelled or failed with is left out.
pub async fn scheduled_messages(client: &Client) -> Result<Vec<ScheduledMessage>, ScheduleError> {
    let client = client.clone();

    RUNTIME
        .spawn(async move {
            let response = client
                .send(get_all_delayed_events::msc4140::Request::new())
                .await?;
            let mut record = load_record(&client).await;
            let known = record.len();

            let mut waiting = Vec::new();
            for event in response.delayed_events {
                let is_message = matches!(
                    event.event_type,
                    TimelineEventType::RoomMessage | TimelineEventType::RoomEncrypted
                );
                if !is_message
                    || event.state_key.is_some()
                    || event.finalized_ts.is_some()
                    || event.event_id.is_some()
                    || event.error.is_some()
                {
                    continue;
                }

                let delay_ms = u64::try_from(event.delay.as_millis()).unwrap_or(u64::MAX);
                let body = record
                    .get(&event.delay_id)
                    .map(|recorded| recorded.body.clone())
                    .or_else(|| {
                        event
                            .content
                            .get_field::<String>("body")
                            .ok()
                            .flatten()
                            .filter(|_| event.event_type == TimelineEventType::RoomMessage)
                    });
                waiting.push(ScheduledMessage {
                    delay_id: event.delay_id,
                    room_id: event.room_id,
                    send_at_ms: u64::from(event.running_since.get()).saturating_add(delay_ms),
                    body,
                });
            }
            waiting.sort_by_key(|message| message.send_at_ms);

            // What is no longer waiting has no text worth keeping.
            record
                .retain(|delay_id, _| waiting.iter().any(|message| message.delay_id == *delay_id));
            if record.len() != known {
                save_record(&client, &record).await;
            }

            Ok(waiting)
        })
        .await
        .expect("task was not aborted")
}

/// Have the homeserver drop the given message unsent.
pub async fn cancel_scheduled(client: &Client, delay_id: String) -> Result<(), ScheduleError> {
    update(client, delay_id, UpdateAction::Cancel).await
}

/// Have the homeserver send the given message now.
pub async fn send_scheduled_now(client: &Client, delay_id: String) -> Result<(), ScheduleError> {
    update(client, delay_id, UpdateAction::Send).await
}

async fn update(
    client: &Client,
    delay_id: String,
    action: UpdateAction,
) -> Result<(), ScheduleError> {
    let client = client.clone();

    RUNTIME
        .spawn(async move {
            client
                .update_delayed_event(delay_id.clone(), action, None)
                .await?;

            let mut record = load_record(&client).await;
            if record.remove(&delay_id).is_some() {
                save_record(&client, &record).await;
            }
            Ok(())
        })
        .await
        .expect("task was not aborted")
}

/// A refusal to schedule, sorted into what the embedder can say.
fn schedule_failure(error: matrix_sdk::Error) -> ScheduleError {
    let text = error.to_string();
    warn!("Could not schedule the message: {text}");
    if text.contains("MAX_DELAY_EXCEEDED") {
        ScheduleError::TooFarAhead
    } else if text.contains("M_UNRECOGNIZED") || text.contains("M_NOT_FOUND") {
        ScheduleError::Unsupported
    } else {
        ScheduleError::Sdk(error)
    }
}

/// How long the homeserver is to wait for a message due at `send_at_ms`.
fn delay_until(send_at_ms: u64, now_ms: u64) -> Result<Duration, ScheduleError> {
    let delay_ms = send_at_ms
        .checked_sub(now_ms)
        .filter(|delay_ms| *delay_ms > 0)
        .ok_or(ScheduleError::InPast)?;
    if delay_ms > MAX_SCHEDULE_DAYS * 24 * 60 * 60 * 1000 {
        return Err(ScheduleError::TooFarAhead);
    }
    Ok(Duration::from_millis(delay_ms))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

async fn load_record(client: &Client) -> HashMap<String, Recorded> {
    match client.state_store().get_custom_value(RECORD_KEY).await {
        Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Ok(None) => HashMap::new(),
        Err(error) => {
            warn!("Could not read the scheduled messages: {error}");
            HashMap::new()
        }
    }
}

async fn save_record(client: &Client, record: &HashMap<String, Recorded>) {
    let Ok(bytes) = serde_json::to_vec(record) else {
        return;
    };
    if let Err(error) = client
        .state_store()
        .set_custom_value_no_read(RECORD_KEY, bytes)
        .await
    {
        warn!("Could not keep the scheduled messages: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delay_is_the_time_left() {
        let delay = delay_until(10_000, 4_000).unwrap();
        assert_eq!(delay, Duration::from_millis(6_000));
    }

    #[test]
    fn a_time_that_has_passed_is_refused() {
        assert!(matches!(
            delay_until(4_000, 4_000),
            Err(ScheduleError::InPast)
        ));
        assert!(matches!(
            delay_until(3_000, 4_000),
            Err(ScheduleError::InPast)
        ));
    }

    #[test]
    fn more_than_thirty_days_is_refused() {
        let month = MAX_SCHEDULE_DAYS * 24 * 60 * 60 * 1000;
        assert!(delay_until(month, 0).is_ok());
        assert!(matches!(
            delay_until(month + 1, 0),
            Err(ScheduleError::TooFarAhead)
        ));
    }
}
