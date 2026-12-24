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

## The order

Status is where the feature stands in the Matrix specification, checked against
the proposals' own pages on 24 December 2026:

* **Spec**: in the published specification, or needs nothing from it.
* **Accepted**: the proposal was accepted and merged. Safe to build on, but the
  homeserver has to support it.
* **PROPOSAL**: still open. It can change or be dropped.

| # | Feature | Status | Apps | Size |
| --- | --- | --- | --- | --- |
| 1 | [Fill the search index](#1-fill-the-search-index) | Spec | Both | Medium, mostly measuring |
| 2 | [Edit history](#2-edit-history) | Spec | Both | Medium |
| 3 | [Say why a message cannot be decrypted](#3-say-why-a-message-cannot-be-decrypted) | Spec | Android | Small |
| 4 | [Show the reason for a removal](#4-show-the-reason-for-a-removal) | Spec | Both | Small |
| 5 | [Block invites](#5-block-invites) | Spec | Both | Small |
| 6 | [Replace an attachment](#6-replace-an-attachment) | Spec | Both | Medium |
| 7 | [Storage breakdown](#7-storage-breakdown) | Spec | Both | Small to medium |
| 8 | [Sign in with a QR code](#8-sign-in-with-a-qr-code) | **PROPOSAL**, close to accepted | Both | Large |
| 9 | [Scheduled messages](#9-scheduled-messages) | Accepted | Both | Medium |
| 10 | [Message retention](#10-message-retention) | **PROPOSAL** | Both | Medium |
| 11 | [User status](#11-user-status) | **PROPOSAL** | Both | Medium |

The first seven need nothing that is still being decided. Search comes first
because 1.rc10 made it worse: the new SDK could not read the old index, so every
encrypted room's index started again from empty. Items 3 and 4 are both one line
of text in the room and make one sitting. From 8 on, check that the homeserver
in use supports the feature before building it.

The standing rule from `doc/gap-closing-plan.md` is to stay close to the
specification and accept what is going to be part of it. By that rule 8 and 9
are fine when wanted, and 10 and 11 wait until their proposals move.

## 1. Fill the search index

**What changes for the user:** a search in an encrypted room finds messages from
about the last three months, including ones this device never loaded. Today it
finds only what the device has already received since the index was made.
Unencrypted rooms are searched by the homeserver and do not change.

**What the SDK has:** `EventCache::run_search_backfill()`
(`matrix-sdk/src/event_cache/search_backfill.rs`). It indexes what is already
stored, once, then pages every room back a week at a time to 13 weeks, the most
recent week of all rooms first. It asks for at most ten pages per room and week.

**The catch:** it does nothing, silently, unless the client is built with
`ClientBuilder::with_enable_automatic_back_pagination(true)`. That is off by
default and Commune does not set it. Turning it on also lets the SDK page
history back to find a room's latest message and its read receipts, so the room
list and the unread counts have to be checked too.

**To decide by measuring, on a large account:**

* Data, battery and time for a first run. On Android, whether it should wait for
  Wi-Fi and charging.
* How often to repeat it, since a busy room can need more than one run.
* Growth of the stores on disk.

**Also:** the index is in memory on Windows (`doc/search.md`), so a run there is
lost at every restart. Leave Windows out or solve that first. The sweep that a
search does and _Re-index This Room_ stay until this is seen working.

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

## 4. Show the reason for a removal

**What changes for the user:** "This message was removed: spam" where a reason
was given. Both applications can already send one, and neither shows it.

**What the SDK has:** `EventTimelineItem::redaction_reason()`.

The reason is text somebody else wrote. Draw it as plain text and limit its
length.

## 5. Block invites

**What changes for the user:** one switch in the account's privacy settings that
refuses every invitation. Today one can only ignore people one at a time.

**What the SDK has:** `Account::set_invite_permission_config()` and the calls to
read and observe it. The homeserver does the refusing, so the switch should only
appear where the homeserver supports it (MSC4380, accepted and in version 1.19
of the specification). Blocking only people one shares no private room with is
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

## 8. Sign in with a QR code

**What changes for the user:** sign in on a new device by scanning a code from
one that is already signed in, with encryption set up in the same step.

**Status:** MSC4108, the sign-in itself, is still a **PROPOSAL**, in its final
comment period and headed for acceptance. MSC4388, the secure channel it uses,
is accepted. The SDK has the second behind the `unstable-msc4388` feature.

**What the SDK has:** the sign-in was there before; new are
`OAuth::check_qr_login_support()` and `check_qr_grant_login_support()`, which
tell whether to offer it at all.

It works only on a homeserver that signs in through OAuth 2.0 and supports the
rendezvous the two devices meet at. **Find out whether ours does before
anything else**; if not, this is not worth building.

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
