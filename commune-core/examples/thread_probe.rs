//! Shows what the core's thread timeline makes of a thread whose replies the
//! event cache already holds in part, with a store that survives the run.
//! What `doc/threads.md` says about a thread that would not load back to its
//! root was seen through this.
//!
//! Usage, the user given as `<user-id> <access-token> <device-id>`, and
//! `THREAD_PROBE_DIR` naming a directory the store is kept in between runs:
//!
//! * `cargo run --example thread_probe -- sync <homeserver> <room-id>
//!   <root-event-id> <seconds> <user>` — sync for that long and leave, the
//!   thread never opened: what a client does that is running while replies
//!   arrive.
//! * `… thread <homeserver> <room-id> <root-event-id> <pages> <user>` — open
//!   the thread's timeline and ask for that many pages, printing what each
//!   request answered and what the timeline holds after it.
//!
//! `RUST_LOG`-style filters go in `THREAD_PROBE_LOG`, for instance
//! `matrix_sdk::event_cache=trace`.
#![recursion_limit = "512"]

use std::{path::PathBuf, time::Duration};

use commune_core::{
    config,
    session::{Timeline, TimelineFocusKind},
};
use matrix_sdk::{
    Client, SessionMeta, SessionTokens,
    authentication::matrix::MatrixSession,
    config::SyncSettings,
    ruma::{EventId, RoomId, UserId},
};
use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().expect("mode");
    let homeserver = args.next().expect("homeserver");
    let room_id = RoomId::parse(args.next().expect("room id"))?;
    let root = EventId::parse(args.next().expect("root event id"))?;
    let count: u64 = args.next().expect("seconds or pages").parse()?;
    let user_id = UserId::parse(args.next().expect("user id"))?;
    let access_token = args.next().expect("access token");
    let device_id = args.next().expect("device id");

    if let Ok(filter) = std::env::var("THREAD_PROBE_LOG") {
        tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
            .with(EnvFilter::new(filter))
            .init();
    }

    let state_dir = PathBuf::from(std::env::var("THREAD_PROBE_DIR").expect("THREAD_PROBE_DIR"));
    config::init(config::CoreConfig {
        app_id: "io.github.steeb_k.Commune.Driver".to_owned(),
        app_name: "Commune".to_owned(),
        device_display_name: None,
        oauth_client: config::OAuthClientConfig {
            client_uri: "https://example.org/".parse()?,
            redirect_uris: Vec::new(),
        },
        profile: "driver".to_owned(),
        build_number: 0,
        data_dir: state_dir.join("data"),
        cache_dir: state_dir.join("cache"),
        settings_store: None,
        credential_label: None,
        klipy_api_key: None,
        packs_room_name: None,
        packs_room_topic: None,
    });

    let client = Client::builder()
        .homeserver_url(&homeserver)
        .sqlite_store(state_dir.join("store"), None)
        .build()
        .await?;
    client
        .restore_session(MatrixSession {
            meta: SessionMeta {
                user_id,
                device_id: device_id.into(),
            },
            tokens: SessionTokens {
                access_token,
                refresh_token: None,
            },
        })
        .await?;
    client.event_cache().subscribe()?;
    client.sync_once(SyncSettings::default()).await?;

    let sync_client = client.clone();
    tokio::spawn(async move {
        let _ = sync_client.sync(SyncSettings::default()).await;
    });

    match mode.as_str() {
        "sync" => {
            tokio::time::sleep(Duration::from_secs(count)).await;
            println!("synced for {count} s");
        }
        "thread" => {
            let room = client
                .get_room(&room_id)
                .ok_or_else(|| anyhow::anyhow!("not in {room_id}"))?;
            let timeline = Timeline::detached(room, TimelineFocusKind::Thread { root });
            anyhow::ensure!(
                timeline.matrix_timeline().await.is_some(),
                "the timeline could not be built"
            );

            println!("on opening:");
            dump(&timeline).await;
            for page in 1..=count {
                let succeeded = timeline.paginate_backwards().await;
                // The diffs of a page reach the timeline on a task of its own.
                tokio::time::sleep(Duration::from_millis(500)).await;
                println!(
                    "page {page}: succeeded {succeeded}, reached start {}, can paginate {}",
                    timeline.has_reached_start(),
                    timeline.can_paginate_backwards(),
                );
                dump(&timeline).await;
            }
        }
        other => anyhow::bail!("unknown mode {other}"),
    }

    Ok(())
}

/// Print every event of the given timeline, oldest first.
async fn dump(timeline: &Timeline) {
    let Some((items, _stream)) = timeline.subscribe_items().await else {
        println!("  no timeline");
        return;
    };
    let mut events = 0;

    for item in &items {
        let Some(event) = item.as_event() else {
            continue;
        };
        events += 1;

        let what = match event.content() {
            TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                MsgLikeKind::Message(message) => format!("{:?}", message.body()),
                _ => "another message-like".to_owned(),
            },
            _ => "state".to_owned(),
        };
        println!("  {:<10} {what}", event.sender().localpart());
    }

    println!("  ({events} event(s))");
}
