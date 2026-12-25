# Replacing an attachment — downstream implementation notes

Item 6 of `doc/sdk-0.21-plan.md`, built 25 December 2026: put another file
in the place of the one in a message already sent, without removing the
message and sending again. Replies, reactions, the pin and the place in the
room all stay, because it is the same message.

## What it is on the wire

An ordinary edit — an `m.replace` relation — whose new content is a whole
media message: the new file's URL (or encrypted file), its info and
thumbnail, and the caption. `Timeline::edit_with_attachment()` in the SDK
(0.21) uploads through the send queue and sends the edit when the upload is
done, so it survives a restart like any attachment.

**Nothing of the old content is carried over.** The caption in the edit is
the message's whole new text, so both applications start the dialog from the
caption the message has and send back whatever is in the field.

**The old file is not deleted.** It stays in the homeserver's media store
and in the message's edit history, and anybody who already has the event
can still fetch it. The dialog says so in one line. Somebody who sent the
wrong picture and wants it gone has to remove the message.

The kind can change: a file can become a picture, a picture a video.

## Who is offered it

The sender alone, as for any edit, on a message that carries a file,
picture, video or audio. Not on a sticker or a voice message — nobody picks
a file for those — and on Android only from the room, not from a thread or
the pinned list.

## Where it shows

* **Desktop:** **Replace File…** in the message's context menu. A file
  dialog, then the attachment dialog the composer uses, with its button
  reading **Replace**, the caption filled in and the line about the old
  file. `MessageToolbar::replace_file()` runs the composer's own
  `send_file_inner()` with a target, so the measuring, the thumbnail and the
  upload-size check are the ones a new attachment gets.
* **Android:** **Replace File** in the long-press sheet. A picker for one
  file (its own launcher, `replacementPicker`, because a cancel has to be
  heard), then the attachment dialog as **Replace File?** with the same
  caption and the same line. `CommuneState.replaceTarget` holds which
  message was meant from the tap until the dialog is answered or the picker
  cancelled.

## What other clients draw

A client that follows edits shows the new file. One that does not apply a
replacement to media — or that has the event from before the edit and
ignores `m.new_content` for non-text messages — goes on showing the old
one, with the fallback body `* caption` nowhere visible. Not checked
against another client; `doc/eyeball-tests.md` has the check.

## Files

| File | What |
| --- | --- |
| `commune-core/src/session/room/timeline.rs` | `replace_attachment()`, `replace_attachment_with()`, `measured_info()` |
| `commune-core/src/facade.rs` | `replace_attachment()` |
| `src/session_view/room_history/message_toolbar/mod.rs` | `replace_file()`, `replace_attachment()`, the `replace` argument of `send_file_inner()` |
| `src/session_view/room_history/message_toolbar/attachment_dialog.{rs,blp}` | `set_replacing()`, the note |
| `src/session_view/room_history/mod.rs` | The `room-history.replace-file` action |
| `src/session_view/room_history/event_actions/group.rs`, `context_menu.blp` | The `event.replace-file` action and its menu item |
| `android-kotlin/.../MainActivity.kt` | `replacementPicker` |
| `android-kotlin/.../CommuneState.kt`, `ui/RoomScreen.kt` | `startReplaceFile()`, `replacementPicked()`, `replaceTarget`, the dialog's replacing form |

## Rebase guide

* The attachment dialog and the context menu are upstream's; the fork adds
  one label and one function to the first and one item to the second.
* `send_file_inner()` has a fourth argument. Every upstream caller passes
  `None`.

## Not done

* Mentions in the old caption are not carried into the new one.
* A message in a thread or the pinned list on Android.
* Pasting or dropping a file onto a message to replace its file.
* Deleting the old file. A homeserver offers a user no call for that.
