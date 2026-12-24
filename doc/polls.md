# Polls — downstream implementation notes

A poll is a question with answers that the room votes on: MSC3381, which is
sent in two forms — the unstable `org.matrix.msc3381.poll.start`, `.response`
and `.end` that every client shipping polls sends, and the stable
`m.poll.start`, `m.poll.response` and `m.poll.end` of the proposal as it was
accepted. Until 22 December 2026 neither application drew either: a poll sent
into a room was nothing at all, not even a line saying something was there.

## Scope

**The core counts polls in both forms, and both applications draw them, vote
in them, end them and make them** — Android first, the desktop since
22 December 2026 ("On the desktop").

What exists:

* `commune-core` turns a poll into one value, `Poll`: the question, whether
  the votes show while it runs, how many answers one user may choose, the
  answers with their counts and whether our own vote is on each, how many
  users voted, whether it has ended and which answers won, whether the counts
  may be shown at all, and whether it was edited. Since 23 December 2026 an
  answer also carries who voted for it ("Who voted").
* Three operations on a timeline: `send_poll`, `vote_poll` and `end_poll`.
* The UniFFI facade carries all of it: `FfiPoll` inside
  `FfiEventKind::Poll`, and `create_poll`, `create_thread_poll`, `vote_poll`,
  `end_poll`, `poll_voters` and `poll_selections_after_press`.
* On Android: a poll bubble in the room, the thread page, the pinned list and
  the focused timeline; a tap votes; _End Poll_ in the long-press sheet; a
  _Poll_ entry in the attach menu that opens a page to write one, in the room
  and in a thread; a tap on the line under the answers opens a sheet of who
  voted for what.
* On the desktop: a poll row in the room, the thread view and a focused
  timeline; a click votes; _End Poll_ in the message menu; a _Poll_ entry in
  the composer's menu that opens a dialog to write one, in the room and in a
  thread; a click on the line under the answers opens a popover of who voted
  for what.
* The Android room list and a notification say "Poll: " and the question.

## Where polls were being dropped

Two places, one for each form.

**The unstable form was dropped by our own filter.** The SDK's timeline
aggregates it completely — a start becomes an item with a `PollState`, and
responses, ends and edits are folded into that item — and its own
`default_event_filter` lets the start through. `show_in_timeline`
(`commune-core/src/session/room/timeline.rs`) is an allow-list on top of that
filter and had no arm for it.

**The stable form is not aggregated by the SDK at all.** At the pinned
revision (`db02d6c` when this was written, and still at `matrix-sdk-0.21.0`,
checked on 23 December 2026) `default_event_filter` rejects `m.poll.start`, and the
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
what one chose oneself are not the result. `PollAnswer::voters` is withheld
with the counts ("Who voted").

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

## Who voted

Added on 23 December 2026. `PollAnswer::voters` is the user IDs of those
whose vote counts for the answer, each once.

* **It is withheld exactly when the count is.** `Poll::new` fills `voters`
  under the same `results_visible` test that zeroes `votes`, in the same
  expression, so there is no poll whose counts are hidden and whose names are
  not. A name is a count of one; an embedder that listed voters from anything
  but this field would be showing what the poll's author asked to keep back.
  Both applications also offer the list only when `results_visible`, but that
  is a courtesy — an empty list is what makes it safe.
* **The order.** For the stable form, the order the votes that count were
  cast in: `tally` now returns a `Vec` an answer where it returned a
  `BTreeSet`, sorted by the timestamp of each user's counting response and by
  user ID where two share one. A response that names one answer twice is one
  voter. **For the unstable form the order is by user ID**, because that is
  what the SDK hands over: `PollState::results()` goes through `ruma`'s
  `compile_unstable_poll_results`, which returns a `BTreeSet` of users, and
  the responses with their timestamps are private to `matrix-sdk-ui`. Vote
  order for the unstable form — which is the form nearly every poll is in —
  needs an accessor in the SDK or a second aggregation here, and neither was
  done. **Looked at again with the move to `matrix-sdk-0.21.0`**: the one
  change is that `PollResult::votes` holds `OwnedUserId`s where it held
  strings; `PollState::response_data` and `ResponseData` are still
  `pub(in crate::timeline)`, and ruma 0.18 still compiles the results into a
  set. So the order stays by user ID.
* **Not in `FfiPoll`.** The facade has `poll_voters(room_id, event_id)`,
  which returns an `FfiPollAnswerVoters { answer_id, user_ids }` an answer, in
  the order of the answers, found with `timeline_holding()` as a vote is. It
  is a call rather than a field of `FfiPollAnswer` because a timeline item
  crosses the boundary whole every time anything about it changes — a
  reaction, a receipt, one more vote — and a poll in a room of thousands
  would carry a string a voter on each of those, for a list that is opened
  rarely. The cost is that the list is fetched: Android asks when the sheet
  opens and again whenever the `FfiPoll` under it changes. The call returns
  nothing for an event that is not a poll in an open timeline, and empty
  lists while the results are kept back.
* **The desktop reads the field directly**, since its `Poll` is the core's.
  A `Poll` is cloned for each redraw of a row, and now clones its voters
  with it; that is a few thousand small allocations for the largest poll
  anybody has seen and was left alone.
* **A pending vote is not in the list.** Both applications draw their own
  vote before the server has it by adjusting the counts; the names are what
  the timeline counted, so for the moment between a press and its echo the
  count on the row can be one off from the names under it.
* **A stable poll in a thread or in the pinned list** has no voters, for the
  reason it has no votes there.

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
`poll_preview()` makes the line: "Poll: " and the question. The core's
`Room::latest_message()` uses it for the Android room list, and
`NotificationBody::of()` returns it as a `Text`. The SDK never offers a
stable poll as a room's latest event, so `latest_message()` finds the newest
one in the store itself (`doc/android-rooms.md`, "Fixes from the fourth
pass").

It is a `Text` rather than a variant of its own on purpose. The desktop
matches `NotificationBody` exhaustively, so a new variant would not compile
there until it had a sentence for it. The core's line is English. The
desktop does not use it: `notification_kind()` in
`src/session/notifications/mod.rs` reads the question itself and builds the
line with `gettext` ("On the desktop").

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
* **Who voted.** The line under the answers is tappable ("View votes" to a
  screen reader) when the poll has an event ID, `results_visible` and at
  least one voter. It opens `PollVotersSheet`, a `ModalBottomSheet`: the
  question, the same line, then each answer with its count and under it its
  voters — avatar, display name and user ID, the way the _Read By_ dialog
  lists readers, with the name and avatar from `composerMembers` and the
  localpart and initials for somebody who is not in that list. The sheet
  asks `CommuneState.pollVoters(eventId)` when it opens and again when the
  poll changes; "Loading…" stands under an answer that has votes until the
  first answer comes. The sheet belongs to the bubble, as the _Read By_
  dialog does, so it closes if the bubble is scrolled out of the list
  behind it. Built on 23 December 2026 and seen on no screen.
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

## On the desktop

Built on 22 December 2026 and seen in the hidden rig only ("Seen in the
desktop rig" at the end); the checks for a real screen are in
`doc/eyeball-tests.md` under "Polls on the desktop".

* **The switch.** `src/lib.rs` calls
  `commune_core::session::set_polls_in_timelines(true)` right after the
  application's name is set, before any session exists.
* **The stable form's hidden items.** The desktop's `Timeline`
  (`src/session/room/timeline/mod.rs`) keeps a `StablePolls` and counts it
  again after every batch of diffs that held an item of a stable poll type
  (`queue_stable_polls_count()` → `count_stable_polls()`, one idle callback a
  batch, with a generation number so that a slow count does not overwrite a
  newer one). A room that has never held a stable poll event never runs it.
  The count is asynchronous, and a row may not be drawn as "Unsupported
  event" while it runs, so **what is hidden is decided synchronously, by the
  event's type**: `Event::is_stable_poll_part()` is true for an
  `m.poll.response`, an `m.poll.end`, and an `m.poll.start` whose raw content
  carries an `m.replace` relation. The filter that hides state events hides
  those. This is a second copy of a rule `StablePolls::hides()` has — the
  one deliberate one — and it is broader by one case: an edit by somebody
  who was not the author is hidden here and ignored there, which is the same
  on screen.
* **Headers.** `update_items_headers()` skips the hidden items when it looks
  for the previous sender, or a poll after somebody's stable vote would lose
  its avatar and name. The core's `can_show_header()` is false for a poll, so
  the desktop's `Event::can_show_header()` adds `is_poll()`.
* **The poll.** `Event::poll()` is `StablePolls::poll_of(item, own_user_id)`
  through `Timeline::poll_of()`; when the count changes a stable poll, the
  timeline emits `item-changed` on that event so the row redraws.
  `Event::is_poll()` makes a poll a message for the menu, the reply and the
  reactions.
* **The row.** `message_row/poll.rs` and `poll.blp`, `MessagePoll`: an icon
  and the question, "Choose one" or "Choose up to N" while it can be voted
  in, "(edited)", the answers, and the line under them — "N votes", "No
  votes yet", "Results are shown when the poll ends", "Final results ·
  N votes". **An answer is a flat `GtkButton`** with a check or radio mark
  inside it that takes no input, the answer, and where `results_visible` the
  count and a `GtkLevelBar` at its share of the voters. A real
  `GtkCheckButton` was the first thought and was dropped: it toggles itself
  on a click, and the row must show what the core says, not what was
  pressed. The button has the accessible role of a radio button or a check
  box, the checked state, and a label that says everything the row draws —
  "Tea, your vote, 3 votes, winner". A winner is bold; once the poll has
  ended the other bars are dimmed and nothing can be pressed. Only stock
  libadwaita classes are used; there is no stylesheet entry for a poll.
  The question is not selectable: a selectable label takes the right click
  and shows GTK's own menu in place of the message's.
* **Who voted.** The line under the answers is a flat `GtkButton`
  (`footer_button`) around the label it always was. `has_voters()` — the
  results are visible and some answer has a voter — decides whether it takes
  input; when it does not, it cannot be targeted or focused and is disabled
  to a screen reader, so it is the plain line it was. A press calls
  `show_voters()`, which builds `voters_popover()`: a `GtkPopover` with the
  `avatar-row-list` class the reaction-senders popover has, a heading an
  answer ("Tea · 3 votes") and under it a `GtkListBox` of
  `MemberTimestampRow`s with no timestamp — the row the reaction and
  read-receipt popovers use. An answer nobody chose keeps its heading. A
  press on a voter opens their `UserProfileDialog`, as in the reaction
  popover. It is built in code in `poll.rs`, with no template of its own, and
  is filled by `fill_voters_popover()` from the poll the timeline counted.
  Since the second pass of 23 December it is filled again whenever the row
  is updated while it is open, keeping its scroll position, and closed if
  nobody is left to name or the row is given another event — it used to
  show the names of the press under a count that had moved on. The headings
  have margins of their own, and the shared `MemberTimestampRow` centers its
  text beside the avatar, which only shows where there is no timestamp line.
  The line and the answers have `focus-on-click` off: a press that took the
  focus scrolled a row that was partly out of view, the button moved from
  under the pointer before the press ended, and the first press opened
  nothing. There is no _View Votes_ entry in the message
  menu: the popover needs something to point at, and the line is it. Built
  on 23 December 2026 and **not seen, not even in the hidden rig**; in
  particular the flat button's padding moves the line a few pixels from
  where the screenshots of 22 December had it.
* **Voting.** A press asks `poll.toggled(answer_id)` and sends the result
  with `Timeline::vote_poll()`. The new selection is drawn at once
  (`poll_with_pending`, as on Android: marks moved, counts adjusted where
  visible), and dropped when the timeline agrees, when the send fails (with
  a toast), and after fifteen seconds regardless. A press on one answer too
  many toasts "This poll takes up to N answers".
* **The menu.** A poll gets what a text gets — reactions, _Reply_, _Reply in
  Thread_, _Pin_, _Copy Message Link_, _Properties_, _Report…_, _Remove_ —
  and _Copy Text_ copies the question. _Edit_ is not offered. **_End Poll_**
  (`event.end-poll` in `event_actions/group.rs`, its own section in
  `context_menu.blp`) is there when the poll is open, has an event ID, and
  is ours or we can redact others'; it asks first, with a destructive
  button. The desktop has no _Forward…_ and no _Select_ for any message, so
  there is none for a poll.
* **A reply to a poll** quotes "Poll: " and the question
  (`poll_summary()` in `src/utils/matrix/mod.rs`), in the row and in the
  composer's reply bar — `MessageEventSource::msgtype()` hands the bar a
  plain text of that line. So does the pinned list's row. A reply to a poll
  saved in a draft is not restored as a reply: the draft code only knows
  room messages.
* **Making one.** _Poll_ in the composer's "more" menu
  (`message-toolbar.create-poll`), hidden where one cannot send.
  `message_toolbar/poll_dialog.rs` and `.blp`, `PollCreateDialog`, an
  `AdwDialog`: the question, two answers to start with and _Add Answer_ up
  to twenty, each with a remove button that is disabled at two, _Allow
  Multiple Answers_ and _Show Results Only After the Poll Ends_. Enter in an
  answer moves to the next or adds one. _Send_ is enabled once there is a
  question and two answers that are not blank; it goes through
  `Timeline::send_poll()` on **the timeline the history shows**, which is
  what puts a poll made in the thread view into the thread. The dialog
  closes when the core has taken the poll and shows the error in its own
  toast when it has not.
* **Errors.** `poll_error_message()` in `src/utils/matrix/mod.rs` is the
  `gettext` rendering of every `PollError`.
* **Notifications.** `notification_kind()` wraps `NotificationBody::of()`
  and returns the translated "Poll: question" for a start event in either
  form. A `Poll` variant in the core would be tidier and waits for the core
  to be open for editing from this side.
* **The sidebar** has no message preview on the desktop, so there is nothing
  to say "Poll: " in.

## Testing

`cargo test --features ffi --lib` runs twenty tests in `poll.rs` — the
counting, the undisclosed rule, winners, the voters of an answer in the order
they voted and kept back with the counts, the press rule, the checks before a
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
  `FfiEventKind::Poll`, `FfiPollAnswerVoters`, the six exports, the room-list
  line, the reply quote, the hidden items.
* `commune-core/examples/poll_probe.rs`.
* `android-kotlin/…/ui/PollBubble.kt` — `PollBody`, `pollWithPending`,
  `PollVotersSheet`, `EndPollDialog`, `PollCreatePage`.
* `android-kotlin/…/ui/MembersScreen.kt` — `MemberAvatar` is `internal` for
  the sheet.
* `android-kotlin/…/ui/RoomScreen.kt` — the bubble's poll arm, the sheet's
  _End Poll_ and _Copy Text_, the attach menu's _Poll_.
* `android-kotlin/…/ui/ThreadScreen.kt` — the same entry and page.
* `android-kotlin/…/CommuneState.kt` — `pressPollAnswer`, `pendingPollVotes`,
  `canEndPoll`, `endPoll`, `pollVoters`, the poll page's state, `sendPoll`.
* `android-kotlin/…/core/commune_core.kt` — regenerated.
* `src/lib.rs` — the switch.
* `src/session/room/timeline/mod.rs` — `StablePolls`, the count, the hidden
  items in the filter and in the headers, `poll_of()`, `send_poll()`,
  `vote_poll()`, `end_poll()`.
* `src/session/room/timeline/event/mod.rs` — `is_poll()`, `poll()`,
  `is_stable_poll_part()`, the header override.
* `src/session_view/room_history/message_row/poll.rs`, `poll.blp` — the row,
  and `voters_popover()`.
  `content.rs` beside them builds it, and the quote of a poll.
* `src/session_view/room_history/message_toolbar/poll_dialog.rs`,
  `poll_dialog.blp` — the dialog; `mod.rs` and `mod.blp` there, the menu
  entry.
* `src/session_view/room_history/event_actions/group.rs`,
  `context_menu.blp` — _End Poll_ and _Copy Text_.
* `src/session_view/room_history/message_toolbar/composer_state.rs`,
  `pinned/row.rs`, `src/session/notifications/mod.rs`,
  `src/utils/matrix/mod.rs` — the "Poll: question" line and the error
  sentences.

## Rebase guide

* Upstream Fractal has no polls, so the new files conflict with nothing. The
  places a rebase can lose are the edits to upstream's files: the filter and
  `update_items_headers()` in `timeline/mod.rs` (lose them and stable votes
  come back as "Unsupported event" rows, or a poll loses its header), the
  poll arm at the top of `update_for_event` in `message_row/content.rs`, and
  `Event::is_message_like()`, which the menu hangs on.
* **An SDK bump is what to watch.** If the SDK starts aggregating the stable
  form, `default_event_filter` will pass `m.poll.start` and the items will
  stop being `MsgLikeKind::Other`: `stable_poll_type()` then finds nothing,
  the stable aggregation quietly does nothing, and whatever the SDK makes of
  the stable form is read by `Poll::from_state` or by nothing. Check the
  stable rows of the probe's `dump` after any bump; when the SDK does it
  properly, delete `StablePolls` and the filter's first block.
* `PollState::results()` is the only way into the SDK's poll state — its
  fields are private — and `PollResult::votes` is a map of answer ID to user
  IDs (typed since `matrix-sdk` 0.20; strings before). A change to either
  fails the build in `Poll::from_state`. If a bump makes the responses or
  their timestamps readable, order the unstable form's voters by them there
  and correct "Who voted".
* The voters popover leans on two of upstream's pieces: `MemberTimestampRow`
  and the `avatar-row-list` class in `_common.scss`. If upstream reshapes the
  reaction-senders popover, this one follows it.
* The poll types in `ruma` are behind `unstable-msc3381`, which `commune-core`
  does not name: `matrix-sdk-ui` turns it on, and features unify. If the SDK
  ever drops it the build fails on `ruma::events::poll`; add the feature to
  both `Cargo.toml`s then, which must stay identical.
* `NotificationBody::of_message()` gained two arms; an upstream change to the
  notification kinds lands in the application's copy of the sentence, not
  here.

## Not done

* On the desktop: a poll in the search results and in the threads list is
  whatever those made of an unknown event; a draft's reply to a poll is
  dropped.
* **Editing a poll.** An edit made elsewhere is shown, with "(edited)"; one
  cannot be made here.
* **A stable poll's votes in a thread or in the pinned list**, as above.
* **Vote order for the unstable form's voters**, and when each voted, as
  under "Who voted".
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

## Seen in the desktop rig

22 December 2026, uncommitted on top of `9dbbfa58`, in the hidden rig of
`testing/headless/` as alice against the throwaway Synapse. Everything below
was a screenshot, and every send was read back from the server.

* The seeded room "Polls": every state draws — both forms, disclosed with
  bars and counts, undisclosed with "Results are shown when the poll ends",
  ended with "Final results", bold winners and dimmed losers, "(edited)" and
  "Choose up to 2"; no stable vote, end or edit is a row; a poll after hidden
  votes keeps its avatar and name; a reply quotes "Poll: question".
* A click on "Yes" in "Made on Android?" moved the mark at once and sent an
  unstable response; _End Poll_ asked, sent the end, the row went to "Final
  results · 1 vote" and the entry left the menu.
* A stable poll: a vote, a second answer, a third refused with the toast, a
  vote taken back — `m.poll.response` each time, `m.selections` as drawn.
* The dialog sent "Made on desktop: which color?" with three answers and
  multiple choice; Enter added an answer, remove and add worked. In the
  thread view it sent a poll with `rel_type: m.thread` on the right root; in
  "Polls (encrypted)" an undisclosed one, voted in, as `m.room.encrypted`.
* A reply to a poll from the composer: the bar and the sent row both quote
  the question. _Remove_ on a poll removed it. Two polls pinned from the
  server show as "Poll: question" in the pinned list, and a click goes to
  the poll.
* The accessibility tree reads "radio button: Cats, 2 votes, winner" and
  "check box: Chips, 1 vote".

Not looked at: the notification, _Copy Text_'s clipboard, _Pin_ pressed from
the menu, the bubble layout, the dark theme, a narrow window, a keyboard-only
vote, a poll in a focused timeline, twenty answers, a failed send.
