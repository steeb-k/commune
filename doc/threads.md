# Threads — downstream implementation notes

Threading is a stable module of the Client-Server API (`m.thread` relations,
the `/threads` endpoint, per-thread receipts), not a proposal. This ledger
covers what this fork draws of it. The build order and the reasoning are in
`doc/gap-closing-plan.md`, round 4: three slices, built in three commits on
26 August 2026, the third of which moved the row into the implemented column
of `doc/spec-gaps.html`.

## Scope

**All three slices are built: a thread announces itself, can be read and
written, and can be found.** A message that is the root of a thread carries a
chip under its content — a thread icon and "N replies" — in every timeline
the ordinary message row draws. The chip opens the thread: the room history
swaps to a timeline holding the thread and nothing else, a banner over it
names the state and offers the way back, the composer at the bottom sends
into the thread, read receipts sent while reading it are the thread's own,
and the thread keeps a draft of its own. With somewhere to read them,
threaded replies do not land inline in the main timeline:
`hide_threaded_events` is on. The threads button in the room history's
header lists every thread of the room off the `/threads` endpoint, most
recent activity first — so a thread whose root has scrolled out of reach is
one press away. And a thread is **started** from any repliable message's
context menu: _Reply in Thread_ opens the thread view rooted at that
message, and the first send through the thread's composer creates the
thread on the wire.

## The summary is the server's, not ours

`ThreadSummary` (reply count, latest event, the user's own per-thread
receipts) arrives on `MsgLikeContent::thread_summary` without any request from
us. The SDK extracts it from the bundled `m.thread` aggregation the server
attaches under `unsigned.m.relations` — `extract_bundled_thread_summary` runs
in `TimelineEvent::new` (`matrix-sdk-common/src/deserialized_responses.rs:619`)
on every event constructed from raw, so it is present even when none of the
thread's replies has ever been loaded. The event cache, which the session
already subscribes to sync (`src/session/mod.rs:500-504`), recomputes the
summary as replies arrive and republishes the root item; that reaches the row
through `Event`'s unconditional `item-changed` emission
(`src/session/room/timeline/event/mod.rs:234`), which `MessageRow` already
listens to for related-event changes. The chip therefore updates live with no
plumbing of its own.

`Event::thread_summary()` is the only new accessor, beside `reply_to_id`,
reading `msg_like.thread_summary` the same way that one reads
`msg_like.in_reply_to`.

### Since `matrix-sdk` 0.20 it is ours after all — 23 December 2026

Everything above describes the SDK up to the pin of August 2026. The pin
moved to `matrix-sdk-0.21.0` on 23 December 2026 (`doc/sdk-unused.md`), and
the summary there is another thing:

* It is **the SDK's count of the replies it holds.** The event cache keeps a
  `ThreadInfo` for a thread it has a chunk of, with `number_of_replies` the
  length of that chunk (`ThreadEventCacheState::update_thread_summary()` in
  `matrix-sdk/src/event_cache/caches/thread/state.rs`), and the timeline
  reads the root's summary from there
  (`matrix-sdk-ui/src/timeline/controller/state_transaction.rs`, "Try to
  fetch the `SdkThreadSummary`").
* The bundled `m.thread` aggregation is only **a fallback for an event that
  just came off the network**: `TimelineEvent::thread_summary()` reads it
  from the event's JSON, and `strip_relations_from_event()`
  (`matrix-sdk/src/event_cache/persistence.rs`) takes the bundle out of
  every event before it is written to the cache.

So a root read back from the cache has no summary unless its thread was
loaded on this device, and a thread of eleven that received one reply while
the application ran says "1 reply". This was seen, on both applications,
the day the pin moved: the first start after the migration emptied the
cache, every root came off the network and every chip was there; after the
next restart there was not one chip in the thread test room or P2 Enc Room, with the
homeserver still bundling counts of 11, 16, 11 and 4 on `/messages` and
`/sync` alike. Nothing upstream changes this up to `cfcc7542`, the head of
`main` that day; the comment at the fallback says the cache "MUST HAVE
populated the `ThreadInfo`", and for a thread it never read it has not.

**What is done about it:** the count is asked of the homeserver.
`ThreadCounts` (`commune-core/src/session/room/thread_counts.rs`), one per
room and reached through `Room::thread_counts()`:

* `keep_fresh()` — called when a room is opened, by `push_timeline_items()`
  on Android and `RoomHistory::set_timeline()` on the desktop — walks
  `GET /rooms/{id}/threads` a hundred roots at a time, twenty pages at the
  most, and keeps `unsigned.m.relations.m.thread.count` of each. Nothing is
  decrypted: the count is outside the encrypted payload. Not more often
  than once a minute for a room.
* From then on it follows the room's event cache. `UpdateThreadSummary` is
  the SDK saying that a thread gained or lost an event; 400 ms after the
  first of a burst, `GET /rooms/{id}/event/{root}` is asked once for each
  root named, and its bundle read the same way.
* `replies(root, held_here)` is what both applications show: **the larger**
  of the homeserver's number and the SDK's. The SDK's can only be ahead by
  an echo of our own reply, and the homeserver's may be a little old.
* A change of the homeserver's number is not a change of any SDK item, so
  it has to be announced. The facade's loop waits on the counts beside the
  timeline's diffs and converts the items again; the desktop `Timeline`
  follows the counts in its `ObjectWatcher` and emits `item-changed` on
  the events whose number is another now (`thread_counts_changed()`).

`Event::thread_summary()` is private now and `Event::thread_replies()` is
what the chip and _View Thread_ ask; `ffi_thread_replies()` is the
facade's half. The thread list is untouched — the SDK's
`ThreadListService` asks the same endpoint and always had the homeserver's
count.

What this leaves:

* A homeserver without `/threads` (it is in the specification since v1.4)
  gives the SDK's count alone, as would no network: `load_all()` logs at
  debug level and tries again at the next opening of the room.
* A room with more than two thousand threads counts its two thousand most
  recently active ones.
* A reply removed from a thread that was never loaded here is not reported
  by the SDK, so the count is one too high until the room is next opened
  after a minute.
* A request for every incoming reply to a thread. One `GET /event` each,
  after the 400 ms, and none for a room that was never opened.

Seen on the emulator and in the hidden desktop rig on 23 December 2026:
the chips back after a restart (11, 16, 11 in the thread test room, 4 in P2 Enc Room,
which is encrypted), 16 becoming 17 on our own reply, 18 when bob replied
from elsewhere and 19 on a reply from the desktop, each on both. The
limits in the list above were not provoked. Three unit tests, over the
merge and over reading the bundle.

## The chip is the way in

The chip was a passive `Gtk.Box` for the day slice 1 stood alone — a button
that does nothing reads as broken — and became the way in when slice 2 landed:
a flat `Gtk.Button` whose action is `room-history.show-thread` with the root's
event ID as the target, set in `update_thread_chip`. The same action backs the
_View Thread_ context-menu entry, which appears on any event that names a
thread root or carries a thread summary.

Three visibility rules, all in `MessageRow::update_thread_chip`:

* **Zero replies means no chip.** `num_replies` can be zero when every reply
  in the thread has been redacted; announcing a thread with nothing to read is
  worse than announcing none.
* **Compact rows hide it**, under exactly the condition that hides the
  reaction list (`ContentFormat::Compact | Ellipsized`) — those formats are
  previews, and a preview does not need a reply count.
* **The thread's own view hides it.** The chip on the root would open the
  very view it sits in, and a thread-focused timeline does not keep the
  summary current, so the count would go stale on top of being redundant.

The same menu that carries _View Thread_ carries _Reply in Thread_ on any
repliable message that is in no thread — the entry that starts one. It only
activates `room-history.show-thread` with the message's own event ID: the
thread view opens on the future root, and the composer does the creating.
The threads panel's empty state names the entry.

The row's grid grew a row: the chip sits at row 3 between the reactions and
the read receipts, which moved to row 4, with the avatar's `row-span` grown to
match. The count string is `ngettext_f("1 reply", "{n} replies", …)`, which
put `message_row/mod.rs` into `po/POTFILES.in`.

## The thread view is the room history, not a sibling of it

The room history already knows how to display a timeline that is not the live
one — that is what a focused timeline is, swapped in by `focus_on_event()` and
swapped back out by `return_to_live()`. The thread view rides exactly that
mechanism rather than building a second stack of scrolling, pagination, sticky
and row machinery: `show_thread()` constructs `Timeline::new_threaded(room,
root)` — `TimelineFocus::Thread` underneath — and sets it as the displayed
timeline. Every row is the real `EventRow`, so context menus, reactions,
editing and read receipts all work in a thread without a line of new row code.

What tells the person where they are is an `Adw.Banner` — _Viewing a thread_,
with _Back to All Messages_ — revealed by binding to the timeline's
`is-thread` property. `return_to_live()` covers threads now, so the banner's
button, and anything else that returns to live, drops back to the room.

A thread timeline is deliberately **not** "live" in the app's sense
(`Timeline::is_live()` excludes it), but it is not focused either:

* Its bottom **is** the present — new thread events arrive from sync — so the
  history sticks to the bottom and scrolls down on entry, unlike a focused
  timeline. It could settle a pixel short and then not stick, which hid one's
  own reply: `doc/guardrails.md`, "One pixel from the bottom is the bottom".
* It paginates backwards through the SDK's thread pagination and never
  forwards; `has_reached_end` is true from birth.
* It does not show the room-wide typing row, is not preloaded, and does not
  drive the room's unread bookkeeping — those belong to the room's own live
  timeline.

## Composing, receipts and drafts are the thread's own

* **Sending needs no new send code.** The composer at the bottom of the room
  history is pointed at the thread timeline while one is shown — the
  `$compose_timeline` closure in `mod.blp` picks the displayed timeline when
  it is a thread and the room's live timeline otherwise. `Timeline::send` on a
  thread focus attaches the `m.thread` relation itself, and the thread
  timeline receives its own local echoes, which the live timeline never did
  for focused views.
* **Read receipts are scoped by the timeline they travel through.**
  `Room::send_receipt` became a thin wrapper over the new
  `Timeline::send_receipt`, and the room history sends `Read` receipts through
  the _displayed_ timeline — the SDK's `infer_thread_for_read_receipt` then
  stamps them with the thread. The `FullyRead` marker is _not_ sent from a
  thread view: it belongs to the room, and a thread event can sit far back in
  the room's own order, so moving the marker there would rewind it.
* **Drafts are per-thread, server-side.** The SDK's
  `save_composer_draft`/`load_composer_draft`/`clear_composer_draft` take an
  optional thread root, and `ComposerState` now carries one. The composer
  states map is keyed by `(room, thread root)`, so the room's half-typed
  message and each thread's are separate states — a draft typed for the room
  is never one thread-open away from being sent into the thread — and they
  survive restarts independently, compatible with other clients that do the
  same.

## `hide_threaded_events` is on, everywhere it exists

With somewhere to read a thread, threaded replies are hidden from the live
timeline (`TimelineFocus::Live { hide_threaded_events: true }`) and from the
non-threaded case of a focused timeline (`Automatic { hide_threaded_events:
true }`). The plan's ordering rule — never hide them before there is somewhere
else to read them — is satisfied in the same commit. A focused timeline whose
_target_ is a threaded event still shows the thread, which is what `Automatic`
means: a permalink or notification for a thread reply lands in the thread's
context rather than nowhere.

## The list is the service, mirrored

`ThreadList` (`src/session/room/thread_list.rs`) wraps the SDK's
`ThreadListService` the way `RoomSearch` wraps the search endpoint: a
`gio::ListStore` of `ThreadListEntry` objects, a `LoadingState`, and a
`load_more()` that asks the service to paginate. The service owns the truth —
it fetches pages from `/threads`, resolves sender profiles, parses content,
and rewrites an item in place when a new thread event arrives from sync — and
the model only mirrors its `VectorDiff`s into the `GListModel`, mapping each
item to a fresh entry object. A `Set` diff therefore replaces the row
wholesale, which is what keeps the reply count and the latest-reply preview
current without any binding plumbing.

The service only rewrites the threads it has already fetched — it never
inserts a thread rooted after its pages were built — so the panel rebuilds
the list from a fresh request every time it is mapped. Opening the threads
list always shows the server's current answer, and a list left open still
updates row by row.

The service spawns its live-update task at construction, so it is built
inside the Tokio runtime and dropped (aborting the task) when the view lets
go of the model — which happens when the room changes, the same lazy
lifecycle as the pinned view: nothing is fetched until the first time the
threads page is mapped.

The view (`src/session_view/room_history/threads/`) is the search page's
shape: a stack of loading/empty/error/results, a `GtkListView` of cut-down
rows — avatar, root sender, timestamp, a two-line preview of the root, and a
dimmed line with the thread icon, the reply count and the latest reply — and
pagination when the scroll approaches the bottom. Activating a row closes the
list and calls `show_thread()`, so the list is the finder and the thread view
stays the reader. The header button is a toggle like the search one, always
visible; unlike pinned messages there is no cheap "has threads" signal to
gate it on, and an empty list page says so. The pinned and threads toggles
put each other out: only one list takes the place of the timeline.

A one-line preview cannot use the real message widgets, so
`content_preview()` flattens `TimelineItemContent` to a sentence — a
message's body, a sticker's, or a phrase for redacted and undecryptable
events. The thread banner from slice 2 is _not_ revealed over the threads
list, even when the displayed timeline is a thread: the list is where
somebody goes to switch threads, and a banner saying they are viewing one
would only confuse.

## The icon is ours

`thread-symbolic.svg` (a speech bubble with two lines knocked out,
`fill-rule="evenodd"`) is hand-drawn for this, since neither the app's icon
set nor the subset of the Adwaita theme we can rely on across the three
platforms carries a thread glyph. It lives with the other action icons and is
registered in `resources.gresource.xml`.

## Files

* `src/session/room/timeline/mod.rs` — `new_threaded()`, the `thread_root`
  state and `is-thread` property, the `TimelineFocus` branches with
  `hide_threaded_events`, and `send_receipt()` (moved here from `Room`, which
  now delegates).
* `src/session/room/timeline/event/mod.rs` — `thread_replies()`, the
  private `thread_summary()` under it, and the `thread_root()` accessor.
* `commune-core/src/session/room/thread_counts.rs` — `ThreadCounts`, the
  homeserver's reply count of every thread of a room; see "Since
  `matrix-sdk` 0.20 it is ours after all".
* `src/session_view/room_history/mod.rs` + `mod.blp` — the
  `room-history.show-thread` action, `show_thread()`, the thread banner, the
  `$compose_timeline` closure, thread-aware `return_to_live()`, and the
  receipt changes.
* `src/session_view/room_history/message_row/mod.blp` + `mod.rs` — the chip
  (a button since slice 2), and the re-rowed grid.
* `src/session_view/room_history/event_actions/group.rs` +
  `context_menu.blp` — the _View Thread_ entry.
* `src/session_view/room_history/message_toolbar/mod.rs` +
  `composer_state.rs` — per-thread composer states and drafts.
* `src/session/room/thread_list.rs` — `ThreadList` and `ThreadListEntry`,
  wrapping `ThreadListService`.
* `src/session_view/room_history/threads/` — the list page and its row.
* `data/resources/icons/scalable/actions/thread-symbolic.svg` +
  `resources.gresource.xml`.
* `data/resources/stylesheet/_room_history.scss` — `.thread-chip`.
* `testing/local-homeserver.sh` — `seed_thread()`: two threads in Invite
  Room — alice's root with three replies from bob, bob's root with one from
  alice — each behind a marker of its own so an old seed picks them up on the
  next `up`.

## The Android thread view

The Kotlin application draws a thread as a screen of its own
(`ui/ThreadScreen.kt`) over the room, on the same `Timeline` composable the
room uses, and reaches it from the chip under a root and from the long-press
sheet. What it shows comes through three calls on `commune-core`'s facade —
`set_thread_listener`, `clear_thread_listener`, `paginate_thread_backwards` —
and what it sends through six: `send_thread_message`,
`send_thread_attachment`, `send_thread_voice_message`, `send_thread_sticker`,
`send_thread_gif` and `send_thread_location`.

**Status: rewritten on 22 December 2026 and not yet seen on a screen.** Until
then the screen opened empty and stayed empty, for every thread. The checks
are in `doc/eyeball-android.md` under the section of that date.
The composer half — everything but text — is the third round of the same day,
was seen on the emulator, and has its own section there.

* **A thread is fetched; it is not simply there.** The SDK's thread timeline
  starts with what the event cache already holds of the thread, which for a
  thread never opened is nothing, and it is filled by paginating backwards:
  each page is a batch of replies from `/relations`, and the root is added
  when the start is reached. The GTK history paginates whatever timeline it
  displays as its top comes into view, so the desktop never had to know
  this. The facade subscribed and never paginated. `paginate_thread_backwards`
  is the missing half; `CommuneState.openThread` calls it once, repeats it
  while nothing has arrived, and from then on the timeline asks for a page
  whenever its top is in view, as the room does (`doc/android-room-screen.md`,
  "Older history is a condition"). A long thread therefore opens on its
  newest replies and loads back towards the root as it is scrolled.
* **The facade keeps the open thread's timeline.** `Room::thread_timeline()`
  makes a fresh timeline each call, by design, and the facade used to call it
  once for the listener and again for every send. `CoreApp::open_thread` now
  holds the one the listener follows — set by `set_thread_listener`, dropped
  by `clear_thread_listener` — and pagination and sending go through it.
* **That is also what fixes the reply fallback.** A message sent into a
  thread carries `m.in_reply_to` with `is_falling_back: true` for clients
  without threads, and the specification points it at the latest event of
  the thread. The SDK fills it from the timeline the message is sent
  through, and resorts to the root when that timeline is empty — which the
  timeline made for the send alone always was. Sent through the displayed
  timeline, the fallback names the newest event on screen. A thread sent
  into before its first page has landed still falls back to the root; the
  SDK says as much in its own comment.
* **The loading state is the screen's.** `threadLoading` draws the loading
  face until the first items arrive or the start is reached, and
  `threadFailed` a line saying the thread could not be loaded;
  `paginatingThread` draws the same spinner at the top that the room draws.
  A request that ends after the thread was closed is told apart by
  `threadVisit` and changes nothing.
* **Reply in Thread.** The long-press sheet in the room carries _Reply in
  Thread_ on a text, media or location message that has an event ID, and
  _View Thread_ when the message already has replies. Both only open the
  thread view on that message, as the desktop entry does: for a message
  with no replies the pagination reaches the start at once and adds the
  root, and the first send through the thread's composer creates the thread
  on the wire. The entry is offered from the room's own timeline only —
  threaded replies are hidden there, so any message in it is a root or free
  to become one — and not from the pinned list, where a pinned reply would
  be taken for a root.

* **The long-press sheet.** `ThreadScreen` composes `EventActionSheet` with
  `SheetPlace.Thread` (second round of 22 December 2026): reactions, Edit,
  Copy Text, Forward, Pin, Copy Message Link, Properties, Report and
  Remove. No _Reply in Thread_ — it is one — and no _Reply_ or _Select_:
  the thread's composer sends into the thread and has no reply to arm, and
  the selection bar is the room's. A reaction goes through
  `toggle_thread_reaction()` and the open thread's timeline, since the
  room's own timeline does not hold a threaded reply. An edit armed from the
  sheet shows over the thread's composer and is sent as an edit;
  `closeThread()` drops it with the sheet.

* **The thread's composer sends everything the room's does** (third round
  of 22 December 2026, seen on the emulator except the GIF). It was text
  alone: `ThreadScreen` gave `Composer` only `onSend`, so the attach button,
  the sticker button and the microphone were disabled. It now gets the same
  callbacks as the room's — _Photos and Videos_, _Take Photo_, _Record
  Video_, _Attach File_, _Share Location_, the sticker and GIF picker, the
  voice recorder — and composes the same preview page, location dialog,
  picker sheet and recording bar. Nothing in those knows about threads:
  `CommuneState` reads `openThreadRoot` at the moment a send is confirmed
  and calls the `send_thread_…` twin of the room's facade method. Each twin
  resolves the timeline with `CoreApp::thread_send_timeline()` — the open
  thread's, or one made for the send when the thread has been closed since —
  and from there runs the code the room's method runs, so the caption, the
  measured info, the thumbnail, the waveform and the upload progress are the
  same. The local echo is the thread timeline's, so "Sending…", the upload
  bar with _Cancel_, and "Not sent" with _Retry_ and _Discard_ are drawn in
  the thread by the `SendStateLine` the room uses.
* **What was begun on one page is not finished on another.** Opening a
  thread and leaving one both drop the files on the preview page, a location
  being confirmed, an open picker and a recording
  (`CommuneState.dropComposerWork`), as leaving the room always has. Files
  still being copied out of the picker when the page changes are deleted
  rather than queued for whichever composer is in front by then.
* **Mentions and emoticons.** The thread's composer completes `@name`,
  `:shortcode` from the packs and `:shortcode` from the emoji table, because
  it is handed the room's members and emoticons; `send_thread_message` takes
  the mentions and emoticons `send_message` takes and composes through the
  same `send_composed()`, `@room` gate included.
* **The core writes the thread relation itself.** Found by sending a text
  after a sticker: the homeserver answered "Cannot start threads from an
  event with a relation", and the message was drawn nowhere. The SDK's
  timeline, sent through with no relation, builds one from the newest event
  it holds — and takes the thread's root from _that event's_ relation,
  through `AnyMessageLikeEventContent::relation()`, which returns nothing
  for a sticker, a poll or a redacted event. With one of those newest, the
  SDK made it the root. `Timeline::thread_relation()` in
  `commune-core/src/session/room/timeline.rs` now makes the relation for a
  text or a location — the root from the timeline's focus, the fallback
  reply to the newest event — so the SDK adds nothing. An attachment's
  relation is made deeper, in the send queue, from an event ID alone, so
  `send_thread_attachment()` there hands the queue the newest event that is
  a message (`thread_reply_target()`), or the root; the fallback reply can
  then skip a sticker, and the thread is right. A sticker or a GIF sent
  into a thread was never affected: the SDK reads the root off the focus for
  those. **The GTK application sends the same way since 22 December 2026.**
  A text and a location go through `Timeline::send_message()` in
  `src/session/room/timeline/mod.rs`, which is the core's `send_message()`.
  An attachment — a file, a picture, a voice message — goes through the
  core's `send_attachment_with()`, which asks `thread_reply_target()` itself
  when the timeline is a thread's. Both were made public on 22 December 2026
  for this, and the desktop's copies of them — `Timeline::thread_reply_target()`
  and the toolbar's `send_thread_attachment()` — are deleted. A caption
  written in the attachment dialog rides the same call, in a room and in a
  thread: `body` is the caption and `filename` the file's name. Run in the
  hidden rig in a thread whose newest event was a sticker, with the copies
  still in place: the text and the file both arrived with
  `rel_type: m.thread` and the right root, the text's fallback reply naming
  the sticker and the file's naming the newest message. Run again through
  the core's function, with a captioned picture sent into a thread: the same
  relation, and the caption as `body`.
  **Still needed at `matrix-sdk-0.21.0`, checked by reading on 23 December
  2026.** `Timeline::send_with_extra_content()` now writes the relation of a
  sticker and of a poll from the focus, as before, but a message still goes
  through `Room::make_reply_event()`, which reads the thread off the
  replied-to event (`content.relation()`), and ruma 0.18's
  `AnyMessageLikeEventContent::relation()` still has no arm for a sticker or
  a poll start. `thread_relation()` and `thread_reply_target()` are as they
  were.

Media inside a thread is fetched, opened and saved, _Properties_ finds the
source of a threaded reply, and _Discard_ finds a local echo inside a
thread: the facade used to look all three up in the room's live timeline,
which hides the thread's replies, and now takes an item back to the timeline
that drew it. The thread timeline's unique IDs carry a prefix for that —
`doc/android-room-screen.md`, "An item belongs to its timeline", has the
mechanism, and the core half of it applies to the GTK application's thread
timelines too, harmlessly.

Not done on Android: the thread's composer keeps no draft — the room's is
one text per room in the SDK's store, and a thread's would need a key of its
own, as the desktop's composer states have — and a message in a thread cannot be
replied to individually. The threads list is not drawn. Going to a message that is a
reply inside a thread — from a search result, say — opens the thread's
events in the room screen's focused view, not in this one.

### A thread is read with a receipt of its own — 23 December 2026

Until this date the Android thread view sent no receipt at all. The room's
receipt is for the room's own timeline (`thread_id: main`), so the homeserver
went on counting every reply in a thread as unread however often the thread
was read: a room whose timeline was read to the end kept its badge, and every
start of the application announced "(11 unread)" for it again.

`Timeline` in `ui/RoomScreen.kt` takes an `onReadToEnd`, called whenever the
newest item is laid out on the display, and the thread screen passes
`CommuneState.threadReadToEnd()`, which coalesces bursts and calls the facade's
`mark_thread_read(room_id, root_event_id)`. That sends `Read` — or
`ReadPrivate`, as the session's setting says — through the open thread's
timeline, and the SDK scopes a receipt by the timeline it travels through, so
it goes out with `thread_id` set to the root. Not while the application is in
the background, as the room's is not.

`mark_thread_read_as(user_id, room_id, root_event_id, event_id)` is the same
receipt for a thread that is not open, by `Room::send_single_receipt` with
`ReceiptThread::Thread`: _Mark as read_ on the notification for a threaded
reply uses it, next to the room's receipt.

Both are on the facade only. Seen on the emulator against Synapse: the
thread's count in `unread_thread_notifications` went from 2 to nothing on
opening the thread, the receipt on the server carried the root as its
`thread_id`, and the room's badge and its notification stayed away after a
restart.

**The tap on that notification opens the thread** (third pass, 23 December
2026, finding C5). It opened the room, where the reply is not shown, and the
thread stayed unread until its chip was found. The notification's content
intent carries the thread's root and `CommuneState.openRoomById()` opens the
thread over the room; `doc/android-notifications.md`, "An invitation in the
first minute, and the tap on a thread reply". Seen on the emulator for both
accounts, the second through its account switch. The thread opens at its
newest reply and is not scrolled to the one the notification named — with
several unread they are the same place or near it.

### The receipt goes on an event of the thread — 23 December 2026

A thread whose newest reply had been removed could not be marked as read: the
receipt went on the newest event the thread's timeline had seen, the
redaction, and Synapse answered 400, "is not related to thread". A homeserver
goes by the relations it has stored. A redaction has none, and a removed reply
has lost its own.

`thread_receipt_target()` in `commune-core/src/session/room/thread_receipts.rs`
picks the newest event that still belongs to the thread: a reply, or an edit
of or a reaction to a reply that is still there. Somebody else's is preferred
over our own, since that is what is unread. It reads the thread's event cache,
and the relations in the store when the thread is not loaded.

* `Timeline::send_receipt_resolved()` uses it for every thread timeline, so
  **the desktop is fixed with it**: `Timeline::send_receipt()` in
  `src/session/room/timeline/mod.rs` goes through the same function.
* `mark_thread_read_as()` uses it through `Room::send_thread_receipt()`: the
  reply a notification names may have been removed since.
* With no event left there is nothing to send, and nothing is.

An unread thread keeps its room's badge up in the Android room list; the
desktop's does not count threads. `doc/android-rooms.md`, "Fixes from the
fourth pass".

### A thread that stopped at its newest few replies — 23 December 2026

Seen the same day as the receipt: a thread that had received replies while
it was not open (P2 Probe on the test server, a root and thirteen related
events) showed only its newest five or six replies after a restart, with no
root, and asked for nothing older; a thread of 35 in Dev Chat that nothing
new had arrived in paginated to its root as it should.

**The cause was the Kotlin timeline's request for the next page, not the
event cache and not the core.** Two things met.

* **What the SDK keeps of a thread it was not showing.** Every sync that
  carries an event of a thread appends to that thread's linked chunk a gap
  holding _the room's_ `prev_batch` and then a chunk with the events
  (`aggregate_timeline_for_threads` copies the token into each thread's
  share of the sync, `ThreadEventCacheState::handle_sync` pushes both). A
  thread whose replies arrived one sync at a time is therefore stored one
  reply to a chunk with a gap before each. After a restart only the last
  chunk is in memory, and `paginate_backwards` on a thread timeline is
  `run_backwards_once`: **one chunk a call**. A gap costs a `/relations`
  request from its token, whose answer is everything older — all of it
  already held, so the SDK drops the answer and the gap; an items chunk is
  read from the device and is one reply. So such a thread comes back a reply
  a page, every other page in under a millisecond, and a page that is an
  edit or a reaction adds no row at all. None of that is wrong: asked for
  page after page, the core walks to the first chunk and reports the start
  there, root included. `commune-core/examples/thread_probe.rs` shows it
  with a store that survives the run — a root, six replies, an edit and a
  reaction came back over twenty-two pages, none of them adding more than
  one row, and `reached start` was reported on the last and not before.
* **How the Android timeline asked.** `Timeline` in `ui/RoomScreen.kt` asks
  for a page while its top is in view, none is being fetched and there is
  one to fetch, as a `snapshotFlow` of that condition
  (`doc/android-room-screen.md`, "Older history is a condition"). A flow
  says nothing until its value changes, so "the end of each fetch puts it to
  the test again" depended on the flow being run while `paginatingThread`
  was up. A page read from the device was over before that: true before,
  true after, nothing said — and when that page had added no row, nothing
  was left to change. The log of the stalled thread ends with the request
  and its answer one millisecond apart, `More`, and no word from the flow
  again. The thread stopped at the first cached reply that was an edit or a
  reaction, which in P2 Probe was the edit before the six newest replies.
  The Dev Chat thread had no such chunks: a thread nothing arrived in is
  fetched in pages of twenty over the network, each slow enough to be seen.

**The fix** is on the Kotlin side alone: `CommuneState.pagesEnded` counts
the requests for a page that have ended, and both of `Timeline`'s flows —
older and newer — carry that count while their condition holds, so a page
ending is always a new value whether or not anybody saw it begin. It covers
the room's own timeline and the one focused on a message as well, which
could stop the same way on a page of hidden events read from the device.

Seen on the emulator against Synapse, with the SDK's event-cache trace
turned on for the run: on the build without the fix the P2 Probe thread
stopped at six replies, the last page answered `More`; with it, fourteen
pages on opening and a fifteenth, reporting the start, when the list was
scrolled to its top, with the root there and every reply under it. A second
thread, made in another room for this — six replies with an edit and a
reaction among them, read once, then five more events while it was closed
and a restart — showed its newest three replies without the fix and the
root and all eleven with it, in twenty-five pages.

**The desktop is not affected, by reading it:** the room history asks again
whenever the timeline's state returns to `Ready`, which every walk of
`paginate_backwards_while()` ends with, and walks several batches at a time
while its top is in view (`load_more_events_if_needed()` in
`src/session_view/room_history/mod.rs`). Not run for this.

**Left as it is:** the one-chunk pages themselves. A thread cached this way
costs a `/relations` request for every gap, each answering with the whole
thread before it and each thrown away; on a slow homeserver that is a reply
at a time arriving visibly. Asking the SDK for `run_backwards_until()`
would hide the trickle and not the requests, and the requests are the
SDK's — the room's token has no business in a thread's chunk. Worth a look
at the next SDK bump.

**Looked at, at `matrix-sdk-0.21.0`, on 23 December 2026: unchanged.**
`Timeline::paginate_backwards()` still asks a thread's cache for
`run_backwards_once()` — one chunk a call
(`matrix-sdk-ui/src/timeline/pagination.rs`) — so the walk in the core
stays.
`thread_probe` against the test server, a thread of sixteen:
from an empty store, eight replies held after a sync and the whole thread
with its root after one page; and the Android application paged the same
thread to its root after the migration had emptied its cache. A cache
holding the thread in single-reply chunks, which is what the trickle
needs, was not built again for this.

## Rebase guide

* Upstream Fractal has no thread UI at all; every file above is either ours or
  carries a small addition. The grid rows in `message_row/mod.blp` are the
  likely conflict — upstream editing the read-receipts row will collide with
  its move to row 4.
* The `item-changed` emission being unconditional is what keeps the chip live.
  If upstream ever makes that emission conditional on content it knows about,
  the chip stops updating and nothing else visibly breaks — check it after
  any rebase that touches `Event::update_item`.
* `ThreadSummary` is re-exported from `matrix_sdk_ui::timeline`; an SDK bump
  that moves or renames it fails the build loudly, which is fine.
* **At every SDK bump, restart twice and look at a room with threads that
  were never opened on the device.** If the chips are there after the second
  start with `ThreadCounts::replies()` made to return the SDK's number
  alone, upstream populates `ThreadInfo` from the bundle now and
  `thread_counts.rs` can go, with its two callers of `keep_fresh()`, the
  `select!` in `push_timeline_items()` and `thread_counts_changed()`. The
  build says nothing either way.
* The composer states map key grew from `Option<OwnedRoomId>` to
  `Option<(OwnedRoomId, Option<OwnedEventId>)>`. Upstream changes to
  `MessageToolbar::composer_state` will conflict there; the thread half of the
  key is the part to preserve.
* `Room::send_receipt`'s body lives in `Timeline::send_receipt` now. An
  upstream change to how receipts are sent lands there, and the room history's
  `update_read_receipts` must keep sending through the _displayed_ timeline,
  not the room.

## Not done

* Thread subscriptions (MSC4306) are out — off spec.
* The latest-event preview and per-thread unread state that `ThreadSummary`
  carries are not drawn; the chip is count-only.
* The room-wide typing row is not shown inside a thread view, and typing
  notifications sent while composing into a thread are the room's ordinary
  ones — the protocol has no per-thread typing.
* On the desktop, a notification for a thread reply opens a focused
  timeline filtered to the thread (the SDK's `Automatic` mode), not the
  thread view proper — close
  enough to read, and the chip on the root is the way into the real one.
