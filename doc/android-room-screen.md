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
still, "Downloading · 58.0 MB" and Cancel, then becomes the player. A page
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
* **There is no progress bar, and that is the core's limit.** The SDK's
  `get_media_content` returns the whole file as a `Vec<u8>` and offers no
  stream, so neither `get_media_file` nor the new `fetch_media_file` has a
  byte count to pass on, and both hold the file in memory before writing it.
  The size the sender declared stands in. A real bar means the core fetching
  media itself — an authenticated, streamed request written to disk as it
  comes, with decryption for an encrypted source — which is a change to what
  both applications run on and was not made here.
* **`fetch_media_file` writes under another name and renames.**
  `get_media_file` writes straight to the path its `exists()` check trusts, so
  a write cut short leaves half a file that is taken for the whole one ever
  after. The new function could not afford that, since it is the one that gets
  cancelled. `get_media_file` itself is as it was.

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
time something is offered.

The media grid under Room Details draws small copies too
(`get_history_media_preview`, 360) where it used to fetch every original to
draw a cell, and a tap on a cell opens the viewer at once.

Rebase guide for this section: nothing upstream has. After a facade change
regenerate the bindings; `getTimelineMediaPreview`, `fetchTimelineMedia`,
`getHistoryMediaPreview` and `fetchHistoryMedia` are in the committed
`core/commune_core.kt`, and so are the five new fields of
`FfiEventKind.Media`. Anyone narrowing `updates_paths.xml` keeps `shared/` or
opening a file and sharing from the viewer stop resolving.
