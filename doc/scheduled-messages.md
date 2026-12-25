# Scheduled messages — downstream implementation notes

Item 9 of `doc/sdk-0.21-plan.md`, built 25 December 2026: write a message
now and have the homeserver send it at a chosen time, with every device of
the account switched off.

## Where it shows

* **Desktop:** the composer's ⋯ menu gets a second section, **Send Later…**
  and **Scheduled Messages…**.
* **Android:** the same two entries at the end of the attach menu, _Send
  Later_ and _Scheduled Messages_.

**Both are hidden unless the homeserver says it keeps delayed events**
(`org.matrix.msc4140` among the unstable features of
`/_matrix/client/versions`). The question is asked when a room is opened and
the entries are off until it is answered.

_Send Later_ takes what is written in the composer, asks for a day and a
time, and empties the composer once the homeserver has the message. The
desktop asks with one dialog of its own, a calendar and two spin buttons;
Android asks with the system's date dialog and then its time dialog.
_Scheduled Messages_ lists what is waiting for the account, **in every
room**, soonest first, each with **Send Now** and **Cancel Message**.

## Decisions

* **Thirty days at most** (`MAX_SCHEDULE_DAYS`). A homeserver has its own
  limit and does not tell a client what it is until a message is refused.
  Thirty days is what the user's own homeserver is set to, and a refusal
  from one that allows less is shown as the same sentence.
* **Only a message of its own.** A reply, an edit and a message in a thread
  are refused with a sentence, and the Android thread page does not offer
  the entries. A reply scheduled for next week to a message that is gone by
  then is a design question of its own.
* **Text only.** A file, a poll, a location and a voice message cannot be
  scheduled.
* **No local echo and no waiting for a connection.** The SDK schedules
  through `Room::send_raw().into_delayed()`, which is not the send queue: a
  message scheduled while offline fails then and there, and the composer
  keeps the words.
* **An encrypted message is encrypted when it is scheduled**, with the key
  the room has at that moment. Somebody who joins before it is sent cannot
  read it. The Send Later dialog does not say so.
* **What the message says is kept on the device.** The homeserver holds
  ciphertext for an encrypted room, so the list could not show the words.
  They are kept in the state store under `commune.scheduled_messages`, by
  the homeserver's ID for the message, and dropped when the message is no
  longer waiting. A message scheduled from another device shows its words
  in a room that is not encrypted and "An encrypted message scheduled from
  another device" in one that is.
* **The list is asked for, not watched.** It is fetched when the dialog
  opens and after each Send Now or Cancel. Nothing in the room says that a
  message is waiting.

## Files

* `commune-core/src/session/scheduled.rs` — `scheduling_supported`,
  `schedule_message`, `scheduled_messages`, `cancel_scheduled`,
  `send_scheduled_now`, `ScheduleError`, and the three tests of the delay.
* `commune-core/src/facade.rs` — the same five for Android, and
  `FfiScheduledMessage`.
* `src/session_view/room_history/message_toolbar/scheduled.rs` — the two
  desktop dialogs. `mod.rs` beside it has the two actions,
  `update_scheduling_actions()` and `send_later()`; `mod.blp` has the menu
  section.
* `android-kotlin/…/CommuneState.kt` — `schedulingSupported`,
  `scheduleMessage`, `scheduledList`, `changeScheduledMessage`.
* `android-kotlin/…/ui/RoomScreen.kt` — the two menu entries in `Composer`,
  `pickSendTime()` and `ScheduledMessagesSheet`.
* `commune-core/examples/search_backfill_probe.rs` — modes `schedule`,
  `scheduled`, `cancel` and `send-now`.

## The homeserver

The SDK schedules with
`PUT /_matrix/client/unstable/org.matrix.msc4140/rooms/{room}/delayed_event/{type}/{txn}`.
**Synapse 1.163 advertises `org.matrix.msc4140` once
`max_event_delay_duration` is set and still answers that path with 404**; it
only knows the older form, a query parameter on the ordinary send. Synapse
1.167 serves it. A homeserver like the first shows the menu entries and then
says "Your homeserver does not keep messages for later" when one is used.

`testing/local-homeserver.sh` now writes `max_event_delay_duration: 30d`
into a configuration it generates. The homeserver the rigs share was
generated before that and runs an image that is too old, so this was tried
against a second, throwaway Synapse 1.167 (`doc/testing.md`).

## Rebase guide

* Everything is the fork's. The only upstream file touched is the message
  toolbar, for one menu section, two actions and one call at the end of
  `set_timeline()`.
* The request that lists what is waiting is ruma's and is sent with
  `Client::send()`. If the SDK grows a call for it, use that.
* ruma's modules for these requests were renamed between its release
  (`msc4140`, `msc4140_v2`) and its main branch (`unstable`,
  `unstable_v2`). An SDK update will want the imports in `scheduled.rs`
  changed.
* When Synapse serves the stable paths of version 1.20 and the SDK calls
  them, the support check should also accept the specification version.

## Not done

* Changing a waiting message: its words or its time. Cancel it and schedule
  another.
* Scheduling a reply, a message in a thread, or anything that is not text.
* Showing in the room that a message is waiting for it.
* The list anywhere but the composer's menu, such as the account settings.
* Telling the user that somebody who joins an encrypted room before the
  message is sent cannot read it.
* A twelve-hour entry on the desktop dialog. The hour is a spin button from
  0 to 23 whatever the system's clock setting is; the list follows the
  setting.
