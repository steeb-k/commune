# Saving media: a folder, a whole room, and new media on its own — downstream implementation notes

This file is the ledger for three things both applications do with the
pictures, videos and files of a room: they save them to a folder the person
chose rather than only to Downloads, they save everything a room has ever held
in one go, and they save new pictures and videos as they arrive, per room or
for every room. See `fork.md` for why none of this goes upstream.

**There are two implementations of one set of rules.** The Kotlin application
got it first, in Kotlin, against Android's storage (`MediaSaver.kt`,
`MediaSaveJobs.kt`, `MediaSaveService.kt`). The desktop got it the same day in
`commune-core/src/media_save.rs`, headless, with the GTK application drawing
it. Most of this document describes the Android one, section by section; "The
desktop" below says what is the same, what differs, and where it lives. They
share the three core functions that do the walking and the error sorting —
`room_media_since`, `room_media_index` and `fetch_history_media_for_save` on
the facade, `session::media_history::{since_of, page_of, fetch_for_export}`
under it. Moving the Kotlin application onto `media_save.rs` is possible and
not done: its destination is a content URI, which the core cannot write to.

**Status: built on 17 December 2026.** What has and has not been seen running
is in `doc/eyeball-android.md` and `doc/eyeball-tests.md`, under the sections
with that date.

## What was already there

Since 28 August 2026 (`a4562dad`) the Media, Files and Audio pages under Room
Details select on a long press and save the selection to Downloads, and since
4 September (`18a53e51`) a strip shows where a save stands. Both are still
there; what changed is where the files go and what the save button does with
nothing selected.

## The save folder

`MediaSaver` (`android-kotlin/.../MediaSaver.kt`) owns the destination, and
every save in the app goes through `MediaSaver.save()`: one file from a
message's action sheet, a selection, a whole room, and the automatic saves.

Without a choice it is Downloads, through `MediaStore.Downloads` as before.
Settings ▸ Media ▸ Save Folder ▸ Change opens the system folder picker
(`ACTION_OPEN_DOCUMENT_TREE`); the grant is persisted with
`takePersistableUriPermission`, the tree URI is kept in the `media_save`
preferences, and files are written with `DocumentsContract.createDocument` —
or, since 23 December 2026, through MediaStore into the same directory where
MediaStore serves it, which is what lets the file be dated ("A chosen folder
is written through MediaStore where it can be", below).
No storage permission is involved either way. The provider picks another name
when one is taken, so two `image.png` become `image.png` and `image (1).png`.

Decisions:

* **One destination for everything.** A folder for automatic saves and
  Downloads for manual ones would be two places to look for the same kind of
  file. The exception is the room-key export, which is not media and always
  goes to Downloads (`MediaSaver.saveToDownloads`).
* **A folder that stops working falls back to Downloads** rather than losing
  the file — a deleted folder, or a grant the system took back. The Save
  Folder row turns red and says so; it clears on the next write that works.
* **Flat, no folder per room.** The usual reason to choose a folder is that
  something else watches it — a sync or a gallery app — and those want files,
  not a tree keyed by room IDs.

## Saving a whole room

On a history page with nothing selected, the header carries the save glyph.
It asks first, then queues a job: `MediaSaveJobs.enqueue(room, name, kind)`.
The first version of this, the same day, was a loop behind the button; it was
replaced before it shipped because a room can hold tens of thousands of
pictures, and saving them is hours of work on a connection that will drop, in
a process that may be killed.

**A job is state on disk** — `filesDir/save-jobs/<id>/`:

| File | Holds |
| --- | --- |
| `job.json` | Room, kind, phase, pagination token, counts, the batch in flight, paused or not |
| `manifest.tsv` | One line per event to save: event ID, MIME type, file name, time sent |
| `failed.txt` | The event IDs that could not be fetched |

It runs in two phases:

1. **Listing.** It walks the room to its start with `room_media_index`, 100
   events a page, appending every event of its kind to the manifest and
   writing the token down after each page.
2. **Saving.** It works through the manifest in batches of six, three fetches
   at once, and writes its position and counts down after each batch.

Listing first is what makes the progress real: "412 of 9,800" instead of "412
so far". It also means the save phase needs no pagination, so a resume is a
line number.

Decisions:

* **Gone is not the same as unreachable**, and the core says which.
  `fetch_history_media_for_save` returns `Fetched`, `Gone` or `Unreachable`
  (`MediaExportError::from_sdk`): a Matrix error answer other than 429 or a
  5xx is Gone, as is media that will not decrypt; no answer at all, a 429 or
  a 5xx is Unreachable. Gone is counted and passed over. Unreachable is
  waited for — 2 s, doubling to a minute — **for as long as it takes**; only
  the person gives up, with Cancel. `get_history_media` could not be used: it
  answers `None` for both.
* **The fetch keeps nothing.** `fetch_media_for_export` bypasses the SDK's
  media cache and writes to `cache/media-export/`, and the job deletes that
  file once it is copied. Through `get_history_media` every file would have
  been left twice more on the device, in the SDK's cache and in
  `cache/media/`. A file the viewers already fetched is reused as it is.
* **A kill costs at most the batch in flight.** The lines of the current
  batch that are settled are in `job.json` (`batchDone`), so a retry after an
  outage does not count a file twice, and the record of saved events
  (below) keeps a batch that was cut off from writing one twice.
* **It resumes by itself.** `CommuneState` wakes the jobs on the first
  room-list delivery, which is the session being ready, and again whenever a
  window appears.
* **One job runs at a time**, in the order they were asked for. Asking again
  for a room that is queued wakes that job; a finished one is replaced.
* **A destination that cannot be written to pauses the job** with the reason
  on its row — a full disk is not something to retry in a loop.
* **Only on Wi-Fi applies.** A job that started on Wi-Fi does not carry on
  over mobile data with the switch on; its row says it is waiting for Wi-Fi.

`MediaSaveService` is the foreground service (`dataSync`) that keeps the
process alive meanwhile. Like `SyncService` it does no work; it carries the
notification — room, "N of total", a progress bar, Pause and Cancel — and is
where those buttons land. With everything left paused the service goes and a
plain notification offers Resume; a finished job posts its result. A process
started in the background is not allowed to raise a foreground service, so
`MediaSaveService.start` is allowed to fail: the job runs without it for as
long as the process lasts and the next window raises it. The worker holds a
partial wake lock, renewed per step.

Progress is in three places: the history page the save was asked from,
Settings ▸ Media (every job, with pause, resume and cancel), and the
notification.

`MediaSaver` keeps a record of every event it has saved, one ID per line in
`filesDir/saved-media.txt`. A job skips what is in it, so a second run over
the same room fetches only what is new, and its result says how many were
skipped. A save of a selection does not consult the record — picking a file
by hand is asking for it again. The record is a fact about a folder, so each
folder has its own: `saved-media.txt` is Downloads', and a chosen folder's is
`saved-media-<first eight bytes of the SHA-256 of its tree URI>.txt`.
Changing the folder takes up that folder's record (`loadSaved()`) and leaves
the other where it is.

Until the third pass of 23 December 2026 there was one record and changing
the folder emptied it (finding C2). Changing the folder and pressing Reset —
back to the folder the files are in — then made the next Save All write every
file again beside itself as `name (1)`, under a dialog that says what is
already saved is skipped. Of the three ways out — keep the record, look in
the folder for the file, or change the dialog's words — keeping one record
for each folder is the one that leaves the design as it was written: the
record stays a fact about a folder, and stops being thrown away when the
folder is merely not in use. Looking in the folder cannot tell a file this
application saved from another of the same name, and through the Storage
Access Framework is a query for each file; and the words were right about
what the feature is meant to do. The dialog now says "already saved there".
What it still does not know: a file deleted from the folder by hand stays in
the record, and is not saved again by Save All — a selection saves it.

Seen on the emulator on 17 December 2026 against a room of 801 pictures: the
homeserver stopped mid-run (the job waited at 336 with nothing written, then
finished), the app force-stopped mid-run (carried on from 120 after relaunch
without the room being opened; 801 files, none twice), pause and resume, and
three files deleted on the server (798 saved, 3 counted, the job finished).
Not seen: two jobs queued, a metered network, a full disk, an encrypted room,
anything on a real phone with the screen off for hours.

Known limits:

* ~~**A file is held in memory whole while it is fetched**~~ — it was, until
  the third round of 22 December 2026: see "Resuming a download, and a save
  that streams" below. Three are still in flight at once, each a piece at a
  time.
* **Android stops a `dataSync` foreground service after six hours in a day**
  from Android 15 on. The job is not lost; it carries on at the next launch.
* **Messages that cannot be decrypted are not listed**, so they are not in
  the total and not in the failed count either.

## Saving new media on its own

Room Details ▸ Save New Media is Default, Always or Never for that room;
Settings ▸ Media ▸ Save New Media in Every Room is what Default means.
Only on Wi-Fi, on by default, holds everything while the active network is
metered.

What is saved: images and videos (`FfiHistoryKind.MEDIA`) sent by somebody
else, from the moment the switch was turned on. Not files, not audio — a voice
message is audio — not the account's own uploads, and nothing older: the
history page's save-all is how the past is fetched.

**It does not listen for events.** The process is not always there to hear
them: under UnifiedPush it exists for moments at a time, and a sync after
time away delivers a gapped timeline. Instead:

* Each room keeps `seen:<room>` — the latest activity that has been dealt
  with. `MediaSaver.onRooms()` runs on every room-list update (the listener
  lives in `CommuneState`, which the `Application` owns, so it is armed
  however the process came to exist) and queues every auto-saving room whose
  `latest_activity` is newer than that.
* One worker thread drains the queue. For each room it calls
  `room_media_since(room, since)`, saves what comes back oldest first, and
  moves `seen` up to the activity that asked.
* `since` is ten minutes behind `seen`, because an event carries its sender's
  server's clock and a slow federation delivers it "in the past". The record
  of saved events keeps the overlap from writing anything twice.
* A file that will not download holds `seen` just behind it and the room is
  left alone for five minutes, then tried again with the next update. After a
  day it stops holding the room back.

So media that arrived while the app was asleep, killed, or on mobile data is
picked up the next time a room-list update finds the room on a connection
that qualifies. Nothing depends on having been awake.

`room_media_since` (`commune-core/src/session/room/media_history.rs`,
`load_since`) is the core function behind this. It walks `/messages` backward in pages
of 50 and stops at the first page that reaches past `since` — judged on every
event returned, not only the media, which is the stop condition the history
viewer's pager cannot give a caller. An unencrypted room filters for events
with a URL on the server, so a quiet stretch is one small request. It gives up
after 20 pages.

Known limits:

* **A message that could not be decrypted when the sweep ran is missed** once
  the ten-minute overlap has passed it. Keys that arrive later do not bring
  the sweep back. Save-all from the history page picks it up.
* **Under UnifiedPush the process may be frozen mid-download.** The sweep has
  no wake lock; the file is fetched the next time the process runs.
* **A room whose `latest_activity` was pinned in the future** by a server
  with a wrong clock never looks newer than `seen`. The core's sidebar order
  has the same blind spot.
* **The cost is one `/messages` request per auto-saving room per burst of
  activity**, and one per such room with unseen activity at process start.
  With the every-room switch on in an account with hundreds of busy rooms
  that is a real number of requests.

## Preferences

All in the `media_save` `SharedPreferences`, device-wide rather than per
account — a room ID is globally unique:

| Key | Meaning |
| --- | --- |
| `folder` | Tree URI of the chosen folder; absent for Downloads |
| `auto_all`, `auto_since` | The every-room switch and when it was last flipped |
| `wifi_only` | Hold automatic saves on a metered network; default true |
| `room:<id>` | `always` or `never`; absent for Default |
| `since:<id>` | When the room was set to Always |
| `seen:<id>` | Latest activity of the room dealt with |

## The desktop

`commune-core/src/media_save.rs` is `MediaSaver` and `MediaSaveJobs` in one
headless type, `MediaSaver`, one per session (`Session::media_saver()`, built
when the GTK session attaches to its core, which is what resumes a job and
starts the sweeps). It is built on the SDK's `Client` rather than on the
core's session so that `examples/media_save_driver.rs` can run it against a
homeserver with nothing else around it.

The same, rule for rule: the two phases and the manifest, batches of six with
three fetches at once, state written after every page and batch, Gone counted
and Unreachable waited for with the same backoff, one job at a time, the
record of saved events, and the rules for new media (images and videos,
not one's own, from the moment it is turned on, ten minutes of overlap, five
minutes after a sweep that could not finish, a day before a file stops holding
a room back).

What differs:

* **State is files under the data directory**,
  `media-save/<session id>/`: `config.json` (folder, the every-room switch,
  each room's mode and marks), `saved.txt`, `jobs/<id>/`. Not `GSettings`: it
  is the core's state, and the marks change as often as rooms are busy.
* **The folder is a path.** Without a choice it is the desktop's downloads
  folder — `Application` hands GLib's answer to
  `media_save::set_default_folder` at startup. A name that is taken gets
  `(1)` after a space, before its extension; the pick and the rename happen under a lock,
  because three files are saved at once and a room is full of `image.png`. A
  file is copied under a dot-name and renamed, so nothing watching the folder
  sees half of one.
* **New media is found by looking, every twenty seconds.**
  `media_save::spawn_sweeps` walks the room list in memory and hands
  `sweep()` each joined room's latest activity. The desktop has no room-list
  callback of the kind `CommuneState` has, and a walk over memory is cheap.
* **No service, no notification, no wake lock.** The job runs while the
  application does and carries on at the next start. A desktop notification
  when a job ends would be reasonable and is not built.
* **No Wi-Fi switch.** `gio::NetworkMonitor` can say a connection is metered;
  nothing asks it.
* **Logging out drops the jobs** (`SessionInner::clean_up`).

In the GTK application:

* `src/components/media_save_jobs.rs` — `MediaSaveJobs`, the rows that draw
  jobs, built in code. It follows the core's jobs through an `ObjectWatcher`.
  It is also where the "Save Everything?" dialog is.
* The three history viewers (`history_viewer/{visual_media,file,audio}`) each
  gained a save button in the header bar and a `MediaSaveJobs` under it,
  filtered to that room and kind.
* Room details ▸ Save New Media, a combo row (`general_page`).
* Account settings ▸ General ▸ Media: the folder with Choose and a reset, the
  every-room switch, and every job.

The single-file save on a message and on a file row still goes through the
file chooser, as upstream's does: asking where is the desktop's convention,
and the save folder is for the saves nobody is there to be asked about.

Seen on 17 December 2026 through the driver, against the same room of 801
pictures with three deleted on the server: the homeserver stopped mid-run
(waited at 690 with nothing written), the driver killed and run again
(carried on from the batch it was in), 798 files at the end, none twice, no
temporary file left.

Seen the same day in the application itself — the development build in a
headless sway under `bwrap`, with its own session bus, keyring, settings and
data folders, driven through AT-SPI and a virtual pointer: the Media group
and the folder chooser, Save All from the Media page (798 saved, 3 gone), a
second Save All (0 saved, 798 already saved), the application killed at 174
of 804 and started again without the room being opened (801 files, none
twice), Pause holding at 321 and Carry On finishing, and a room on Always
saving two pictures somebody else sent and neither their file nor one's own
picture. After 1.rc9 was tagged, the same day: the every-room switch (one
picture somebody else sent saved; a file of theirs and a picture of one's own
not) and Save All on the Files page (both files in the room). Not driven
there: Audio, and an outage while the window is up. `doc/eyeball-tests.md` lists all of it as
unseen by a person.

## Whose media, and a selection — changes of 17 December 2026, after 1.rc8

**A save of a room leaves one's own uploads alone**, as the saving of new
media does: it is that, done for the past. The confirmation has a box, "Also
save what I sent", that is off; a job carries the answer as `include_own`
(`includeOwn` in the Kotlin one) and the listing drops the account's own
events unless it is set. Until this the save of a room took everything, which
was reported as wrong the day it shipped. Seen through the driver against the
test room: 803 files and not the one picture of one's own; 804 with the box.
The Kotlin engine's was seen on the emulator after 1.rc9 was tagged: 806
listed without the box, 807 with it.

**The desktop's Media page has a selection mode.** Android could already save
a handful of picked media; the desktop could save one or all. A Select toggle
in the header bar makes a click on a media pick it instead of opening it —
`HistoryViewerEvent` grew a `selected` property and the item draws a check
from it — and the save button, which now carries its label rather than only
an icon, reads "Save N Selected" while the mode is on. What is picked is
saved by `MediaSaver::enqueue_selection`: a job like the save of a room, with
the same waiting and carrying on, whose manifest is written when it is asked
for and which never lists the room (`selection` on the job; it does not
replace or block the room's own job). Leaving the mode lets go of everything
picked. Files and Audio got the labeled button and no selection mode.

## A save that fails says so and leaves nothing behind — fix of 22 December 2026

Android only. A selection saved from the Media page left a row of empty
`.pending-…` files in Downloads and a toast that mentioned none of it. Three
things were wrong, and the first was only the trigger.

* **The selection trusted remembered paths.** `downloadHistoryEvents` took
  each file's path from `CommuneState.historyMedia`, a map filled as the grid
  drew. Android trims an application's cache directory when it wants the
  room, and the paths then named files that were gone. The map is deleted.
  A selection now asks `fetch_history_media_for_save` for every file, as a
  save of a room does: the core hands back the cached copy when it is really
  there and fetches it again when it is not, and what it fetched for this
  alone is deleted once copied.
* **`MediaSaver.saveToDownloads` never took its row back.** It inserts a
  MediaStore row with `IS_PENDING`, writes, and publishes; an exception after
  the insert was swallowed with the row still there. It now deletes the row on
  any failure and logs why. `saveToTree` does the same with the document it
  created. Both refuse a source that is not a file before creating anything,
  and so does `save()`.
* **The count of failures was thrown away.** `downloadHistoryEvents` calls
  back with how many were saved and how many could not be, and the toast says
  both: "Saved 3 files to Downloads. 2 files could not be saved." A batch that
  was cancelled does not count what it never reached as failed.

Not done: the empty pending files an earlier build left are not swept up.
MediaStore expires pending rows by itself after about a week.

The viewer's save button (`CommuneState.saveViewerPage`,
`doc/android-room-screen.md`) is one more caller of `MediaSaver.save()`.

**A cached file can no longer be half a file.** Second round of 22 December
2026, in the core, and it reaches every save. `fetch_media_for_export` hands
back the viewers' cached copy when there is one, trusting that it exists; and
`get_media_file` used to write that copy straight to its final name, so a
process killed during the write left a truncated file that a later save
copied out as if it were whole. Every writer of the media cache now writes
beside the name and renames (`write_whole_file`, and the streamed fetch the
viewer uses — `doc/android-room-screen.md`, "The download is streamed"). A
truncated file an earlier build left is still there and still trusted;
clearing the application's cache removes it.

That round left a save of a room fetching each file through the SDK into
memory and writing `media-export/` files directly. The next section is what
replaced it.

## Resuming a download, and a save that streams — third round of 22 December 2026

In the core, `commune-core/src/matrix/media.rs`, and so in both applications.
`doc/android-room-screen.md`, "The download is streamed", is the round before
this one and describes the request itself; this section is what changed
underneath it.

**A save of a room streams.** `fetch_media_for_export` now goes through the
same streamed fetch the Android viewer uses (`fetch_streamed`, with
`Destination::Export` for the directory), so a file passes through a 256 KiB
buffer instead of being held whole — three long videos in flight are three
buffers of memory, not three videos. The two halves of its answer are what
they were: the viewers' cached copy when there is one, which is not the
caller's to delete, or a file under `media-export/`, which is. It still runs
on a task of its own (`spawn_tokio!`), because the desktop awaits it from
GLib's main loop, so dropping it stops nothing, as before. A file already
under `media-export/` is never handed out again: every export is written to a
name of its own (see the fixes at the end of this section). When the streamed
request is answered with a failure status the fetch falls back to the SDK's
in-memory one, as the viewer's does, written to `media-export/` without
touching the SDK's media store.

**A download that stops short is resumed** — where the homeserver allows it,
which stock Synapse does not; see the end of this section. What the
homeserver sends is written as it comes to `<key>.partial-resume` beside
where the file will be, with `<key>.partial-resume.meta` (JSON: the total,
the `ETag`, the `Last-Modified`) beside that. When the fetch fails, stalls,
ends short or is dropped, the two stay. The next fetch of the same media
finds them, sends `Range: bytes=<what is there>-`, appends, and reports
progress from that offset on.

Decisions:

* **Canceling keeps the partial file too.** Canceling is dropping the
  future, and the core cannot tell a user who pressed Cancel from one who
  swiped to the next picture, left the room, or lost the screen to a phone
  call; nor is "I pressed Cancel" a wish to lose 400 MB of a 500 MB video. So
  every way of stopping is treated alike and the bounds below are what limits
  the cost. The alternative considered — remove on cancel, keep on error —
  would have needed the foreign side to say which it was, on a call whose
  only way to cancel is to be dropped.
* **The bounds: a day, and a gibibyte.** `tidy_partials` removes a partial
  file last written more than 24 hours ago (`STALE_PARTIAL_AGE`, the age the
  sweep of orphaned files already used), and removes the oldest resumable
  ones until those of one directory take no more than 1 GiB together
  (`PARTIAL_STORE_LIMIT`). The newest is never removed for its size, so one
  video larger than the bound can still be resumed; it is the only way the
  bound is exceeded. It runs once per directory per process and again
  whenever a fetch leaves a partial file behind. A file a fetch is writing is
  never touched: resumable ones are claimed in a registry (and, where the
  standard library has one, by an advisory lock, which is what keeps a second
  process away), and the per-fetch `.partial-<pid>-<n>` files are protected
  by their age as before.
* **An encrypted file is kept as ciphertext, and decrypted in a second
  pass.** The SDK's `AttachmentDecryptor` cannot be started in the middle:
  both its AES-CTR state and its running SHA-256 begin at byte zero. Rather
  than carry cipher state across processes — a second implementation of the
  attachment format — the partial file holds exactly what the homeserver
  sent, and once it is whole `decrypt_file` reads it through the SDK's
  decryptor into a `PartialFile`, which is renamed into place only when the
  hash matched. The hash is therefore computed over every byte of the
  ciphertext in one go, whichever fetch wrote it: a part that went bad on the
  disk between two fetches fails it exactly as a bad download does, and what
  fails it is removed, never resumed. (What the caller is told differs: see
  the fixes at the end of this section.) The price is one more local pass over
  the file (it is read and written again) and, for its duration, the file on
  the disk twice. Plaintext that has not been checked no longer exists
  outside that last pass. The key is checked before the download begins, so a
  file that cannot be decrypted at all is not downloaded to find that out.
* **Only an answer that adds up is appended.** The rest is taken only from a
  `206` whose `Content-Range` starts at the byte asked for, whose total is
  the total recorded before, and whose `ETag`, when both fetches saw one, is
  the same. The request carries `If-Range` with the recorded strong `ETag`
  (or the `Last-Modified`) so that a server whose file changed sends the
  whole new one. A `200` is written from byte zero into a new file; a `416`
  or a `206` that does not add up discards the partial file and asks again
  for everything, within the same call. A plain file has no hash, so for one
  these checks are all there is: a server that sent neither validator and
  swapped the file for another of the same size would be stitched. Matrix
  media is immutable under its `mxc:` URI, which is why that is accepted.
* **Kept only where it can be used.** A partial file survives only when the
  answer it came from said `Accept-Ranges: bytes` (or was itself a `206`).
  Without that the file is removed when the fetch stops, as it always was —
  keeping up to a gibibyte of bytes that the server will never let us
  continue from would be all cost.
* **A whole partial file asks for nothing.** A fetch dropped between the last
  byte and the rename — in practice, during the decryption pass — leaves a
  partial file as long as its recorded total. The next fetch sees that and
  goes straight to the rename or the decryption, without a request.
* **Two fetches of one media do not share.** The second gets a
  `.partial-<pid>-<n>` file of its own that resumes nothing and is removed
  when it stops, which is the behavior from before this round. In the cache
  both then rename onto the one name, which is the same bytes twice; among
  the exports each has a name of its own.
* **`Accept-Encoding: identity`** goes on every streamed request, so that the
  offsets of a range are offsets into the media and not into a compressed
  copy of it.

**Synapse does not serve ranges.** Checked against the test homeserver,
Synapse 1.163.0, on 22 December 2026: `Range: bytes=100000-` on
`/_matrix/client/v1/media/download/…` is answered `200` with the whole file,
there is no `Accept-Ranges`, and the `ETag` is the literal `1` for every
media. So against a stock Synapse nothing is kept and a download that stops
starts again from zero — exactly the behavior before this round, reached
through the same code. Resuming takes effect where something in front of or
instead of Synapse's own media repository honors `Range`. It was exercised
end to end through a small proxy that adds range support to the test
homeserver (numbers in `doc/android-room-screen.md`), not against a real
second server implementation.

Not done: the bubbles' small copies (`get_media_file`) still come through the
SDK into memory; they are thumbnails. A `206` that covers less than was asked
for is appended and then reported as a download that ended short, to be
continued by the next try, rather than followed by a second request in the
same call. The `media-export/` directory gets the same partial files and the
same bounds as the cache, counted separately.

### Fixes after a review — fourth round of 22 December 2026

An independent read of the above found five defects, two of them in this
round's code and three older ones it had walked past. All in
`commune-core/src/matrix/media.rs` but the last.

* **A write that fails ends the partial file.** The loop used to flush
  whatever the body had brought, however the body ended — including when what
  ended it was a failed _write_. A `tokio::fs::File` accepts a buffer, writes
  it on another thread, and reports a failure of that write as the answer to
  the _next_ one, once; a `BufWriter` keeps what it could not hand over. So
  the flush after the error wrote the later pieces directly behind a piece
  that had only partly reached the disk, and the file — its length right, a
  part missing in the middle — was kept and continued with `Range`. For a
  plain media nothing would ever have noticed. `write_body` now tells the two
  ends apart (`BodyError::Network`, `BodyError::Local`): a body that fails,
  stalls or ends short is flushed and kept, as designed; after any failed
  write, flush or `sync_data` nothing more is written and the partial file is
  discarded, so the next fetch starts from nothing. The same holds for the
  decryption pass, which already wrote to a file that is removed when it
  fails. A disk that is full therefore loses the progress of the download
  that filled it; that is the price of not guessing.
* **A hash that fails after a resume is not "gone".** Every failure of the
  decryption pass used to come back as `MediaExportError::Gone`, which a save
  of a room counts as failed and saving new media takes as "gone for good"
  and never tries again. But a file put together from more than one fetch —
  continued at an offset, or found whole from an earlier fetch — can fail the
  hash because of the putting together: the part on the disk went bad, or the
  homeserver sent the rest of something else. The partial file is discarded
  either way; the caller is now told `Unreachable`, so it tries again, and
  that try is one fetch from byte zero whose verdict is final. A mismatch on
  a file fetched in one piece is `Gone`, as before, and so is a key that
  cannot be used at all. This cannot loop: the second try has nothing to
  resume.
* **Every export is a file of its own.** `fetch_media_for_export` used to
  write `media-export/<name>` and hand that path to the caller to copy and
  remove. A save of a room fetches three files at a time, and two events that
  carry the same `mxc:` — a forwarded picture — were handed the same path:
  the slower one found its file removed by the faster, the copy failed with
  "not found", and the job stalled blaming the folder. The finished file is
  now `<name>.export-<pid>-<n>`, unique to the call (`export_file_name`),
  while the partial file is still named after the media, so an export that
  stopped is resumed as before. An export whose caller went away before
  removing it used to stay forever; `tidy_exports` removes every finished
  file in `media-export/` that is more than 24 hours old, on the first export
  of a process and at most hourly after that. Nothing says which exports are
  still being copied, so their age is what protects them, as it does the
  per-fetch partial files. Files of the old bare names are swept by the same
  rule.
* **A plain and an encrypted request do not share a file.** The SDK's key for
  a request (`UniqueKey for MediaSource`) is the `mxc:` URI alone, and the
  cache file was named after it. A plain request for the URI of an encrypted
  attachment gets ciphertext, an encrypted one gets the attachment, and under
  one name each could be served the other's — and continue the other's
  partial file. `media_file_name` is now the one place every writer of the
  cache takes its name from (`get_media_file`, `fetch_media_file` and the
  streamed fetch each used to spell it out), and it adds `_plain` to a plain
  file and `_enc_<16 hex digits>` to anything encrypted, the digits being a
  SHA-256 over the attachment's description — key, IV and ciphertext hash —
  so two descriptions of one URI that disagree are two files as well. A plain
  thumbnail keeps its old name, which is every avatar. **The SDK's own media
  store is not changed** and still keys by the URI alone; the streamed fetch
  still asks it first, for media this session sent.

  The cost, once: every full-size file cached by an earlier build is under a
  name nothing looks for anymore, so it is fetched again when next wanted,
  and the old file stays on the disk until the cache is cleared (Android
  clears it by itself when it wants the room). Nothing reads or removes the
  old names, so an old and a new file side by side are harmless; an old
  `.partial-resume` goes with the daily sweep. Not sweeping the old files was
  a choice — they end in `_file`, so they could be found — because deleting
  from the cache on an upgrade is not something to do unasked.
* **A shared file's name is cut by bytes.** Android,
  `MediaFiles.safeName`. The name given to a file handed to another
  application was cut to 120 characters, and a file system counts 255
  _bytes_: 86 characters of Chinese or Japanese are more than that, and
  opening or sharing such a file failed. It is now cut to 200 bytes of UTF-8,
  from the end of what stands before the extension, between two code points.
  The old cut kept the end of the name; the new one keeps the beginning and
  the extension.

Known limits, left as they are:

* **Two processes on one cache.** On the desktop two instances of the
  application share a cache directory. The advisory lock keeps a second
  process from writing a partial file the first is writing, but the steps
  around it are not atomic: between one process looking for a partial file
  and locking it, the other may finish and rename it, or the sweep of one may
  remove what the other is about to claim. The outcome is a download that
  starts again from zero or an error worth another try, not a wrong file —
  the rename is of a file that was whole. Android is one process.
* **The lock can outlive the fetch that held it.** A write that was already
  handed to the blocking pool when a fetch was dropped keeps its handle, and
  with it the lock, until it finishes. A fetch of the same media started in
  that instant finds the file taken and gets a file of its own that resumes
  nothing — one download from zero that could have been continued.
* **The SDK's store is still keyed by the URI alone**, as said above.
  `get_media_file` and `fetch_media_file` fetch through it and the streamed
  fetch asks it before the homeserver, so a plain and an encrypted request
  for one URI can still meet _there_; what the file names fix is the files.
* **A full disk forgets the download that filled it**, as said above.

## Saving one file twice asks first — 23 December 2026

_Save_ in the viewer and in a message's menu wrote a second copy, "name
(1).mp4", for every press, and said "Saved" each time. Both go through
`CommuneState.saveOnce()` now: when the event is in the record of what was
saved — the one _Save All_ and the automatic saving already kept — a dialog
says "Already Saved … Saving it again makes a second copy" with _Save Again_
and _Cancel_ (`SaveAgainDialog` in `ui/SharePickerDialog.kt`). The record is
by event, so a file saved and then deleted from the folder by hand still
asks; _Save Again_ is the way through.

Copies of sent files in `cache/outgoing` are deleted at each start of the
process once they are more than a day old (`CommuneApplication.sweepOutgoing`).
Nothing removed them before, and a 25 MB video stayed until the system
wanted the room.

## A saved file carries its message's date — 23 December 2026

Both applications. A file saved out of a message was dated with the moment it
was fetched, so a gallery sorted a room's two-year-old pictures as today's
(finding G3 of the Android pass). Every save now gives the file the event's
`origin_server_ts` as its modification time. Names, the flat folder and the
record of saved events are what they were: the record is by event ID and the
free name is found by looking, and neither reads a date.

**The rule** is one function in the core, `media_save::file_time_for`: a time
of zero is not known and a time ahead of this machine's clock is a homeserver
with a wrong clock — either leaves the file dated now. A file dated next year
would sit at the top of every gallery for a year. Kotlin's
`MediaSaver.usableFileTime` is the same rule for the two places that do not go
through the core.

**The date never fails a save.** Every step below is tried, logged when it
does not take, and otherwise forgotten.

### The desktop

* **The save folder** (`MediaSaver::save_file`, so a save of a room, a
  selection and new media): the time is set on the dot-named temporary file
  before it is renamed into place (`set_file_time`), so the file appears
  under its name already dated. `save_file` takes the time as a fourth
  argument.
* **The file chooser** — _Save_ on a message, in the media viewer and on a
  row of the Files page: `date_saved_file` in
  `src/utils/matrix/media_message.rs` sets `time::modified` on the `GFile`
  after `replace_contents`, called from `MediaMessage::save_to_file` and from
  `FileRow::save_file`. The media viewer is handed an event ID and not an
  event, and used to pass "now" for a timestamp nothing read; it now asks the
  SDK for the event (`sent_at`, `load_or_fetch_event`, which is the event
  cache when the picture was just on screen) and falls back to now. A file
  chosen through the document portal in a Flatpak may refuse the attribute;
  then it is dated now.

### Android

Android has no call for this. `DocumentsContract` cannot set when a document
was changed, `MediaStore` owns its date columns, and `android.system.Os`
leaves `futimens` out. So the core does it: `set_saved_file_time(fd,
timestamp_ms)` on the facade takes a descriptor opened from the content URI
and sets the time on it (`media_save::set_file_time_of_fd`; the descriptor
stays Kotlin's). `MediaSaver.save()` takes the time as its last argument and
every caller passes its event's.

* **Downloads** (`saveToDownloads`, which is `saveToCollection` on the
  Downloads collection): after the bytes are written and while
  the row is still pending, in this order — `datePendingFile` (the path
  from the row's `DATA` column and `File.setLastModified`, which Android 11
  and later allow for a file the application put there); when that is
  refused, `dateFile` (the descriptor); then `dateRow`, which writes `DATE_TAKEN`
  for an image or a video and `DATE_MODIFIED`, each in an update of its own
  so that a refusal of one is not a refusal of both. Only then is
  `IS_PENDING` cleared. The order matters: publishing is what makes
  MediaStore read the file, and it sets `DATE_MODIFIED` from the file's own
  time then, and `DATE_TAKEN` from the picture's EXIF when it has any. So
  what `dateRow` wrote survives only where MediaStore does not overwrite it,
  and the file's own time is the one that counts.
* **A chosen folder** (`saveToTree`): through MediaStore where the folder
  is one it serves, and then exactly as Downloads; otherwise a document,
  which is dated only if its provider allows it. The next section is the
  whole of it.
* **The room-key export** goes through `saveToDownloads` with no time and is
  dated now, which is right: it is not a message's file.

A save of a room has only its manifest to go by when it reaches a file, so
the manifest gained the time as a last field — `event\tmime\tname\ttime` in
the Kotlin one, `event\tname\ttime` in the core's (`Entry::line`,
`Entry::parse`). A line without it, from a job an earlier build left half
done, reads as time zero and its file is dated now. A name never holds a tab,
so the last field cannot be mistaken for part of one. Going back to an older
build in the middle of a job would read the time as the end of the name.

`ViewerPage` gained `timestamp` for the viewer's save button.

Not done, and why:

* **A picture's own EXIF is not touched.** A gallery that reads "date taken"
  from EXIF shows the camera's date for a photograph, which is better than
  the message's; a screenshot or a forwarded picture without EXIF gets the
  file's date.
* **`DATE_ADDED` is when the file was added**, and stays that. A gallery
  that sorts by it — rather than by date taken or modified — still shows a
  save of a room as one block of today's.
* **Files already saved are not re-dated.**
* **On Android 10 a file in Downloads may stay dated now** if the
  descriptor is refused: there is no path access to fall back to.

When this was written none of the Android side had been seen. The third
pass of 23 December 2026 saw it on the emulator (API 36): every save into
Downloads is dated as its message, and a save into a chosen folder was dated
today — the next section. The core's part is under test
(`a_saved_file_takes_the_date_of_its_message`, on a descriptor as well as a
path).

### A chosen folder is written through MediaStore where it can be

Finding C1 of the third pass. A file saved to a folder chosen in the picker
was dated today on both paths tried, and the folder was an ordinary one —
`Pictures/CommuneP3`, served by Android's own storage provider, as nearly
every folder anybody picks is. So the date reached Downloads and nothing
else.

**Why.** A document made with `DocumentsContract.createDocument` is the
storage provider's file. The system lets only a file's owner change its
times, and every way of asking was refused, each with
`E/MediaProvider: Permission to access file: … is denied`:

| tried | result |
|-------|--------|
| a descriptor opened from the document URI after the write, `futimens` in the core | `Permission denied` (what shipped, and what the pass found) |
| the descriptor the bytes were written through, dated before it is closed | `Permission denied` |
| the path the document ID spells out (`primary:Pictures/…` → `/storage/emulated/0/Pictures/…`) and `File.setLastModified` | refused |

There is no column either: `DocumentsContract` has nothing for a
modification time, and the document is not a MediaStore row of ours.

**What works** is not making a document. A folder on the device's own
storage under one of the standard directories is also a place MediaStore
writes to, and a file inserted there is this application's, to date like one
in Downloads. `saveToTree` therefore tries, in order:

1. `collectionPathOf(tree)` — the tree URI as a MediaStore `RELATIVE_PATH`
   (`Pictures/CommuneP3/`), when the authority is
   `com.android.externalstorage.documents`, the document ID begins
   `primary:`, the path is not the top of the storage, and the grant for the
   tree is still held (`persistedUriPermissions`). The last is so that a
   folder the person took back in the system's settings is not written to by
   another door.
2. `saveToCollectionFolder` — an insert into the collection of the file's
   kind (Images, Video or Audio by MIME type), then into Files. MediaStore
   decides which directories each takes and refuses the rest before
   anything is created (`IllegalArgumentException`, "Primary directory
   Pictures not allowed for …; allowed directories are [Download,
   Documents]"), so a refusal costs nothing. The write, the date and the
   publish are `saveToCollection`, the same code as Downloads.
3. `saveToDocumentTree` — the document, as before, when MediaStore will not
   have it. `dateDocument` asks the descriptor of any provider but the
   device's own storage, where the answer is known and each try is an error
   line from the system; the file then keeps today's date and one line at
   info level says so.

What that comes to:

| the folder | the file | dated as its message |
|------------|----------|----------------------|
| under Pictures or DCIM | a picture or a video | yes |
| under Movies | a video | yes |
| under Music and its kin | audio | yes |
| under Documents or Download | anything | yes |
| under Pictures | a PDF, an archive | no — MediaStore refuses it there, the document is the provider's |
| a card, a USB drive, a cloud provider | anything | only if that provider lets a descriptor be dated; not seen |

The top of the storage cannot be chosen at all: the system's picker says
"Can't use this folder".

Seen on the emulator, 23 December 2026: a picture saved from a message's
menu and one from the viewer into `Pictures/CommuneP3`, dated 20 December
09:04 and 18 December 20:17 as their messages were; an archive and a shell
script into the same folder, dated today, with the info line. A name that is
taken gets `(1)` after it from MediaStore, as it did from the provider.

A side effect worth knowing: a file written this way belongs to Commune in
MediaStore's books, as a file in Downloads does, where a document belonged
to nobody. Nothing reads that today.

**The log.** The core's "Could not date a saved file through its descriptor"
was a warning on every save into Downloads — 140 in one pass — though the
path then dated the file. It is at debug level now
(`media_save::set_file_time_of_fd`), the path is tried first, and Kotlin
warns once, under the tag `MediaSaver`, only when nothing dated the file.
The core's own lines are under the tag `Commune`, not `MediaSaver`.

## Rebase guide

`commune-core` is this fork's own crate and the Kotlin application has no
upstream, so an upstream release touches neither. In `src/` the additions to
upstream files are small and marked by their comments: one template child, one
`ensure_type()`, a few lines at the top of `set_timeline` and one callback in
each of the three history viewers, with a button and a `$MediaSaveJobs` in
their blueprints; a combo row and its callback on the room details page; a
group and four callbacks on the account settings page; one line in
`Session::attach` and one block in `Application::startup`. Upstream changing a
history viewer's header bar is the likeliest conflict. The dating of saved
files adds `date_saved_file` and one call to it in
`src/utils/matrix/media_message.rs`, one call in `FileRow::save_file`, and in
the media viewer `sent_at` with a changed `save_file` — upstream passes "now"
there, and taking theirs only loses the date for a save from the viewer. After a facade change,
regenerate the Kotlin bindings as `android-kotlin/README.md` says —
`roomMediaSince`, `roomMediaIndex`, `fetchHistoryMediaForSave` and
`setSavedFileTime` are in the committed `core/commune_core.kt`.
