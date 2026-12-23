//! Shows what the core makes of the polls in a room, and drives the poll
//! calls against a homeserver without an application around them. What
//! `doc/polls.md` says was seen was seen through this.
//!
//! Usage, each user given as `<user-id> <access-token> <device-id>`. The
//! stores are in memory, so in an encrypted room each run needs a device
//! that has never uploaded keys — a fresh login:
//!
//! * `cargo run --example poll_probe -- dump <homeserver> <room-id> <user>` —
//!   every item of the room's timeline as the core converts it: the polls
//!   counted, the items that are part of a poll named as hidden.
//! * `… thread <homeserver> <room-id> <root-event-id> <user>` — the same for a
//!   thread.
//! * `… vote <homeserver> <room-id> <poll-event-id> <answer-id,…> <user>` and
//!   `… end <homeserver> <room-id> <poll-event-id> <user>` — one call, then the
//!   dump; how the stable form of each was seen to be sent.
//! * `… exercise <homeserver> <room-id> <author> <voter>` — the author sends a
//!   poll through the core, both vote, the voter tries to end it and is
//!   refused, the author ends it; then the same poll again inside a thread. Run
//!   it in an encrypted room to see that none of it minds.
#![recursion_limit = "512"]

use std::{path::PathBuf, time::Duration};

use commune_core::{
    config,
    session::{NewPoll, Poll, PollKind, Timeline, TimelineFocusKind, set_polls_in_timelines},
};
use matrix_sdk::{
    Client, SessionMeta, SessionTokens,
    authentication::matrix::MatrixSession,
    config::SyncSettings,
    ruma::{
        EventId, OwnedEventId, OwnedRoomId, RoomId, UserId,
        events::room::message::RoomMessageEventContent,
    },
};
use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};

type Args = std::iter::Skip<std::env::Args>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().expect("mode");
    let homeserver = args.next().expect("homeserver");
    let room_id = RoomId::parse(args.next().expect("room id"))?;

    let state_dir = PathBuf::from(std::env::var("POLL_PROBE_DIR").expect("POLL_PROBE_DIR"));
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
    // What an embedder that draws polls does once.
    set_polls_in_timelines(true);

    match mode.as_str() {
        "dump" => {
            let client = restore(&homeserver, &mut args).await?;
            let timeline = timeline(&client, &room_id, TimelineFocusKind::Live).await?;
            dump(&timeline).await;
        }
        "thread" => {
            let root = EventId::parse(args.next().expect("root event id"))?;
            let client = restore(&homeserver, &mut args).await?;
            let timeline = timeline(&client, &room_id, TimelineFocusKind::Thread { root }).await?;
            dump(&timeline).await;
        }
        "exercise" => {
            let author = restore(&homeserver, &mut args).await?;
            let voter = restore(&homeserver, &mut args).await?;
            exercise(&author, &voter, &room_id).await?;
        }
        "vote" | "end" => {
            let poll_id = EventId::parse(args.next().expect("poll event id"))?;
            let selections = if mode == "vote" {
                args.next()
                    .expect("answer ids")
                    .split(',')
                    .filter(|id| !id.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            } else {
                Vec::new()
            };
            let client = restore(&homeserver, &mut args).await?;
            let timeline = timeline(&client, &room_id, TimelineFocusKind::Live).await?;

            let result = if mode == "vote" {
                timeline.vote_poll(poll_id, selections).await
            } else {
                timeline.end_poll(poll_id).await
            };
            println!("{mode}: {result:?}");
            // Let the send queue deliver before the process goes.
            tokio::time::sleep(Duration::from_secs(3)).await;
            dump(&timeline).await;
        }
        other => anyhow::bail!("unknown mode {other}"),
    }

    Ok(())
}

/// A client for the next user among the arguments, syncing.
async fn restore(homeserver: &str, args: &mut Args) -> anyhow::Result<Client> {
    let user_id = UserId::parse(args.next().expect("user id"))?;
    let access_token = args.next().expect("access token");
    let device_id = args.next().expect("device id");

    let client = Client::builder().homeserver_url(homeserver).build().await?;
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

    Ok(client)
}

/// The core's timeline of the given room, loaded back to its start.
async fn timeline(
    client: &Client,
    room_id: &OwnedRoomId,
    focus: TimelineFocusKind,
) -> anyhow::Result<Timeline> {
    let room = client.get_room(room_id).ok_or_else(|| {
        anyhow::anyhow!(
            "{} is not in {room_id}; it knows {:?}",
            client.user_id().expect("logged in"),
            client
                .rooms()
                .iter()
                .map(|room| (room.room_id().to_owned(), room.state()))
                .collect::<Vec<_>>()
        )
    })?;
    let timeline = Timeline::detached(room, focus);

    anyhow::ensure!(
        timeline.matrix_timeline().await.is_some(),
        "the timeline could not be built"
    );
    for _ in 0..50 {
        if timeline.has_reached_start() {
            break;
        }
        timeline.paginate_backwards().await;
    }

    Ok(timeline)
}

fn describe(poll: &Poll) -> String {
    let mut text = format!(
        "POLL [{:?}, {}, max {}{}{}] {:?}\n      {} voter(s), results {}",
        poll.form,
        match poll.kind {
            PollKind::Disclosed => "disclosed",
            PollKind::Undisclosed => "undisclosed",
        },
        poll.max_selections,
        if poll.is_ended { ", ENDED" } else { "" },
        if poll.is_edited { ", edited" } else { "" },
        poll.question,
        poll.total_voters,
        if poll.results_visible {
            "visible"
        } else {
            "hidden"
        },
    );
    for answer in &poll.answers {
        text.push_str(&format!(
            "\n      [{}] {:<12} {} vote(s){}{}",
            if answer.is_own_vote { "x" } else { " " },
            answer.text,
            answer.votes,
            if answer.is_winner { "  WINNER" } else { "" },
            format_args!("  (id {})", answer.id),
        ));
    }
    text
}

/// Print every item of the given timeline as the core converts it.
async fn dump(timeline: &Timeline) {
    let Some((items, _stream)) = timeline.subscribe_items().await else {
        println!("no timeline");
        return;
    };
    let polls = timeline.stable_polls(&items).await;
    let own = timeline
        .matrix_timeline()
        .await
        .expect("built")
        .room()
        .own_user_id()
        .to_owned();
    let mut hidden = 0;

    for item in &items {
        let Some(event) = item.as_event() else {
            continue;
        };
        if polls.hides(&item.unique_id().0) {
            hidden += 1;
            continue;
        }

        let what = if let Some(poll) = polls.poll_of(event, Some(&own)) {
            describe(&poll)
        } else {
            match event.content() {
                TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                    MsgLikeKind::Message(message) => format!("text {:?}", message.body()),
                    MsgLikeKind::Redacted => "redacted".to_owned(),
                    MsgLikeKind::UnableToDecrypt(_) => "UNABLE TO DECRYPT".to_owned(),
                    MsgLikeKind::Other(other) => format!("OTHER {}", other.event_type()),
                    _ => "another message-like".to_owned(),
                },
                _ => "state".to_owned(),
            }
        };
        println!(
            "{:<10} {}",
            event.sender().localpart(),
            what.replace('\n', "\n           ")
        );
    }

    println!("({hidden} item(s) hidden: stable responses, ends and edits)");
}

/// The poll with the given question in the given timeline, once it is
/// there and the given test passes.
async fn wait_for_poll(
    timeline: &Timeline,
    question: &str,
    test: impl Fn(&Poll) -> bool,
) -> anyhow::Result<(OwnedEventId, Poll)> {
    let matrix_timeline = timeline.matrix_timeline().await.expect("built");

    for _ in 0..150 {
        let items = matrix_timeline.items().await;
        let polls = timeline.stable_polls(&items).await;
        let found = items.iter().find_map(|item| {
            let event = item.as_event()?;
            let event_id = event.event_id()?.to_owned();
            let own = matrix_timeline.room().own_user_id();
            let poll = polls.poll_of(event, Some(own))?;
            (poll.question == question && test(&poll)).then_some((event_id, poll))
        });
        if let Some(found) = found {
            return Ok(found);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    anyhow::bail!("timed out waiting for the poll {question:?}")
}

/// Drive the poll calls: the author and the voter of one poll in the room,
/// then of one in a thread.
async fn exercise(author: &Client, voter: &Client, room_id: &OwnedRoomId) -> anyhow::Result<()> {
    let author_room = author.get_room(room_id).expect("author is in the room");
    println!(
        "room {room_id}, encrypted: {:?}",
        author_room.encryption_state()
    );

    let theirs = timeline(author, room_id, TimelineFocusKind::Live).await?;
    let ours = timeline(voter, room_id, TimelineFocusKind::Live).await?;
    // A question of this run's own, so that a poll left by an earlier run
    // is not taken for it.
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        % 100_000;
    run_poll(&theirs, &ours, &format!("Probe {run}: which editor?")).await?;

    // The same inside a thread: a root from the voter, and a poll from the
    // author sent through the thread's timeline.
    let root = author_room
        .send(RoomMessageEventContent::text_plain(
            "Probe: a thread to put a poll in",
        ))
        .await?
        .response
        .event_id;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let focus = TimelineFocusKind::Thread { root: root.clone() };
    let theirs = timeline(author, room_id, focus.clone()).await?;
    let ours = timeline(voter, room_id, focus).await?;
    let poll_id = run_poll(
        &theirs,
        &ours,
        &format!("Probe {run}: which editor, in a thread?"),
    )
    .await?;

    let event = author_room.event(&poll_id, None).await?;
    let json = event.raw().deserialize_as::<serde_json::Value>()?;
    println!(
        "the thread poll's relation (root is {root}): {}",
        json["content"]["m.relates_to"]
    );

    Ok(())
}

/// One poll, from sending to ending, seen from both sides.
async fn run_poll(
    theirs: &Timeline,
    ours: &Timeline,
    question: &str,
) -> anyhow::Result<OwnedEventId> {
    theirs
        .send_poll(NewPoll {
            question: question.to_owned(),
            answers: vec![
                "Helix".to_owned(),
                "  ".to_owned(),
                "Emacs".to_owned(),
                "Vim".to_owned(),
            ],
            kind: PollKind::Undisclosed,
            max_selections: 2,
        })
        .await?;

    // The voter sees it, decrypted where the room is encrypted.
    let (poll_id, poll) = wait_for_poll(ours, question, |_poll| true).await?;
    println!("voter sees:\n{}", describe(&poll));
    let ids = poll
        .answers
        .iter()
        .map(|answer| answer.id.clone())
        .collect::<Vec<_>>();

    // Three answers to a poll that takes two are refused before anything
    // is sent, and so is an answer the poll does not have.
    println!(
        "three selections: {:?}",
        ours.vote_poll(poll_id.clone(), ids.clone()).await.err()
    );
    println!(
        "an unknown answer: {:?}",
        ours.vote_poll(poll_id.clone(), vec!["nope".to_owned()])
            .await
            .err()
    );

    ours.vote_poll(poll_id.clone(), vec![ids[0].clone(), ids[2].clone()])
        .await?;
    let (_, poll) = wait_for_poll(ours, question, |poll| poll.own_selections().len() == 2).await?;
    println!("voter, after voting for two:\n{}", describe(&poll));

    // The author sees one voter, and no counts: the poll is undisclosed.
    let (_, poll) = wait_for_poll(theirs, question, |poll| poll.total_voters == 1).await?;
    println!("author sees:\n{}", describe(&poll));
    theirs
        .vote_poll(poll_id.clone(), vec![ids[0].clone()])
        .await?;
    wait_for_poll(theirs, question, |poll| poll.total_voters == 2).await?;

    // The voter takes one answer back.
    let (_, poll) = wait_for_poll(ours, question, |poll| poll.total_voters == 2).await?;
    let fewer = poll
        .toggled(&ids[2])
        .expect("a chosen answer can be taken back");
    ours.vote_poll(poll_id.clone(), fewer).await?;
    wait_for_poll(ours, question, |poll| poll.own_selections().len() == 1).await?;

    // Only the author may end it.
    println!(
        "the voter ending it: {:?}",
        ours.end_poll(poll_id.clone()).await.err()
    );
    theirs.end_poll(poll_id.clone()).await?;
    let (_, poll) = wait_for_poll(ours, question, |poll| poll.is_ended).await?;
    println!("voter, after the author ended it:\n{}", describe(&poll));
    println!(
        "a vote after the end: {:?}",
        ours.vote_poll(poll_id.clone(), vec![ids[1].clone()])
            .await
            .err()
    );
    println!(
        "ending it twice: {:?}",
        theirs.end_poll(poll_id.clone()).await.err()
    );

    Ok(poll_id)
}
