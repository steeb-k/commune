//! Drives [`commune_core::media_save::MediaSaver`] against a homeserver
//! without the application around it: logs in, queues a save of a whole
//! room, and prints the job every time it changes. What `doc/media-saving.md`
//! says was seen running on the desktop engine was seen through this.
//!
//! Usage: `cargo run --example media_save_driver -- <homeserver> <user>
//! <password> <room-id> <state-dir> <folder> [auto|own]`
//!
//! With `own`, the job saves what the user sent as well. With `auto`, no job is
//! queued: the room is set to save on its own and swept every five seconds
//! instead.
//!
//! The state directory is what makes a second run a resume: stop the
//! driver in the middle and run it again with the same arguments.
#![recursion_limit = "512"]

use std::{path::PathBuf, time::Duration};

use commune_core::{
    config,
    media_save::{MediaSaver, RoomSaveMode, SavePhase},
    session::MediaHistoryKind,
};
use matrix_sdk::{Client, config::SyncSettings, ruma::RoomId};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let homeserver = args.next().expect("homeserver");
    let user = args.next().expect("user");
    let password = args.next().expect("password");
    let room_id = RoomId::parse(args.next().expect("room id"))?;
    let state_dir = PathBuf::from(args.next().expect("state dir"));
    let folder = PathBuf::from(args.next().expect("folder"));
    let mode = args.next();
    let auto = mode.as_deref() == Some("auto");
    let own = mode.as_deref() == Some("own");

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
        .build()
        .await?;
    client
        .matrix_auth()
        .login_username(&user, &password)
        .initial_device_display_name("media-save-driver")
        .await?;
    client.sync_once(SyncSettings::default()).await?;
    println!("logged in and synced");

    let saver = MediaSaver::new(client.clone(), state_dir.join("media-save"), folder);

    if auto {
        saver.set_room_mode(&room_id, RoomSaveMode::Always);
        println!("watching {room_id}");
        loop {
            client
                .sync_once(SyncSettings::default().timeout(Duration::from_secs(1)))
                .await
                .ok();
            // Now stands in for the room's latest activity: the driver has
            // no room list to ask, and a sweep with nothing new is cheap.
            let now = u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_millis(),
            )?;
            saver.sweep(&[(room_id.clone(), now)]).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    let mut jobs = saver.subscribe_jobs();
    if saver.jobs().iter().any(|job| job.phase != SavePhase::Done) {
        println!("resuming");
        saver.start();
    } else {
        saver.enqueue(&room_id, "driver room", MediaHistoryKind::Media, own);
    }

    loop {
        let Some(job) = saver.jobs().into_iter().find(|job| job.room_id == room_id) else {
            println!("no job");
            break;
        };
        println!(
            "{:?} {}/{} saved={} skipped={} failed={} waiting={:?} error={:?}",
            job.phase,
            job.done(),
            job.total,
            job.saved,
            job.skipped,
            job.failed,
            job.waiting,
            job.error,
        );
        if job.phase == SavePhase::Done || job.paused {
            break;
        }
        if jobs.next().await.is_none() {
            break;
        }
    }

    Ok(())
}
