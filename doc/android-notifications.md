# Message notifications on Android — downstream implementation notes

This file is the ledger for how the Kotlin application (`android-kotlin/`)
announces messages in the shade: one notification per room, carrying only the
newest message, with the rest of the unread counted above it. It covers what
was built, why, where it lives and what to check when rebasing. The GTK
application's notifications — one plain notification per message, no buttons —
are `src/` and are not described here; `doc/notifications.md` is the push
rules, which decide _whether_ the server counts a message, not how either
application shows it. See `fork.md` for why none of this goes upstream.

**Status: built on 15 October 2026 and never put in front of a device.** Not
the emulator, not the Pixel. What exists is the code read twice and a host
check of the core; no APK built from it had been produced on this machine when
this was written. The sync half — the sidebar's counts reaching the shade — can be
exercised on the emulator against `testing/local-homeserver.sh`. The push half
cannot: the emulator has no UnifiedPush distributor, so everything below that
starts in `Push.kt` waits for the Pixel with ntfy. The checks are in
`doc/eyeball-android.md` under the section dated 15 October 2026, written as
what to do and what to expect.

**Reworked on 22 December 2026 for delivery while the phone sleeps, and
that work has not been on a device either.** It compiles; nothing more is
claimed. No part of it has run on a phone, with or without ntfy, and the
emulator was deliberately not used. "Delivery while the phone sleeps" below
is the design, and its last subsection is the list of what nobody has seen.

**Made to notify for every account on 22 December 2026**, the way the GTK
application does. That is "Every account notifies" below, which also says
what of it was run on the emulator — the sync half, all of it — and what of
the push half was run without a distributor.

## The complaint

In the user's words, on 15 October 2026: swiping notifications away without
reading them meant the next notification showed the old messages before the
new ones; they wanted only the most recent message, with "…3 more" or similar
above it, the latest always in focus, "like any other messaging app".

The shape that produced it was the one built on 4 September: a
`Notification.MessagingStyle` per room that accumulated, each post reading the
shade's messages back out of `EXTRA_MESSAGES` and adding one, up to
twenty-five, oldest first. That shape was the visible half. The swiped
messages coming back was not a presentation problem at all, and there were two
causes under it.

## The two root causes

**Two announcers, one bookkeeping.** Messages reach the shade from two places.
`Notifier.update` mirrors the server's per-room notification counts on every
room-list update, posting the room's latest message when the count rises;
`Push.kt` posts from a UnifiedPush delivery while the app sleeps. The push
service posted and recorded nothing. When the user swiped its notification
away and the sync later caught up — the next push waking the process, or the
app being opened — `Notifier.update` saw a count above the last one it had
announced and posted the room's latest body, which was the very message the
user had just swiped. The next real message then arrived underneath it. That
is the "old before new". The sync path also only knew the latest _body_, not
which event it was, so it had nothing to tell "already shown" from "new"
except the text-and-sender of the newest entry still in the shade — which a
swipe removes.

**The account key was empty at startup.** The bookkeeping was keyed
`"$accountKey|$roomId"`, and `Notifier.accountKey` was set only by
`CommuneState.refreshAccounts()`, which runs on login, logout and the account
switcher, not at launch. So the record lived under two key families, `""` and
the session's, and every switch between them read "known" as zero and
re-announced the latest body of every unread room.

## The design

**One record, keyed by event, consulted by both sources.** `AnnouncedMessages`
in `MessageNotifications.kt` is that record, and its `claim()` is the only
place the rule lives: a message is announced if and only if its event ID has
not been seen for the room **and** its timestamp is not more than a minute
(`SKEW_MS`) behind the newest message already announced there. Claiming
records the ID and moves the timestamp in the same synchronised step, because
the two sources run on different threads. Within the minute the event ID alone
decides, which is the whole of the rule in Element X and Signal; the timestamp
is only there to drop a genuinely stale preview — a room list restored from
the store that still names a latest message from before the shade moved on —
since the badge already counts it and the newest message is what the user
asked to have in focus. The minute is for clocks: the timestamp is the origin
server's, and in a federated room two servers stamp within seconds of each
other, so a strict order would have counted a message from the slower server
in the badge and never shown it. The order the first draft of this had was
strict, and that consequence is why it is not.

The record lives in the existing `"notified"` SharedPreferences file, under
`"$account|$roomId|ts"`, `"$account|$roomId|ids"` (the last fifty event IDs,
newline-joined; older ones are caught by the timestamp) and
`"$account|$roomId|known"`. The keys of the bookkeeping it replaced have no
field suffix, cannot collide with these, and are left lying there harmlessly
rather than migrated.

**A swipe needs no bookkeeping.** Everything posted was claimed before it was
posted, so what the user dismissed is already in the record and cannot be
raised again. That is why there is no `deleteIntent`: the fix for the
complaint is that the swipe is never the thing being remembered.

**The account is asked for, not remembered.** Both callers take
`app.sessionUserId()` at the moment they need it — `Notifier.update` at the
top of each pass, the push thread after its fetch, which is what waits for the
session to exist. `Notifier.accountKey` and the line in `refreshAccounts()`
that set it are gone. An account switch needs nothing cleared: the keys simply
differ. _Since 22 December 2026 the account arrives with the rooms, or with
the push, because every account is mirrored and not only the active one;
`AnnouncedMessages.account()` is left for a push that names none._

**The shade shows the newest message only.** `postRoomMessage` still builds a
`MessagingStyle` — the platform's conversation shape, with the avatar, the
sender, the group title and the lock-screen stand-in exactly as before — but
with one message in it. The rest is a count in the conversation title, "4
unread" in a direct chat (the platform names the sender on the message line,
and with the name in the title too the bundled row read "bob · 2 more: bob
r2 m3"), "weekend plans (4 unread)" in a room, and the plain name when there
is no rest. The figure is the whole unread count, capped at "99+" like the
room list's badge. Until 22 December 2026 it was the count less one, as
"weekend plans · 3 more", and the collapsed row made "Dev Chat · 234 more:
Bob Fischer" of that, which read as 234 more people of that name. The subtext
was the first place the count went,
and the emulator showed why it cannot be: once Android bundles two of the
application's notifications into a group — two rooms notifying at once is
enough — each child's header shows only its time and the subtext is gone,
while the conversation title is drawn in every state the shade has. With the
server's
count known, "more" is the count less one and the badge (`setNumber`) is the
count. The push service does not know the count, so with `count` null "more"
is the figure already in the shade plus one — read back from the
notification's own extras under `io.github.steeb_k.commune.MORE` — or zero
when the shade holds nothing for the room, and the badge stays as the shade
had it; the next sync replaces both with the server's. The collapsed text
stays "Sender: text" in a group room and "text" in a direct one; Mark as
Read, `VISIBILITY_PRIVATE` with its public version, auto-cancel, the category
and the per-room content intent are unchanged. `MAX_MESSAGES` and the
`EXTRA_MESSAGES` read-back are gone, and with them the text-and-sender dedup.
`postLock` stays: two sources still race on the read-back of "more".

**The sync path's three cases.** For a room with a count above zero that is
not the visible room, not the call room, and with notifications on,
`Notifier.update` does one of three things. A readable latest message from
someone else that `claim()` accepts is posted, its sender named through
`senderPerson` off the main thread as before, and `known` set to the count. A
readable latest message already announced raises nothing: if the room's
notification is still in the shade, `refreshRoomCount` brings its "more" and
badge in line with the server, and if it was swiped away nothing happens at
all — that branch is the whole of the fix. A room with no readable latest
message falls back on the count: only a count above `known` posts the generic
"N new messages" line, with the room as the speaker. That line is flagged
`summary` (`io.github.steeb_k.commune.SUMMARY` in the extras) and gets no
"more", since "2 more" above "3 new messages" would count the same messages
twice. It is also not in the conversation shape: with the room as the speaker
that shape read "Invite Room: Invite Room: 5 new messages" on the emulator,
and a plain title and line say it once.

`refreshRoomCount` rebuilds the active notification with
`Notification.Builder.recoverBuilder`, changing only the conversation title
of the recovered style, the number and the extra, and sets `setOnlyAlertOnce`
so the correction does not sound
again. It returns early when nothing would change.

**Clearing.** When the sync sees a room's count at zero, or the room becomes
the visible one, or is the call room, the room's
record is forgotten and its notification canceled; with the account's
notifications off the notification is canceled and the record kept up to
date instead ("The account's own switch" below). Mark as Read cancels and
marks the room read; the count reaching zero on the next sync is what forgets
the record. If that request fails the record stays, the room stays unread, and
the message the user dismissed with the button still does not return — the
next new message does. A push whose unread count is zero cancels the room's
notification but leaves the record to the sync.

**The push path fetches every message.** `Push.kt` used to post plain rooms
straight from the gateway payload and fetch only when the payload had no body
or was `m.room.encrypted`. It now goes through
`app.fetchPushedNotification(roomId, eventId)` for every message push, as
Element X does, because the fetched event is what has an `origin_server_ts` for
the rule to order by, and it names the sender and the room the way the sidebar
does. The payload is the fallback when the fetch fails, is slow, or cannot be
expected to run at all — "Delivery while the phone sleeps" below says when
each happens: its body (or "New message" when it has none) is claimed under
the payload's event ID stamped with `System.currentTimeMillis()`, so a later
sync preview of the same message is older and stays quiet. The behaviors that were already
there are kept: an
unread count of zero clears, a push with no event is badge synchronisation and
only holds the CPU for the sync, `m.call.*` pushes are ignored (the fetch also
returns nothing for a call invite), our own message from another device is
dropped, and an emote is spoken by the room rather than named twice. The
payload format stays full — that settlement in `doc/track3-convergence.md`
still holds, for a smaller reason: the payload is now the fallback and the
call filter rather than the source.

## Delivery while the phone sleeps — 22 December 2026

The owner's report: on a real phone with ntfy, sometimes no notification
arrives until the app is opened after waking the phone. It could not be
reproduced on the emulator, which has no distributor, so what follows came
from reading the code against the UnifiedPush connector (3.3.5, read from its
bytecode and its documentation) and against what Android does to a sleeping
application. Four things were wrong, and any one of them produces the report.

**What the connector does and does not do.** Its broadcast receiver takes a
ten-second wake lock, binds `Push`, calls `onMessage`, and releases the lock
as soon as the callback returns; the binding is dropped about five seconds
later. Nothing of the connector's covers work that outlives the callback.
After that the process is a cached one, which Android freezes after roughly
ten seconds, and in Doze an application that is not exempt from battery
optimization has no network and has its wake locks ignored.

**1. Nothing kept the fetch alive.** `onMessage` started a bare thread and
returned. `handlePush` (the old `postFromPayload`) now takes a partial wake
lock, `commune:push-message`, before the thread starts and releases it when
the notification is posted, with a 45-second ceiling — the core's own bounds
on the fetch (eight seconds for the sessions, twenty-five for the request)
and room to post. `holdAwake` in `Push.kt` is the one helper; the badge push,
the pusher update and the Reply button use it too. A foreground service was
not used: an application in the background may not start one unless it is
battery-exempt, so it could not be the mechanism for everybody, and a wake
lock needs no notification of its own. An expedited WorkManager job was not
used because the application does not have WorkManager, and a job is no more
exempt from Doze than a wake lock is. What a wake lock cannot do is stop the
freezer or work in Doze, which is what 2 and 4 are for.

**2. A fetch that failed, or hung, was silence.** Two faults, one on each
side of the FFI. In the core, `fetch_pushed_event` returned `None` both for
"nothing to show" and for "the request failed" or "timed out", so the
fallback in `Push.kt` — written for an exception — could never run: a phone
with no network swallowed the push. It now returns
`Result<Option<PushedNotification>, PushedFetchError>` (`NotReady`, `Fetch`,
`TimedOut`), `fetch_pushed_notification` in the facade returns
`Result<Option<FfiPushedNotification>, CoreError>`, and the bindings were
regenerated. On the Kotlin side nothing was posted until the fetch returned,
however long that took.

The rule now, in `PushedMessage`:

* The fetch is given `FALLBACK_AFTER_MS`, six seconds — inside the ten or so
  a process woken for a push is left running. If it has not answered, the
  payload is announced as a **stand-in** and the fetch carries on behind it.
* If the phone is dozing and Commune is not battery-exempt (`dozing()`:
  `isDeviceIdleMode` or `isDeviceLightIdleMode`, and not
  `isIgnoringBatteryOptimizations`), the stand-in is posted **inside
  `onMessage`, before it returns**, because after it the CPU owes the process
  nothing. The fetch is still started; it completes whenever the process
  next runs.
* When the fetch lands on a stand-in: real words replace it with
  `setOnlyAlertOnce`, so there is no second sound, and only if the stand-in
  is still in the shade (`replaceFallback` checks the
  `io.github.steeb_k.commune.FALLBACK_FOR` extra) — one the user swiped
  stays swiped. A fetch that says the event is nothing to show — filtered by
  the push rules, redacted, a call, our own — takes the stand-in down
  (`withdrawFallback`), again only if it is still that stand-in.
* A fetch that fails outright announces from the payload at once, as before.

**The trade-off.** The alternative was to post from the payload immediately,
always, and replace. It is the fastest and the most robust, and it was not
chosen as the general rule because the homeserver cannot evaluate the push
rules for an encrypted room: it pushes every encrypted message, and the
device is the one that decides, after decrypting, that a room set to mentions
only has nothing to say. Posting first would sound and slide down "New
message" for every one of those and then take it away. Waiting six seconds
keeps the suppression exact in the ordinary case — own message, filtered,
redacted and call never reach the shade — and pays for it with a late
notification only when the fetch is slow. Where waiting cannot work at all,
in Doze without the exemption, the choice flips: a notification that may
turn out to be a filtered one, and is then withdrawn when the process next
runs, was judged better than no notification until the phone is picked up.
The stand-in cannot be more than "New message" for an encrypted room; that
is all the payload holds.

De-duplication is unchanged in kind: the stand-in claims the event in
`AnnouncedMessages` before it is posted, so the sync cannot raise the same
event, and the replacement posts without claiming. Two things were added to
make that hold. `AnnouncedMessages.account()` remembers the last session's
user ID, because a stand-in can now be claimed before any session is
restored, and a claim under an empty account is one the sync would not find.
And when the sync sees an event already claimed whose stand-in is still in
the shade, it puts the readable body in (`Notifier.post(replacing =)`), so
"New message" does not outlive a sync that knows better.

**3. A new endpoint never reached the homeserver.** `PushManager.onEndpoint`
was assigned only by the onboarding page's Connect, so in every later
process `Push.onNewEndpoint` saved the endpoint and told nobody: the
homeserver kept pushing to the old one. Registration was also never renewed,
which the connector's documentation asks for "from time to time, like every
time the application starts". Now:

* `PushManager` keeps three values in the `push` preferences: `endpoint`
  (what the distributor last said), `registered` (what the homeserver was
  last successfully pointed at) and `stale` (endpoints once registered and
  since replaced, at most four). **The "pusher needs update" flag is
  `endpoint != registered || stale is not empty`** — it is derived, so it
  cannot be forgotten, and it is written with `commit()` because the process
  may be gone a moment later.
* `PushManager.reconcile` does the work off the main thread under a wake
  lock: waits up to eight seconds for a session, `setPushGateway` for the
  current endpoint, then `removePushGateway` for each stale one — in that
  order, so there is no moment with no pusher. It runs when an endpoint
  arrives (in the service, with no UI) and from the room-list listener in
  `CommuneState.kt`, whose delivery is the proof a session is up; that
  second call is what finishes the job in a later process. Unforced it tries
  at most once a minute. An installation from before this has no
  `registered`, so its first start re-registers the endpoint it has, which
  the core's `set_push_gateway` turns into no request at all when the pusher
  is already there.
* `PushManager.onProcessStart`, from `CommuneApplication.onCreate`, calls
  `UnifiedPush.register()` when the mode is UnifiedPush. If the saved
  distributor is no longer installed it does what `onUnregistered` does:
  the endpoint goes to `stale`, the mode becomes the sync, and the activity
  starts `SyncService` as it does for that mode.
* The onboarding page listens through `PushManager.onRegistered` for how it
  went; it no longer does the registering.
* `Push.onUnregistered` called `SyncService.start` from the background,
  which Android 12 and later refuse with an exception. It is caught; the
  activity starts the service when it is next created.

**4. Nobody was asked about battery optimization.** This is not a nicety:
with ntfy restricted the push does not reach the phone, and with Commune
restricted a push that arrives in Doze can only ever be the stand-in.
`ui/PushBattery.kt` is a page with one card for Commune — an Allow button
that raises the system's own dialog
(`ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, hence the new
`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` permission) — and, in UnifiedPush
mode, one for the distributor, named by its label, with a button to its
system settings page, since no application can ask on another's behalf.
Each card says what the system reports and loses its button once allowed.

It is not a nag. It appears once, by itself, after a delivery method is
chosen while something is still restricted — and once for an installation
that chose before this existed — and "Not now" is an answer
(`battery_prompt_seen`). It is drawn by `PushOnboardingScreen`, which is the
notification-method page: `MainActivity` shows that page while the mode is
unset **or** `state.pushBatteryPrompt` is set, and the page draws
`PushBatteryPage` once a mode is chosen. Because reopening the method page
from Settings disconnects UnifiedPush first, there is deliberately a second
way in that does not: `CommuneState.showPushBatteryPrompt()`, and
`PushBatteryRows(pushMode)` is the same content as a composable for a
settings page to embed. **Neither is wired into `ui/SettingsScreen.kt`
yet** — that file was being restructured by other work when this was
written — so until one is, a user who answered "Not now" has no way back to
the page.

### In the foreground

Heads-up notifications slid down over the application while it was in use,
including for the room on screen, and the same count line sounded again
minutes later. Three causes.

* **The push path did not know what was on screen.** Only `Notifier` did.
  `AppForeground` in `MessageNotifications.kt` now holds the visible room
  (mirrored by `Notifier.visibleRoomId`'s setter), whether any activity is
  started (activity lifecycle callbacks in `CommuneApplication`), and the
  account's notification switch; `handlePush` returns early for the visible
  room, and for an account with notifications off.
* **Nothing was ever quiet.** Whether a notification may interrupt is its
  channel's importance, not the notification's, so there is a second
  channel, `messages_quiet` — "Messages while Commune is open", low
  importance. `postRoomMessage` uses it whenever an activity is started:
  counted in the shade and on the badge, no sound, no heads-up. An update
  keeps the channel the news arrived on.
* **The sync overwrote a push with a count.** A push announced "bob: hello";
  the next room list, not yet able to read that event, saw a count above
  the one it knew and posted "1 new message" over it, with a sound, for the
  same hello. `Notifier.update` now treats a latest event that
  `AnnouncedMessages.announced` already knows, or that is our own, as not
  news; where the shade holds a real message it keeps its words and takes
  the new figure; and a count line that is still showing is corrected with
  `update = true`, which is `setOnlyAlertOnce` and no change to "more".

The cost of the last one is stated plainly: in a room whose messages the
sync cannot read, a second and third message no longer sound while the first
count line is still in the shade. With UnifiedPush each of them is announced
by its own push; with the background sync alone they are a silent change of
figure.

### Reply

The facade already allowed it: `send_message(room_id, body, mentions,
emoticons)` needs a ready session and nothing from the UI, the same shape
`mark_room_read` has. `ReplyReceiver` takes the `RemoteInput` text, waits up
to eight seconds for a session in a process the tap started, sends it as
Markdown through the same call the composer uses, takes the notification
down, and marks the room read. A reply that fails puts "Reply to _room_ not
sent" with the typed words in the notification's place. The action is first,
Mark as read second, and an invitation has no Reply. The broadcast is let go
after eight seconds whatever happens — the system allows about ten — and a
wake lock carries the rest.

### What has never been seen

All of it. Specifically, and none of this is a formality:

* Whether a partial wake lock held by a battery-exempt Commune really keeps
  the fetch running through Doze on the Pixel, and whether six seconds is
  the right side of the freezer on that phone. Both numbers are from
  documentation and AOSP defaults, not from a measurement.
* Whether `isDeviceIdleMode` is true at the moment ntfy delivers in Doze, or
  whether ntfy's own delivery happens in a maintenance window in which it
  reads false — in which case the six-second path runs instead, which is
  also fine if the process gets six seconds, and not if it does not.
* That ntfy answers `register()` on every start with the same endpoint and
  no other side effect, and what it does when it genuinely rotates one.
* That `PowerManager.isIgnoringBatteryOptimizations` answers truthfully for
  another package. If the platform filters it, the distributor's card always
  says restricted and always shows its button; it does no harm, and the page
  is still shown only once.
* The stand-in being replaced in place without a second sound, and withdrawn
  for a filtered event.
* The quiet channel: that a low-importance channel shows no heads-up on the
  owner's Android version, and that moving one notification ID between two
  channels behaves as an update.
* Reply from a process the tap itself started.
* An existing installation's first start: one silent re-registration, and
  the battery page once.

`doc/eyeball-android.md`, the section dated 22 December 2026, is these as
steps, with the `adb shell dumpsys deviceidle` commands.

## Where it lives

| What | Where |
|---|---|
| The rule and the record | `MessageNotifications.kt`: `AnnouncedMessages.claim`, `known`/`setKnown`, `forget` |
| Posting the one-message notification | `MessageNotifications.kt`: `postRoomMessage` (`count: Int?`, `timestamp`, `summary`), `moreText`, the `EXTRA_MORE` and `EXTRA_SUMMARY` keys |
| Correcting the count in place | `MessageNotifications.kt`: `refreshRoomCount` |
| Mark as Read | `MessageNotifications.kt`: `MarkReadReceiver`, unchanged |
| The sync source | `Notifier.kt`: `Notifier.update`, called from the room-list listener in `CommuneState.kt` (`notifier.update(rooms)`); `Notifier.post` names the sender off the main thread |
| The push source | `Push.kt`: `handlePush` (was `postFromPayload`), `PushedMessage` (`postFallback`, `conclude`), `dozing`, `holdAwake`, `pushedSentence` |
| The stand-in | `MessageNotifications.kt`: `postRoomMessage(fallbackFor =, update =)`, `fallbackShownFor`, `replaceFallback`, `withdrawFallback` |
| What is on screen | `MessageNotifications.kt`: `AppForeground`; fed by `CommuneApplication.watchForeground` and the setters of `Notifier.visibleRoomId` and `Notifier.enabled` |
| The two channels | `MessageNotifications.kt`: `createMessageChannels`, `MESSAGES_CHANNEL_ID`, `QUIET_MESSAGES_CHANNEL_ID`, `isMessageChannel` |
| Reply | `MessageNotifications.kt`: `ReplyReceiver`, `postReplyFailed`, `cancelReplied`; declared in the manifest |
| Every account's rooms | `commune-core/src/facade.rs`: `AccountRoomsListener`, `set_account_rooms_listener`, `push_account_rooms`; `CommuneState.kt`: `accountRoomsListener`; `Notifier.kt`: `update(account, enabled, rooms)`, `setEnabled`, `accountGone` |
| A notification's account | `MessageNotifications.kt`: the tag, `roomNotificationId`, `requestCode`, `accountLabel`, `conversationTitle`, `roomOnScreen`, `awaitAccount`, `AppForeground.disabledAccounts`, `AnnouncedMessages.forgetAccount` |
| Acting as an account | `facade.rs`: `mark_room_read_as`, `send_message_as`, `room_member_as`, `get_avatar_as`, `set_push_gateway_as`, `remove_push_gateway_as`, `session_of`, `room_of`; `FfiSessionInfo::display_name` |
| A tap going to its account | `CommuneState.kt`: `openRoomById(roomId, account)`, `pendingNotification`, `sessionsRestored`; `facade.rs`: `wait_for_ready_session`; `session_list.rs`: `is_active_loading` |
| Whose push it is | `commune-core/src/session/notifications/mod.rs`: `PUSHER_USER_ID_KEY`, `append` in `set_push_gateway`; `pushed.rs`: `fetch_pushed_event(…, user_id)`, `PushedNotification::user_id`; `Push.kt`: `handlePush`, `PushedMessage.fallbackAccount` |
| A pusher per account | `Push.kt`: `registered_for`, `unregistered`, `readyAccounts`, `accountLeft`, `removePushers`, `reconcileOnce` |
| The endpoint and the pusher | `Push.kt`: `PushManager.endpointChanged`, `distributorLost`, `reconcile`, `onProcessStart`; called from `Push`, `CommuneApplication.onCreate` and the room-list listener in `CommuneState.kt` |
| The battery page | `ui/PushBattery.kt`: `PushBatteryPage`, `PushBatteryRows`; `PushManager.batteryExempt`, `batteryPromptDue`; `CommuneState.pushBatteryPrompt`, `showPushBatteryPrompt`, `dismissPushBatteryPrompt`; the condition in `MainActivity.kt` |
| Failed against nothing-to-show | `commune-core/src/session/notifications/pushed.rs`: `PushedFetchError`; `facade.rs`: `fetch_pushed_notification` returns a `Result` |
| The account key | `AnnouncedMessages.account()`: `app.sessionUserId()`, the facade's `session_user_id`, or the last one seen while the sessions restore; `Notifier.accountKey` removed, and its assignment in `CommuneState.refreshAccounts()` |
| The event's identity and order | `commune-core/src/facade.rs`: `FfiRoom::latest_event_id` (`Option<String>`) and `FfiRoom::latest_event_timestamp` (`u64`, ms, 0 when none), filled from `LatestPreview`'s new `event_id` and `timestamp`, which `latest_preview` takes from the same `Remote` event it already read the body from |
| The bindings | `android-kotlin/app/src/main/java/io/github/steeb_k/commune/core/commune_core.kt`: `FfiRoom.latestEventId` and `latestEventTimestamp` (a `ULong`; `Notifier` calls `toLong()`) |

The bindings are generated, never edited by hand: step 3 of "Building" in
`android-kotlin/README.md`, the same way `5b870043` did it, from a host build
of the crate. This regeneration also moved the API checksum of
`set_update_feed` — the committed bindings had drifted from a doc-comment
change in the facade since the last regeneration — which is harmless, and is
the generator being right.

## What was not done

No `deleteIntent`, by design (above). No conversation shortcut. No short
foreground service around the fetch, which is what would keep a
battery-exempt Commune out of the freezer for the whole of a slow fetch
rather than its first seconds; the stand-in covers the gap, and it is the
next thing to build if the Pixel shows "New message" more often than words.
No row in Settings for the battery page (above). No group summary
notification across rooms or per account: each room is its own notification,
and the system bundles them as it likes. Calls and verification requests are
still the active account's alone — `watchCalls()` and `watchVerifications()`
follow the session on screen, and making every account ring is its own piece
of work. The "more" on the push path is an estimate until the
next sync; it is not the server's figure.

**A known race, left unguarded.** `claim()` and `postRoomMessage` are each
atomic but not together. If the sync and the push claim two _different_
messages for the same room at nearly the same moment, the one claimed first
can be posted second, and the shade then shows the older message until the
next one arrives. The cost is a briefly stale line, never a message raised
twice, and holding one lock across the sender lookup — which may fetch an
avatar — was judged worse.

**What the minute's allowance still leaves.** A sync whose room list lags by
less than a minute behind a push — a response generated before the pushed
message existed, delivered after it — posts the older message as the newest,
and the shade says so until the next message. Clocks more than a minute apart,
between two homeservers or between the phone and the server when the push
fallback stamps with the phone's clock, still drop real messages as stale.
Both are the rule doing what it says, written down so that nobody mistakes
them for a fresh bug; the first was judged the rarer and the cheaper of the
two.

## Two messages of one sync

Seen by the tester of 23 December 2026 in 2 of about 20 bursts: the
notification counted both messages and showed the words of the older one. Each
is posted from a thread of its own, and the older could come last.
`postRoomMessage()` now remembers the message it last raised for a room: an
older one arriving within five seconds only adds its thread and the count,
without a sound. After those five seconds an older time stamp is a message
delayed on another server, which is news.

The same tester found Mark as read leaving one of two threads unread, 2 times
in 7. The second post reads the first one's threads from the system's list of
active notifications, and that list follows a post some milliseconds later: it
was still empty, and only the last message's thread reached the button. For a
second after a post `activeRoomNotification()` now answers with what was
posted. Every post and cancel of a room's notification therefore goes through
`notifyRoom()` and `cancelRoomId()`.

That was only half of it: 8 of 13 rounds still failed. The room list's newest
message can be a reply in a thread, and when `Notifier.update()` announced it
before `announce()` did, it did not say so. The core's `LatestMessage` now has
the root of the thread, `FfiRoom` carries it as `latest_event_thread_root`, and
both ways of announcing hand it over. A tap on such a notification opens the
thread for the same reason.

## Rebase guide

None of this touches a file upstream Fractal has: the Kotlin application and
`commune-core` are the fork's own, so a Fractal release cannot conflict with
it. What can break it is the core moving underneath. If `LatestEventValue`
changes shape in a `matrix-sdk` bump, `latest_preview` in `facade.rs` is where
the event ID and `origin_server_ts` come from, and both must keep coming from
the same event as the body — an ID from one event and a body from another
would announce the wrong message under the right key. Any change to `FfiRoom`
means regenerating the Kotlin bindings in the same commit. `PUSHER_USER_ID_KEY`
is written twice, in the core and in `Push.kt`, and the two must agree: a
pusher registered under one name and read under another makes every push
anonymous again, and the second account in a shared room silent.
`set_push_gateway` must keep `append: true`. `fetch_pushed_notification` must keep
telling a failure from nothing to show
— an `Err` and an `Ok(None)` — because the Kotlin fallback hangs on exactly
that difference; folding them back into one `None` brings the swallowed push
back with no test to notice. If the push format
is ever narrowed to `event_id_only`, read the section of
`doc/track3-convergence.md` on `set_push_gateway` first: the fetch now carries
every notification, but the payload is still the fallback and the call filter.
And if someone reintroduces accumulation, it has to go through
`AnnouncedMessages` too, or the swiped messages come back exactly as before.

## A new account's first minute

A new login's first sync delivers every room with the unread count the server
holds, and `Notifier.update()` took each for news: adding a second account put
"Family: 102 new messages" in the shade for a backlog months old.
`AnnouncedMessages.settling()` is true for sixty seconds after
`beginSettling()`, which `CommuneState.finishLogin()` calls, and for those
seconds the notifier claims each room's latest event and records its count
without posting. An account the bookkeeping first hears of without a login —
one in use before this was kept — is settled already if it has any entry, so
an upgrade swallows nothing. A message that really does arrive in that minute
was not announced either, until 23 December 2026: see "What a sync says
notifies" below.

An invitation in that minute was still lost after that (finding C4 of the
third pass): it carries no time to tell backlog from news by, so
`Notifier.announce()` dropped every invitation while `settling()` held. The
core now says which is which — `FfiSyncNotification.backlog`, below — and
the clock is no longer asked about invitations at all.

## Every account notifies — 22 December 2026

The user asked how notifications work with several accounts on the desktop
and said to do the same on both. The GTK application gives every session a
notifications object of its own and every session syncs, so every account
notifies; a notification's ID is `{session}//{room}`, its action names the
session, and activating it switches the window to that session before the
room opens. A notification is withheld only when the window is active,
showing that session and showing that room. Android had none of it: the
notifier was fed by the room-list listener, which follows the account on
screen, so every other account was silent until switched to.

**Nothing had to be made to sync.** `SessionList::restore_sessions()`
prepares every stored session and each runs its own sync loop whichever is
active; the facade simply never showed anybody the other accounts' rooms.

**The feed.** `set_account_rooms_listener` in the facade takes an
`AccountRoomsListener` and runs one room-list pump per ready session —
`push_room_updates`, the same one `set_room_list_listener` runs — each
calling `on_update(session_id, user_id, notifications_enabled, rooms)`. It
watches the session list, so an account that signs in later gets a pump and
one that leaves has its pump stopped and `on_gone(session_id, user_id)`
called; it is armed once, in `CommuneState`'s `init`, and never again. A
listener over all sessions was chosen over a subscription per session
because the embedder would otherwise have to follow the session list itself
to know what to subscribe to, which is the core's knowledge. The setting
rides along because it is per session and the notifier is no longer looking
at "the" session's.

**Identity is the pair of account and room.** The account is the Matrix
user ID, because that is what `AnnouncedMessages` was already keyed by and
what a push can carry (below); the session ID is looked up from it only at
the moment the window has to switch. A room's notification is posted with
the user ID as its **tag** and `roomId.hashCode()` as its ID as before, so
"this account's notifications" is a filter on the tag, and one room in two
accounts is two notifications. The pending intents take
`"$account|$roomId".hashCode()` as their request code: two intents that
differ only in extras are one intent to the system, and the second account's
notification would have opened the first's. `postRoomMessage`,
`refreshRoomCount`, `replaceFallback`, `withdrawFallback`,
`fallbackShownFor`, `summaryShownFor` and `postReplyFailed` all take the
account. The record, the counts and the quiet first minute were per account
already and needed nothing.

A notification posted by a build from before this has no tag, and nothing
here would take it down. Nothing has to: installing an update clears the
application's notifications — seen on the emulator, where the old build's
"Bob Only (2 unread)" was gone the moment the new one was installed — so
the two never meet. The receivers still accept an intent with no account
and act as the active session, which costs two lines.

**Which account, in the title.** With one account signed in nothing is
added and nothing looks different. With more, `accountLabel()` gives the
account's display name — what the GTK application passes on its Android
build — or the Matrix ID when it has none yet or two accounts here share a
name, and the conversation title becomes "For Bob Fischer · Dev Chat (4
unread)"; in a direct chat "For Bob Fischer · 4 unread", or "For Bob
Fischer" alone. A count line's plain title is "For Bob Fischer · Dev Chat".
The title is where it goes for the reason the unread count is there and not
in the subtext (above): it is the one line the shade draws in every state,
and a bundled child loses its subtext. It goes in front because a title too
long for its row loses its end, and the account is the only thing telling
two notifications for one room apart. It says "For" because a bare name in
a messaging notification reads as the sender. The room name and the label
are also kept in the extras (`ROOM_NAME`, `ACCOUNT_LABEL`), since
`refreshRoomCount` rebuilds the title and can no longer take the room's name
from the title it is replacing.

**A tap goes to the account.** The content intent carries `account` beside
`room_id`, and `CommuneState.openRoomById(roomId, account)` calls
`switchAccount()` first when the account is not the one on screen. A tap
that starts the process arrives before the stored sessions have been read,
so it is kept (`pendingNotification`) and acted on when `restoreSessions()`
returns. An account that has since left the device opens nothing.
`wait_for_ready_session` in the facade had to change for this: it took the
first ready session while the chosen one was still restoring
(`SessionList::active_session()`'s fallback), so a listener armed in that
window followed the other account for good. It now waits while
`SessionList::is_active_loading()`.

**Reply and Mark as Read act as the account, and the window stays.** Their
intents carry `account`, and the receivers call `send_message_as(user_id,
room_id, body)` and `mark_room_read_as(user_id, room_id)`, which resolve the
session by user ID instead of asking for the active one. The sender's name
and picture come through `room_member_as` and `get_avatar_as` for the same
reason. `awaitAccount()` waits for that account's session in a process the
button started; Mark as Read used not to wait at all, and in such a process
did nothing.

**Suppression is the desktop's.** `roomOnScreen(app, account, roomId)` is
the one test, used by the sync source and the push source: the room is the
visible one **and** the account is the active session's. The same room in
another account notifies. The call room is treated the same way, since the
call handler follows the active session.

**The account's own switch.** `on_update` carries the session's
`notifications_enabled`, read when the snapshot was taken, so each account
is mirrored under its own setting; `AppForeground.disabledAccounts` is the
set the push source reads. Flipping the switch calls
`Notifier.setEnabled(account, enabled)`, which goes through what that
account last delivered again, so its notifications come down at once
without waiting for a sync. While the switch is off the account's rooms are
recorded the way a settling account's are — claimed, not announced —
instead of having their records dropped, which is what the single-account
code did: on the emulator, switching alice back on then put five rooms'
old messages in the shade at once. Now it announces what comes next.

**An account leaving.** `on_gone` reaches `Notifier.accountGone`, which
cancels the notifications tagged with the account, forgets its record
(`AnnouncedMessages.forgetAccount`) and drops it from the push bookkeeping
(`PushManager.accountLeft`). Whenever the number of accounts changes,
`relabelRoomNotifications` rebuilds the titles of what is already in the
shade, quietly: the last other account leaving takes "For …" off the
notifications that remain, and a second account arriving puts it on.
Because the record is forgotten, signing in to
the same account again is a first hearing and gets its quiet minute from
`settling()` whether or not `beginSettling()` won the race with the first
room list. `Notifier.update` ignores a list for an account the core no
longer lists, so one already on its way cannot put the notifications back.

### UnifiedPush with several accounts

The endpoint is the device's and stays single. What was missing is on the
homeserver side, and there were three things.

**One pusher per account.** Only the account on screen when the endpoint
was registered ever got a pusher. `PushManager` now keeps `registered_for`,
the user IDs that have one at `registered`, and the pusher needs work when
the endpoint differs from `registered` **or a ready account is missing from
`registered_for`** or `stale` is not empty. `reconcileOnce` calls
`set_push_gateway_as(user_id, …)` for each missing account and
`remove_push_gateway_as` on every ready account for each stale endpoint.
It runs from the all-accounts listener, so a login is picked up, and
`finishLogin()` forces it rather than waiting out the minute between
unforced attempts. Leaving UnifiedPush from Settings removes the pusher
from every account (`PushManager.removePushers`); a logout removes the
leaving account's, as it did.

**`append`.** `POST /pushers/set` without `append: true` tells the
homeserver to remove every other user's pusher with the same pushkey and
application ID, and the pushkey is the device's one endpoint — so on one
homeserver, registering the second account would have unregistered the
first. `Session::set_push_gateway` sets it.

**Whose push it is.** A gateway payload names the room and the event and
not the user, and one room in two accounts is pushed twice with nothing to
tell the pushes apart. The pusher's `data` now carries `commune_user_id`
(`PUSHER_USER_ID_KEY`), which a homeserver hands back under
`notification.devices[].data` with every push — in the `event_id_only`
format too, should the format ever be narrowed. `handlePush` reads it and
passes it to `fetch_pushed_notification(room_id, event_id, user_id)`, and
`fetch_pushed_event` then asks that account's session; the answer carries
`user_id`, which is what the notification is recorded and posted under. A
pusher that already exists without the key is registered again, which
replaces it. A push that names no account — from a pusher of before — is
answered by the first session that knows the room, as every push was, and a
stand-in that went up under the active account is moved if the room turns
out to be another's. An unread count of zero clears only that account's
notifications. A push for an account the device no longer has — a pusher
that outlived its logout — is answered "nothing to show" as soon as the
stored sessions have been read, instead of after the eight-second wait for
a session that cannot come.

### What a reply leaves behind

Found while checking Reply, and not about accounts: on Android 15 and later
the system keeps a notification that was replied from
(`FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY`) and ignores the application's
cancel while that flag is set, so after a reply had been sent and the room
marked read the notification stayed in the shade — on the emulator, API 36.
An update from the application clears the flag. `cancelReplied` in
`MessageNotifications.kt` therefore posts the notification once more as it
is, silently, waits 600 ms and cancels. The wait is fixed because nothing
can be watched: `getActiveNotifications` answers with the update while it
is still queued, and a cancel that arrives before the update is posted only
withdraws it — both were tried and seen to fail before this was.

### What was run, 22 December 2026

On the headless emulator (API 36), background-sync mode, against the
throwaway Synapse, signed in as alice and bob, who share "Dev Chat"; "Bob
Only" has bob and not alice.

* alice on screen, application in the background, a message to Bob Only:
  one notification, tag `@bob:localhost`, "For Bob Fischer · Bob Only (3
  unread)".
* Tapping it: the window went to bob's account and Bob Only opened — behind
  the "Verify This Session" page, which a switch to an unverified account
  raises every time and which is not this work's. The same intent starting
  the process from nothing also landed in bob's Bob Only.
* A message to Dev Chat: two notifications, tags `@alice:localhost` and
  `@bob:localhost`, "For alice · Dev Chat (99+ unread)" and "For Bob Fischer
  · Dev Chat (99+ unread)", both readable in the bundled row and in the
  expanded bundle.
* Mark as Read on bob's: bob's came down, alice's stayed, and on the server
  bob's read receipt was on the newest event and alice's was not.
* alice on screen with Dev Chat open, a message there: nothing for alice,
  and bob's notification arrived on the quiet channel.
* Reply typed into bob's notification while alice was on screen: the server
  has the message from `@bob:localhost`, the window stayed on alice's Dev
  Chat and showed it arrive from Bob Fischer, alice got a notification for
  it, and bob's came down.
* alice's switch off: her notification came down at once, bob's stayed and
  took the next message; back on: nothing old returned.
* Logging bob out: the window went to alice, bob's two notifications left
  the shade, alice's stayed and lost its "For alice", and the next message
  to Dev Chat was one notification with no account in its title — the
  shade as it was before any of this. A message to Bob Only raised nothing.
* Logging bob in again: nothing for his backlog, alice's notification in
  the shade gained "For alice", and a minute later bob notified again.
* With a made-up endpoint in place (below), the logout removed bob's
  pusher and left alice's, and the login registered one for bob beside it.

The UnifiedPush half has still never met a distributor. What was run of it
went through a receiver compiled in for the test and taken out again, which
handed `PushManager` a made-up endpoint and `handlePush` hand-written
gateway payloads:

* An endpoint arriving: `GET /pushers` then listed one pusher for alice and
  one for bob at it, each with its own `commune_user_id`. A second endpoint:
  both moved, and the first endpoint's two pushers were gone. The
  distributor "lost": both removed.
* Against the same Synapse with plain requests: without `append` the second
  user's registration deleted the first user's pusher; with it both stayed.
* `fetch_pushed_notification` for one event in Dev Chat answered as alice
  when asked for alice, as bob for bob, as the first session for no
  account, and "nothing to show" for an account not on the device.
* Two payloads for one event, one naming each account, for an event the
  sync had not announced: two notifications, one under each tag. With bob
  reading the room, the payload naming bob raised nothing and the one
  naming alice did. A payload with `unread: 0` naming bob took down bob's
  notification for the room and left alice's.

**Never run:** a real distributor, so whether ntfy relays `devices[].data`
untouched (its gateway forwards the request body, by its documentation);
two accounts on two different homeservers; the stand-in path with several
accounts (the application could not be cut off from the server on the
emulator — the sync won every race, so the stand-in was never what went
up); the pusher of an account whose session fails to restore, which a
replaced endpoint's clean-up cannot reach.

## From the review of 22 December 2026

An independent read of the notification code after the multi-account work.
What it found and what was done:

* **A zero count from before the push took the push's notification down.**
  `Notifier.update()` reads a count of zero as "read on every device" and
  cancels. A room-list snapshot older than the pushed message also says
  zero, and in a process a push started the first snapshot is exactly that:
  restored from the store, a second or three after the stand-in went up. The
  message then waited for a sync, which is to say for the phone to be picked
  up. `predatesAnnounced()` now leaves the notification alone when the
  room's latest event is not one that was announced and is stamped before
  the newest that was, for ten minutes at most. Not run: it needs a real
  push into a stopped process.
* **A fast clock muted a room.** `claim()` refuses anything stamped more than
  a minute before the newest announced message, and kept the newest as the
  maximum seen, so one message stamped five minutes ahead silenced five
  minutes of honest ones. The stored time is now never later than the
  phone's own. A phone whose own clock runs a minute fast still has the
  problem with its stand-ins.
* **The quiet minute was only a minute.** A first sync slower than that, or
  an encrypted room whose old messages become readable when the session is
  verified, announced the backlog after all. The login time is kept, and
  `beforeLogin()` records without announcing anything stamped before it.
  The minute now starts only from `beginSettling()`, which a login calls;
  it used to start for any account the bookkeeping had no entry for, which
  on an upgrade was an account with every room read.
* **A failed logout was taken for a logout.** `logout()` swallowed the error
  and went to the Welcome page with the session still syncing and notifying
  behind it. It now says "Could not log out" and stays, and the distributor
  is disconnected only after the logout has succeeded. Logging out with no
  connection is therefore not possible, as on the desktop.
* **Action intents told apart by a hash alone** now carry the account and
  room as data.

### The six hours

`SyncService` is a `dataSync` foreground service, and from Android 15 the
system allows one about six hours in twenty-four while the application is
in the background, then calls `onTimeout()` and fails a service that is
still running a few seconds later. There was no override. There is one now
and it stops the service, so the process is not killed for it — but
**background sync then stops until the application is opened again.** This
is from the platform's documentation as the reviewer remembered it, not
from a run, and it is the likeliest explanation on the list for
notifications that arrive only when the phone is picked up in
background-sync mode. The fix is a decision: another service type, or
UnifiedPush as the only supported way to be told while closed.

### Left as found

A push for a room the session does not know yet posts its stand-in at six
seconds and withdraws it at eight. A Connect that registers one account's
pusher and fails the other's leaves the first behind. `update()` asks the
system for the active notifications several times per unread room, on the
main thread. The `Push` service is exported and need not be. The pusher's
data carries the user ID through the push gateway.

## What a sync says notifies — 23 December 2026

Fixes from the second heavy-use pass. Four things were wrong, and they had
one cause between them: in background-sync mode the notifier had nothing to
go on but each room's unread count from the room list.

* A reply in a thread was announced, when it was at all, as a bare count: the
  room's latest event, which is where the words came from, is the latest of
  the room's own timeline, and a threaded reply is not in it.
* The core's `Room::notification_count()` is zero whenever the room's own
  timeline is read. The server's count is not — the core syncs without
  `unread_thread_notifications`, so the one number is the room's and its
  threads' together. Every sync that reported a read room therefore took the
  notification of a threaded reply down again and forgot its record, and the
  next start of the application announced the same replies, loudly.
* An invitation has no unread count, so it was never announced.
* A message that arrived in a new account's first minute was recorded as
  backlog with the rest and never announced.

The core now hands over what the homeserver's push rules said about each
event of a sync. `AccountRoomsListener` has a second method,
`on_notification(FfiSyncNotification)`: `watch_sync_notifications()` in the
facade registers the SDK's notification handler once for each session — the
same handler the desktop's `show_push` is fed by — and
`sync_notification()` builds the record: account, room, event ID, the thread
root when the event is a reply in a thread, the sender, the body as the push
path words it, the timestamp, and the server's count for the room at that
moment. Our own events, call invitations and events with no words are left
out there.

`Notifier.announce()` posts it. It refuses what `update()` refuses — an
account that is signed out or has notifications off, the room that is on
screen — and three things of its own: an event stamped before the account's
login (`AnnouncedMessages.beforeLogin`), an invitation that is part of a new
account's first sync, and a message in a room the server already counts as
read, which is a notification that another device answered while this one
was catching up. The event is claimed in `AnnouncedMessages` by its own ID,
so the count path and a push for the same event stay silent about it.
An invitation reads "Carol Nguyen invited you" and carries _Mark as read_
only, as the desktop's does.

`update()` is still what takes notifications down and what keeps the
"(N unread)" in a title right. What changed in it:

* It reads `FfiRoom.server_notification_count`, the server's own number, and
  no longer the core's, so a room with unread threads is not "read".
* A room at zero, or on screen, has its notification canceled and its record
  **kept**. Forgetting the record is what made every restart loud.
* What it posts for an event stamped more than a minute before the process
  started goes to the quiet channel. Nobody needs to hear at nine about a
  message from six that the phone already rang for.
* A bare "N new messages" waits two and a half seconds
  (`COUNT_LINE_WAIT_MS`) for `announce()` to bring the words.
* During a new account's first minute only the backlog is recorded; what
  arrives live in it is announced.

_Mark as read_ on the notification for a threaded reply sends the thread's
receipt as well as the room's (`mark_thread_read_as`, `doc/threads.md`).

The "For … ·" label named an account by its user ID until its profile had
loaded, which after a restart was every notification posted in the first
seconds. `AccountNames` (`MessageNotifications.kt`) keeps each account's
display name in the preferences and is what the label reads.

### An invitation in the first minute, and the tap on a thread reply

Two findings of the third pass, 23 December 2026.

**C4.** `FfiSyncNotification` gained `backlog`: whether the event came with
the first sync of a session that had never synced. `watch_sync_notifications()`
reads the state store for a sync token when it registers the handler
(`StateStoreDataKey::SyncToken`; the client's own `sync_token()` is not
public) and holds the session weakly; a notification is backlog when there
was no token and the session is not yet `SessionState::Ready`, which it
becomes in `handle_sync_response` — after the SDK has called the handler for
everything in that first response. `Notifier.announce()` drops an invitation
that is backlog and announces every other. A session restored with a token
has no backlog by this definition, on purpose: what its first sync of a run
brings arrived while the application was away, and an invitation among it is
news.

Messages still go by their time (`beforeLogin`), which also covers what the
flag cannot: an old message of an encrypted room that only becomes readable
later.

**C5.** The tap on a notification opened the room, where a reply in a thread
is not shown, and the thread stayed unread. The content intent now carries
`thread_root` — it was already on _Mark as read_'s — and
`CommuneState.openRoomById()` takes it and opens the thread over the room,
through the `restoreThread` that reopens a thread after the process was
killed. A process the tap started carries it in `pendingNotification` until
the sessions are restored. The intent is the newest message's: a room
notification that gathered a thread reply and then a message of the main
timeline opens the room.

### What a notification covered, and what became of it

Two findings of the fourth pass, 23 December 2026. Compiled and, in the core,
unit-tested; not seen on the emulator.

**_Mark as read_ reads every thread the notification announced.** A room has
one notification, showing its newest message, and the button knew that
message's thread alone. A thread reply followed by a message of the main
timeline therefore left the thread unread. The notification's extras now keep
the threads it announced replies in, each with its newest reply
(`EXTRA_THREAD_ROOTS`, `EXTRA_THREAD_EVENTS`), and hand them to the next
version of it. _Mark as read_ sends the room's receipt and one for each; one
that is refused does not stop the others. _Reply_ marks the room as read and
does the same. The push path did not know threads at all:
`FfiPushedNotification` gained `thread_root`. Not covered: a stand-in made
from the push payload that no fetch ever replaced, which has no thread to
name, and threads that were unread before the notification.

**A message that was edited or removed is not left standing.** The
notification keeps the ID of the event it shows (`EXTRA_EVENT_ID`), and with
each delivery of the room list `Notifier.recheck()` asks the core what became
of it (`notified_event_state()`, from the event cache; no request). Edited:
the new words go in. Removed: the notification becomes the count, "3 new
messages", since the older messages were not kept; with nothing else unread it
is taken down as before. Neither makes a sound. An edit counts when the SDK
takes it for valid, by the sender of the message. An emote keeps its old line.
The core delivers the list for every change in the stored events of a room
with something unread, which is what brings the look about for a thread reply.
A count line also follows the count now, where its text used to stay.

`server_notification_count` and the list's badge are the same figure since
the same day (`doc/android-rooms.md`).

### What was run, 23 December 2026

Emulator, two accounts, background sync, against the throwaway Synapse; the
names in parentheses are screenshots in the QA rig's `shots/`.

* carol replied in a thread of a room alice had read, with the application
  in the background: "For alice · P2 Probe: Carol Nguyen — f23 thread reply
  from carol while the room is read" (`f_006_b23_shade`), and one for bob.
  _Mark as read_ on alice's put a receipt with the thread's root as its
  `thread_id` on the server.
* The process was killed in the background and the application opened:
  nothing was posted again, for either account.
* carol invited both accounts to a new room: "Carol Nguyen invited you" for
  each (`f_030_b21_invites`).
* A third account was added and carol wrote in a room it was in fourteen
  seconds later, with the application in the background: it was announced
  for all three.

Not run: any of this over UnifiedPush; a message read on another device
while this one is offline; the quiet re-post of something older than a
minute, which needs a notification that is unread and whose record is lost.
