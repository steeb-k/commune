//! Runs the sweep that fills the search index, without the application
//! around it, and says what it cost. What `doc/search.md` says about how
//! long the sweep takes and what it leaves on disk was measured through
//! this.
//!
//! Usage, with `SEARCH_PROBE_DIR` naming a directory that is kept between
//! runs:
//!
//! * `cargo run --example search_backfill_probe -- login <homeserver> <user>
//!   <password> <recovery-key>` — sign in as a new device and recover, so that
//!   the room keys of old messages come from the backup.
//! * `… run [seconds]` — one run of the sweep; with a number, the sweep is
//!   switched off after that many seconds, which is the run a closed
//!   application leaves behind.
//! * `… search <room-id> <words>` — ask the index, with nothing fetched.
//! * `… coverage` — how far back each room is recorded as covered.
//!
//! `RUST_LOG`-style filters go in `SEARCH_PROBE_LOG`.
#![recursion_limit = "512"]

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use commune_core::session::SearchBackfill;
use matrix_sdk::{
    Client, SessionMeta, SessionTokens,
    authentication::matrix::MatrixSession,
    config::SyncSettings,
    encryption::{BackupDownloadStrategy, EncryptionSettings},
    ruma::RoomId,
    search_index::SearchIndexStoreKind,
};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

const PASSPHRASE: &str = "probe";

async fn client(dir: &Path, homeserver: &str) -> anyhow::Result<Client> {
    Ok(Client::builder()
        .homeserver_url(homeserver)
        .sqlite_store_with_cache_path(dir.join("data"), dir.join("cache"), Some(PASSPHRASE))
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            auto_enable_backups: false,
        })
        .search_index_store(SearchIndexStoreKind::EncryptedDirectory(
            dir.join("cache").join("search_index"),
            PASSPHRASE.to_owned(),
        ))
        .build()
        .await?)
}

/// The size of everything under the given path, in bytes.
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        std::fs::read_dir(path)
            .map(|entries| entries.flatten().map(|entry| size_of(&entry.path())).sum())
            .unwrap_or(0)
    } else {
        meta.len()
    }
}

/// The resident memory of this process, in kilobytes.
fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

fn sizes(dir: &Path) -> String {
    format!(
        "stores {:.1} MB, index {:.1} MB, memory {:.0} MB",
        (size_of(&dir.join("data")) + size_of(&dir.join("cache"))
            - size_of(&dir.join("cache").join("search_index"))) as f64
            / 1e6,
        size_of(&dir.join("cache").join("search_index")) as f64 / 1e6,
        rss_kb() as f64 / 1e3,
    )
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().expect("mode");
    let dir = PathBuf::from(std::env::var("SEARCH_PROBE_DIR").expect("SEARCH_PROBE_DIR"));
    std::fs::create_dir_all(&dir)?;

    if let Ok(filter) = std::env::var("SEARCH_PROBE_LOG") {
        tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
            .with(EnvFilter::new(filter))
            .init();
    }

    let session_file = dir.join("session.json");

    if mode == "login" {
        let homeserver = args.next().expect("homeserver");
        let user = args.next().expect("user");
        let password = args.next().expect("password");
        let recovery_key = args.next().expect("recovery key");

        let client = client(&dir, &homeserver).await?;
        client
            .matrix_auth()
            .login_username(&user, &password)
            .initial_device_display_name("search-backfill-probe")
            .await?;
        let session = client.matrix_auth().session().expect("logged in");
        std::fs::write(
            &session_file,
            serde_json::to_vec(&serde_json::json!({
                "homeserver": homeserver,
                "user_id": session.meta.user_id,
                "device_id": session.meta.device_id,
                "access_token": session.tokens.access_token,
            }))?,
        )?;

        client.sync_once(SyncSettings::default()).await?;
        client
            .encryption()
            .recovery()
            .recover(&recovery_key)
            .await?;
        println!(
            "logged in as {}, recovered, backups enabled: {}",
            session.meta.device_id,
            client.encryption().backups().are_enabled().await
        );
        return Ok(());
    }

    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(&session_file)?)?;
    let field = |name: &str| stored[name].as_str().expect("session field").to_owned();
    let client = client(&dir, &field("homeserver")).await?;
    client
        .restore_session(MatrixSession {
            meta: SessionMeta {
                user_id: field("user_id").try_into()?,
                device_id: field("device_id").into(),
            },
            tokens: SessionTokens {
                access_token: field("access_token"),
                refresh_token: None,
            },
        })
        .await?;

    let backfill = SearchBackfill::new(client.clone(), dir.join("cache").join("search_backfill"));

    match mode.as_str() {
        "run" => {
            let stop_after: Option<u64> = args.next().map(|s| s.parse()).transpose()?;

            client.sync_once(SyncSettings::default()).await?;
            let sync_client = client.clone();
            tokio::spawn(async move {
                let _ = sync_client.sync(SyncSettings::default()).await;
            });

            println!("before: {}", sizes(&dir));
            backfill.set_enabled(true);
            let started = Instant::now();

            let mut status = backfill.subscribe_status();
            tokio::spawn(async move {
                while let Some(status) = status.next().await {
                    println!("  {:>6.1} s  {status:?}", started.elapsed().as_secs_f64());
                }
            });
            if let Some(seconds) = stop_after {
                let backfill = backfill.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(seconds)).await;
                    backfill.set_enabled(false);
                });
            }

            let run = backfill.run_once().await;
            println!("{run:#?}");
            println!("after: {}", sizes(&dir));
            // The decryption of what came with keys from the backup is not
            // part of the run; give it a moment before the process ends.
            tokio::time::sleep(Duration::from_secs(5)).await;
            println!("settled: {}", sizes(&dir));
            // What the event cache still holds in memory: with nothing
            // subscribed it should be one chunk per room.
            let mut held = 0;
            for room in client.joined_rooms() {
                if let Ok((cache, _handles)) = client
                    .event_cache()
                    .expect("event cache")
                    .room(room.room_id())
                    .await
                {
                    held += cache.events().await.map(|events| events.len()).unwrap_or(0);
                }
            }
            println!("events held in memory: {held}");
            // Whether what is left is held or only not given back: glibc
            // keeps freed memory, and this asks it not to.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                unsafe extern "C" {
                    fn malloc_trim(pad: usize) -> i32;
                }
                // SAFETY: `malloc_trim` only releases free memory.
                unsafe { malloc_trim(0) };
                println!("after giving freed memory back: {}", sizes(&dir));
            }
        }
        "search" => {
            let room_id = RoomId::parse(args.next().expect("room id"))?;
            let query = args.collect::<Vec<_>>().join(" ");
            let room = client
                .get_room(&room_id)
                .ok_or_else(|| anyhow::anyhow!("not in {room_id}"))?;
            let results = room
                .search(&query, 500, None)
                .await
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            println!("{} result(s) for {query:?}", results.events.len());
            for (timestamp, event_id) in results.events.iter().take(5) {
                println!("  {timestamp:?} {event_id}");
            }
        }
        "coverage" => {
            for room in client.joined_rooms() {
                if let Some(coverage) = backfill.coverage(room.room_id()) {
                    println!(
                        "{:<28} {coverage:?}",
                        room.cached_display_name()
                            .map(|name| name.to_string())
                            .unwrap_or_default()
                    );
                }
            }
        }
        "storage" => {
            let dir = std::path::PathBuf::from(std::env::var("SEARCH_PROBE_DIR")?);
            let what = args.next().unwrap_or_else(|| "show".to_owned());
            let before =
                commune_core::session::measure_storage(client.clone(), dir.clone(), dir.clone())
                    .await;
            println!("before: {before:#?}");
            match what.as_str() {
                "clear-media" => commune_core::session::empty_media_cache(client.clone()).await?,
                "compact" => commune_core::session::compact_stores(client.clone()).await?,
                _ => return Ok(()),
            }
            let after =
                commune_core::session::measure_storage(client.clone(), dir.clone(), dir).await;
            println!("after: {after:#?}");
        }
        // Scheduled messages, against a homeserver that holds delayed
        // events: `schedule <room> <seconds> <words>`, `scheduled`,
        // `cancel <delay id>`, `send-now <delay id>`.
        "schedule" => {
            use commune_core::session as core;
            let room_id = RoomId::parse(args.next().expect("room id"))?;
            let seconds: u64 = args.next().expect("seconds").parse()?;
            let words = args.collect::<Vec<_>>().join(" ");
            client
                .sync_once(matrix_sdk::config::SyncSettings::default())
                .await?;
            println!("supported: {}", core::scheduling_supported(&client).await);
            let room = client.get_room(&room_id).expect("room");
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis() as u64;
            let message = core::schedule_message(
                &room,
                ruma::events::room::message::RoomMessageEventContent::text_plain(words),
                now + seconds * 1000,
            )
            .await;
            println!("{message:?}");
        }
        "scheduled" => {
            for message in commune_core::session::scheduled_messages(&client).await? {
                println!("{message:?}");
            }
        }
        "cancel" => {
            let id = args.next().expect("delay id");
            commune_core::session::cancel_scheduled(&client, id).await?;
        }
        "send-now" => {
            let id = args.next().expect("delay id");
            commune_core::session::send_scheduled_now(&client, id).await?;
        }
        other => anyhow::bail!("unknown mode {other}"),
    }

    Ok(())
}
