# Showing or hiding removed messages — downstream implementation notes

This file is the ledger for the switch that decides whether a removed message
leaves a row in the timeline. That a removed message leaves a row at all, and
what the row says, is `message-shields.md`, "The removed message says why".
See `fork.md` for why none of this goes upstream.

**Status: built on 28 December 2026 and seen in the hidden desktop and on
the emulator, in one unencrypted room of the local homeserver.** What was
not seen is in `doc/eyeball-tests.md` and `doc/eyeball-android.md` under the
sections of the same date.

## What it is

Since 25 December 2026 every removed message leaves a placeholder. On 28
December the user asked for a way to turn that off again, for the whole
account and not room by room.

| | Desktop | Android |
| --- | --- | --- |
| Where | Account Settings ▸ General ▸ Messages ▸ **Removed Messages** | Account Settings ▸ Privacy ▸ **Show Removed Messages** |
| Default | on | on |

Turned off, a removed message has no row: not in a room, not in a thread, not
in the list of pinned messages, and not when it is removed while the room is
on screen. Turned on again, the rows come back where they were. Nothing is
fetched either way.

## Decisions

* **It is a setting of the session, kept by the core**
  (`StoredSessionSettings::show_removed_messages` in
  `commune-core/src/settings.rs`), beside Send Read Receipts and Send Typing
  Notifications. That makes it one switch per account _on each device_: the
  desktop and the phone are set separately, and it is not in account data.
  The user asked for "account-wide" as opposed to per room; following the
  account across devices would need an event type of our own in account data
  and was not asked for.
* **The rows are hidden where they are drawn, not where they are fetched.**
  `show_in_timeline()` still lets the redacted forms through, because the
  SDK's filter is asked once per event when the event arrives and never
  again: a switch read there would only apply to what comes afterwards, and
  the timeline would be half one thing and half the other until the next
  start. Both applications already had a second filter over the SDK's items —
  for the parts of a stable poll and for an event held twice — and this is
  one more condition in each:
  * the desktop's `Timeline` filter (`src/session/room/timeline/mod.rs`,
    `hides_removed_message()`);
  * the facade's two item loops (`push_timeline_items` and the pinned one in
    `commune-core/src/facade.rs`, through `is_removed_message()`).
* **What counts as a removed message** is one function,
  `TimelineItemContentExt::is_removed_message()`: a message-like item whose
  kind is `Redacted`. A removed state event was never a placeholder and is
  not touched.
* **The switch is followed live.** The core's settings had no change
  notification; this one value has an `eyeball::SharedObservable` beside the
  stored one (`subscribe_show_removed_messages()`), and the facade's loops
  wake on it and hand the items over again. The desktop needs none of that:
  its `SessionSettings` shell notifies, each `Timeline` listens, tells its
  filter and works the headers out again.
* **A message removed while it is on screen** is the same item with new
  content, and a `GtkFilterListModel` only asks about an item when it
  arrives. `Timeline::update_item()` compares before and after and tells the
  filter when the answer changed.
* **A hidden row is not the row before another.** The desktop's
  `update_items_headers()` skips it as it skips the parts of a poll, so the
  message after a hidden one is grouped with the message before it. Android
  groups what it is handed, which no longer includes the row.

## What it does not do

* A reply to a removed message still quotes "This message was removed."
  The quote is part of the reply.
* The sidebar's last-message line, the unread counts and notifications are
  as they were.
* A day on which every message was removed keeps its date divider.
* A read receipt that sits on a removed message is not drawn while the row
  is hidden.

## Rebase guide

* `commune-core/src/settings.rs`: one stored field with its default, the
  observable beside `stored`, three methods.
* `commune-core/src/matrix/ext_traits.rs`: `is_removed_message()`.
* `commune-core/src/facade.rs`: `FfiSessionSettings::show_removed_messages`,
  `CoreApp::set_show_removed_messages()`, one condition and one `select!` arm
  in each of the two item loops. The Kotlin bindings are generated.
* `src/session/session_settings.rs`: one property.
* `src/session/room/timeline/mod.rs`: two fields, the watch in `set_room()`
  and its disconnect in `dispose()`, the filter's condition, the header
  closure, `update_item()`.
* `src/account_settings/general_page/`: one row and its binding in
  `set_session()`. It is bound to the session's settings, unlike the rows
  around it, which are the application's `GSettings`.
* Android: one `SettingSwitch` in `ui/SettingsScreen.kt`, one setter in
  `CommuneState.kt`.
