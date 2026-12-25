# The Android room screen's touch handling — downstream implementation notes

This file is the ledger for four things the Kotlin application's room screen
(`android-kotlin/app/src/main/java/io/github/steeb_k/commune/ui/RoomScreen.kt`)
does with a finger that it did not do before 15 October 2026: a long press
anywhere on a message opens its action sheet, a swipe towards the end edge
arms a reply, the attach menu opens without closing the keyboard, and the
attach menu can take a photo with the system camera. `doc/chat-bubbles.md` is
the GTK bubbled layout and says nothing about Android; the Kotlin bubble's
shape is the comment on `MessageBubble`, which points there for the
measurements. See `fork.md` for why none of this goes upstream.

**Status: built on 15 October 2026 and never seen on a screen**, emulator or
phone. The checks are in `doc/eyeball-android.md` under the section dated 15
October 2026.

## Long press anywhere on a message

The bubble's `combinedClickable` always opened the action sheet on a long
press, but the picture, the video poster, the "play video" row, the map, the
"open in maps" row and the link-preview card each had a plain `clickable` of
their own, and a clickable child takes the whole gesture, long press
included. The bubble never heard it, so the only way to reach "Save to
Downloads" for a picture was to find the sliver of bubble padding around it.

`MessageBubble` now builds one `onBubbleLongPress` — toggle selection in
select mode, otherwise `state.showActionSheet(event)` — and every one of those
children is a `combinedClickable` that hands its long press to it.
`UrlPreviewCard` takes it as a new `onLongClick` parameter, null by default so
its other callers are unchanged. The children's taps go through `childTap`,
which in select mode selects the message instead of opening the picture, the
player or the map, as a tap on the bubble's padding already did; the link card
does the same when it has been given `onLongClick`.

## Swipe to reply

`Modifier.swipeToReply(key, onReply)` in `RoomScreen.kt`, applied to the
message's outer row. The row follows the finger one for one up to 64dp, then
at a third of the pace up to a stop at 96dp, so the point of no return is felt
as the row getting heavier. A reply arrow (`Icons.AutoMirrored.Filled.Reply`,
in the primary colour) is drawn behind the row at the start edge and fades in
with the distance; the phone ticks once, a `LongPress` haptic, when the
threshold is crossed. Letting go past it calls `state.startReply(event)` and
the row springs back; letting go short of it only springs back. Only
horizontal drags are claimed, so the timeline still scrolls, and a drag that
begins on a code block's own sideways scroll moves the code. Distances run
from the start edge, so in a right-to-left layout the swipe and the arrow
mirror; the lambda form of `offset` is not mirrored by Compose, which is why
the modifier names the edge itself.

With `onReply` null the modifier returns `this` — no drag handler, no drawing.
Only `RoomScreen`'s own `Timeline` passes `onSwipeReply`, because the reply it
arms is the one the room's composer sends; the thread view and the pinned
list get null and their messages do not move. Within the room it is also null
for a message with no event ID yet (a local echo), for the "muted" kinds that
are not text, media or a location, and while messages are being selected.

## The attach menu keeps the keyboard

The composer's attach menu is a `DropdownMenu`, which is a popup window, and a
focusable popup takes window focus from the activity when it opens: the text
field lost focus, the keyboard closed, the room column's `imePadding()`
collapsed and the composer dropped to the bottom of the screen, taking the
menu that hangs off the attach button with it. The menu is now opened with
`PopupProperties(focusable = false, dismissOnClickOutside = true)`, so the
keyboard stays up and the menu appears above the composer where the button
is.

Two consequences, both deliberate. A non-focusable popup does not swallow the
outside tap that dismisses it, so a tap on the attach button itself would
close the menu on the press and open it again on the release; the button
therefore ignores a press within 300ms of an outside dismissal
(`attachMenuDismissedAt`, against `SystemClock.uptimeMillis()`). And a
non-focusable window never receives the back key, so back does not close the
menu: with the keyboard up the first back closes the keyboard anyway, and with
it down back leaves the room, which takes the menu with it.

## Take Photo

A "Take Photo" item in the attach menu, between "Attach File" and "Share
Location", present when `CommuneState.takePhoto` is set — which
`MainActivity.onCreate` does, and clears with the other activity callbacks.
`MainActivity.takePhoto()` asks for the `CAMERA` runtime permission through
the existing `state.ensureCameraPermission`. That is needed although the app
never opens the camera itself: `CAMERA` is declared in the manifest for calls
and the QR scanner, and an app that declares it and has not been granted it
is refused `IMAGE_CAPTURE` with a `SecurityException`.

It then clears `cacheDir/outgoing/camera/`, names a file
`IMG_yyyyMMdd_HHmmss.jpg` there, and hands the system camera app a
`FileProvider` URI for it through `ActivityResultContracts.TakePicture`. The
previous shot can be deleted at that point because `queueAttachmentsFromUris`
has long since copied it into `outgoing/`. A shot that comes back goes through
`queueAttachmentsFromUris` exactly as a picked file does, so it lands in the
same "Send File?" preview and nothing is sent until that is confirmed; a
cancelled shot's empty file is deleted. With no camera app, the file is
deleted and a toast says so.

`TakePicture` reports only whether a picture was taken, not where, so the
activity remembers `cameraUri`, and keeps it across a recreation in
`onSaveInstanceState` under `"camera_uri"`: rotating the phone inside the
camera app recreates this activity behind it.

The URI is served by the existing provider with the authority
`${applicationId}.updates`, which until now exposed only `cache/updates/` for
handing a downloaded APK to the installer. `res/xml/updates_paths.xml` gains a
second `cache-path`, `outgoing/camera/`. It is the same provider rather than a
second one because two `FileProvider`s in one manifest each need their own
subclass, and the authority keeps the name "updates" because `Updates.kt` and
`doc/updates.md` both name it. From API 30 an app sees only the packages it
declares an interest in, so the manifest gains a `<queries>` entry for
`android.media.action.IMAGE_CAPTURE`; without it the intent resolves to
nothing on a phone that has a camera.

## A launch intent is acted on once

`MainActivity.onCreate` acts on its launch intent — a share (`ACTION_SEND`,
`ACTION_SEND_MULTIPLE`, with or without a share target's
`EXTRA_SHORTCUT_ID`), a notification's or launcher shortcut's `room_id`, a
Matrix link, a login redirect, a call notification's answer or decline —
only when `savedInstanceState` is null and the intent does not carry
`FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`. `onNewIntent` is unguarded.

The reason is a user's report (December 2026): the same photo came up in the
"Send File?" preview on the first launch of every day, and Cancel never made
it stop. Android keeps the intent an activity was started with in the
system's record of the task, not in the app, and delivers that same intent to
`onCreate` every time it rebuilds the activity: after the process was killed
in the background, after the activity alone was destroyed, and (with the
history flag) when a finished task is reopened from Recents. So an app that
was cold-started by a share replayed the share on every relaunch for as long
as the task stayed in Recents. `handleShare` already set `intent.action =
null` after handling, but that changes the copy inside the process and is
gone with it; Cancel clears `pendingAttachment`, which is in memory too. A
share that arrived through `onNewIntent`, with the app already running, was
never affected, because the system does not keep those for a relaunch —
which is why it took one particular share to start it.

Both conditions are needed. Saved state covers a rebuild of a live activity
record, whose intent carries no history flag; the flag covers a task whose
activity was finished (back, on Android 11 and older) and is started afresh
from Recents with no saved state.

The same replay applied to every other launch intent: a task started by a
notification tap reopened that room after each process death, and one started
by a Matrix link ran the link again. The guard covers them all.

## Rebase guide

Nothing here is in a file Fractal has, so an upstream release cannot conflict
with it. Within the fork: anything new drawn inside `MessageBubble` that
answers a tap must also take `onBubbleLongPress`, or long press stops working
on it again; a new list that shows messages passes `onSwipeReply` only if its
composer is the room's. Anyone renaming the `updates` provider authority
changes `MainActivity.takePhoto` with it, and anyone narrowing
`updates_paths.xml` keeps `outgoing/camera/` or Take Photo stops resolving.
Anything new that `MainActivity.onCreate` reads from its launch intent goes
inside the `if (!replayed)` block, or it fires again after every process
death.

## The room keeps its place, and opens at the newest message

Changed on 17 December 2026, after 1.rc7.

A room opens at the newest message. It used to open at the oldest unread one
when it was opened from a notification, and hold the read marker there for
the visit; that is gone, with `jumpToUnread`, `completeUnreadJump` and
`suppressMarkRead`. A notification tap now opens the room like any other tap
and the room is marked read as it is shown.

The timeline's scroll state is `CommuneState.TimelineScroll` — the
`LazyListState`, whether the view is holding the bottom, and whether it has
landed — and `openRoom` makes a new one. It is in the state because the room
screen leaves composition whenever something covers it, the picture viewer
above all, and a screen that came back with a list of its own landed at the
bottom again however far up the reader had been. Going back from a picture
now returns to where the room was. A thread's timeline keeps its own, in the
screen.

The view goes back to holding the bottom only when a scroll ends there. It
used to do so whenever nothing was below, and that is also true for a moment
while the pictures on screen reload and have no height: back from the viewer,
the view was dragged to the bottom, and the two effects that hold the bottom
could chase each other. That is the likeliest cause of a report of the screen
flickering after going back from a picture at the bottom of a room until it
was scrolled up a little; the flicker itself was never reproduced on the
emulator, only the drag to the bottom was.

## The timeline fixes of 22 December 2026

Nine defects found on an emulator against a seeded homeserver, all of them
places where the GTK application was right and this screen was not. **Built
on 22 December 2026 and not yet seen on a screen**; the checks are in
`doc/eyeball-android.md` under the section of that date. The thread half is
in `doc/threads.md`, "The Android thread view".

### Older history is a condition, not an event

The room asked for a page of older history when the list's first visible
index changed to one near the top. A page that adds no rows changes no
index, and the room's timeline hides thread replies, so a run of them — 140
replies is seven pages of twenty — ended the scroll: one page was fetched,
nothing moved, and nothing asked for the next. With no sign of loading at
the top either, it read as the start of the room.

`Timeline` now takes `loadingOlder`, `canLoadOlder` and `onLoadOlder`, and
asks for a page whenever the top is in view, no page is being fetched and
there is one to fetch. The end of each fetch puts that to the test again, so
pages follow one another until rows arrive, the reader's place moves away
from the top, or the start is reached. For that the request has to say how
it ended: `paginate_backwards` on the facade returns an `FfiPagination` —
`More`, `ReachedStart` or `Failed` — where it returned nothing.
`CommuneState.paginatingOlder` is Compose state now, and `olderExhausted`
stops the asking at the start of the room and, for five seconds, after a
failure, so a room that cannot be paginated is not asked in a loop. A
timeline the SDK starts over (a gap it could not fill) loses its start item,
and an update without one clears `olderExhausted`. `roomVisit` tells a
request that ended after the room was left from one that belongs to it.

**"The end of each fetch" is a count, since 23 December 2026.** The asking
is a `snapshotFlow` of the condition, and a flow says nothing until its
value changes: the end of a fetch was only ever noticed as
`paginatingOlder` going up and coming down. A page that the event cache
answers from the device is over in under a millisecond, before the flow has
been run to see the flag up, and if that page also adds no row, nothing on
screen changes and nothing asks again. A thread cached one reply to a page
stopped that way at its newest few replies (`doc/threads.md`, "A thread
that stopped at its newest few replies", has the whole of it).
`CommuneState.pagesEnded` goes up when any request for a page ends, and the
flows for older and for newer history carry it while their condition
holds — `NOT_WANTED` otherwise — so every page that ends is a new value and
is followed by the next request.

The facade's request also builds the timeline before paginating it. A
timeline that was never built refuses to paginate, and the request that
follows opening a room could arrive before the listener's task had built
it, which made the first page of a room a matter of timing.

The spinner is a small disc drawn over the top of the list while a page is
being fetched and the top is in view. It is deliberately not a row of the
list: a lazy list holds its place by the key of its first visible item, and
a spinner row above the oldest message would be that item, so the page that
arrived under it would push the reader's place down the screen.

### Jump to latest, and a send goes to the bottom

A small floating button at the bottom end of the timeline, shown when the
view is not holding the bottom and there is something below. It only sets
`stickToBottom`; the effect that holds the bottom does the scrolling, and
keeps doing it as pictures measure in.

Sending while scrolled up now goes to the bottom too, in the room and in a
thread. The timeline watches for its last item becoming an own local echo
that is still being sent — what a send looks like from the list — and sets
`stickToBottom`. It is done there rather than in each of the state's send
functions because there are a dozen of them. An echo already in flight when
the screen comes back into composition does not count, so going back from
the picture viewer keeps its place.

### Names

A reply quote named the sender by the localpart of their ID, and state
lines named the member the event is about the same way while naming the
event's sender by display name, so "bob joined this room." stood next to
"Bob Fischer created this room.". `FfiInReplyTo` gains
`sender_display_name`, and the `Membership` and `ProfileChange` kinds gain
`user_display_name`: the name the event itself carries, else the room
member's, else nothing and the localpart is the fallback on this side.

A reply could also show "In reply to …" with no quote although the message
replied to was on screen: the SDK embeds the replied-to event only when it
holds it at the moment the reply is added. The facade's listeners
(`push_timeline_items`, which the room, the thread and the pinned list now
share) ask the SDK for the details of every reply that lacks them, once
each, as the GTK reply row does with `fetch_missing_details`; the SDK
republishes the item and the quote fills in. Until it does, the bubble
quotes a message that is in its own list from the list.

### The bubble header

The sender's name is one line and ellipsizes; the timestamp is one line that
does not wrap. A long display name used to take the row and leave the time a
column one character wide.

### Dates carry the year when it is not this one

`dayLabel()` formats a date divider with the year for any date outside the
current year, and the room search's result line does the same through
`isThisYear()`. The pinned list draws its dividers through the same
`Timeline`. The media history already wrote the year always.

### Editing keeps mentions

The editor was loaded from the message's plain body, where a mention is
only its name, and the edit was sent with no mentions at all: the pill and
the entry in `m.mentions` were both lost. `CommuneState.startEdit` now
builds the text through `editSource()`, which looks for the name of each of
the message's user pills in the body, in order, and rewrites it `@Name` —
the form the composer's completion writes and the send path finds a mention
by. `edit_message` on the facade takes the mentions and emoticons that
`send_message` takes and gates `@room` the same way; `sendEdit` passes the
mentions the message had that are still written in the text, with any the
completion added. It is the GTK composer's `set_edit_source`, with its
weakness: a pill's name that also stands earlier in the text as a plain
word is found there first.

### Rebase guide, for these

`Timeline`'s list sits in a `Box` so that the spinner and the jump button
can be drawn over it; the `LazyColumn` inside was left at its old
indentation to keep the change to a shared file small. Anything that sends
through a new timeline should send through the one that is displayed, for
the reason `doc/threads.md` gives. A change to an exported function's
signature in `facade.rs` needs the Kotlin bindings regenerated and the
native library rebuilt together, or the checksums disagree at load.

## Media in the room: frames, small copies, and a viewer that opens at once

Changed on 22 December 2026, after 1.rc9. Never seen on a screen; the checks
are in `doc/eyeball-android.md` under that date.

The report was one sentence: tapping a large photo or video looks like nothing
is happening until the file is fully downloaded, then it suddenly appears. It
had three causes, and they are fixed in three places.

**A bubble draws a small copy, in a frame it knows the size of.**
`ui/MediaBubbles.kt` holds `ImageBubble`, `VideoBubble` and `FileBubbleRow`;
`MessageBubble` only calls them. An image used to fetch its original with
`get_timeline_media` and draw nothing until all of it had come — a blurhash if
the sender had sent one, otherwise the file name as text — and could not be
tapped meanwhile. It now asks `get_timeline_media_preview(…, 720)`, which is,
in order: the thumbnail the sender attached; a copy the media repo scales, for
a plain image; the image itself, for an encrypted one without a thumbnail,
where nothing smaller exists. The frame is `Modifier.mediaFrame(ratio)`, sized
from the event's `info.w` and `info.h` — `FfiEventKind::Media` now carries
`width`, `height`, `size`, `duration_ms` and `mime_type` — so it is the same
size holding a blurhash as holding the picture and the timeline does not move.
An event that declares no size gets a 200 dp stand-in and moves once, as
before.

Decisions:

* **`mediaFrame` is a `layout` modifier, not `BoxWithConstraints`.** A bubble
  sits under ancestors that ask for intrinsic sizes, and a subcomposing layout
  cannot answer them.
* **The tap is taken by a layer over the picture**, not by the picture. A
  moving picture is drawn by an `ImageView` inside an `AndroidView`, and a GIF
  could not be opened. The layer takes the long press too, and still hands it
  to `onBubbleLongPress`; the rule in the rebase guide above holds.
* **GIF and WebP are followed by the original.** A small copy of one is a
  still, so `mayAnimate` — by MIME type, by extension when none is declared —
  fetches the original after the copy and swaps it in. Stickers are usually
  one of the two, and keep moving. Everything else stays a small copy until it
  is opened.
* **A picture that will not come says so.** A frame with a broken-picture
  glyph, "Could not load the picture" and "Tap to try again", where there used
  to be a file name. The tap asks again.
* **A video always has a frame**: the still it carries, else its blurhash,
  else a dark 16:9 box, with the play button over it and "1:23 · 58.0 MB" in
  the corner from `info.duration` and `info.size`. The bare "Play video" row is
  gone. A video whose file will not come says so in the viewer, with Try
  Again, rather than on a button that did nothing.
* **A file shows its size and opens on a tap.** `CommuneState.openTimelineFile`
  fetches it and `MediaFiles.view` hands it to `ACTION_VIEW`; the glyph is a
  spinner meanwhile and a second tap does not start a second fetch
  (`openingFiles`). No app for the type, or a file that will not come, is a
  toast that says which.

**The viewer opens before the file is there.** `CommuneState.viewerOpen` puts
it up; `viewerPages` is what it pages through and `viewerLoads` says where
each page's file stands — `MediaLoad.Loading`, `Ready(path)` or
`Failed(gone)`. `openTimelineImage`, `openMediaPlayer`, `openHistoryImage` and
`openHistoryPlayer` all only build pages and show the viewer; none waits for
anything. A page (`ViewerPage`) carries a `preview` — the small copy the
bubble or the grid was already showing — and a `load`. A picture page draws
the preview at once with a small spinner and puts the original over it when it
is decoded, never blinking to black between the two; a page with nothing to
show says "Loading" and the declared size. A video or audio page shows the
still, "Downloading · 58.0 MB" and Cancel — a bar and "12.3 of 58.0 MB" once
the homeserver begins to answer, see "The download is streamed" below — then
becomes the player. A page
that failed says whether the file is gone or could not be downloaded, with Try
Again. Swiping to a neighbor that has not been fetched shows the same thing
rather than a black page. Only the page on screen asks for its original; the
ones next door draw their small copies and wait, so that on a slow link they
do not take from the picture being looked at.

* **The fetches belong to the viewer**, in `CommuneState.loadViewerPage`, not
  to the page composable: a page that leaves the pager and comes back, or a
  screen rebuilt underneath, finds its fetch where it stood and does not start
  another. Closing the viewer — back, the arrow, Cancel, a swipe down —
  cancels every one of them and bumps `viewerGeneration`, so nothing can
  arrive for a viewer that is gone. The old `openMediaPlayer` waited in a
  thread and then set the viewer's path, whatever was on screen by then; a
  second tap started a second download.
* **Cancelling really stops the download.** `fetch_timeline_media` and
  `fetch_history_media` on the facade run the fetch on a task that is aborted
  when the call is dropped (`AbortOnDrop`), and UniFFI drops the call when the
  Kotlin coroutine is cancelled. `get_timeline_media` could not be used for
  this: it spawns tasks that outlive their caller, and answers `None` for
  every kind of failure. The new calls answer with `FfiMediaFetch`, the type
  the save of a room already had.
* **There was no progress bar, and that was the core's limit.** The SDK's
  `get_media_content` returns the whole file as a `Vec<u8>` and offers no
  stream, so neither `get_media_file` nor `fetch_media_file` has a byte count
  to pass on, and both hold the file in memory before writing it. That was
  the state of the first round; the second, below, is the core fetching the
  file itself.
* **Every media file is written under another name and renamed.**
  `get_media_file` used to write straight to the path its `exists()` check
  trusts, so a process killed during the write left half a file that was taken
  for the whole one ever after. `fetch_media_file` never did; since the second
  round neither does `get_media_file` — both go through `write_whole_file` and
  its `PartialFile`. Nothing else about `get_media_file` changed.

**The download is streamed, and says how far it has got.** Second round, also
22 December 2026, also never seen on a screen. `fetch_media_file_streamed` in
`commune-core/src/matrix/media.rs` reads the homeserver's answer a piece at a
time and writes it — decrypted on the way — to a `….partial-<pid>-<n>` file
beside the cache file, which is renamed into place only when it is whole. The
facade has it as `fetch_timeline_media_streamed` and
`fetch_history_media_streamed`, each taking an optional
`MediaProgressListener` (`on_progress(received, total)`); the viewer's pages
and `openTimelineFile` call those now. `fetch_timeline_media` and
`fetch_history_media` are still there and unchanged, and nothing in the
Kotlin application calls them any more.

In the viewer, `CommuneState.viewerProgress` holds what the listener last
said for each page being fetched, and `LoadingNotice` reads it: a spinner and
the declared size until the core says anything, then a bar that fills over
"Downloading · 12.3 of 58.0 MB" (`MediaFiles.formatProgress`, both numbers in
the unit of the total). A homeserver that does not announce a length — one
that compresses its answer — gets the spinner and what has arrived, measured
against the size the sender declared when that is plausible. The small ring
over a picture's preview fills the same way.

Decisions:

* **The request is the SDK's in everything but how its body is read.** It is
  built by the same ruma request types the SDK's `DefaultMediaFetcher` uses,
  with the same test for which endpoint — the authenticated
  `/_matrix/client/v1/media/download/…` where the homeserver supports it, the
  legacy `/_matrix/media/v3/download/…` where it does not — and sent on
  `Client::http_client()` with `Client::access_token()`, so the proxy, the
  TLS roots of `commune_core::tls` and the user agent are the session's own.
  There is no second HTTP client.
* **Anything but a successful answer is handed back to the SDK.** A 401
  wants a token refresh, a 429 wants a wait, and a 404 wants its Matrix error
  read; the SDK's request does all three. So a streamed fetch that is answered
  with a failure status drops the answer and calls `fetch_media_file`, before
  a byte has been written. So does a thumbnail request and a session with no
  access token. The cost is one extra request on a failure.
* **An encrypted file is decrypted as it streams, by the SDK's decryptor.**
  `matrix_sdk_base::crypto::AttachmentDecryptor` is what the SDK itself uses;
  it wraps a blocking reader and reads an empty read as the end of the
  attachment, checking the SHA-256 of the ciphertext there. `ChunkFeed` hands
  it one piece of the answer at a time and is never read while empty until the
  stream has ended. Plaintext reaches the partial file before the hash is
  known, which is why the rename waits for the verdict: a mismatch removes the
  partial file and answers `Gone`. `matrix-sdk-base` became a named dependency
  of `commune-core` for this one type; it was already in the tree at the same
  revision, and the application names it too.
* **Dropping the call leaves nothing.** `PartialFile` removes its file when
  it is dropped uncommitted, so a cancelled fetch, a failed one and a hash
  mismatch all clean up the same way. A process killed outright cannot, so the
  first streamed fetch of a process removes `….partial-…` files more than a
  day old.
* **A stall is an error, a long download is not.** There is no limit on the
  whole fetch. Sixty seconds without the answer beginning, or without a next
  piece, ends it as `Unreachable`, which the viewer shows with Try Again. An
  answer that ends short of its announced length is `Unreachable` too.
* **What is streamed stays out of the SDK's media store.** The store keeps
  media as blobs in SQLite, and `get_media_content(…, true)` puts every file
  it fetches there as well as in the cache directory — a second copy of a
  58 MB video. The streamed path writes the file and nothing else. It does
  read the store first: a file this session sent is already there, and is
  written out from it without a request.
* **The listener is called about a hundred times**, not once per piece:
  `ProgressMeter` reports every 1 % of the total, never less than 64 KiB or
  more than 1 MiB apart, plus the start and the end. It is called on a thread
  of the core, and `CommuneState` posts to the main thread and drops a report
  whose viewer has gone.

**A download that stops short is resumed, where the homeserver serves
ranges.** Third round, also 22 December 2026, also never seen on a screen.
The design is in `doc/media-saving.md`, "Resuming a download, and a save that
streams", because the save of a room moved onto the same fetch in the same
round; what it changes in the list above:

* The partial file is `<key>.partial-resume`, with a `.meta` beside it, and
  holds what the homeserver sent as it came. **An encrypted file is no longer
  decrypted as it streams**: it is decrypted from the partial file in a
  second pass once that is whole, by the same `AttachmentDecryptor` through
  the same `ChunkFeed`, and the hash is checked there over all of it.
* **Dropping the call no longer leaves nothing.** A fetch that fails, stalls
  or is canceled keeps its partial file for a day when the homeserver said
  `Accept-Ranges: bytes`, and the next fetch asks for the rest with `Range`.
  Against a homeserver that does not — stock Synapse — the file is removed as
  before and the next fetch starts from zero.
* **The first progress report is not always zero.** It is the offset the
  fetch resumes from. `viewerProgressListener` remembers it as
  `MediaProgress.resumedFrom`, and `LoadingNotice` then says "Resuming · 31.0
  of 58.0 MB" over a bar that begins part full. Nothing else in the viewer
  changed: Try Again on a failed page and Play after a Cancel were already
  the same call, and it is that call that resumes.
* After the last byte of an encrypted file there is a pause with the bar
  full while the file is decrypted. It is not new work — the same bytes went
  through the same decryptor before, during the download — but it is now all
  at the end. For the 50 MiB file below it was about 3.4 s in an unoptimized
  build on the development machine; a release build on a phone has not been
  timed.

Measured on 22 December 2026 with the ignored test
`resumed_fetch_against_a_homeserver`, a 52,428,800-byte file, and a proxy in
front of the test Synapse that throttles and adds range support (Synapse has
none):

* Plain, at 8 MB/s, the proxy killed after 3 s: the fetch failed with
  22,000,000 bytes in `.partial-resume`. With the proxy back, the next fetch
  sent `Range: bytes=22000000-` with `If-Range`, was answered `206`, reported
  progress first at (22,000,000 of 52,428,800) and finished in 4.0 s instead
  of 6.9 s. The SHA-256 of the file equals that of an unthrottled fetch
  straight from Synapse and of the file that was uploaded.
* Encrypted, the proxy killed twice (at 21,600,000 and 36,400,000 bytes): two
  `206` answers, progress resuming at each offset, and the decrypted file's
  SHA-256 equals the plaintext's.
* The test process killed outright (`SIGKILL`) at 21,927,415 bytes: the next
  process resumed from exactly there, same SHA-256.
* The proxy restarted with another `ETag` for the same file: `If-Range` did
  not match, the answer was `200`, the fetch began again at zero and the
  file is right.
* The proxy with range support off, which is Synapse: the failed fetch left
  nothing in the directory and the next began at zero.
* The same kill and resume through `fetch_media_for_export`, encrypted: one
  `206`, the right SHA-256, the file under `media-export/`.
* Peak resident memory of the test process fetching the 50 MiB file straight
  from Synapse: 33 to 35 MiB, plain or encrypted, viewer or export — the
  file is not in it.

Not measured: anything on a device, a real homeserver that serves ranges, a
file larger than 50 MiB, and the bounds on a directory that really holds a
gibibyte of partial files (unit tests only).

Not done: the bubbles' small copies (`get_media_file`) still fetch through
the SDK into memory.

**The viewer has a bar.** Back, the file name, "3 of 12 · alice · 22 Dec 2026,
14:03", save and share. It is up when the viewer opens; a single tap puts it
away and brings it back, where a single tap used to close the viewer — which
is what a double tap a little too slow did instead of zooming. On a video the
bar follows the player's own controls. Save goes through `MediaSaver.save`
like every other save; share goes to the system sheet. Both wait for the file.
While the viewer is up the system bars carry light glyphs (`DarkSystemBars`)
and the surface behind them is black (`MainActivity`), and both are put back
on the way out.

**Handing a file to another application** is `MediaFiles.kt`. The media cache
names files after the request that fetched them — no name, no extension — so
the file is hard-linked (copied where that fails) to
`cache/shared/<key>/<its own name>` and served by the existing `updates`
`FileProvider`, which gained a third `cache-path`, `shared/`. The media cache
itself is not exposed. What is there for more than a day is removed the next
time something is offered. The name is made one path segment and cut to 200
bytes of UTF-8 — bytes, because that is what a file system counts and a name
in Chinese has three to a character — keeping the extension (`safeName`).

The media grid under Room Details draws small copies too
(`get_history_media_preview`, 360) where it used to fetch every original to
draw a cell, and a tap on a cell opens the viewer at once.

Rebase guide for this section: nothing upstream has. After a facade change
regenerate the bindings; `getTimelineMediaPreview`, `fetchTimelineMedia`,
`getHistoryMediaPreview`, `fetchHistoryMedia`, the two `…Streamed` calls and
`MediaProgressListener` are in the committed `core/commune_core.kt`, and so
are the five new fields of `FfiEventKind.Media`. On an SDK bump, read
`DefaultMediaFetcher` in the SDK's `media.rs` against
`media_download_request`: the endpoint test is copied from it, and
`AttachmentDecryptor`'s empty-read-is-the-end rule is what `ChunkFeed` is
built around. Anyone narrowing `updates_paths.xml` keeps `shared/` or
opening a file and sharing from the viewer stop resolving.

## The composer, the action sheet and attachments — second round of 22 December 2026

The same heavy-use pass, the part of it that is the room's bottom half and
what a long press opens. **Compiled; none of it has been seen on a screen.**
The checks are in `doc/eyeball-android.md` under this date.

### The action sheet offers what will work

`EventActionSheet` takes a `SheetPlace` — `Room`, `Thread` or `Pinned` — and is
composed by all three screens. It used to be composed by the room alone, so a
long press in a thread or in the pinned list armed `actionSheetEvent` and
showed nothing until the way back, where the sheet opened over the wrong
list; `closePinned()` now clears it as `closeThread()` did.

What each entry asks before it is offered:

* _Remove…_ — `CommuneState.canRemove`: one's own message when
  `can_redact_own`, anybody's when `can_redact_other`. It was offered on own
  messages only, so a moderator could not moderate. The answer is
  `message_permissions()` on the facade, three booleans out of the room's
  `Permissions`, fetched when the room opens and again each time the sheet
  does. Until the first answer own messages are removable and nobody else's
  is.
* _Pin_ / _Unpin_ — `can_pin`, and not offered at all until the core has said
  so. It was offered to everybody and failed for most.
* _Report…_ — other people's messages only.
* _Copy Text_ — a text message's body, or a media message's caption. The body
  of a picture without a caption is its file name.
* _Edit_ — own text messages, in the room and in a thread.
* _Reply_, _Reply in Thread_, _Select_ — the room only. A thread's composer
  sends into the thread and has no reply of its own; selection is the room's
  bar.
* _Save_ — any media message that is not a sticker, in all three places. It
  was the room's alone while the facade looked every item up in the room's
  live timeline; "An item belongs to its timeline" below is what changed.
  _Properties_ had the same root and now finds a threaded reply.
* _Show in Room_ — the pinned list only; the same jump a tap makes.
* _Try Sending Again_ and _Discard_ — a local echo; the first once it has
  failed (`doc/failed-sends.md`).
* The quick reactions — in all three places since the third round of
  22 December 2026. In a thread they go through `toggle_thread_reaction()`,
  because a reply in a thread is not in the room's own timeline and the SDK
  reacts through a timeline that holds the event. In the pinned list they
  go through `toggle_reaction()`, which asks the room's timeline and then
  every open one (`timeline_holding()`), the pinned list's included; the
  sheet hid them there from before the facade could do that.
  `PinnedScreen` composes `ReactionChooserSheet` for _More Reactions_. Seen
  on the emulator on a pinned message from 2025 that the room's timeline had
  not loaded: added from the grid, added from the chooser, and taken back by
  tapping the chip.

The order is by how often a thing is reached for — Reply, Reply in Thread,
Edit, Copy Text, Forward, Select, Save, Pin, Copy Message Link, Properties,
Report — with the destructive entry last and in the error color, and every
row has an icon. The sheet opens whole (`skipPartiallyExpanded`); it used to
open at half height with the lower entries under the fold and nothing to say
so. Where even the screen is too short the list scrolls and an arrow over a
fade says there is more. The sheet reads the message through
`currentEvent()`, so a pin or a reaction that lands while it is open shows.

_Remove…_ asks first (`RemoveDialog`), with an optional reason when the
message is somebody else's; `redact_event_because()` carries it. The
selection bar's _Remove_ goes through the same dialog and the same
`canRemove`. What the timeline shows afterwards is unchanged and was already
right: the core delivers a redacted item as `FfiEventKind.Redacted` and the
bubble reads "Message removed" in italics, where the desktop reads the same.

### The composer

* **Reply and Edit put the cursor in the entry.** `Composer` takes a
  `focusRequest` — the unique ID of the armed reply or edit — and asks for
  focus and the keyboard when it changes, twice: at once, which is enough
  after a swipe, and again 350 ms later, when the action sheet has gone. The
  sheet is a window of its own, the room's window has no focus while it
  leaves, and a keyboard asked for by a window without focus does not come.
* **A completed mention is drawn as a pill.** It is still the characters
  `@Name` in the entry — that is what `send` and `sendEdit` find a mention
  by — styled through a `VisualTransformation` with an identity offset
  mapping (`mentionRanges`). A backspace into one removes all of it
  (`wholeMentionDelete`): half a mention was sent as plain text. A real pill
  — an inline object that is not characters — is not something
  `OutlinedTextField` over a `TextFieldValue` can hold; that would be a
  different field.
* **`:shortcode` completes emoji**, from the table the reaction chooser reads
  (`assets/emoji.json`, `gen-emoji-data.py`). The table has names and
  keywords, not shortcodes, so a name is matched with its spaces as
  underscores (`:thumbs_up`), then by keyword, and some forty shortcodes
  people type from habit (`:+1:`, `:tada:`, `:joy:`) are an alias map in
  `RoomScreen.kt`. A shortcode typed whole, closing colon included, becomes
  its emoji unless one of the account's own emoticons has that name. The
  packs' emoticons complete in the same row, first.
* **Completion follows the cursor**, not the end of the text.
* **The attach menu** has icons and five entries: _Photos and Videos_ (the
  system photo picker, `PickMultipleVisualMedia`, up to twenty, no storage
  permission), _Take Photo_, _Record Video_ (`CaptureVideo`, into the same
  `outgoing/camera/` directory through the same FileProvider; the manifest's
  `<queries>` gained `VIDEO_CAPTURE`), _Attach File_ and _Share Location_.

The thread's composer is this one with the same callbacks, minus the draft
and the share prefill; `doc/threads.md`, "The Android thread view", says how
its sends find the thread.

### The attachment dialog

The files picked are asked about one at a time (`AttachmentPreviewDialog` in
`RoomScreen.kt`, a dialog, composed by the room and by the thread page): a
preview of this file — its picture, a video's first frame, or only the row
with its name and size — a caption field for **this file**, and _Cancel_,
_Send_ and, when more wait behind it, _Skip_ and _Send All (n)_, where n
counts this file and the ones behind it. It is the desktop's `AttachmentDialog` and
`send_files_inner`:

* **Send** sends this file with its caption and the dialog moves to the next
  file, with an empty caption field.
* **Send All** sends this file with its caption and every one behind it
  without asking; those have no caption.
* **Skip** (`skipPendingAttachment()`, asked for by the user on 25 December
  2026) leaves this file out and moves to the next. It is not shown on the
  last file, where it would be Cancel under another name, nor when a file
  is being replaced. The desktop dialog has no such button.
* **Cancel**, or the back key, stops at this file: it and everything behind
  it are dropped and their cached copies deleted. What was already sent stays
  sent. A touch outside the dialog does nothing, since it would throw away
  every remaining file and a caption half typed.

**Why it changed, twice.** Until 22 December 2026 this was a "Send File? (4
picked)" dialog that stepped through the files with no caption at all. The
second round of that day replaced it with a full-window page
(`AttachmentPreviewPage`) that showed everything picked as cards, each with a
button to take it back out, and one caption that went on the first file. On
25 December 2026 the user asked for the stepping dialog back, with the
caption the page had brought: a caption for each attachment, or "send all"
with one, as on the desktop — the full-screen, single-caption page read as a
step back. The page and `removePendingAttachment` are gone; taking one file
out of a batch is no longer possible short of Cancel. Where older entries
here or in `doc/eyeball-android.md` say "the preview page", this dialog is
what they now mean.

The state is all in `CommuneState`, and the dialog reads nothing else:

* `pendingAttachments: List<PendingAttachment>` — what is picked and not
  sent, in the order picked. The first is the one shown;
  `size - 1` is what waits behind it. The dialog is open while it is not
  empty. `PendingAttachment` is `path`, `name`, `mime`, `size`.
* `queueAttachmentsFromUris(uris)` — appends. The picker, the photo picker,
  Take Photo, Record Video and a share into the app all come through it.
* `sendPendingAttachment(caption, all = false)` — Send and Send All.
* `cancelPendingAttachments()` — Cancel; also called when the room or the
  thread is left.

Sends go through one single-thread executor (`attachmentSends`), each call
into the core awaited before the next. A thread for each press would not
keep the order: Send on the second file can be pressed while the first, a
video, is still being measured.

The dialog's window fits the system bars and the keyboard by itself, and
nothing inside pads for them. The page did both — the window, the safe
drawing insets and `imePadding` each took the keyboard off the height — and
was blank while a caption was typed. Inside, the preview is the part that
scrolls and gives way; the caption field and the buttons are outside it.
**Built and not seen on a screen**: `doc/eyeball-tests.md` has the checks.

A caption is a field of one message —
MSC2530, in the specification since 1.10: `body` is the caption and
`filename` the name — and `send_attachment_captioned()` hands it to the SDK's
`AttachmentConfig`. The same call turns on the send queue's upload-progress
reporting.

**A caption is Markdown, as a message is** (23 December 2026). It used to go
out as plain text in both applications, so `**bold**` arrived with its
asterisks while the same words in the composer arrived bold.
`caption_content()` in the core's `timeline.rs` is the one place a caption
becomes content: trimmed, nothing when blank, and through
`TextMessageEventContent::markdown()` — which leaves a caption with no markup
in it without a `formatted_body`. `send_attachment_captioned()` always reads
it as Markdown, like `send_composed()`; the desktop's toolbar passes its
Markdown switch. The facade's signature did not change. A caption has no
mentions: neither caption field completes one. Seen from the desktop in the
rig — the event on the server has `formatted_body` with `<strong>` and
`<em>` — and **not seen from Android**.

The copy under `cache/outgoing/` is deleted when the send call returns
(third round of 22 December 2026): the core has read the file by then and
the send queue keeps its own copy for retries. It used to stay, and it took
its name with it — the next pick of the same picture was copied to
`1-name.jpg`, and that is the name it went out under. Copies left by older
builds are not swept; they go when the system clears the cache.

A share that picks its room closes the media viewer too
(`CommuneState.shareTo`): sharing a picture from the viewer's own _Share_
button back into Commune left the viewer over the room and over this dialog.

### Delivery state

A local echo says how far it has got under its words (`SendStateLine`): a
clock and "Sending…" while it waits in the queue — where a message written
offline sits — and "Not sent" in the error color with _Retry_ and _Discard_
once it has failed, for both kinds of failure. A media echo shows the upload
as a bar with a percentage when the queue reports one
(`FfiTimelineItem.Event.upload_progress`, from
`EventSendState::NotSentYet { progress }`) and carries _Cancel_, which is
`discard_local_echo()`: the SDK's redaction of a local echo aborts its send
handle, upload included.

Own bubbles no longer print the sender's name: on one's own side, in one's
own color, with the time before it, it read as a mirrored "09:14 alice". The
time alone stays.

### What a media bubble prints

`FfiEventKind.Media` gained `filename`, `caption`, `is_voice`, `is_sticker`
and `waveform`. The caption is ruma's `caption()`: present only when the event
has a `filename` that differs from its body. The bubble prints the caption
and nothing else — the body of a picture without one is its file name, which
used to be printed under it as though it were a caption. File rows, the
viewer's title, saving and opening use `filename`.

A picture is drawn no wider than it is: a pixel of the picture to a
density-independent pixel, 96 dp at least, so a small image keeps its size
and a photo still fills the bubble. This reverses a deliberate choice — the
frame used to scale small originals up to the bubble, as the GTK history
does — because a 48-pixel image blown up to 320 dp was the complaint. A
sticker stops at 160 dp and has no bubble behind it.

A location prints no body: it is the raw `geo:` URI, and the map says it. A
code block has a copy button in its corner (`RichText.kt`).

### Going to a message

A search result, a tap on a pinned message, _Show in Room_, a tap on the
quote of a reply and a link to a message all call
`CommuneState.jumpToEvent()`. It does what the desktop's `focus_on_event()`
does (`doc/search.md`, "A focused timeline is the last resort, not the
first"):

* A message the room's own timeline has loaded is scrolled to there — a
  third of the way down, the bottom let go of, tinted for three seconds.
  That timeline is the one that goes on receiving.
* Any other message opens **a timeline focused on it**, in place of the
  room's own list: `open_focused_timeline()` on the facade, which is
  `Room::focused_timeline()` in the core and `TimelineFocus::Event` in the
  SDK. While it is fetched a bar over the composer says "Looking for the
  message…" with a Cancel, which cancels the call. The list then shows the
  message and some ten either side of it, scrolls to it and tints it, loads
  further back as the top nears and further forward as the bottom does
  (`paginate_focused_backwards()`, `paginate_focused_forwards()`), and keeps
  a "Jump to latest" button in its corner, which is `jumpToLatest()`: the
  focused timeline is let go of and the room's own comes back, at its newest
  message.

It used to stay in the room's timeline and pull history in, forty pages of
twenty at the most, so anything more than eight hundred events back was
"too far back to go to from here", and a reply inside a thread — hidden from
the room's timeline — was never found. Neither limit is left: nothing is
paged through to find a message any more.

What is true of the focused view, each a decision:

* **Back leaves it before it leaves the room** (`leaveFocus()`), the
  system's and the header's alike, and lands where the room's own list was
  before the message was gone to — that list's scroll state was never
  touched. "Jump to latest" is the other way out, and goes to the bottom.
* **It never receives.** The SDK does not feed such a timeline from sync,
  even once it has been paged to the newest event. The room's own timeline
  goes on being fed underneath, and is where "Jump to latest" lands.
* **Nothing is marked read from it.** `roomHistoryActive()` is false while
  it is open: what arrives at the bottom of the room is not on the display.
* **Sending leaves it.** The live listener sees our own echo arrive at the
  bottom of the room and calls `jumpToLatest()`, whatever was sent — text,
  a file, a voice message. An edit sends nothing new and stays.
* **A room that has only just been opened waits for its first items**
  (`pendingJump`) before it decides, so a link to a recent message does not
  build a focused timeline for something the room was about to show.
* **A target inside a thread opens the thread page and scrolls to it.**
  `jumpToEvent()` asks the facade's `event_thread_root()` for any target that
  neither the live nor the focused list holds: one lookup of the event, from
  the event cache or else the homeserver, reading only its relation. With a
  root it opens that thread, and `seekInThread()` pages the thread back
  until its list holds the reply; the thread's `Timeline` is given
  `jumps = true` and scrolls to and highlights the target as the room's
  lists do. A thread that is whole without the reply gives up two seconds
  after the pagination says so, not at once: "reached the start" can arrive
  before the list update that carries the last page, and giving up at once
  lost that race every time in a thread of one page. Until 22 December 2026
  such a target opened the thread's events in the room screen, through the
  SDK's `TimelineEventFocusThreadMode::Automatic`, with a composer under it
  that sent to the room. A jump that waited in `pendingJump` for a room
  that had only just opened still goes that older way.
* **The quote of a reply is a button only in the room's lists** — the live
  one and the focused one. In a thread and in the pinned list the room is
  underneath, and going there would close them.
* One focused timeline at a time, as one thread: the facade's slot is
  `open_focus`, and opening the next lets go of the last.

`FfiPagination::ReachedStart` from `paginate_focused_forwards()` means the
other end — the newest event is loaded. The enum was not given a fourth case
for one caller.

### An item belongs to its timeline

Everything that crosses the FFI with a `unique_id` — `get_timeline_media()`
and its `_thumbnail` and `_preview`, `fetch_timeline_media()`,
`fetch_timeline_media_streamed()`, `discard_local_echo()` — looked the item
up in `room.live_timeline()`, whichever list had drawn it. The SDK numbers
the items of every timeline from zero, so the ID of a picture in a thread or
in the pinned list was, in the room's timeline, some other message or
nothing: the wrong picture opened, or none did.

Two changes, both in the core:

* **A timeline that is not the live one prefixes its IDs**
  (`Timeline::with_focus()`, through the SDK's `with_internal_id_prefix()`):
  `t`, `p` or `f` for a thread, the pinned events or a focus, then a number
  that is different for every timeline made, then a dash — `t7-3`. The live
  timeline's stay bare numbers. `Timeline::owns_item()` says whether an ID
  is one of its own. The number is there so that the next thread opened does
  not hand out the IDs of the last one, which the Kotlin lists key their
  remembered pictures on. The GTK application compares these IDs for
  equality within one timeline and nothing else, so it does not notice.
* **The facade takes an ID back to its timeline** (`timeline_of_item()`):
  the open thread's, the open focus's or the pinned list's when the ID is
  theirs, the room's otherwise. The pinned listener therefore keeps its
  timeline now (`open_pinned`), as the thread's always has — it used to make
  one inside its task and nothing else could reach it.

By event ID rather than unique ID, `event_source()` and `toggle_reaction()`
ask each open timeline whether it holds the event (`timeline_holding()`),
the room's first. `event_source()` then falls back to `Room::event()` — the
event cache, else the homeserver — so _Properties_ answers for an event no
list has loaded.

A viewer outlives the list it was opened from only in theory — the thread
stays open under it — but the fetch does not rely on that:
`CommuneState.fetchEventMedia()` asks by unique ID and, on "gone", asks
again by event ID through `fetch_history_media_streamed()`. A file that is
really gone costs one more request to be told so twice.

**What was run, and what was not.** Both halves were driven through the
facade on 22 December 2026 by a throwaway program against the local Synapse
(`doc/testing.md`): a room with a picture, a thread holding another, a
pinned third and a target message, then a thousand messages after them — past
the old forty-page limit — and a fresh login, so that the live timeline held
the newest ten events and none of those. `open_focused_timeline()` returned
in about half a second with the target in its items; pagination went forward
a batch and back to the start of the room; the three pictures were fetched
through the focused, thread and pinned timelines' own IDs (`f0-2`, `t1-4`,
`p2-0`) with the right byte counts; `event_source()` answered for all of
them, and for the threaded one with nothing open; an event ID that does not
exist came back as "Could not load that message". Nothing of the Kotlin half
has been seen on a screen: `doc/eyeball-android.md`, "Search and going to a
message" and "Media outside the room's own list".

### Shields

One shield for a run of messages from the same sender with the same verdict,
not one a bubble; smaller, and a tap opens a dialog that says what it means.
`doc/message-shields.md` has the reasoning.

### Rebase guide, for this round

Nothing upstream has. The facade additions are one block ahead of the
"Updates" section of `facade.rs` — `FfiMessagePermissions`,
`message_permissions`, `redact_event_because`, `send_attachment_captioned`,
`send_voice_message_with_waveform`, `toggle_thread_reaction` — plus five
fields on `FfiEventKind::Media` and `upload_progress` on the event item.
`Timeline::send_voice` takes the waveform and `send_attachment_with` the
caption; `send_attachment` is `send_attachment_captioned` with none.

## From the review of 22 December 2026

Eight findings of an independent read of the timeline and account code, all
confirmed against the sources. None of it has been run on a device: the
changes compile, the Rust tests pass, and that is all.

* **The room list's forwarders end with their listener.** `watch_room()`
  spawns eight tasks a room, and each one noticed that the listener was gone
  only when its own subscriber next fired. Every arming of the room-list
  listener — start, login, account switch — and every account's pump for the
  notifier left a set behind, and after a logout the latest-event watcher, which
  owns the SDK's room, kept that account's client and store alive. Each now
  selects on `notify_tx.closed()` as well, and so does the task that watches the
  list for new rooms.
* **`clear_timeline_listener()` and `clear_typing_listener()` exist.**
  `closeRoom()` calls both, which covers an account switch (it closes the room
  first) and a logout with another account left; `leftSession()` calls them for
  the last account. `openRoom()` arms both as before. `finishLogin()` does not
  clear them: adding an account does not close a room.
* **A pagination's outcome is its own.** `paginate_backwards()` and
  `paginate_forwards()` of the core's timeline return whether the request
  succeeded, and `FfiPagination::Failed` is built from that rather than from the
  timeline's state, which both directions of a focused timeline write.
* **A timeline's category watch ends when the timeline is dropped**, rather than
  at the room's next change of category.
* **Canceling a jump always frees the core's focused timeline.** A fetch that
  finished in the core as it was canceled here threw `CancellationException`
  past the cleanup, and `closeFocus()` returned before
  `clearFocusedListener()` when nothing was on screen. The cancellation now
  posts the cleanup itself, `closeFocus()` clears the core's slot first, and a
  failed fetch clears it too.
* **A room-list delivery says which arming it is from.** `roomListListener()`
  makes a fresh listener for every arming, numbered from `roomListArming`, and
  one that is no longer current is dropped on the main thread. The pinned list
  got `pinnedVisit`, the guard `threadVisit` is for a thread.
* **The pause after a failed page lasts its five seconds.** `olderBackingOff`
  keeps a timeline update from clearing `olderExhausted` meanwhile; only the
  timer, or leaving the room, ends it.
* **A mention is a whole name.** `composer_chunks()` found `@Name` by searching
  the text, so `@Alex` and `bob@Al.example` both mentioned somebody called Al.
  `is_whole_mention()` now requires that the name is not followed by a letter or
  a digit, and that the `@` does not follow one, nor `.`, `_`, `-` or `+` — the
  characters an address's local part ends in. So `...@Al` is no longer a
  mention either; a space before the `@` is what the completion writes. Two
  members under one name: the first given, as before. A member with an empty
  name is skipped rather than found at every `@`. The Kotlin side still chooses
  candidates with `contains`, which is only a filter: the core decides. The test
  is `a_mention_is_a_whole_name_and_not_part_of_a_word_or_an_address`.

### Seen on the emulator after the review fixes

22 December 2026, build `ec85ed3c`. With a thread of Parity Check open, a
notification for Bob Only was tapped: Bob Only opened, and not the thread
under its name. `mail x@alice.example then @alice ok` was sent with one
mention, of alice, at the second place only. Bob's devices were removed on
the server while Bob was the account on screen: the application went to
alice's room list by itself. Not tried: a logout with no connection, and a
link to a threaded reply in a room that is not open.

## Fixes of 23 December 2026, from the second heavy-use pass

**Where Back goes.** Following a link to another room pushed nothing, so Back
from the room it led to went to the room list. `CommuneState` keeps a short
stack of places (`roomBackStack`, eight deep) that `openMatrixLink()` pushes
the room being left onto, and `roomBack()` returns through it. A result
opened from the room's search comes back to the results, with the query and
the list where they were (`openSearchResult()`, `returnToSearch()`); the
search page's state moved into `CommuneState` for that.

**After the process is killed.** The activity saves the account, the room and
the thread in `onSaveInstanceState` and `restorePlace()` reopens them, so an
application the system killed in the background comes back in the room it
was in and not on the room list. Not the scroll position within the room.

**The location map** drew the one tile the point falls in, with the pin
wherever in that tile the point was — at an edge as often as not, and
outside the picture for a point near the tile's bottom. `centeredMap()` in
`ui/LocationMap.kt` cuts a tile-sized picture out of the up to four tiles
around the point, so the point is its middle, and the pin is the same red in
both themes. The dialog before a location is sent shows that map and the
coordinates to five places with the accuracy, where it showed the raw `geo:`
URI.

**A long press that starts on a mention pill or a link** opened what the
pill points at — the Direct Chat dialog — because a link takes the press and
calls it a tap when the finger lifts. `RichLine` notes when the finger went
down and hands a press as long as the platform's long press to the
message's menu (`LocalBodyLongPress`).

**A user ID typed by hand** — `@carol:example.org` — is a mention when it is
a member's: `composer_chunks()` in the facade matches a mention by the
member's whole ID as well as by `@` and their name, and the Kotlin side
offers it the members whose ID stands in the text. The test is
`a_user_id_typed_by_hand_is_a_mention`. An ID in a message somebody else
sent as plain text is still plain text.

**Smaller.** Stickers are not pages of the picture viewer. A bubble may be
three quarters of the window wide where that is more than 320 dp, so a phone
on its side no longer wraps every message into its left third. The search
results' sender name gives way to the date, which a long name had squeezed
into a column one letter wide. The toast for a logout the homeserver did not
answer no longer says "Could not log out: Could not log the session out".

**Not done.** HTML tables rendered run together when this was written;
"Tables in a message" below is what was done about it. A caption for each file of a
multi-file send was not there when this was written; the attachment dialog
of 25 December 2026, above, is what was done about it.

## Back after a jump inside the room — third pass, 23 December 2026

Finding C3. A tap on the quote of a reply goes to the message, and Back
afterwards left the room for the room list. It read as a regression and was
one in effect, though no line of the going-to-a-message code had changed:
`roomBack()` undoes a focused timeline (`leaveFocus()`), and a message the
room's own timeline already holds is scrolled to in place, with nothing for
Back to undo. That case used to be rare. Since the paging fix of the same
day (`doc/threads.md`, "A thread that stopped at its newest few replies") a
room keeps reading its history back while its top is in view, and the event
cache holds what was read, so a quote's target is now usually loaded — in
Announcements, all of the room — and nearly every jump became the kind Back
could not undo.

`CommuneState` now keeps where the room's own timeline was each time a
message in it is gone to: `jumpReturns`, a stack of `ScrollPlace` (the key of
the item at the top of the list, its pixel offset, or "holding the bottom"),
eight deep like the stack of rooms. `goToEvent()` pushes onto it when the
target is in the room's own timeline — `rememberJumpOrigin()` reads
`timelineScroll.list` — and `roomBack()` pops it after the search results and
the focused timeline and before the stack of rooms: `returnFromJump()` sets
`scrollRestore`, which `Timeline` takes in a `LaunchedEffect`, scrolls to, and
hands back with `scrollRestored()`. So Back's order on the room screen is:
search results, focused timeline, the place before a jump, the room a link
was followed from, the room list.

Decisions:

* **Only a jump asked for from inside the room is remembered**
  (`jumpToEvent(remember = true)`, the default): the quote of a reply, a
  pinned message, a link to a message of the same room. A search result has
  its results to go back to, and a message gone to as the room opens — a
  link from another room, `pendingJump` — has the room it came from.
* **Reaching the newest message by hand forgets the places**
  (`forgetJumpReturns()`): a scroll that comes to rest at the bottom, or the
  arrow that goes there. Back from the newest message leaves the room, as
  it always has; it does not first scroll up to where a quote was tapped
  ten minutes ago. Opening and leaving a room forget them too.
* **A jump that opened a focused timeline pushes nothing.** Leaving the
  focus is the way back, and the room's own timeline was never moved.
* **Inside a thread nothing changed.** A quote in a thread is not a link
  (see "Going to a message"), and Back closes the thread onto the room.

**The clock setting** (C10). `Clock.is24Hour` was a plain field, read when a
row was composed, so a change of the system's 12/24-hour setting showed only
on rows composed afterwards — after a restart, in practice. It is Compose
state now, and `CommuneApplication.watchClockSetting()` observes
`Settings.System.TIME_12_24`, so the room list and the timeline are drawn
again the moment the setting changes.

**The viewer's sender** (C11). A page opened from Room Details ▸ Media named
its sender by localpart, because the media history carries user IDs only;
`historyPage()` looks the name up in the room's members
(`composerMembers`), and falls back to the localpart for somebody who has
left.

**Not done: a kill one second after Home** (C13). The place is saved in
`onSaveInstanceState`, which Android calls as the activity stops, and it
stops the activity only once the launcher has finished appearing — about a
second after Home. A process ended inside that second has saved nothing, and
the next start is an ordinary one. Writing the place to disk at every pause
would cover it, at the price of telling an ordinary cold start (task swiped
away: room list) from this one, which the saved-state bundle does for free.
The system does not kill a process in the second after it leaves the
screen; `kill -9` from a shell does.

## Tables in a message — 23 December 2026

A `formatted_body` with a `<table>` in it read "col acol b12" in both
applications. Neither renderer had ever heard of a table: both sanitizers
listed the elements they draw and overrode the default list with them, so
`table`, `tr` and `td` were unwrapped and their text ran together. The
desktop does **not** draw from the core's `rich_text` — it has the
widget-building original in `src/session_view/room_history/message_row/text/`
that `rich_text` was transcribed from — so this is two renderers and one
shared piece.

**The shared piece** is in `commune-core/src/matrix/rich_text.rs`.
`SUPPORTED_TABLE_ELEMENTS` is the six elements a table is made of besides
`table`, and both sanitizer configurations now allow them; they are on the
specification's list, the SDK already let them through, and nothing else
about the sanitizing changed — no attribute was added, so `colspan` and
`rowspan` still do not arrive. `table_nodes()` sorts a table's children into
a caption, rows and cells: a row is found directly in the table or in its
`thead` or `tbody`, never inside a cell, a row is a header row when it sits
in `thead` or all of its cells are `th`, and anything else that says
something is returned as `stray` so that no text can go missing.

**Android** gets `BlockKind::Table { caption, rows }`, which crosses the
facade as `FfiRichBlockKind.Table` with `FfiRichTableRow` and
`FfiRichTableCell`. A cell is one line of runs, so bold, code, links and
pills survive. Blocks inside a cell are built as a document of their own and
flattened by `flatten_blocks()`, one block to a line: a list item keeps its
marker, a quote a `>`, and a table inside a cell becomes rows of text with
` │ ` between the cells. `TableBlock` in `ui/RichText.kt` is a custom
`Layout`: every cell is measured at up to 220 dp wide, a column is as wide
as its widest cell, and the whole is inside a `horizontalScroll`, the way a
code block is, so a wide table scrolls within the bubble instead of widening
it. The lines and the header tint are drawn behind the cells from the text
color at a quarter and a twelfth strength, so they read in both bubbles.
Rows of different lengths are filled up with empty cells.

**The desktop** builds a `MessageTable` in `widget_for_table()` in
`widgets.rs`. Each cell is `widget_for_html_nodes()` over the cell's
children, so a cell is drawn by the same code as the rest of the message and
may hold anything a message may, another table included. The lines are CSS
(`.message-table` in `_room_history.scss`). Where a single line is wanted,
`table_line_text()` gives the caption, or else the first row with ` │ `
between its cells.

`MessageTable` (`text/table.rs`) is a widget with its own layout, since
23 December's second pass. It was a `GtkGrid` for half a day, and the pass
found what that costs:

* **A grid crushes.** It shares the width out until every column is a letter
  wide, so in a narrow window words broke in the middle ("hold-s a") and the
  one long cell was twenty-nine lines high.
* **A grid that is not stretched warns.** With `halign: start` GTK asks a
  widget how wide it would be at the height it was given, and a grid's
  smallest height with no width named is larger than its height at the width
  it has — `Trying to measure GtkGrid … for height of 61, but it needs at
  least 106`, 193 times in one session.
* **A `GtkScrolledWindow` around it cuts cells off**, as the first version of
  this section said: one that scrolls sideways only asks its child for a
  height without naming a width.

So the table measures and places its own cells:

* A column is never narrower than twelve characters while a cell in it has
  more to say, nor so narrow that a cell would wrap into more than about four
  lines; a cell that fits in less is as wide as it is. A column never asks
  for more than forty-eight characters. `ColumnRequests::add_cell()`.
* With room for what every column would like, each gets it and the table is
  as wide as that — it does not stretch to the message. With less, what there
  is beyond the narrowest widths goes to the columns in proportion to how
  much more each wanted, so the column with the sentence gets the room and
  the column of numbers stays narrow. `ColumnRequests::widths_for()`, which
  has the unit tests.
* **With less than the narrowest widths the table scrolls sideways in
  place**, under a scrollbar of its own that appears only then. The cells
  keep their narrowest widths and are moved by a `GtkAdjustment`; the widget
  clips them. A sideways scroll, or a scroll with Shift held, moves the
  table, and any other scroll is left to the room. Its height for a width
  includes the scrollbar when there is one, which is the thing a scrolled
  window could not say.
* Its height with no width named is its height at its natural width, which
  is the least it is ever high; that is what makes the `halign: start`
  question answerable and the warning go away.

Seen in the hidden rig on 23 December 2026 (`f3d_tables4`, `f3d_tables5`,
`f3d_tables_narrow`, `f3d_bubbles2` in the QA folder's `shots/`): an
eight-column table in a 1100-pixel window scrolls under its own bar, a click
in the bar's trough brings the last column in, and its long cell is five
lines of whole words; at 560 pixels the same table scrolls, the two-column
table has shrunk to fit with its long column wrapped, and no word is broken;
a table in a quote has its own left line; bubbles on, each is inside its
bubble. No `Trying to measure` line in the log across all of it. Scrolled
only by a click on the scrollbar: the wheel, a touchpad and Shift with the
wheel were **not tried**, as the rig has a pointer that clicks and nothing
else.

Not done: the keyboard cannot scroll a wide table, the scroll is not kinetic,
and right-to-left is laid out left-to-right.

**A table in a quote** (`<blockquote>` holding nothing but a table) lost its
left line under the quote's bar, because the widget returned for the quote
was the table itself and both rules drew on one node. `widget_for_html_block()`
wraps a bare table in a bin for the bar.

**The message quoted above a reply shows a table as its one line.** The
first version of this section named "a reply's quote" as the place for the
one-line form, and only the composer's reply bar did it: the timeline's quote
is drawn in the `Compact` format, which leaves text whole, so the grid was
drawn in full inside the quote. It reads as one line there now
(`HtmlWidgetConfig::one_line_tables`, set for every format but `Natural`).
A quote is there to say which message is being answered; its text is short
enough to show whole, but a grid in it was the largest thing in the reply
and pushed the reply itself off the screen. The rest of a quoted message is
drawn as before, and a click on the quote still goes to the message with
the whole table.

**What did not need changing.** The room list's preview, the notification
and Copy Text all read the plain `body` in both applications, which is
whatever the sender's client wrote there.

**Rebase guide.** `text/mod.rs` and `widgets.rs` are Fractal's files: keep
`"table"` in `SUPPORTED_BLOCK_ELEMENTS`, the extra `.chain()` in the
sanitizer configuration, and the `MatrixElement::Table` arm in
`widget_for_html_block()`. Everything else is appended at the end of
`widgets.rs` and `tests.rs`, or is in `table.rs`, which is ours alone. The
`Blockquote` arm wraps a bare table, and `HtmlWidgetConfig` has a field
upstream's does not.

## Captions and day dividers — fourth pass, 23 December 2026

**A caption is drawn formatted.** `ffi_rich_blocks()` answered for text
messages only, so a caption with a `formatted_body` showed its Markdown,
`**bold**` and all. It takes `caption()` and `formatted_caption()` of a
picture, a video, an audio file or a file now, and `rich` holds the caption.
The bubble already drew `rich` where there was any; a file's caption, printed
beside its row, does so too. The bubble is the thread's as well.

**Day dividers follow the phone to another time zone.** The SDK places a
divider as it adds an event, by the zone of that moment, and a room's timeline
lives as long as the process: after a change of zone the times were new and
the days old. `dividedByLocalDay()` in `ui/DayDividers.kt` goes over every
list a `TimelineListener` delivers and puts a divider where the day changes
now. One that is right stays the same item, and in the ordinary case the list
comes out as it went in. `Intent.ACTION_TIMEZONE_CHANGED` has the lists on
display gone over again. `Clock` holds the zone, so the times and the
dividers' words are drawn again, and the formats that were made once per
process (`DATE` here, two in `HistoryScreen.kt`) are gone. The desktop has
the same fault by its code, which draws the same dividers, and was left alone.

## SVG pictures

An SVG is sent and arrives as an `m.image` like any other, and the
platform's decoders (`ImageDecoder`, `BitmapFactory`) do not read one: until
25 December 2026 such a message was a bubble with its caption and nothing
above it. `MediaImage` in `ui/Common.kt` now falls back to `decodeSvg()`
when the platform refuses a file, which draws it with AndroidSVG
(`com.caverock:androidsvg-aar`, a new dependency) at the size the frame asks
for.

* Only a file that begins like markup is parsed, and none over 8 MB.
* The library runs no script and fetches nothing: what the file refers to
  outside itself is left out.
* A file that says no size is drawn in its view box, and failing that as a
  square.

Not done: the avatar loaders, which decode with `BitmapFactory` directly; an
SVG avatar still shows initials. `MediaMeasure` does not measure an SVG that
is being sent either, so the message carries no width and height, as it did
before.
