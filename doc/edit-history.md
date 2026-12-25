# Edit history — downstream implementation notes

Item 2 of `doc/sdk-0.21-plan.md`, built 25 December 2026: the earlier
versions of a message that was edited, each with its time. Until now an
edited message showed its newest text and a mark, and what it used to say
could only be read out of the event source of the latest edit.

## Where it shows

* **Desktop:** the message's context menu has **Edit History** when the
  message was edited. It opens a dialog, "Message Edits", that lists the
  versions oldest first: _Original_, each _Edit_, and _Current_, with the
  date and time each was sent.
* **Android:** a tap on "(edited)" beside the message, or **Edit History** in
  the long-press sheet, opens a bottom sheet with the same list. It works
  from the room, a thread and the pinned list.

Both open at once and fill when the versions arrive, because the homeserver
may have to be asked.

## Where the versions come from

`Timeline::edit_revisions()` in `commune-core/src/session/room/timeline.rs`,
over the SDK's call of the same name (0.21): the event and every `m.replace`
relation to it, from the event cache and otherwise from the homeserver's
`/relations`. The lookup is by event ID, so the room's live timeline answers
for a message that is on screen in a thread or the pinned list.

## What a version shows

`EditRevisionContent` is deliberately small — the list is for reading what
was said, not for drawing each version as the timeline would:

| Version | Shown |
| --- | --- |
| A text message, or a file with a caption or a name | Its plain body, selectable |
| Could not be decrypted | "This version could not be decrypted" |
| Removed | "This version was removed" |
| Anything else (a sticker, a poll) | "This version has no text to show" |

Formatting is not kept: a version that was bold reads as its plain text. A
message that has been removed is not offered its history: its row carries
no edit mark to ask from.

## Files

| File | What |
| --- | --- |
| `commune-core/src/session/room/timeline.rs` | `edit_revisions()`, `EditRevision`, `EditRevisionContent` |
| `commune-core/src/facade.rs` | `edit_history()`, `FfiEditRevision`, `FfiEditRevisionKind` |
| `src/session_view/room_history/event_actions/edit_history_dialog.rs` | The dialog, built in code |
| `src/session_view/room_history/event_actions/group.rs`, `context_menu.blp` | The `event.edit-history` action and its menu item |
| `android-kotlin/.../CommuneState.kt`, `ui/RoomScreen.kt` | `showEditHistory()`, `EditHistorySheet` |

`testing/headless/vclick.c` gained a `right 0` argument in the same commit:
the hidden desktop could not open a context menu before.

## Rebase guide

* The context menu and its action group are upstream's. The fork adds one
  menu item above Properties and one action, added only when
  `event.is_edited()`.
* The dialog has no template; nothing in `src/ui-blueprint-resources.in`
  names it.

## Not done

* The differences between two versions are not marked; each is shown whole.
* Formatted bodies, and the picture of a version whose file was replaced
  (that needs item 6 of the plan).
* A click on the pencil mark on the desktop. The menu item is the way in.
* Polls: an edited poll shows "(edited)" and is not offered its history.
