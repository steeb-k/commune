# Polls — downstream implementation notes

A poll is a question with answers that the room votes on: MSC3381, which is
sent in two forms — the unstable `org.matrix.msc3381.poll.start`, `.response`
and `.end` that every client shipping polls sends, and the stable
`m.poll.start`, `m.poll.response` and `m.poll.end` of the proposal as it was
accepted. Until 22 December 2026 neither application drew either: a poll sent
into a room was nothing at all, not even a line saying something was there.

## Scope

**The core counts polls in both forms, and the Android application draws
them, votes in them, ends them and makes them. The desktop draws nothing
yet** — see "What the desktop needs" for exactly what is waiting for it.

What exists:

* `commune-core` turns a poll into one value, `Poll`: the question, whether
  the votes show while it runs, how many answers one user may choose, the
  answers with their counts and whether our own vote is on each, how many
  users voted, whether it has ended and which answers won, whether the counts
  may be shown at all, and whether it was edited.
* Three operations on a timeline: `send_poll`, `vote_poll` and `end_poll`.
* The UniFFI facade carries all of it: `FfiPoll` inside
  `FfiEventKind::Poll`, and `create_poll`, `create_thread_poll`, `vote_poll`,
  `end_poll` and `poll_selections_after_press`.
* On Android: a poll bubble in the room, the thread page, the pinned list and
  the focused timeline; a tap votes; _End Poll_ in the long-press sheet; a
  _Poll_ entry in the attach menu that opens a page to write one, in the room
  and in a thread.
* The room list and a notification say "Poll: " and the question.

## Where polls were being dropped

Two places, one for each form.

**The unstable form was dropped by our own filter.** The SDK's timeline
aggregates it completely — a start becomes an item with a `PollState`, and
responses, ends and edits are folded into that item — and its own
`default_event_filter` lets the start through. `show_in_timeline`
(`commune-core/src/session/room/timeline.rs`) is an allow-list on top of that
filter and had no arm for it.

**The stable form is not aggregated by the SDK at all.** At the pinned
revision (`db02d6c`) `default_event_filter` rejects `m.poll.start`, and the
event handler has no case for it or for `m.poll.response` and `m.poll.end`:
each would become an item of kind `MsgLikeKind::Other`, which keeps the event
type and nothing else. So the stable form is aggregated here, in
`commune-core/src/session/room/poll.rs`, from the timeline's own items.

## Polls are off unless the embedder turns them on

`set_polls_in_timelines(true)` is a process-wide switch, off by default, read
by the event filter. The facade turns it on in `CoreApp::new()`.

It is a switch because the desktop's timeline is the core's timeline: the
filter is shared, and an item the desktop does not know is drawn as
"Unsupported event". With the filter simply opened, every poll on the desktop
would have become that row, and — for the stable form — so would every vote.
Off, the desktop is exactly as it was. It is process-wide rather than a
parameter of each timeline because there are five places a timeline is made
and an embedder either draws polls or does not.

## One model for two forms

`Poll` (`poll.rs`) is plain data with no SDK type in it, made two ways:

* `Poll::from_state(&PollState, own_user_id)` for the unstable form, from the
  SDK's `results()`.
* `aggregate_stable_polls(events, own_user_id, may_end)` for the stable form,
  over `StablePollEvent`s parsed from JSON by `StablePollContent::parse`.

Both end in `Poll::new(definition, voters, …)`, so everything that is a rule
about presentation is written once: the winners are the answers with the most
votes once the poll has ended, and none if nobody voted;
**`results_visible` is false for an undisclosed poll that has not ended, and
while it is false every answer's `votes` is zero and none is a winner.** The
counts are withheld in the model, not left for a view to remember to hide.
`total_voters` and `is_own_vote` are not withheld: how many people voted and
what one chose oneself are not the result.

`Poll::form` says which events the poll is made of. A vote and an end are
sent in the same form as the poll, because a client that counts one form does
not count the other — the SDK included, which swallows an unstable response
to a stable poll as an aggregation with nothing to attach to.

The counting of the stable form (`tally`) follows the specification and
agrees with `ruma`'s `compile_poll_results`, which the SDK uses for the
unstable form: the latest response of each user counts, and the first of two
with one timestamp; a response naming an answer the poll does not have is
spoiled and its sender has no vote; selections past the maximum are dropped;
an empty response takes the vote back; nothing sent after the end counts. A
kind this version does not know is undisclosed, as the specification asks.

Three rules are the stable aggregation's own:

* **Who may end a poll.** Its author, or somebody the room lets remove other
  people's messages. An `m.poll.end` from anybody else is ignored.
  `Timeline::stable_polls()` reads the room's power levels for this, and only
  when the items hold an end at all. **The SDK does not check this for the
  unstable form**: it marks a poll ended on any `…poll.end` that relates to
  it, whoever sent it. That is the SDK's to fix and is not worked around.
* **Edits.** An `m.poll.start` that replaces another is applied when the
  poll's author sent it and the poll had not ended; the latest wins. The votes
  are kept, as the SDK keeps them for the unstable form, so a vote for an
  answer the edit removed becomes a spoiled one.
* **Hidden items.** A stable response, end or edit is an item of the timeline,
  because the filter has to let it in for it to be readable anywhere.
  `StablePolls::hides(unique_id)` names them, and an embedder leaves them out.
  A local echo of one has no JSON and is hidden by its type alone.

The stable aggregation sees only what the timeline has loaded. In a timeline
that reaches the present that is everything that matters — every vote is
newer than its poll, so it is loaded once the poll is. In the pinned list and
in a thread, where a vote is not part of what the timeline holds, **a stable
poll shows no votes**; the unstable form is the SDK's there and was seen
counted in a thread.

## The operations

All three are on `Timeline` (`timeline.rs`) and return `PollError`, whose
`to_user_facing()` is the sentence the Android toast shows.

* **`send_poll(NewPoll)`** sends the **unstable** form. It is the one every
  client that draws polls reads, the SDK's own included; a stable poll sent
  today would be invisible in most of them. `NewPoll::validated()` trims,
  drops blank answers, refuses fewer than two answers or more than twenty or
  no question, and brings the number of selections within the number of
  answers. The fallback text for clients without polls is the question with
  the answers numbered under it. Answer IDs are random.
* **`vote_poll(event_id, selections)`** sets the whole vote; a response
  replaces the one before it, and none takes it back.
  `Poll::valid_selections()` refuses an unknown answer, more answers than the
  poll takes, and any vote in an ended poll — refused rather than repaired,
  because every client that counts it would spoil or truncate it, and that is
  a vote for something other than what was asked for.
* **`end_poll(event_id)`** refuses with `NotAllowed` unless the poll is our
  own or the power levels let us remove other people's messages, since an end
  from anybody else is to be ignored by every client and would only be noise.

The rule for a press on an answer is `Poll::toggled()` /
`toggle_poll_selection()`: a chosen answer is taken back; another replaces
the choice of a single-choice poll and is added to a multiple-choice one
while there is room; nothing happens in an ended poll.

**In a thread.** `send_poll` through a thread timeline writes the thread
relation itself, with the root from the timeline's focus and the fallback
reply to the newest event — `Timeline::thread()`, the helper
`thread_relation()` now shares. The SDK would add the same relation, but only
when it can infer a reply, and `doc/threads.md` has what its inference does
with a root. A poll that is the newest thing in a thread is already covered
by the workaround there: a text sent after it gets its relation from
`thread_relation()`, and an attachment's fallback skips it.

**Encrypted rooms** need nothing: a poll, a vote and an end are ordinary
events, encrypted and decrypted like any other, and both aggregations work on
the decrypted item.

## The room list and notifications

`poll_question()` reads the question out of a start event in either form, and
`poll_preview()` makes the line: "Poll: " and the question. The facade's
`latest_preview()` falls back to it when the room's latest event is not a
message, and `NotificationBody::of()` returns it as a `Text`.

It is a `Text` rather than a variant of its own on purpose. The desktop
matches `NotificationBody` exhaustively, so a new variant would not compile
there until it had a sentence for it. **This does change the desktop**: a
notification for a poll now reads "sender: Poll: question" where there was
none. The line is English and untranslated until the variant exists.

A poll counts as unread and as activity (`counts_as_unread` in
`matrix/ext_traits.rs`), in both forms; a vote and an end do not.

## The facade

`commune-core/src/facade.rs`:

* `FfiPoll` and `FfiPollAnswer` mirror `Poll` and `PollAnswer`. `is_disclosed`
  and `is_stable` are the two enums as booleans.
* `FfiEventKind::Poll { poll }`. The item's `body` is the question, which is
  what Copy Text, a reply's quote and the composer's reply bar read.
  `is_edited` is true for an edited poll.
* `push_timeline_items` computes `timeline.stable_polls(&items)` on every
  update and leaves the hidden items out of the list it hands over.
* `create_poll(room_id, question, answers, is_disclosed, max_selections)` and
  `create_thread_poll(room_id, root_event_id, …)`.
* `vote_poll(room_id, event_id, selections)` and
  `end_poll(room_id, event_id)` find the poll in whichever open timeline holds
  it — the room's, the open thread's, the pinned list's, the focused one —
  with `timeline_holding()`, as a reaction does.
* `poll_selections_after_press(poll, current, answer_id)` is the press rule
  as a plain function. `current` is passed apart from the poll because the
  screen shows a vote before the server has it.
* A reply to a poll quotes "Poll: " and the question.

## On Android

`android-kotlin/…/ui/PollBubble.kt` holds the drawing; the rest is small
additions to `ui/RoomScreen.kt`, `ui/ThreadScreen.kt` and `CommuneState.kt`.

**Status: built on 22 December 2026 and seen on no screen.** The checks are in
`doc/eyeball-android.md` under "Polls".

* **The bubble.** `MessageBubble` draws a poll like any other message — the
  header, a reply's quote, reactions, the readers, the thread chip — and puts
  `PollBody` where the words go: an icon and the question, "Choose one" or
  "Choose up to N" while it can be voted in, a row an answer, and a line
  under them. A row carries a mark — a radio button for a single choice, a
  check box for several, a check on our own vote once the poll has ended —
  the answer, and where `results_visible` its count, over a bar as wide as
  its share of the voters. A winner is bold with a stronger bar. The line
  under them is "N votes", "No votes yet", "Results are shown when the poll
  ends", or "Final results · N votes".
* **Voting.** A tap on an answer calls `CommuneState.pressPollAnswer`, which
  asks the core what the selections become and sends them. The new selection
  is put in `pendingPollVotes` first and `pollWithPending()` draws the poll
  as it will stand — marks moved, counts adjusted where they are visible — so
  the row answers the tap at once. The entry is dropped when the server's
  count agrees with it, when the send fails (with a toast), and after fifteen
  seconds regardless, so that a vote that was never counted does not stay on
  screen. A press that changes nothing because the poll is full says how many
  answers it takes.
* **The long-press sheet.** A poll is content: quick reactions, _Reply_,
  _Reply in Thread_ / _View Thread_, _Forward…_, _Select_, _Pin_, _Copy
  Message Link_, _Properties_, _Report…_ and _Remove…_ are offered as for a
  text. _Copy Text_ copies the question. _Edit_ is not offered: editing a
  poll is not built. _Forward…_ sends the poll again as a new, unanswered
  poll, since forwarding re-sends an event's content. **_End Poll_** is
  offered when `CommuneState.canEndPoll` says so — the poll is open, and it
  is ours or `messagePermissions.canRedactOther` — and asks first, because it
  cannot be taken back.
* **Making one.** _Poll_ is the last entry of the composer's attach menu, in
  the room and in a thread. `PollCreatePage` is a page over the window, as the
  attachment preview is: the question, two answers to start with and _Add
  Answer_ up to twenty, each with a remove button that is disabled at two,
  _Allow multiple answers_ and _Show results only after the poll ends_.
  _Send_ is enabled once there is a question and two answers that are not
  blank. "Multiple" means as many as there are answers; the page asks whether
  more than one may be chosen, not how many. The page closes when the core
  has taken the poll and keeps what was written when it has not. It is
  dropped with the rest of a composer's unfinished work when the thread or
  the room is left (`dropComposerWork`).

## What the desktop needs

Nothing in `src/` was changed, and the desktop behaves as before except for
the notification line above. To draw polls it has to:

1. Call `commune_core::session::set_polls_in_timelines(true)` once at start.
   From then on its timelines hold poll items, and — for the stable form —
   response, end and edit items.
2. On every change of a timeline's items, call
   `CoreTimeline::stable_polls(&items)` (async; it reads power levels only
   when an item ends a poll) and keep the `StablePolls`.
3. Skip every item for which `StablePolls::hides(&item.unique_id().0)` is
   true. Without this each stable vote is an "Unsupported event" row.
4. For an event item, `StablePolls::poll_of(event, Some(own_user_id))` is
   `Some(Poll)` when it is a poll in either form. Read `question`, `kind`,
   `max_selections`, `answers` (`id`, `text`, `votes`, `is_own_vote`,
   `is_winner`), `total_voters`, `is_ended`, `end_time`, `results_visible`
   and `is_edited`. Draw counts only when `results_visible`; they are zero
   otherwise anyway.
5. A press on an answer: `poll.toggled(answer_id)` gives the new selections
   or `None`; send them with `CoreTimeline::vote_poll(event_id, selections)`.
   Ending is `end_poll(event_id)`, creating is `send_poll(NewPoll { … })`,
   each through the timeline that is displayed. `PollError` wants a
   `gettext` rendering beside the English `to_user_facing()`.
6. Give `NotificationBody` a `Poll(String)` variant with a translated
   sentence, and have `of_message()` return it in place of the `Text`.

The desktop's "Unsupported event" arm in `message_row/content.rs` is where a
poll lands until step 4 is done, which is why step 1 is not on yet.

## Testing

`cargo test --features ffi --lib` runs seventeen tests in `poll.rs` — the
counting, the undisclosed rule, winners, the press rule, the checks before a
vote is sent, a new poll's validation, the stable parser, who may end a
stable poll, stable edits, the room-list line — and one in
`notifications/body.rs`.

`commune-core/examples/poll_probe.rs` drives the core against a homeserver
with no application around it. On 22 December 2026, against the throwaway
Synapse of `doc/testing.md`:

* `dump` on a room seeded over HTTP with polls in both forms showed each one
  counted as written: a changed vote, a spoiled vote, a vote after the end
  ignored, an undisclosed poll with its counts kept back and then shown once
  ended, an edited poll in each form, a stable poll that somebody without the
  power to end it had sent an end for and that stayed open, and eighteen
  stable responses, ends and edits hidden.
* `thread` showed an unstable poll inside a thread with its votes.
* `vote` and `end` sent a stable response and a stable end through the core,
  the end from a moderator who was not the poll's author.
* `exercise`, in an **encrypted** room with two fresh devices: a poll sent
  through `send_poll`, seen decrypted by the other user, three selections and
  an unknown answer refused, a vote of two, the other user's `end_poll`
  refused, the author's accepted, the counts appearing at the end, a vote
  after the end and a second end refused; then all of it again through a
  thread timeline, with the poll's relation read back from the server as
  `m.thread` on the right root.

Taking a vote back — an empty response — is covered by the unit tests only.

The probe's stores are in memory, so in an encrypted room it needs a device
that has never uploaded keys for each run. Synapse also caches an initial
sync for two minutes: a room made less than that after a device's last run
is not there on the next one.

## Files

* `commune-core/src/session/room/poll.rs` — the model, the counting, the
  stable parser and aggregation, `NewPoll`, `PollError`, the preview line,
  the switch.
* `commune-core/src/session/room/timeline.rs` — the two filter arms,
  `stable_polls()`, `poll()`, `send_poll()`, `vote_poll()`, `end_poll()`,
  `thread()`, and `detached()` for the examples.
* `commune-core/src/session/room/mod.rs`, `session/mod.rs` — re-exports, and
  `WeakSession::dead()` for `detached()`.
* `commune-core/src/session/notifications/body.rs` — the notification line.
* `commune-core/src/matrix/ext_traits.rs` — a poll counts as unread.
* `commune-core/src/facade.rs` — `FfiPoll`, `FfiPollAnswer`,
  `FfiEventKind::Poll`, the five exports, the room-list line, the reply
  quote, the hidden items.
* `commune-core/examples/poll_probe.rs`.
* `android-kotlin/…/ui/PollBubble.kt` — `PollBody`, `pollWithPending`,
  `EndPollDialog`, `PollCreatePage`.
* `android-kotlin/…/ui/RoomScreen.kt` — the bubble's poll arm, the sheet's
  _End Poll_ and _Copy Text_, the attach menu's _Poll_.
* `android-kotlin/…/ui/ThreadScreen.kt` — the same entry and page.
* `android-kotlin/…/CommuneState.kt` — `pressPollAnswer`, `pendingPollVotes`,
  `canEndPoll`, `endPoll`, the poll page's state, `sendPoll`.
* `android-kotlin/…/core/commune_core.kt` — regenerated.

## Rebase guide

* Upstream Fractal has no polls; nothing here conflicts with it. `src/` is
  untouched.
* **An SDK bump is what to watch.** If the SDK starts aggregating the stable
  form, `default_event_filter` will pass `m.poll.start` and the items will
  stop being `MsgLikeKind::Other`: `stable_poll_type()` then finds nothing,
  the stable aggregation quietly does nothing, and whatever the SDK makes of
  the stable form is read by `Poll::from_state` or by nothing. Check the
  stable rows of the probe's `dump` after any bump; when the SDK does it
  properly, delete `StablePolls` and the filter's first block.
* `PollState::results()` is the only way into the SDK's poll state — its
  fields are private — and `PollResult::votes` is a map of answer ID to user
  ID strings. A change to either fails the build in `Poll::from_state`.
* The poll types in `ruma` are behind `unstable-msc3381`, which `commune-core`
  does not name: `matrix-sdk-ui` turns it on, and features unify. If the SDK
  ever drops it the build fails on `ruma::events::poll`; add the feature to
  both `Cargo.toml`s then, which must stay identical.
* `NotificationBody::of_message()` gained two arms; an upstream change to the
  notification kinds lands in the application's copy of the sentence, not
  here.

## Not done

* **The desktop draws nothing**, as above.
* **Editing a poll.** An edit made elsewhere is shown, with "(edited)"; one
  cannot be made here.
* **A stable poll's votes in a thread or in the pinned list**, as above.
* **Who voted for what.** The model carries counts, not voters.
* **The SDK's missing check on who ends an unstable poll**, as above.
* A read receipt that sits on a hidden stable response is not drawn, and a
  day whose only events are stable votes still gets its date divider.
* A stable vote of our own has no local echo to count: the poll changes when
  the server answers. On Android the pending vote covers the gap.
* Polls in the search index, in the media-less room preview of an invite, and
  in the threads list's "latest event" line are whatever those made of an
  event they do not know before, which is nothing.
* `MSC3930`'s push rules for polls are the homeserver's and the SDK's; whether
  a poll notifies at all in an unencrypted room depends on them.

## Seen on the emulator

22 December 2026, build `6136d199`, as alice in the seeded room "Polls".
Both forms draw, with bars, counts, "Choose up to 2", "(edited)" and
"Final results". The room list says "Poll: question". A tap on "Wait" in
alice's own poll counted at once and sent an unstable response; End Poll in
the long-press sheet asked, sent the end, and the bubble went to "Final
results · 4 votes" with both answers as winners. The create page from the
attach menu sent "Made on Android?" as an unstable start with its text
fallback. Not looked at: the thread page, an encrypted room, an undisclosed
poll's footer, multiple choice from the device, the light theme.
