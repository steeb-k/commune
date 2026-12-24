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
out ahead of it. So a room with one failed message now shows the messages
typed after it as still sending, for as long as the failed one is left
alone; that is the SDK's choice and nothing here works around it.

Two more things changed underneath and need nothing from this tree: a
failure that parks a request no longer switches the room's queue off as well
(retrying or discarding is enough, where `set_enabled(true)` was also needed
before), and most 4xx and 5xx answers are now failures for good rather than
something to try again — 429, the usual gateway errors and 520 still are.
The room's own watcher (`watch_send_queue()` in the core) only acts on the
recoverable kind and is as it was.

## Rebase guide

The action is `event.retry-send` in `event_actions/group.rs` beside
`event.cancel-send`, and one menu item in `context_menu.blp`. If upstream
reshapes the actions group, those two are the whole feature.

## On Android

`SendStateLine` in `ui/RoomScreen.kt`, second round of 22 December 2026,
compiled and not yet seen. A local echo shows a clock and "Sending…" while
it waits, and "Not sent" with _Retry_ and _Discard_ once it has failed —
both error states, for the reason above. _Retry_ is `retry_sends()`, which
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
process is killed and restarted. Not tried: a failed attachment, reaction,
edit or redaction, and failures in several rooms at once. Neither
application says why a send failed, or that the messages behind it are
waiting for it. The long-press sheet carries _Try Sending Again_ and _Discard_
for the same echo. A media echo also shows its upload and can be cancelled;
`doc/android-room-screen.md`, "Delivery state".

A thread's page draws the same line for what was sent from it (third round
of 22 December 2026, seen on the emulator with the connection cut): the echo
is the thread timeline's, `discard_local_echo()` finds it by the prefix on
its unique ID, and _Retry_ is the same account-wide `retry_sends()`. A text
left "Sending…" behind a failed one went out by itself when the connection
came back.
