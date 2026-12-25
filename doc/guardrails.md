# Guardrails — downstream implementation notes

Three small guards from the 26 August SDK audit's "smaller wins" list,
built 26 August 2026 in one sitting, plus two entries the audit priced
and this round declined. None of them is a feature; each is a mistake
the app used to let happen.

## A duplicate direct chat is not created

`User::get_or_create_direct_chat` checked only the local heuristic — a
joined room whose computed direct member matches — before creating a new
room. The SDK's `Client::get_dm_room()` reads `m.direct` itself, so it
still finds the direct chat whose membership does not currently look
like one (the other side left, the room not yet recomputed), which is
exactly the case that used to end in a duplicate. It is asked second,
after the local check and before creating.

## Logging out the last device says what it costs

The logout page hedged: "if this is your last connected session…".
`Recovery::is_last_device()` answers the question, so when verification
or recovery is not set up the warning now says plainly that this _is_
the last session and encrypted messages will be lost for good. An error
from the check keeps the hedged sentence — guessing "not last" would
soften a warning that exists to be heard.

## A too-large file is refused before the upload

`Client::load_or_fetch_max_upload_size()` is asked before an attachment
is sent — the answer is cached after the first ask — and a file over the
homeserver's limit gets a toast naming the limit instead of a full
upload that ends in a refusal. When the limit cannot be had, the upload
proceeds and the server stays the judge.

## From the desktop pass of 22 December 2026

A test pass in the hidden rig (`testing/headless/`) found two ways the
application stopped for good or grew without end, and a few smaller things.
None is a feature either.

### A video player is never dropped on the main thread

`release_player()` in `src/components/media/video_player.rs` is where every
`gst_play::Play` this application makes must end, and its comment is the long
form of this. In short there are two threads that must not drop the last
reference:

* **The main thread**, because `gst_play_dispose()` joins the player's thread,
  that thread waits for the streaming threads, and the streaming threads are
  inside `gtk4paintablesink`'s state change waiting for the main context. A
  timeline video row disposed while its player was starting froze the window
  for good: seen twice, once on opening a room and once within twenty quick
  room switches.
* **The player's own thread**, because a message `GstPlay` posts holds a
  reference to the player, and a bus that is flushing frees the message where
  it is posted. If that was the last reference the player is disposed and
  freed inside the function that posted the message. The first version of
  the fix set the bus flushing and segfaulted within forty switches.

So the widget removes its bus watch, hands the player to a short-lived
`play-release` thread, and that thread empties the bus for as long as anything
still holds the player. `VideoPlayer` builds its `Play` in code now, not in the
template: a template child is released by GTK, on the main thread, with no
say in it. `GstMediaStream` (macOS, Windows, Android) ends its player the
same way; that half was type-checked on Linux and has **not been run** on any
of the three.

### The viewer does not use `gtk_video_set_file()`

On a `GtkVideo` that is already realized, `gtk_video_set_file()` realizes the
stream it creates and then `gtk_video_set_media_stream()` realizes it again.
Each takes a reference to the stream; unrealizing gives one back. The stream,
its `GstPlay`, that player's thread and the frames its pipeline held then live
until the process ends. The media viewer keeps one `GtkVideo` and is realized
by the time a file arrives, so every video after the first leaked: one
`GstPlay` thread and 150 to 200 MB each, measured. Read in GTK 4.24.1,
`gtk/gtkvideo.c`.

`set_video_file()` in `content_viewer.rs` makes the `GtkMediaFile` itself and
uses `set_media_stream()`, which realizes once; `clear_video()` unsets the
stream the same way, since `set_file(NULL)` does nothing for a file that was
never set. After the change eight open-and-close cycles left the thread count
where it started.

### Backing out of a login says whether the device is gone

`Login::drop_session()` logged the half-set-up session out and threw the
result away. It now logs a line when the device is gone and shows a toast
when it could not be removed, and in that case the session's data stays so
the account is there at the next launch to be logged out properly. The
report that started this — the device left logged in after pressing Back on
the session setup — **could not be reproduced**: three attempts in the rig,
from the verification page, from _Reset Account Recovery_ and three seconds
after logging in, each removed the device from the homeserver's list within
half a second.

### Smaller ones

* **The viewer's fallback page can be read.** A video that could not be
  fetched showed _Video not Playable_ in the theme's dark text on the
  viewer's black. `MediaContentViewer::set_on_dark_background()` gives the
  fallback page libadwaita's `osd` style, and the media viewer calls it.
* **Nobody is offered to report their own message**, and inside a thread's
  view no row offers _View Thread_ or _Reply in Thread_
  (`event_actions/group.rs`).
* **New Room follows the kind.** The heading, the button and the visibility
  group say _Space_ when a space is being made. They never did: the handler
  was on the _Room_ radio, and a radio group turns the old choice off before
  it turns the new one on, so the handler always read "not a space". It is
  on the _Space_ radio now. See `doc/spaces.md`.

## From the desktop pass of 23 December 2026

The second pass in the hidden rig (`desktop-pass2-report.md` in the QA
folder). Two of these are other people's bugs that this application was
standing in the way of.

### A label with a link does not take the application down under a screen reader

With any AT-SPI client attached — a screen reader, or the rig's own `ax.py` —
the application aborted in GTK's accessibility cache a room switch or two
after the client had read the timeline: `gtk_at_spi_context_to_ref: assertion
'GTK_IS_AT_SPI_CONTEXT (self)' failed`, then `g_variant_new: expected GVariant
of type '(so)'`. Six times in that pass, and at once in the first run of this
round.

**It is GTK's bug, and nothing this fork added causes it.** A debugger on a
GTK 4.24.1 built with symbols showed the whole of it inside GTK: a reader asks
for a `GtkLabel` that has a link, GTK realizes the label's accessibility
context and, before marking it realized, describes it; describing it counts
its children; `GtkLabel` makes its link objects the first time they are asked
for; a new link is realized and described at once, and describing it names
its parent, for which GTK realizes the label's context — a second time, since
it is not marked yet, under a second path. The cache now holds the context
under two paths and takes it out under one when the label is destroyed. The
other entry points at freed memory, and the next `GetItems` follows it.
Upstream fixed the cache in 4.25.1 (`5c7a8705`, "a11y: protect cached
contexts during GetItems", merge request 10672); 4.24.2 does not carry it,
and 4.24.1 is what this machine has. Fractal has the same crash: its
messages are labels with links too.

`src/utils/label_a11y_guard.rs` is the guard, installed from `startup()` on
Linux when GTK is older than 4.25.1. It replaces one entry of `GtkLabel`'s
`GtkAccessible` table, `get_first_accessible_child`: while the label's own
context is not realized the label says it has no children, so no link is made
in the middle of the label's realization; afterwards it answers as GTK wrote
it. A table entry rather than a subclass because `GtkLabel` cannot be
subclassed, and rather than a call at each place a label gets a link because
those places include libadwaita's own widgets. Only a reader's questions go
through it, so it costs nothing without one.

What it costs with one: the first description a reader gets of a label says
it has no children, and the links appear when the reader asks the label for
them. The links of a label are also reachable through the hypertext
interface, which is not touched. **No screen reader was run against it** —
the rig has `ax.py`, which walks the tree and is what crashed it before.

Seen in the rig, on the system's GTK 4.24.1: see "Seen in the rig" below.

### An event the SDK hands over twice is drawn once

Two polls were each drawn twice in a room, the older copy never updating
again. The server had one of each. It is not about polls: at the revision
of `matrix-sdk-ui` pinned then (`db02d6c`), `TimelineBuilder::build()` subscribes to the
room's event cache, then asks for the room's encryption state — a request to
the homeserver when it is not known — and only then reads what the cache
holds (`init_focus()`). An event that a sync delivers in between is in what
is read _and_ in the update that was waiting for the subscriber, and the
replay does not look for it: it is appended again, as an item of its own with
its own unique ID. Everything that happens to the event afterwards — a vote,
an edit, the end of a poll — is applied to the last item with that event ID,
so the first copy stays as it was. It lives as long as the room's timeline
does, which is until the application is restarted. Upstream fixed it on
9 October 2026 (`e3a21fd`, "fix(ui): Avoid duplicated events when building a
live timeline") by reading the initial events from the subscription itself;
the pin was from August then.

**The pin is past that fix since the SDK update of 23 December 2026**
(`matrix-sdk-0.21.0`, `4ce4c515`, which also has #7570 for the same symptom
after a lagging subscriber). `EventCache::subscribe`, which `2b1a28d` removed
and which was the reason the pin was not moved in the pass, is simply gone
from `session/mod.rs`: the cache is always on now and is fed by the sync
itself. Both guards below stay, as the net under the next cause.

**Found by reading, not reproduced**: the pass could not reproduce it on
demand, and neither could the round after it. The round that moved the pin
did not try on the old one; on the new one, five rounds of stopping both
applications and starting them with polls in both forms, votes and messages
arriving from two other users as the room opened showed every event once,
on the emulator and in the desktop rig, and neither log has the sentence.
That is what the fix predicts and not a proof of it, nor of the guards. What
was done instead:

* `build_sdk_timeline()` in the core asked for the encryption state itself
  before it built, so that the builder's own question was answered from
  memory and the window was as short as two awaits. **Removed with the pin
  move**: the builder no longer has the window.
* The desktop's `Timeline` (`src/session/room/timeline/mod.rs`) notices when
  an event is created under an event ID that another event already has, and
  once the whole list of changes is in, `check_duplicates()` looks for events
  whose entry in the event map is a different object. If there are any it
  logs a warning naming the room and the event IDs — **this line is the
  proof the theory lacks; if duplicates are seen again without it, the cause
  is something else** — and the filter hides the older copies.
* **Android has the same protection since the pin move, in the core.**
  `DuplicateGuard` (`commune-core/src/session/room/timeline.rs`) is asked by
  both of the facade's loops that turn the SDK's items into `FfiTimelineItem`s
  — `push_timeline_items()`, which is the room, the thread and the focused
  timeline, and `push_pinned_items()` — and the items it names are left out
  of the list that crosses the boundary, exactly as the items of a stable
  poll's votes are. So Kotlin never sees the older copy and has nothing to
  do. It logs the same sentence as the desktop, with the room, once for each
  change in what is duplicated rather than once an update.

  The rule is `superseded_positions()`, a function over (event ID, is it
  remote) pairs so that it can be tested without a timeline: of the items
  sharing an event ID the last remote one stays, or the last of them when
  none is remote. "Last" because the SDK applies a vote, an edit or the end
  of a poll to the last item it holds under the ID; "remote" because a local
  echo keeps its place at the end of the list and would otherwise win over
  the event it stands in for. An item with no event ID — a divider, the read
  marker, an echo the server has not answered — is never hidden, and an echo
  the server has answered is the only item under its ID until the event
  replaces it in place, so sending is untouched. It is one pass and one hash
  map an update, beside a loop that already converts every item an update;
  the set it returns is not allocated unless something is duplicated.

  It is in the core and not in Kotlin because the list is rebuilt there on
  every change anyway, because one place covers the four kinds of timeline,
  and because the core is where the item's event ID and origin are still
  typed. The desktop keeps its own: its rows are objects it holds on to, and
  the facade's loops are not in its path.

### A name is not markup

`Failed to set text 'Files & Audio' from markup` when a profile with shared
rooms opened. The row was built with `use_markup(false)` and the title in one
builder call, and the title was applied first. Fixed by setting them one
after the other, and the same mistake was looked for and found nearby:

* A row titled with a room or space name, a server name or an email address
  that left markup on: the space picker, the parent spaces in Room Details,
  the server ACL rows and the email rows. A space called "R&D" had an empty
  title.
* A display name or room name put between `<b>` and `</b>` without being
  escaped: all ten pages of the verification flow, the verification bar in a
  room, "… is typing…", and the restricted join rule's description. A user
  called "Tom & Jerry" made the whole sentence fail to be set — in the
  verification flow that is the instruction telling the user what to do.
  Each escapes the name with `glib::markup_escape_text()` now. These are
  upstream's lines; a rebase that takes theirs brings the mistake back
  without any conflict to announce it.

### A new room takes the keyboard

After _Create Room_ the new room opened and what was typed next went to the
main menu's button, because closing a dialog gives the focus back to whatever
had it when the dialog opened. `CreateRoomDialog` asks
`SessionView::focus_content()` for the composer once it has closed. That
function waits: the composer of a room made a moment ago is not there, since
the toolbar shows "no permission to write" until the room's power levels
arrive, and the first version of this fix put the focus on the room's title
instead — where a space typed next opened Room Details. It puts the focus on
the page, then tries the composer every tenth of a second for three seconds,
and gives up at once if the focus has moved from where it put it.
`CreateDirectChatDialog` does the same since the third pass, below.

### One map renderer, not one for each map

The pass saw the process at 1.2 GB after an afternoon and asked whether it
was a leak. It was, and a narrow one. Twenty rounds of twelve room switches
by pointer, on the build before this fix:

| | Resident | Anonymous | Threads | Descriptors |
| --- | --- | --- | --- | --- |
| At the start | 312 MB | 133 MB | 45 | 212 |
| After 5 rounds | 482 MB | 282 MB | 52 | 230 |
| After 10 rounds | 564 MB | 364 MB | 53 | 252 |
| After 20 rounds (240 switches) | 723 MB | 523 MB | 50 | 294 |
| A minute idle after that | 722 MB | 522 MB | 43 | 293 |

A straight line, about 1.7 MB a switch, that an idle minute does not give
back; and four descriptors a round, which an allocator holding on to freed
memory would not show. The threads do not grow.

Pairing each room with a quiet one found where: two rooms grew and ten did
not move by a kilobyte, and the two are the ones with a location message in
them. Every `LocationViewer` made its own `ShumateVectorRenderer` — the style
JSON parsed, two sprite sheets, and a connection to libshumate's tile cache —
and a debugger counted twelve viewers made and twelve dropped across six
visits while twelve more descriptors on `shumate/cache.db` stayed open. So
our widget goes and libshumate 1.7.0 keeps what the renderer made. That part
is theirs and upstream Fractal has it too; it was not followed into
libshumate.

`map_renderer()` in `src/components/media/location_viewer.rs` makes one
renderer for the thread and hands every map the same one, which is what a
map source is for. The same ten rounds afterwards: 386 MB at the start (the
two rooms had been opened once already), 440 MB after five rounds, 447 MB
after ten, 447 MB after an idle minute, descriptors 186 falling to 182. The
last five rounds add 8 MB, where they added 81 MB before. What is left was
not looked into: it may be the rest of what libshumate keeps for each map,
and it may be the allocator. A map still draws (`f3d_map1`).

### Scrolling to the end counts the rows when it scrolls

`scroll_down()` in `room_history/mod.rs` counted the rows, then scrolled to
the last one from an idle callback. If the room was changed in between for
one with fewer rows, GTK logged `gtk_list_view_scroll_to: assertion 'pos <
gtk_list_base_get_n_items'` and did nothing. Seen four times in sixty room
switches once the rig had a room of three rows beside one of hundreds, and
only with the main loop slowed by an accessibility client. The callback
counts again.

### Seen in the rig

On 23 December 2026, system GTK 4.24.1, the build of this round:

* **The accessibility crash.** Before the guard, with `ax.py tree` after
  each room switch: dead after one switch, and after two. With the guard:
  120 switches, a whole-tree walk after each, the application still up and
  no critical in its log; then 60 and 60 more on the later builds of the
  round, the same. Under a debugger on the GTK built with symbols, a
  breakpoint on a second realization of one context fired on the first walk
  without the guard and never in 30 switches with it.
* **A name is not markup.** Bob's profile lists "Files & Audio" and the log
  has no `from markup` line. The other rows and the verification pages were
  changed by reading and **not seen**: nothing in the rig has an ampersand
  in a space's, a server's or a user's name.
* **A new room takes the keyboard.** A room made from the menu, then keys
  with no click: they are in the composer. Seen failing first, as above.
* **An event drawn twice**: not seen, before or after.

## A long paragraph does not freeze the composer

Found on 23 December 2026: 70 KB pasted as one line froze the window for more
than four minutes. The composer walked its text with
`GtkTextIter::forward_cursor_position()`, whose cache of cursor positions
stops working after the first edit of a buffer: GTK clears it when the text
changed but does not store the new stamp (`_gtk_text_buffer_get_line_log_attrs()`
in 4.24.1), so it is cleared at every call. Each step then looks at the
whole paragraph.

Measured on a bare `GtkTextBuffer` that was edited once: 0.3 s for a
paragraph of 1000 characters, 1.2 s for 2000, 3 s for 4000, against 0.005 s
or less by `char`. The draft is checked while typing, so this was felt in a
long message and not only in a paste.

`ComposerParser::next_chunk()` and `is_buffer_empty()` go by `char`. The
search for a word in `completion_popover.rs` does too, through
`forward_word_char()` and `backward_word_char()`, which step over combining
marks so that a decomposed accent does not end the word. All of this is
upstream's code; keep ours in a rebase, and do not bring a cursor position
move back into a loop over the composer.

A second GTK bug showed up behind the first: after a paste longer than the
entry, the box grew but showed two lines at its top and nothing below. The
text view does not take over its new height while it is still scrolling to the
cursor. `settle_entry_height()` in `message_toolbar/mod.rs` asks for a new
allocation on each frame until it has, about a fifth of a second.
Reproduced in a bare `GtkSourceView`, nine pastes of nine, and gone in nine of
nine with the same loop.

Seen in the application on 23 December 2026, in the hidden rig: 20 KB pasted
in 1.8 s where it took 109 s, 70 KB in 3.9 s, and a key typed into 5 KB in
0.7 s where it took 3.7 s or more, all counting the test tool's own 0.7 s.

## From the third desktop pass — 23 December 2026

Found in the hidden rig. The fixes compile, what can be computed is tested,
and the causes in GTK were checked on a bare list view; **none was seen in the
application**.

### Media rows are filled when the media arrive a few at a time

`VisualMediaRowModel` rebuilt its rows from the one a change falls in. Events
are inserted between the last media and the loading item, so that was the
loading item's row, and a partial row above it was never completed. An
encrypted room is loaded twenty events at a time whatever they are, so the
batches hold a few media each, and the Media page showed rows of 5, 1, 3 and
2. The computation is in `visual_media_row_model/layout.rs` now, without GTK
objects, and its tests make many small changes and compare each result with
the rows made in one go.

### The Files and Audio pages open at the newest

A `GtkListView` holds on to the item it is scrolled to, and the first item was
the loading row: everything inserted before it was pushed out of the top. The
Media page scrolls back after every batch until its first load is over.
`hold_first_event()`, in `history_viewer/mod.rs`, does it once for the other
two, when the first event is inserted, so that the list holds that one and
somebody who scrolls during a long load is left alone.

### Lists on the Media page are white on black

libadwaita sets the text color of every `listview` to a view's, which is black
in the light style, over the white the page asks for. The list inherits its
color now, so the date headings can be read.

### One pixel from the bottom is the bottom

`GtkListView` turns its position into whole pixels at each allocation and can
lose one just after we scrolled to the end. The rounding only goes wrong when
there is little to scroll, up to about a screen or two, which is why it was a
short thread that showed it. `is_at_bottom()` wanted an exact
match, so the history stopped following its newest message and one's own reply
in a thread stayed below the composer. It accepts two pixels
(`BOTTOM_TOLERANCE`), which is less than any scroll made on purpose.

### New Direct Chat

A chat that was just made takes the keyboard, the way a new room does. Escape
closes the dialog from its search entry, which handles that key itself and
said so with `stop-search`, to nobody.

### The role of a sender's name does not change

GTK refuses a new accessible role once a screen reader has seen a widget, and
logs a critical. `MessageSenderName` switched between button and label when
the permissions changed. It is always a button now, disabled when the sender
cannot be mentioned.

`gtk_at_context_set_accessible_role: assertion '!self->realized' failed` is
another matter, and is **not fixed**. `gtk_widget_set_accessible_role()` checks
first, so our calls cannot reach that assertion; what is left is
`gtk_widget_root()`, for a widget whose context a reader realized before the
widget was in a window. Which widgets those are is not known.

## Declined, and why

* **Merging the receipt requests** (`send_multiple_receipts`): the read
  receipt and the fully-read marker fire on different clocks on purpose
  — the receipt promptly, the marker after a timeout and never from a
  thread. Folding them into one request would change when each moves to
  save one HTTP round trip.
* **The storage settings page** (`get_store_sizes`, `optimize_stores`,
  a configurable `MediaRetentionPolicy`): a page of its own, deferred
  whole rather than shipped as a stub. **Built on 25 December 2026**, less
  the configurable policy: `doc/storage.md`.

## Memory that was free and not given back

The third desktop pass saw memory grow by 0.6 MB for each change of room, most
of it in rooms with pictures. It was not a leak: `malloc_trim()`, called from a
debugger after 192 changes in and out of an encrypted room with pictures, took
the process from 639 MB to 239, where it had started at 196. glibc makes up to
eight heaps for each processor and keeps what is freed in them. `src/main.rs`
now limits it to two. The same 192 changes then stayed between 290 and 350 MB,
from the second dozen on. glibc on Linux only; macOS and Windows have their own
allocators and were not measured.

## Rebase guide

The third pass touched `VisualMediaRowModel` (ours), one line after
`set_model()` in the history viewers `file.rs` and `audio.rs`, `is_at_bottom()`
in `room_history/mod.rs`, the end of `create_direct_chat()`, and
`update_activatable()` in `sender_name.rs`; the last four are upstream's code.

The pass of 23 December moved the making of the map renderer out of
`LocationViewer::constructed()` into `map_renderer()`; upstream builds it in
`constructed()`, and taking theirs brings back a leaked database connection
for each map. It added `src/utils/label_a11y_guard.rs`, which is
self-contained and removes itself on a new enough GTK; its one line in
`Application::startup()` is the thing to keep. The escaped names are single
lines in upstream's files, listed under "A name is not markup". The duplicate
check is three additions to the desktop's `Timeline`: the two cells, the
`is_superseded()` test in the filter, and the lines at the end of
`update_with_diff_list()` and in `create_item()`. The SDK pin is past
`e3a21fd` now: the check stays as a diagnostic, the extra request in
`build_sdk_timeline()` is gone, and the core's `DuplicateGuard` is two lines
in each of the facade's two item loops.

The pass of 22 December rewrote `video_player.rs` around a `Play` built in
code (its `.blp` lost the `GstPlay.Play` object and the binding on the
picture), changed two functions at the top of `content_viewer.rs`, and
`drop_session()` in `login/mod.rs`. Upstream's `VideoPlayer` keeps the player
in the template; taking theirs brings the freeze back.

The original three are point edits: one early-return block in `user.rs`, one sentence
fork in `log_out_subpage.rs` (the warning update became async for it),
one pre-flight block at the top of the toolbar's `send_attachment`.
