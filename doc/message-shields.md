# Message shields — downstream implementation notes

Round 8 of `doc/gap-closing-plan.md`, first item, built 26 August 2026:
the per-message trust verdict, and the real reason a message cannot be
decrypted. Both verdicts were computed by the SDK on every timeline item
all along — the fork's work is saying them.

## The shield

`EventTimelineItem::get_shield(false)` — the non-strict bar, the one the
other clients present by default — answers for every item of an encrypted
room: nothing for an ordinary well-attested message, a grey shield for a
caveat (authenticity not guaranteed), a red one for a warning (unverified
or mismatched sender, an unsigned or unknown device, a message sent in
the clear in a room that encrypts). `Event::shield()` exposes it and the
message row draws it: a small icon beside the delivery state, red in the
error color, grey dimmed, with a tooltip sentence per code
(`shield_message` in `message_row/mod.rs`). Most messages draw nothing,
which is what keeps the two that do readable.

The strict bar and `ClientBuilder::with_decryption_settings` stay
untouched: the default trust requirement is the field's, and a setting
for it can come the day somebody asks.

## The undecryptable message says why

`MsgLikeKind::UnableToDecrypt` used to bind its payload to `_` and draw
one sentence for every failure. The payload carries `UtdCause`, and each
cause now reads differently (`could_not_decrypt_message` in
`message_row/content.rs`): sent before the account joined the room;
withheld by the sender, with or without the reason being this device's
verification; the sender's identity changed since verification; history
unavailable because key backup is off, or because this session is not
verified yet — the one case where the sentence can say what to do. Only
the unknown cause still promises a retry, because only there is one
coming. The `matrix-sdk-base` crate joined the dependencies for the
`UtdCause` type; it was in the tree all along.

**On Android since 25 December 2026.** The facade dropped the cause at
`MsgLikeKind::UnableToDecrypt(_)` and the Kotlin bubble said "Could not
decrypt this message" for everything. `FfiEventKind::UnableToDecrypt` now
carries an `FfiUtdCause` — the SDK's causes one for one, and
`UnsupportedAlgorithm` for a message that is not Megolm — and
`couldNotDecryptText()` in `ui/RoomScreen.kt` has the desktop's sentences word
for word. The mapping in `facade.rs` has no wildcard, so a new cause in the SDK
stops the build there as it does on the desktop.

## The removed message says why

Since 25 December 2026 (`doc/sdk-0.21-plan.md`, item 4). Both applications
could send a reason with a removal and neither showed one. The SDK has it
since 0.20 as `EventTimelineItem::redaction_reason()`, from the server's
`redacted_because` or from our own removal while it is still on its way.

**A removed message did not have a row to say it on.** The plan took the
sentence "This message was removed." in the row's code for something that was
drawn. It was not: `show_in_timeline()` in `commune-core`'s
`session/room/timeline.rs` named the original form of each event alone, so the
SDK took the row out the moment the removal arrived and never made one after a
restart, on both applications. The sentence was only ever read in a quote.
**The user decided on 25 December 2026 that every removed message leaves a
placeholder**, with or without a reason. The filter now lets the redacted form
of `m.room.message`, `m.sticker`, `m.room.encrypted` and the unstable poll
start through. A removed reaction is still nothing, and so is a removed stable
poll, which the SDK keeps nothing of. `can_show_header()`
(`matrix/ext_traits.rs`) counts a removed message as a message, so the row
says whose it was and groups with its neighbors; without that the placeholders
stood with no name over them.

* **The reason is somebody else's text**, and whoever can remove a message
  can write anything there. `commune_core::utils::redaction_reason_for_display`
  makes it one line — control characters and line breaks become spaces, runs
  of spaces become one — and cuts it at 200 characters with an ellipsis. Both
  applications print what it returns as plain text and neither parses it.
* **The desktop** prints "This message was removed: spam" in the row, in at
  most the three lines the info row allows
  (`MessageContent::update_for_event`, through `Event::redaction_reason()`).
  The reason is on the event and not in its content, so a quote of a removed
  message in a reply still says only "This message was removed."
* **Android** has it as `FfiEventKind::Redacted { reason }` and prints
  "Message removed: spam".
* The thread list and the notifications keep the sentence without a reason.
* Since 28 December 2026 the account can turn the placeholders off again:
  `doc/removed-messages.md`.

## Rebase guide

* `Event::shield()` is one method; the icon is one template child in the
  message row's grid, updated beside the thread chip on item changes.
* The cause sentences live in one function each in `content.rs` and
  `mod.rs`; if the SDK grows a new `UtdCause` or shield code, the match
  breaks loudly and the new arm writes itself.
* A new `UtdCause` also needs its variant in `FfiUtdCause` and its sentence
  in `couldNotDecryptText()`; regenerate `commune_core.kt` after the first.

## On Android: one shield for a run

The Kotlin bubble drew the shield on every message, as the desktop row does,
and in a room with somebody whose device is unverified that is every bubble
of theirs: a column of red marks that stopped meaning anything. The premise
above — "most messages draw nothing, which is what keeps the two that do
readable" — is the design, and that screen had lost it. So, second round of
22 December 2026 (compiled, not yet seen):

* **The verdict is unchanged** and still computed per message; nothing is
  hidden from `FfiTimelineItem.Event.shield`.
* **It is drawn once for a run**: on a message whose predecessor in the list
  is from a different sender, is not a message, or carries a different
  verdict (`Timeline` in `ui/RoomScreen.kt`, `showShield`). A change of
  verdict in the middle of a run — a message sent in the clear among
  encrypted ones — therefore still shows.
* **It is smaller and less saturated**, and a tap opens a dialog with the
  code's sentence and what the mark does and does not mean, where it used to
  raise a toast.

The desktop row is untouched.
