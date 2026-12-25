# Plan: what matrix-sdk 0.21 offers that Commune does not use yet

Written on 24 December 2026, the day 1.rc10 shipped with `matrix-sdk` 0.21.0.
**Nothing here has been started.** It lists the features the SDK gained between
0.18 and 0.21 that Commune does not have, in the order proposed for building
them. `doc/sdk-unused.md` is the wider inventory; this is the part of it worth
doing, and why in this order.

Found by reading the changelogs of `matrix-sdk`, `matrix-sdk-ui`,
`matrix-sdk-base`, `matrix-sdk-crypto`, `matrix-sdk-sqlite` and
`matrix-sdk-search`, then looking for each call in `src/`, `commune-core/src/`
and `android-kotlin/`. SDK paths are relative to
`~/.cargo/git/checkouts/matrix-rust-sdk-*/4ce4c51/crates`.

**Checked on 25 December 2026** by a second reading of the same changelogs and
sources, with the proposals and Synapse looked up again and the homeserver in
use asked what it supports. Every call named here exists and none is called
yet. What that reading corrected is marked "25 December" where it stands, and
[What our homeserver has](#what-our-homeserver-has) and
[Also unused, and not ordered yet](#also-unused-and-not-ordered-yet) are new.

## The order

Status is where the feature stands in the Matrix specification, checked against
the proposals' own pages on 24 December 2026:

* **Spec**: in the published specification, or needs nothing from it.
* **Accepted**: the proposal was accepted and merged. Safe to build on, but the
  homeserver has to support it.
* **PROPOSAL**: still open. It can change or be dropped.

| # | Feature | Status | Apps | Size |
| --- | --- | --- | --- | --- |
| 1 | [Fill the search index](#1-fill-the-search-index) | Spec | Both | **Done** 25 December 2026, `cf78dbbf`, but for Windows and a count of results |
| 2 | [Edit history](#2-edit-history) | Spec | Both | **Done** 25 December 2026, `b79b4616`; `doc/edit-history.md` |
| 3 | [Say why a message cannot be decrypted](#3-say-why-a-message-cannot-be-decrypted) | Spec | Android | **Done** 25 December 2026, `6245b439` |
| 4 | [Show the reason for a removal](#4-show-the-reason-for-a-removal) | Spec | Both | **Done** 25 December 2026, `6245b439`, and removed messages are now drawn |
| 5 | [Block invites](#5-block-invites) | Spec | Both | **Done** 25 December 2026, `6ba86f10`; `doc/invite-blocking.md` |
| 6 | [Replace an attachment](#6-replace-an-attachment) | Spec | Both | **Done** 25 December 2026, `7e15ca2a`; `doc/replace-attachment.md` |
| 7 | [Storage breakdown](#7-storage-breakdown) | Spec | Both | **Done** 25 December 2026, `b29c761f`; `doc/storage.md` |
| 8 | [Sign in with a QR code](#8-sign-in-with-a-qr-code) | **PROPOSAL** | Both | Large; **not possible on our homeserver** |
| 9 | [Scheduled messages](#9-scheduled-messages) | Accepted | Both | **Done** 25 December 2026, `77f46b66`; `doc/scheduled-messages.md` |
| 10 | [Message retention](#10-message-retention) | **PROPOSAL** | Both | Medium |
| 11 | [User status](#11-user-status) | **PROPOSAL** | Both | Large: it needs sliding sync first |

The first seven need nothing that is still being decided. Search comes first
because 1.rc10 made it worse: the new SDK could not read the old index, so every
encrypted room's index started again from empty. Items 3 and 4 are both one line
of text in the room and make one sitting. From 8 on, check that the homeserver
in use supports the feature before building it.

The standing rule from `doc/gap-closing-plan.md` is to stay close to the
specification and accept what is going to be part of it. By that rule 9 is
fine when wanted, and 10 and 11 wait until their proposals move.

**25 December:** 8 was placed with 9 because its proposal was thought to be in
its final comment period. It is not, and our homeserver cannot do it at all,
so it waits with 10 and 11. Item 9 is the only one past 7 that can be built and
tried today.

## 1. Fill the search index

**Decided on 24 December 2026: this is wanted, and it goes first.** The user
called it "a pretty huge usability feature".

**Built on 25 December 2026.** `doc/search.md`, "The sweep that fills the
index", is the ledger: how a run goes, the record, what it cost when measured
and what the user sees. What follows is the plan as it was written, kept for
its reasoning. Where the build differs:

* **Three passes, not thirteen** — one week, four, thirteen — with a cap on
  requests for each room and pass.
* **Stored events are handed to the index page by page** as the walk reads
  them, not in a step of their own.
* **Android: unmetered by default and no rule about charging.** A switch
  allows mobile data. Nothing runs while the application is closed.
* **No "skip and say why" without a key backup.** The sweep runs and the
  sentence in the search pane says that messages without keys are not found.
* **Not done:** the count of results and a next page (point 10), progress in
  the settings, a choice of depth, and Windows.
* **Not measured:** a real account, a telephone's battery, a release build,
  the homeserver's rate limit. The two decisions at the end of this section
  are still the user's, and are now better asked after a week of use.

**What changes for the user:** a search in an encrypted room finds messages from
about the last three months, including ones this device never loaded. Today it
finds only what the device has received since the index was made, and 1.rc10
started every index again from empty. Unencrypted rooms are searched by the
homeserver and do not change.

### What the SDK has, and why not to call it as it is

`EventCache::run_search_backfill()`
(`matrix-sdk/src/event_cache/search_backfill.rs`) indexes the stored events once,
then pages every joined room back a week at a time to 13 weeks, the most recent
week of all rooms first. Read closely, it does not fit:

* **It does nothing, silently, unless** the client is built with
  `with_enable_automatic_back_pagination(true)`, which Commune does not set.
  That switch also lets the SDK page a room back, at high priority and with no
  limit, to find its latest message, and page back for read receipts. Those
  are changes to the room list and the unread counts that nobody asked for.
* **It covers every joined room**, unencrypted ones included, which Commune
  never searches on the device. All of that would be downloaded for nothing.
* **It reports nothing** but log lines: no progress and no result.
* **Its depth is fixed**, and so is its limit of ten pages of 30 events for each
  room and week. A room with more than about 300 events a week is left for a
  later run.
* **It is slow by design in the foreground**: a second between rooms, thirteen
  times over. With 200 rooms that is over 40 minutes of waiting alone, at the
  worst: a room that reaches its beginning is left out of the later weeks.

The queue under it cannot be used directly either: `BackPaginationQueue` is
public but its requests are not.

### Proposed: a sweep of our own

In `commune-core`, so both applications get it, using the room event cache's
public pagination (`RoomEventCache::pagination()`). It needs no switch, and an
event fetched that way is indexed as it is stored, as scrolling back already
does. Since 0.20 that includes one decrypted later. Keep the SDK's good idea:
the newest week of every room before the week before it.

What it needs:

1. **Encrypted joined rooms only**, no spaces, most recently active first.
2. **The stored events first.** `RoomSearch::index_loaded_events()` covers what is
   loaded in memory; what is only in the store has to be read too. The SDK's
   version of that step is private. On an installation that came through 0.19
   and 0.20 this finds little, because both emptied the event cache; it earns
   its place the next time an index is recreated.
3. **A record for each room** of how far back it has got, kept with the
   session's data, so that a restart carries on and a finished room is not
   asked again. It is reset when the index is recreated.
4. **To stop and carry on**: at logout, with no connection, and on Android when
   the system wants the application gone. A rate limit from the homeserver is
   waited out.
5. **To give way**: never in the first seconds after a start, few rooms at once,
   and behind whatever room is open.
   **To give the memory back** (25 December): hold a subscription to the room
   (`RoomEventCache::subscribe()`) for as long as it is being paged and drop it
   afterwards. Dropping the last subscriber is what makes the cache shrink to
   its last chunk again; the SDK's own queue does exactly this
   (`back_pagination_queue.rs`, "keep a subscription to the room for the whole
   run"). Without it every event the sweep fetches stays in memory.
6. **Decryption.** Old messages need their keys, which come from the key backup
   one failure at a time (`BackupDownloadStrategy::AfterDecryptionFailure`).
   Without a verified session or a backup there is nothing to index: skip the
   sweep and say why. Count how many requests this adds.
7. **Something to see.** In search: "Searching back to 3 October" and a mark
   while the sweep is running, so that finding nothing is not mistaken for there
   being nothing. In the settings: a switch and how far it has got.
8. **Android:** only on an unmetered network by default, as saving media does,
   and only while charging unless measuring shows it is cheap. Start with the
   time the application is open anyway; a background job is a second step.
9. **Windows:** the index is in memory there and every restart loses it
   (`doc/search.md`). **Leave Windows out** (25 December): storing it on disk
   is not ours to do. The SDK still names each room's directory after the room
   ID (`matrix-sdk-search/src/index/builder.rs`), and Windows refuses the
   colon. Only a patched SDK would change that.
10. **More results.** A search shows at most 500 (`LOCAL_MAX_RESULTS`), which
    was plenty for what had been scrolled past and may not be for three months.
    Since 0.20 a search returns how many matches there are in all and sorts
    them newest first, so "500 of 2,140" and a next page are both there to use.

### In this order

1. Measure, on the test homeserver with a large encrypted room and then on a
   large account: events, megabytes, requests, minutes, battery on a phone, and
   what the stores and the memory grow by.
2. The sweep in the core with its record, tested by a restart in the middle, a
   lost connection and a logout.
3. The desktop, on by default if the numbers allow it.
4. Android while it is open and on an unmetered network. Then the background.

### Decisions for the user, once measured

* Is three months the right depth, or should it be a choice, up to everything?
* On Android, is mobile data ever acceptable for this?

**It is done when** a word from a message two months old, in an encrypted room
never opened on that device, is found after a fresh sign-in on both
applications. _Re-index This Room_ stays until then.

## 2. Edit history

**What changes for the user:** a click or a tap on "edited" shows the earlier
versions of a message with their times.

**What the SDK has:** `Timeline::edit_revisions(event_id)`
(`matrix-sdk-ui/src/timeline/mod.rs`): every version from oldest to newest, from
the local store or else the homeserver. It works in rooms, threads and the
pinned list. A revision carries its content and its time.

**Work:** a facade call for Android, a dialog on the desktop and a sheet on
Android. The content is a normal timeline content, so the existing drawing code
should do. Decide what to show for a version that cannot be decrypted, and for a
message that was removed.

## 3. Say why a message cannot be decrypted

**What changes for the user:** Android says "it was sent before you joined the
room" or "the sender did not share the key", as the desktop does, instead of
"Could not decrypt this message" for everything.

This is not new in the SDK, only noticed while making this list. The desktop has
the sentences in `could_not_decrypt_message()`
(`src/session_view/room_history/message_row/content.rs`). The facade drops the
cause at `MsgLikeKind::UnableToDecrypt(_)`; it needs to pass it on, and
`ui/RoomScreen.kt` needs the sentences.

**Done on 25 December 2026.** `doc/message-shields.md`, "The undecryptable
message says why".

## 4. Show the reason for a removal

**What changes for the user:** "This message was removed: spam" where a reason
was given. Both applications can already send one, and neither shows it.

**What the SDK has:** `EventTimelineItem::redaction_reason()`.

The reason is text somebody else wrote. Draw it as plain text and limit its
length.

**Done on 25 December 2026, and it was more than the reason.** "Neither shows
it" was true because neither showed a removed message at all: the timeline's
filter dropped them. The user decided that every removed message leaves a
placeholder, so this item also changed what a removal looks like in every
room. `doc/message-shields.md`, "The removed message says why".

## 5. Block invites

**What changes for the user:** one switch in the account's privacy settings that
refuses every invitation. Today one can only ignore people one at a time.

**What the SDK has:** `Account::set_invite_permission_config()` and the calls to
read and observe it. The homeserver does the refusing, so the switch should only
appear where the homeserver supports it (MSC4380, accepted and in the
specification since version 1.18). Blocking only people one shares no private room with is
MSC4494, which is still a **PROPOSAL**; leave it out.

**A ledger to correct with it:** `doc/spec-gaps.html` has counted "Invite
permission" among the modules already conformant since 23 August 2026. Nothing in
the source mentions it.

## 6. Replace an attachment

**What changes for the user:** swap a wrong photo or file in a message that was
already sent, without removing it and sending again.

**What the SDK has:** `Timeline::edit_with_attachment()`, through the send queue.
The caption goes with the new attachment, so the current one has to be passed
along or it is lost.

**To check:** what other clients draw for such an edit; one that does not
understand it may go on showing the old picture. The old file also stays on the
homeserver, which the dialog should say.

## 7. Storage breakdown

**What changes for the user:** a settings page with how much space Commune uses
and how much of it is pictures, videos and files, for all rooms or one.

**What the SDK has:** `Client::media_metrics()`, `Room::media_metrics()` and
`Client::get_store_sizes()`, which now includes the search index. The media
numbers cover what is in the local event cache and cached on the device, not
everything the room has on the homeserver, and the page has to say so.

Better after item 1, which makes the stores grow.

**25 December:** this is the storage settings page that
`doc/gap-closing-plan.md` deferred whole, and it should be built as that page
and not beside it. Showing sizes is half of it. The other half is giving space
back, which 0.21 made safe: `optimize()` on the stores now writes a compacted
copy and swaps it in, where the old `VACUUM` built its copy in memory on
Android, and `SqliteStoreConfig::convert_to_incremental_auto_vacuum(true)` lets
an existing database return freed pages without a full rewrite each time. The
compaction needs free space about the size of the data and blocks the store
while it runs, so it is a button with a warning and not something done at
start.

**Later the same day the button was taken out.** `optimize()` and
`optimize_stores()` are both marked "DO NOT use in production" upstream, and
the user does not want anything so marked shipped. Clear now relies on the
incremental auto-vacuum alone, and old databases are converted to it when
opened. `doc/storage.md`, "No compaction".

## 8. Sign in with a QR code

**What changes for the user:** sign in on a new device by scanning a code from
one that is already signed in, with encryption set up in the same step.

**Status:** MSC4108, the sign-in itself, is still a **PROPOSAL**. It is
proposed for a final comment period and not in one: on 25 December 2026 four of
ten reviewers had agreed, and that had not moved since May. MSC4388, the secure
channel it uses, is accepted (merged on 18 November 2026) and not yet in a
released version of the specification. The SDK has the second behind the
`unstable-msc4388` feature.

**What the SDK has:** the sign-in was there before; new are
`OAuth::check_qr_login_support()` and `check_qr_grant_login_support()`, which
tell whether to offer it at all.

It works only on a homeserver that signs in through OAuth 2.0 and supports the
rendezvous the two devices meet at. **Find out whether ours does before
anything else**; if not, this is not worth building.

**Found out on 25 December: ours does not.** It signs in by password, has no
authorization server metadata, and answers `org.matrix.msc4108: false`. Getting
there means moving the homeserver to Matrix Authentication Service, which is a
migration of every account on it and not a setting. Not worth it for this.

## 9. Scheduled messages

**What changes for the user:** write a message now and have it sent at a chosen
time, even with the application closed, because the homeserver holds it.

**Status:** MSC4140, accepted. The homeserver has to support it and may limit
how long a delay can be.

**What the SDK has:** `into_delayed()` on a send, and
`Client::update_delayed_event()` to cancel it or send it at once.

**To design around:** in an encrypted room the message is encrypted when it is
scheduled. Somebody who joins before it is sent cannot read it. There also has to
be a place to see and cancel what is waiting, which is most of the work.

**25 December:** the SDK has no call that lists what is waiting. The request
exists in ruma (`delayed_events::get_all_delayed_events`) and has to be sent
with `Client::send()`. `into_delayed()` is on `Room::send_raw()` and not on the
timeline or the send queue, so a scheduled message has no local echo and is not
kept for later when the device is offline: scheduling needs a connection at
that moment. The proposal is in version 1.20 of the specification, but Synapse
still serves it only under the unstable paths, which is what the SDK calls.

**Done on 25 December 2026.** `doc/scheduled-messages.md`. Text messages of
their own only, up to 30 days ahead, with a list that sends now or cancels.
Tried against a throwaway Synapse 1.167; never against our own homeserver, and
never left to arrive by itself after more than eight seconds.

## 10. Message retention

**What changes for the user:** see that a room deletes messages after a time,
set it as an administrator, and have the device forget them too.

**Status:** MSC1763, still an open **PROPOSAL**, marked as needing an
implementation. Homeservers that enforce it do so by configuration.

**What the SDK has:** `Room::effective_retention()`,
`RoomPrivacySettings::update_room_retention()` and
`Client::find_expired_events()`.

This is the one item here that deletes things. If it is built, show the policy
first and delete nothing until that has been right for a while.

## 11. User status

**What changes for the user:** an emoji and a short text beside a name, such as
"in a meeting".

**Status:** MSC4426, still an open **PROPOSAL**, marked as needing an
implementation.

**What the SDK has:** `Account::set_status()` and `clear_status()`, behind the
`unstable-msc4426` feature. Only people on clients that support the same proposal
would see it.

**25 December: on classic sync this can set a status and never show one.** The
SDK learns other people's profiles from one place, the profiles extension of
sliding sync (`matrix-sdk-base/src/sliding_sync.rs`, MSC4262). Synapse can also
send them in classic sync (MSC4429), which is what Commune uses, but the SDK
has no code that reads that. So this item is behind the move to sliding sync,
the 2.0 round of `doc/gap-closing-plan.md`, and is not a reason to make that
move: Synapse sends these updates for local users only.

## What the homeserver needs

For Synapse, checked on 24 December 2026 against its documentation and the source
of 1.163.0; the newest release was 1.167.1, a security release.

| # | Feature | Synapse | Shown in `/_matrix/client/versions` as |
| --- | --- | --- | --- |
| 1-4, 7 | Search, edits, reasons, storage | Nothing | |
| 5 | Block invites | 1.149 or newer, no setting | `org.matrix.msc4380.stable` |
| 6 | Replace an attachment | Nothing new; `max_upload_size` applies | |
| 8 | QR code sign-in | Matrix Authentication Service, then `experimental_features`: `msc4108_enabled` or `msc4388_mode` | `org.matrix.msc4108` |
| 9 | Scheduled messages | 1.164 or newer, `max_event_delay_duration` | `org.matrix.msc4140` |
| 10 | Message retention | `retention.enabled` deletes; `experimental_features.msc1763_enabled` only lets a client read the policy, which the SDK needs | |
| 11 | User status | `include_profile_updates_in_sync`, and sliding sync in the client | `org.matrix.msc4262` (`org.matrix.msc4429` is for classic sync, which the SDK does not read) |

* 1.164 is where Synapse got the endpoint that the SDK schedules through. An
  older one can advertise delayed events and still refuse ours.
* Synapse does not rate-limit reading a room's history or the key backup, so the
  search sweep needs no exception there. It should be gentle all the same.
* **`retention.enabled` deletes messages from the server for good** wherever a
  policy applies. It is not to be turned on to try item 10.

## What our homeserver has

Asked on 25 December 2026, without signing in: `/_matrix/client/versions`,
`/_matrix/federation/v1/version`, `/_matrix/client/v3/login` and the
authorization server metadata. It is Synapse 1.167.1.

* **1-4, 6, 7:** nothing needed.
* **5, block invites: ready.** `org.matrix.msc4380.stable` is true.
* **9, scheduled messages: ready.** `org.matrix.msc4140` is true and the
  version is past 1.164. `max_event_delay_duration` is `30d` in its
  configuration, so a message can be scheduled up to 30 days ahead.
* **8, QR code sign-in: not possible.** Password sign-in only, no Matrix
  Authentication Service, `org.matrix.msc4108` false.
* **10, retention: off**, which is where it should stay. The policy endpoint
  answers 404.
* **11, user status: off.** `org.matrix.msc4262` and `org.matrix.msc4429` are
  both false, so `include_profile_updates_in_sync` is not set.
* **Sliding sync is already on** (`org.matrix.simplified_msc3575` is true);
  Synapse has it by default. Nothing is missing on the server for the 2.0
  round. Whether to make that move is a question about the client alone, and
  nothing in items 1 to 9 asks for it.
* Also true and used by nothing in this plan: the stable mutual rooms endpoint,
  which `doc/mutual-rooms.md` already calls, and the stable MatrixRTC transport
  and LiveKit endpoints (`org.matrix.msc4143.stable`,
  `org.matrix.msc4195.stable`).

## Also unused, and not ordered yet

Found on 25 December in the same changelogs. Each is on the specification or
needs nothing from it, and `doc/sdk-unused.md` names most of them without
saying whether they are wanted. They are not in the table until somebody
decides that.

* **Reactions on anything.** Since 0.20 the SDK keeps a reaction on a
  membership change, a state event or a call invitation, where it used to drop
  it; the specification allows a reaction on any event. The desktop still
  filters to messages on purpose (`src/session/room/timeline/event/mod.rs`,
  `matches!(item.content(), TimelineItemContent::MsgLike(_))`) and Android
  shows them on messages only. Small. Somebody on another client who reacts to
  "joined the room" is invisible here today.
* **Progress while a file downloads.** New in 0.21:
  `Media::get_media_file()` and `get_media_content()` return something that can
  be subscribed to for progress. Uploads already show theirs on Android.
  Small to medium, and most worth it for video and for saving a room's media
  (`doc/media-saving.md`).
* **Search in every room at once.** `Client::search_messages()` and
  `matrix_sdk_ui::search::SearchService` work on the same index, newest first
  since 0.20, and `doc/search.md` lists this as not done. It means little
  until item 1 has filled the index and is the obvious thing to build after
  it. Medium.
* **A milder warning before resetting the identity** for somebody with no
  encrypted rooms: `Client::has_encrypted_rooms()`. One sitting.
* **One unread total** for a badge on the application's icon:
  `Client::observe_total_unread_notifications()`. Since 0.20 it leaves out
  spaces and rooms that were upgraded, which is what kept such a badge stuck.
* **Opening the stores faster:** `SqliteStoreBuilder::high_entropy_passphrase()`
  skips the key stretching on every start. It **migrates the stores one way**,
  to a form an older build cannot open, so it goes with a release that is not
  going to be rolled back.

## Left alone on purpose

The SDK now has its own version of several things Commune does by hand: mutual
rooms, reporting a user, presence, link previews and image packs. Ours are seen
working and nobody would notice the difference. Take the SDK's when one of ours
breaks. `doc/sdk-unused.md` names the calls.

## When picking this up

* An item is done when it is in both applications where the table says so, was
  seen in the hidden desktop and on the emulator, and has its ledger, its entry
  in the eyeball lists and its row in the HTML pages.
* Mark it done in the table here, with the commit.
* If the SDK has moved since, check the calls named here first.
