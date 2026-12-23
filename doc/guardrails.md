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

## Declined, and why

* **Merging the receipt requests** (`send_multiple_receipts`): the read
  receipt and the fully-read marker fire on different clocks on purpose
  — the receipt promptly, the marker after a timeout and never from a
  thread. Folding them into one request would change when each moves to
  save one HTTP round trip.
* **The storage settings page** (`get_store_sizes`, `optimize_stores`,
  a configurable `MediaRetentionPolicy`): a page of its own, deferred
  whole rather than shipped as a stub.

## Rebase guide

The pass of 22 December rewrote `video_player.rs` around a `Play` built in
code (its `.blp` lost the `GstPlay.Play` object and the binding on the
picture), changed two functions at the top of `content_viewer.rs`, and
`drop_session()` in `login/mod.rs`. Upstream's `VideoPlayer` keeps the player
in the template; taking theirs brings the freeze back.

The original three are point edits: one early-return block in `user.rs`, one sentence
fork in `log_out_subpage.rs` (the warning update became async for it),
one pre-flight block at the top of the toolbar's `send_attachment`.
