# Failed sends — downstream implementation notes

Round 8 of `doc/gap-closing-plan.md`, second item, built 26 August 2026:
a message that failed to send can be sent again. Upstream carried the
send queue and drew the failure — the error icon on the row, and a
_Discard_ in the context menu that redacts the local echo — but a failed
message could only be thrown away, never retried, even though
`SendHandle::unwedge()` sat on every local echo.

## What was added

One context-menu entry, _Try Sending Again_, on a local echo in either
error state (`MessageState::RecoverableError` and `PermanentError` both:
retrying something the server will refuse again is harmless and the
person may have fixed the reason). It takes
`EventTimelineItem::local_echo_send_handle()` and calls `unwedge()`,
which puts the transaction back in the queue; the row's state stack then
tells the rest of the story the way it already did. _Discard_ is
untouched.

## What was left

`SendQueue::local_echoes()` — an outbox listing across rooms — stays
unused: the failed message is visible in the room it failed in, and a
global outbox page is a feature of its own for a round that wants it.
Upload progress, the audit's other rider, also stays for later. Attachment
captions were built on 22 December 2026 (`doc/threads.md`).

## A failed message holds its room back, since the SDK update

With the move to `matrix-sdk-0.21.0` (23 December 2026) the send queue sends
strictly in order. A request that fails for good is parked — "wedged" — and
**everything queued after it in the same room waits** until it is retried
(`SendHandle::unwedge()`, which _Try Sending Again_ is) or removed
(_Discard_). Before, the queue stepped over it and the later messages went
out ahead of it. That order is the SDK's choice and is kept; what this tree
does about it is the next section.

Two more things changed underneath and need nothing from this tree: a
failure that parks a request no longer switches the room's queue off as well
(retrying or discarding is enough, where `set_enabled(true)` was also needed
before), and most 4xx and 5xx answers are now failures for good rather than
something to try again — 429, the usual gateway errors and 520 still are.
The room's own watcher (`watch_send_queue()` in the core) restarts the queue
after the recoverable kind, as it always did.

## What has no row is undone and reported

Found by both testers on 23 December 2026: a refused reaction or edit is
parked like a message, but it has no row to say "not sent" on. The reaction
stayed under the message and the edit looked saved, while everything written
in the room afterward stayed on "Sending…", across restarts and after the
permission came back. Taking the reaction off released the room; for an edit
nothing in the room did, not even removing the message.

`commune-core/src/session/room/refused_sends.rs` is the answer, for both
applications. When a request is parked, `watch_send_queue()` reads the room's
queue: a message, a sticker or a new poll keeps its row and stays; a reaction,
an edit, a redaction, a poll answer or anything else without a row is aborted.
The abort releases the queue and makes the SDK's timeline take the change
back. The same is done for what an earlier run left parked, when the room's
watcher starts. A request waiting for a new access token is left alone, since
the SDK sends that one again by itself.

What was undone goes out on `Session::subscribe_refused_sends()`. The desktop
shows a toast, with _Copy Text_ and no timeout for an edit; Android shows a
toast, or a dialog with _Copy My Text_ for an edit. The words of a long edit
are not something to lose without asking. What was undone while starting up
may come before anybody listens, and is then only in the log.

A message that keeps its row now says why: `SendFailureReason`, read from the
error, and after a restart from the text the SDK stored of it. The desktop has
it in the tooltip of the error icon and Android after "Not sent". While one
holds the room back, `Room::is_send_queue_blocked()` is true, and both show "A
message was not sent, and the ones after it are waiting" with _Try Again_: a
banner over the room on the desktop, a line over the composer on Android. The
failed one can be out of sight, further up or in a thread, so its row alone
does not explain the others.

Seen on the desktop on 23 December 2026, in the hidden rig: a room left stuck
by the build before released itself at the first start and sent its waiting
message; a refused reaction (403) and a 36 KB edit (413) were undone with
their toasts, and _Copy Text_ gave the whole edit back; a 70 KB message showed
its reason and the banner, _Try Again_ tried it, and _Discard_ let the message
behind it go out.

## Rebase guide

The action is `event.retry-send` in `event_actions/group.rs` beside
`event.cancel-send`, and one menu item in `context_menu.blp`. If upstream
reshapes the actions group, those two are the whole feature.

## On Android

`SendStateLine` in `ui/RoomScreen.kt`, second round of 22 December 2026,
compiled and not yet seen. A local echo shows a clock and "Sending…" while
it waits, and "Not sent" with _Retry_ and _Discard_ once it was refused. A
failure of the connection, which is tried again by itself, reads "Waiting to
send…" since the fourth round; it used to read "Not sent" too. In a room our
own member may not write in, the composer is replaced by a line that says so,
as on the desktop. _Retry_ is `retry_sends()`, which
re-enables the send queue and respawns its tasks, so it retries everything
unsent in every room and not the one message: the facade has no per-item
`unwedge()`. Since the SDK update of 23 December 2026 it also unwedges every
parked request it finds in `SendQueue::local_echoes()`, because a parked
request now holds back the rest of its room (above) and re-enabling the
queue does not touch it — without that, _Retry_ on a message the server had
refused would have done nothing and left the room behind it stuck.
**Seen on 23 December 2026** on the emulator and in the hidden desktop rig, in a
plain and an encrypted room: a message the server refused with 403 (the
sender's power level lowered under it) or 413 (a 70 KB body) holds the ones
behind it; _Retry_ once the cause is gone sends all of them in order and once
each, _Discard_ releases the ones behind, and both still work after the
process is killed and restarted. The long-press sheet carries _Try Sending Again_ and _Discard_
for the same echo. A media echo also shows its upload and can be cancelled;
`doc/android-room-screen.md`, "Delivery state".

A thread's page draws the same line for what was sent from it (third round
of 22 December 2026, seen on the emulator with the connection cut): the echo
is the thread timeline's, `discard_local_echo()` finds it by the prefix on
its unique ID, and _Retry_ is the same account-wide `retry_sends()`. A text
left "Sending…" behind a failed one went out by itself when the connection
came back.
