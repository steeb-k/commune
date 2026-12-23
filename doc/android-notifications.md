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
differ.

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
the visible one, or is the call room, or notifications are off, the room's
record is forgotten and its notification cancelled. Mark as Read cancels and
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
| Reply | `MessageNotifications.kt`: `ReplyReceiver`, `postReplyFailed`; declared in the manifest |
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
notification across rooms: each room is its own notification, and the system
bundles them as it likes. The "more" on the push path is an estimate until the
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

## Rebase guide

None of this touches a file upstream Fractal has: the Kotlin application and
`commune-core` are the fork's own, so a Fractal release cannot conflict with
it. What can break it is the core moving underneath. If `LatestEventValue`
changes shape in a `matrix-sdk` bump, `latest_preview` in `facade.rs` is where
the event ID and `origin_server_ts` come from, and both must keep coming from
the same event as the body — an ID from one event and a body from another
would announce the wrong message under the right key. Any change to `FfiRoom`
means regenerating the Kotlin bindings in the same commit. `fetch_pushed_notification` must keep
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
is not announced either; the room list shows it.
