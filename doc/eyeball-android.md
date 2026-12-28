# What still needs a pair of eyes, on Android

The Android sheet of `doc/eyeball-tests.md`. That file records what has been
looked at on desktop; nothing in it says anything about a phone, and the merge
of 27 August 2026 — which brought 172 commits of desktop work onto the Android
port and 109 commits of Android work under the desktop features — invalidated
every sighting the port had of its own. **This file is the Android baseline
sweep: every check the desktop ledger carries, re-run on the device, plus the
sections only Android has.** Once it has been through one full pass, only new
work needs both sheets.

Same conventions as the desktop ledger: `[ ]` not yet looked at on Android,
`[x]` looked at and behaves, `[!]` looked at and wrong (with what happened).
Strike an entry here only for what was seen **on the device** — a date inside
an entry's text is a desktop sighting carried over so the runner knows what
right looks like, not an Android result. A subsection that takes something away
opens with a line in italics beginning **Destructive** and sits at the end of
its section, and the run sheet reads that line the same way the desktop one
does.

Two translations apply throughout: where a check says right-click, long-press;
where a check depends on hover, there may be nothing to translate to — mark it
`[!]` with a note saying the control is unreachable rather than skipping it
silently, because unreachable-on-touch is itself a finding.

---

## How to run this

Build and install per `doc/android.md`; the APK comes out of the WSL build
host, and `adb logcat -s Commune` is where the app's own diagnostics land.

The homeserver harness runs on the host exactly as for desktop:

```sh
testing/local-homeserver.sh up      # or `reset` for a clean slate
testing/local-homeserver.sh verify
adb reverse tcp:8008 tcp:8008
```

`adb reverse` makes `localhost:8008` on the device reach the harness on the
host, so the ledger's instructions — log in as **alice** via _Another
Homeserver_ → `localhost:8008` — read the same on the phone as on desktop.
This route is stated, not yet seen: if it fails, the fallback is the host's
LAN address, and every check that names `localhost` means that address
instead. The passwords and the cast (alice, bob, carol, admin) are as the
desktop ledger's _How to run this_ says.

**Work newest first.** The two sections below are the newest code on this
sheet — the merge's own seams, then the port's features under the merged code
— and the copied desktop sections follow, oldest first, exactly as the desktop
ledger orders them.

---

## The merge of 27 August 2026 — its own seams

Eighteen files carried real conflicts, and their resolutions are the newest
untested code on this sheet. Each check below is one resolution's visible
surface.

* [ ] **The app starts at all.** The merge moved Android's GStreamer static
      plugin registration and the JVM capture out of `run()` into
      `Application::startup`, following desktop's startup-race rework. Launch:
      the window appears, and `adb logcat -s Commune` shows a line ending
      "plugins registered" with a two-digit count, and no line saying "Could
      not reach the Java VM".
* [ ] **An existing session survives the update.** Install the merged APK over
      the previous build: the session unlocks from the keystore-backed secret
      store without asking to log in again. The JVM capture moved; this is
      what breaks if it moved wrong.
* [ ] **The redesigned first page, on a phone.** Login now offers matrix.org
      first with _Another Homeserver_ beneath — desktop work the port has
      never drawn. The radio rows fit the width, and choosing _Another
      Homeserver_ reveals the entry with the URL keyboard — "/" and "." on
      the first rank, no capitalised first letter. The `input-purpose` was
      re-applied to a row the redesign had moved; this is the check that it
      landed.
* [ ] **The composer's rows share their buttons out right.** The port moves
      attach, emoji, sticker and More to their own row above the entry;
      desktop's new voice button is not in that move, so it should sit beside
      the entry with Send. Check the split is exactly that, nothing overlaps,
      and Send was not pushed off the screen — which is the bug the second
      row exists to prevent.
* [ ] **A voice recording that cannot start says so.** Press the microphone.
      Recording is _expected to fail_: `build-aux/android/patch-manifest.sh`
      declares no `RECORD_AUDIO`, and nothing asks for it at runtime — that is
      known follow-up work, not a finding. What needs eyes is the failure
      itself: `ae417095` made a missing microphone name itself even when it
      fails late, and this is that path's first outing on the platform that
      will hit it every time. A toast naming the microphone is a pass; a
      silent dead button or a crash is the `[!]`.
* [ ] **A notification still arrives put together.** Message the device from
      desktop with Commune backgrounded: one notification, in the room's
      conversation, whose tap opens the room. The send path now carries the
      Android and Windows arms side by side; the Android arm's button payload
      order differs from Windows' on purpose.
* [ ] **A picked photo still sends.** The picker hands a `content://` file;
      the preview appears and the send completes. The path-less early bail
      desktop used to have was removed in the resolution — this confirms the
      copy-once detour still runs.
* [ ] **HEIC and AVIF still draw.** Send one of each from desktop (the
      harness's media fixtures, or any phone photo): both render as images,
      not as files. The named-loader fallback survived a twelve-hunk
      conflict.
* [ ] **A video plays and its viewer closes.** Open a video message full
      screen, play it, close it, three times over: no hang. The
      teardown-on-idle that dodges the `GstPlay` deadlock is intact.
* [ ] **Key export and import round-trip.** Settings → export keys to a file,
      then import the file back: both directions go through the temporary-file
      detour and neither errors.

## What only Android has — `doc/android.md`

The port's own features, each seen working before the merge and none seen
since. The S-step that first proved each is named where it helps.

* [ ] **The one-time setup dialog asks once.** A fresh install's first session
      raises the setup dialog (delivery choice, battery lock — S5b's round);
      dismissing it and relaunching does not raise it again.
* [ ] **One delivery mode at a time.** Flipping the background delivery
      setting starts or stops the sync service to match, immediately — the
      settings page write is what acts, not the next restart.
* [ ] **A push wakes a dead Commune.** Force-stop the app, message alice from
      desktop: a notification arrives anyway (UnifiedPush endpoint as pusher),
      and its tap opens the room in a freshly started app.
* [ ] **One notification per conversation.** Three messages in one room while
      backgrounded make one conversation notification, not three cards.
      Since 15 October 2026 it shows only the newest message with the rest
      counted above it — the section of that date at the end of this sheet
      has the full set.
* [ ] **A room read on the desktop leaves the phone shade.** In both
      delivery modes: with a message notification showing on the phone,
      read that room on the desktop. Sync mode clears it at the next sync.
      Push mode: the badge push wakes the app, which syncs and clears it —
      allow a few seconds with the screen off. Since ba284741 the notifier
      cancels any room the shade shows once its count is zero, whichever
      source posted it, and a zero badge no longer cancels a ringing call.
* [ ] **The offline banner tells the truth after a freeze.** Airplane mode on,
      background the app minutes long, airplane mode off, foreground: the
      banner clears once connectivity is rechecked rather than claiming
      offline forever.
* [ ] **The back gesture goes back.** In room → room list → app minimised, one
      gesture per step; in the login flow it pops one page per gesture rather
      than closing the app (S10).
* [ ] **The keyboard capitalises sentences.** New message: the first letter
      offers as a capital, and after a full stop the next one does again
      (S10).
* [ ] **Backspace over composed text.** Type with a composing IME (Gboard
      suggestions on), backspace mid-word, keep typing: no doubled or eaten
      letters. Fixed as `74ef6af3` and seen on the Pixel on 27 August 2026 —
      on the pre-merge build, which is why it is unstruck here.
* [ ] **The space bar does not cancel the word** being composed (S9's reset
      bug stays fixed).
* [ ] **Both attachment pickers work** — the photo picker and the document
      picker (S4), including a file with a shortcode-bearing name (S4 found a
      real shortcode bug once).
* [ ] **The status and navigation bars respect the theme** rather than drawing
      light-on-light (the S3 rounds' insets and theming work, unverified since
      the merge).

## Calls — absent on purpose

Calls are WebRTC over GStreamer, which is not cross-built for Android; see
`doc/android.md`. The feature is compiled out, and what needs eyes is that its
absence is tidy rather than broken.

* [ ] **No call button anywhere.** A DM's header, a room's header and menus
      offer no way to start a call.
* [ ] **An incoming `m.call.invite` does not crash.** From desktop, call a room
      the device has open: the timeline may show the invite row or nothing, but
      the app stays up and the room stays usable.

## Server ACLs — `doc/server-acls.md`

* [ ] **The timeline line, which has never been drawn.** `show_in_timeline()`
      dropped `m.room.server_acl` before it could reach a row; that was fixed
      on 23 August 2026 alongside pinned messages. Change an ACL and check the
      sentence appears — "Alice blocked evil.example from taking part in this
      room" for a deny-list-only change, "changed which servers can take part
      in this room" otherwise.
      Needs `testing/local-homeserver.sh`; do not do this to a real room.

## Pinned messages — `doc/pinned-messages.md`

Nothing in this feature has been seen on screen yet. Every item below is new
drawing code.

* [ ] **The header toggle appears** when a room has a pinned message, and only
      then. Seen 23 August 2026: pinning raised the icon, unpinning from the
      timeline took it away again.
* [ ] **Pin from the context menu.** Seen 23 August 2026. Not yet seen: that
      the entry is _absent_ without the power level for `m.room.pinned_events`,
      which needs a room where we are not the moderator.
* [ ] **The menu keeps up.** Seen 23 August 2026 — the same message was
      unpinned from its context menu straight after being pinned, so the entry
      had flipped. The `pinned-events-changed` handler in `EventRow` works.
* [ ] **The pinned view lists them.** Seen 23 August 2026 and reported as
      looking right. The lazy build — on first opening, not on entering the
      room — was not separately checked and is not visible anyway.
* [ ] **Clicking a row jumps to the message** in the timeline and closes the
      pinned view. Seen 23 August 2026.
* [ ] **The unpin button on a row works and does not also jump.** Seen
      23 August 2026 — the button claims the click, the row does not activate
      behind it. The risk was real and did not land.
* [ ] **The unpin button's icon reads as "unpin".** It was
      `list-remove-symbolic` on first pass and read as a stray horizontal rule;
      changed to `close-symbolic`, which is what `removable_row.blp` and the
      explore server row already use for taking an item off a list. Not a
      wastebasket on purpose: the context menu's _Remove_ redacts the message,
      and a wastebasket here would read as that. Needs another look.
* [ ] **Unpinning the last message _while the pinned view is open_** leaves
      the toggle visible and shows the empty page, rather than hiding the only
      way back. Unpinning from the timeline with the view closed correctly
      hides the toggle, and that much was seen on 23 August 2026 — this is the
      other case.
* [ ] **The empty page** — `view-pin-symbolic`, "No Pinned Messages".
* [ ] **The timeline sentence**: "{user} pinned a message." / "unpinned a
      message." Seen 23 August 2026. The third case, "changed the pinned
      messages", needs a reorder or a simultaneous pin-and-unpin and has not
      been seen.
* [ ] **The server notices room is unaffected**: its pinned events still raise
      the notice banner and must not appear in a pinned messages view. The
      toggle should never appear in that room.
      Needs `testing/local-homeserver.sh` — `./testing/local-homeserver.sh
      notice` then `limit on`.
* [ ] **Nothing regressed in the live timeline.** `is_live()` replaced three
      `!is_focused()` checks: read receipts still move, the typing row still
      appears, and the timeline still preloads.

## Presence — `doc/presence.md`

Nothing here has been seen on screen. The user's homeserver runs the Presence
module, so unlike most of the field this can be exercised on a real account.

* [ ] **A badge appears** for people who are around, green for online. Seen
      23 August 2026 on a profile page. Amber for idle, and the absence of a
      badge for offline, are not yet seen.
* [ ] **The badge sits on the avatar's corner.** It did not on first pass: the
      overlay filled the space the avatar widget was given rather than hugging
      the avatar, so on a profile page the dot landed a few hundred pixels to
      the right. Fixed with `halign`/`valign` on the overlay — check the corner
      is right at size 24, 32 and 128, and check the fix did not move any
      avatar that was relying on being stretched.
* [ ] **A badge appears in the member list** specifically.
* [ ] **The badge scales.** It is sized from the avatar, a third of it clamped
      to 8–24px. Check it at size 32 in the member list and at size 128 on a
      profile page; the failure modes are a smudge on the big one and a dot
      covering the initials on the small one.
* [ ] **The badge has a ring** in the window colour, so it reads as sitting on
      the avatar rather than as part of the picture.
* [ ] **A direct chat's sidebar row carries the other person's badge**, and an
      ordinary room's does not. Added on 23 August 2026 after the first pass
      left it out; the room's avatar mirrors its `direct_member`.
* [ ] **The badge appears nowhere else** — not on inline mentions, read
      receipts, the typing row, the New Direct Chat picker, message rows or
      ordinary room avatars. It is opt-in and three sites opted in.
* [ ] **A profile page shows the status message** when the person set one, and
      shows nothing rather than an empty gap when they did not.
* [ ] **It changes live.** Go idle or online in another client on the same
      account, or ask somebody to, and watch the badge follow without a
      restart.
* [ ] **Somebody who has not moved still gets a badge.** This is the store
      read: sync only sends presence when it changes, so a person who was
      already online before Commune started would otherwise have none until
      they did something.
* [ ] **The switch is in Account Settings ▸ Privacy and starts on.** Turning it
      off should make you go offline for other clients within a moment — this
      is the half that was never optional before, so it is worth confirming
      from a second client rather than trusting it.
* [ ] **Turning it back on** makes you online again without restarting.

## Signing up and resetting a password — `doc/registration.md`

The sign-up half was run on 24 August 2026 and reported as going well end to
end. Struck below are the things that run says were seen; the edge cases and
the ones with no local harness are still open, and the reset half has not been
touched at all.

Use `testing/local-homeserver.sh` for all of it — it runs with open
registration, so Synapse asks for `m.login.dummy` and no stage needs input.
Registering on a public server leaves a junk account behind.

* [ ] **The _Create Account_ button is there at all**, under _Log In_ on the
      greeter, and is a plain pill rather than a suggested one. Seen
      24 August 2026.
* [ ] **It leads to the same homeserver page** as logging in, with the same
      domain entry and the same advanced switch. Seen 24 August 2026 — and the
      thing that page needs is a default, which is the next piece of work.
* [ ] **The register page draws**: the title says "Create an account on
      localhost", the homeserver URL sits under it with the house icon, and
      there are three rows — username, password, confirm password.
      This page is `form-page`-styled but sits in the login flow, so the
      margins and the 24px spacing come from CSS rather than the template;
      that combination had never been rendered. Seen 24 August 2026.
* [ ] **The strength meter fills** as the password gets better, in five
      discrete blocks, and turns green at full. The offsets are added from Rust
      here rather than from the template. Seen 24 August 2026.
* [ ] **The username check says something.** Type a name that exists (`alice`
      after seeding) and the row should go amber with "This username is already
      taken" about half a second after the last keystroke; a free name should
      go green with no message. Seen 24 August 2026. The fast-typist case — an
      answer arriving for a prefix of what was typed — was not separately
      provoked.
* [ ] **The button is insensitive** until the username has been answered for,
      the password is at full strength and the confirmation matches. Seen
      24 August 2026. Not seen: that it is _sensitive_ on a server which
      refuses to answer the availability question at all, which is the case the
      four-state machine exists for and which the local harness does answer.
* [ ] **The account is actually created** and lands in the encryption setup
      pages, the same as a password login. The UIAA dialog should flash past
      without asking anything, because the only stage is `m.login.dummy`. Seen
      24 August 2026 — an account was made and the session came up.
* [ ] **A taken username refused at the last moment** — register `bob` in two
      windows at once, or take the name between the check and the button — says
      "This username is already taken" from the new error mapping.
* [ ] **Going back cleans the page.** Leave the register page, come back, and
      the three rows should be empty with no leftover green or amber, and the
      meter at zero.
* [ ] **Registration switched off** says "This homeserver does not allow
      creating an account", not "Invalid credentials". Seen 24 August 2026.
* [ ] **The registration token page.** `./testing/local-homeserver.sh signup
      token` prints a token; the dialog should show a plain entry with
      _Continue_ insensitive until something is typed. Type the wrong token
      first: the toast should say "The registration token is invalid" and the
      entry should come back rather than the dialog closing. Seen
      24 August 2026.
* [ ] **The terms page**, which has no harness at all — Synapse only asks for
      `m.login.terms` with a `user_consent` block and its template files. A
      check button per policy document, each row with an external-link button
      that opens it, and _Agree_ insensitive until every box is ticked. The
      most likely things to be wrong here are the row layout (prefix check
      button, suffix link) and which language of the document is picked.
* [ ] **The fallback page**, for a stage this client still does not draw — a
      captcha, or an emailed token: the homeserver's own web page should appear
      inside the dialog. `matrix.org` asks for a captcha, which is one run
      through it and no more.
* [ ] **The OAuth path**, which needs a server with the OAuth 2.0 API: the
      browser should open the server's _sign-up_ form rather than its sign-in
      form, and a server that does not advertise `prompt=create` should say so
      with a toast instead of opening a browser at all. Nothing in the harness
      speaks OAuth, so this needs `matrix.org` or another real server.
* [ ] **Nothing regressed in logging in.** The greeter's _Log In_ button and
      the password path go through the same code with the purpose left at
      `LogIn`. Seen 24 August 2026. The SSO path was not exercised.

### Choosing a homeserver

The page both flows share, reworked on 24 August 2026 after the sign-up run:
`matrix.org` is offered first and the old entry is behind a second row.

* [ ] **The two rows draw** as a boxed list with radio buttons, matrix.org
      checked, and the entry hidden underneath.
* [ ] **Picking _Another Homeserver_ reveals the entry** and puts the cursor in
      it; picking matrix.org again hides it.
* [ ] **_Next_ is sensitive immediately**, with nothing typed, and pressing
      Return goes straight on — the button takes the focus when the page is
      shown with the default picked.
* [ ] **The _Advanced…_ button is hidden** while matrix.org is chosen and comes
      back with the entry. Auto-discovery is meaningless for the default.
* [ ] **The next page says "Log in to matrix.org"** (or "Create an account on
      matrix.org"), which is the `server_name()` that moved onto the page.
* [ ] **A custom homeserver still works both ways** — a domain name with
      auto-discovery on, and a URL with it off through _Advanced…_. This is the
      path that used to be the only one, so it is the regression to watch.
* [ ] **Going back to the greeter and returning** puts the choice back on
      matrix.org with the entry empty.
* [ ] **Logging in against the local harness still works**, which now means
      picking _Another Homeserver_ and typing `localhost:8008` — the flow every
      other test here starts with.

### Resetting a password

Nothing here has been seen, and there is **no local harness for any of it** —
Synapse sends no email without an SMTP server. What can be checked without one
is everything up to the point where the email would arrive.

* [ ] **The _Forgot Password?_ link** is on the password login page, under the
      password row, flat and centred. **It cannot be reached on matrix.org**,
      which delegates authentication and so never shows that page — use
      _Another Homeserver_ and the local harness. That is behaviour, not a
      fault: `account.matrix.org` carries its own reset.
* [ ] **The page draws**: title "Reset your password on localhost", the
      homeserver URL under it, an explanation, one email row and a _Send Link_
      button that is insensitive until something is typed. Seen 24 August 2026 —
      it was reached and used, which is what produced the answer below.
* [ ] **A homeserver that cannot send email says so.** Seen 24 August 2026:
      _"Email-based password resets have been disabled on this server"_ — which
      is Synapse's own sentence under `M_UNKNOWN`, arriving through the
      catch-all rather than through this fork's `M_THREEPID_DENIED` arm. Good
      enough that the mapping was left alone; `registration.md` records why.
* [ ] **An address on no account** says "No account on this homeserver uses that
      email address."
* [ ] **The stack moves on** to the password half only once the server has
      answered, and the explanation names the address the link went to.
* [ ] **The strength meter and the confirmation** behave as they do on the
      other two pages. Half seen on 24 August 2026: Account Settings ▸ Change
      Password works end to end, so the shared helpers did not break the page
      that existed before them. The reset page's own copy is still unseen.
* [ ] **Pressing _Reset Password_ before opening the link** says "Open the link
      in the email first, then try again" and leaves the page as it was. This is
      the 401-with-a-UIAA-body case, and it is the most likely thing in the
      whole flow to be wrong.
* [ ] **The whole thing, end to end**, on a homeserver that does send email:
      the new password works, and every other session is logged out.
* [ ] **Going back and returning** empties both halves and starts at the email
      step again.

## Spaces — `doc/spaces.md`

Round 3. Slice 1 made spaces stop being invisible; slice 2 made the space page
list the rooms inside one. The slice 1 checks are about a space being present,
openable, leavable and findable; the slice 2 checks are under _What is inside
one_.

### Setting up

Everything except the last group runs against `testing/local-homeserver.sh`,
which seeds a public space called **Test Space** (`#test-space:localhost`,
created by alice) with six rooms inside it, one for each shape a listing has
to draw:

| Room | Why it is there |
| --- | --- |
| `Public Room` | alice has joined it — the button should say _View_ |
| `Restricted Room` | alice has joined it too, and it names the space in its join rule |
| `Bobs Room` | bob made it and alice never joined — the button should say _Join_ |
| `Sub Space` | a space inside a space — where the one-level limit shows |
| `Readable Room` | `world_readable`, but alice's own, so she is in it |
| `Peekable Room` | `world_readable` and bob's — the one alice can preview |

Naming a space in a join rule is **not** the same as being a child of it, so
`seed_space_children()` writes the `m.space.child` events, and
`seed_peekable_room()` adds the last of them. Both run outside the
`seeded.json` gate, which means an existing server picks the children up:

```sh
testing/local-homeserver.sh up        # or `reset` for a clean slate
```

Log in as alice — the greeter now offers matrix.org first, so this means
_Another Homeserver_ → `localhost:8008`. For the invite check, log in as bob in
a second run.

### The sidebar

* [ ] **A "Spaces" section appears**, between _Server Notices_ and
      _Favorites_, holding Test Space. This much was seen on 24 August 2026 on
      the user's own account — the rest of this list was not.
* [ ] **It is collapsed on an existing session and expanded on a new one.**
      Expected, not a fault: the expanded sections are stored as a set of
      names, and a session saved before this change has no `space` in it.
      Check both: an account already logged in, and one logged in fresh after
      `rm -rf ~/.local/share/commune` (or a second account).
* [ ] **The expander remembers.** Collapse it, quit, start again: still
      collapsed. This is the `space` string reaching `SessionSettings`, and a
      typo there fails silently.
* [ ] **The section disappears when it is empty.** Leave the last space and
      the header should go with it, the way _Favorites_ does.
* [ ] **The row carries a grid icon** with a "Space" tooltip on hover.
* [ ] **The icon did not steal anyone else's.** A direct chat still shows the
      person icon, a call room the video icon, the server notices room the
      warning triangle. The space branch was put _ahead_ of all three, so this
      is the regression to watch.
* [ ] **A space with unread state does not shout.** A space receives no
      messages, so its row should carry no unread dot and the section header no
      count. If a count appears, the aggregation in `SidebarSection` is
      counting something that is not a message.
* [ ] **The sidebar room search finds it.** Ctrl+K, type "Test" — the space
      should be among the results and selecting it should open the space page,
      not an empty timeline.

### The space page

* [ ] **Selecting the space opens a page with its name**, not an empty room
      history. This is the visible bug slice 1 exists to fix, so if anything
      here is wrong, this is the thing to report.
* [ ] **The header bar** shows the space name as the title and the word
      "Space" underneath as a subtitle.
* [ ] **The header bar is the same height as every other page's.** Switch
      between a room, Explore and the space with the sidebar visible. It was
      added to the size group by hand and the array's length is a literal.
* [ ] **The body**: an avatar, the name in large type, the canonical alias
      `#test-space:localhost` under it, and the list of rooms below that.
* [ ] **A space with no topic hides the topic label** rather than leaving a
      gap — and a space _with_ one shows it. Set one from another client, or
      check against a space on matrix.org.
* [ ] **A topic containing a matrix.to link is clickable** and opens that room
      or user inside the app rather than a browser. Same handler as the invite
      page; it is wired separately here.
* [ ] **The header bar has a menu**, at the right. It offers _Space Details_,
      _Invite New Members…_, _Leave Space_ and _Report Space…_. There was none
      at all until 24 August 2026, which left every page of the room details
      unreachable for a space. Reported working on 24 August 2026.
* [ ] **_Space Details_ opens them**, and the _Spaces_ group in there can put
      this space inside another one. Reported working on 24 August 2026.
* [ ] **_Invite New Members…_ is absent without the power to invite.**
* [ ] **Somebody already in the space says so.** Search for `bob`, who is a
      member of both spaces: his row has no checkbox and a chip reading
      _Already a member_ where the checkbox would be. Reported on 24 August
      2026 as a row that could not be clicked with nothing saying why — the
      chip was a dim label sharing its space with the user ID, and it
      ellipsized away.
* [ ] **Somebody who is in nothing can be picked.** Search for `carol` and her
      row has a checkbox.
* [ ] **Return in the search box does not put a line break in it.** It is a
      text view, because a pill has to sit inside the text, and it used to
      take Return as a new line — which also put a newline in the term being
      searched for. Return should now invite whoever is selected, or do
      nothing when the button is insensitive.
* [ ] **_Leave Space_ asks first**, and leaving works.
* [ ] **No composer and no member list.** The space page is not a room
      history; if the call buttons or the search button turn up on it, the
      wrong page is being shown.

### What is inside one

Slice 2. All of this is on the space page, below the topic.

* [ ] **The six seeded rooms appear** under a _Rooms_ heading: Public Room,
      Restricted Room, Bobs Room, Sub Space, Readable Room and Peekable Room.
      Not five, not seven, and **not Test Space itself** — the space is the
      first room the endpoint returns and it is skipped on purpose.
* [ ] **A spinner shows first and is replaced.** Select the space from a cold
      start. If the spinner stays forever the request failed silently; if the
      page is blank the stack landed on the wrong child.
* [ ] **The buttons say the right thing.** As alice: _View_ on Public Room,
      Restricted Room and Readable Room, _Join_ on Bobs Room and Peekable Room.
      As bob, who is in Bobs Room, Peekable Room and Sub Space and not the
      rest, they swap over. This is `RoomListRoomInfo`, and a button that says
      _Join_ for a room you are already in means the identifiers are not
      matching.
* [ ] **_View_ opens the room.** Clicking it selects that room in the sidebar
      and shows its timeline.
* [ ] **_Join_ joins it, in place.** Click _Join_ on Bobs Room: the button
      shows its loading state, the room appears in the sidebar under _Rooms_,
      and the button on the space page turns into _View_ **without reopening
      the page**. That last part is the live half of `RoomListRoomInfo`; if it
      needs a revisit to update, the handler is not connected.
* [ ] **Sub Space is marked as a space** — the dimmed grid icon and the word
      _Space_ — and its button behaves like any other room's.
* [ ] **Sub Space opens its own page too.** _View_ it (join it first if need
      be) and you land on a second space page, for Sub Space.
* [ ] **An empty space says so.** Sub Space has no children of its own, so its
      page should read "There are no rooms in this space yet." rather than
      showing a spinner or an empty heading.
* [ ] **Each row shows what it should**: avatar, name, topic where there is
      one, canonical alias where there is one, and a member count. A room with
      no topic must not leave a gap.
* [ ] **Switching between two spaces swaps the lists.** Select Test Space, then
      Sub Space, then Test Space again. The second page must never show the
      first page's rooms, even for an instant — the list is cleared before the
      new request goes out, and the response of a space you have navigated away
      from is dropped.
* [ ] **The list survives a reselect.** Leave the space page, come back: the
      rooms are still there, or are fetched again, but never half of them.
* [ ] **No truncation notice on a small space.** "This space holds more rooms
      than are listed here." should be **invisible** for Test Space. It only
      belongs on a space with more than 200 rooms, which the harness has no way
      to make — check it on matrix.org if you find one.
* [ ] **The error state is reachable and recoverable.** Stop the homeserver
      (`testing/local-homeserver.sh down`), open a space you have not opened
      this session: the page should say the rooms could not be listed and offer
      _Try Again_. Bring the server back up and press it — the list should
      fill in. A dead-end error page is the failure here.
* [ ] **A space on matrix.org lists its rooms too.** This is the check that
      the `via` servers are being read: a real space holds rooms on other
      homeservers, and joining one of those from the list is what fails if the
      `m.space.child` events were not parsed.

### Opening a subspace in place

* [ ] **A subspace has an expander** — a triangle to the left of its row —
      and an ordinary room does not. Put a room inside `Sub Space` from another
      client first, or with _Add to Space…_, so it has something to show.
* [ ] **Opening it draws its rooms underneath, indented**, without a spinner
      and without a pause. The whole hierarchy arrives in one walk, so this
      should be instant even on a slow homeserver — if it stalls, something is
      fetching per expansion.
* [ ] **A subspace of a subspace expands too**, as deep as the space goes.
* [ ] **A space with nothing in it has no expander.** `Sub Space` before you
      put anything in it must be a plain row.
* [ ] **Closing it puts the rooms away** and the row keeps its own button.
* [ ] **A loop does not open forever.** From another client, add `Test Space`
      as a child of `Sub Space`, so `Test Space → Sub Space → Test Space`.
      Opening `Sub Space` should show `Test Space` as a **plain row with no
      expander** — it is already one of the spaces above it. Without that
      guard it would open forever, and this is the check most worth doing.
* [ ] **A room in two spaces appears in both**, which is what the hierarchy
      says. Add `Public Room` to `Sub Space` as well and open both.
* [ ] **The order is the specification's.** `m.space.child` carries an
      `order`; set one on two of `Test Space`'s children from another client
      and confirm they sort by it, before the ones without, and that the rest
      sort oldest-event-first.
* [ ] **The buttons still work at depth.** _Join_ and _Preview_ on a row three
      levels down behave the same as at the top.

### Finding one in Explore

* [ ] **Explore lists spaces at all.** Search for "Test" on `localhost` — the
      space should be in the results next to the ordinary rooms. Before this
      change the directory was asked to exclude them.
* [ ] **A space row says "Space"** — a dimmed grid icon and the word, beside
      the member count. An ordinary room row must **not** show it; that is the
      half of this check that catches a property left always-true.
* [ ] **Joining from Explore** works and the room lands in the Spaces section,
      not in _Rooms_. The button should read _Join_, and _View_ once joined.
* [ ] **On matrix.org**, where the directory is large: search for a known
      space (`#space:matrix.org` and similar) and confirm the marker appears
      there too. The local harness has one space and one shape of summary; a
      real directory is where a missing `room_type` shows up.

### Invites, and what these slices deliberately do not change

* [ ] **An invite to a space still goes to _Invited_** and opens the ordinary
      invite page. Invite **carol** to Test Space and log in as her — bob is
      already a member of both spaces and cannot be invited to either, which
      the invite page correctly refuses to offer. Accepting should drop the
      space into her Spaces section on the next sync; declining should behave
      like declining a room. The invite page says nothing about it being a
      space, which is known and recorded in `spaces.md`.
* [ ] **A room added to a space while its page is open does not appear.**
      Known, and recorded in `spaces.md` under _Not done_: the listing is
      fetched once. Reselecting the space should pick the new room up. This
      check exists so the behaviour is not re-reported as a bug.
* [ ] **Nothing regressed for ordinary rooms.** Favorites, Low Priority,
      Historical and the drag-and-drop between them all still work; the
      _Forget_ target is still at the bottom of the sidebar. The section index
      map was rewritten by hand and it is exactly the kind of change that
      moves a section's contents into its neighbour.

### A room you have knocked on

_Destructive, mildly: it leaves a knock behind if you stop halfway._

Not spaces, but the same bug and found with it: a knocked room is drawn in an
_Invite Requests_ section and its row had no menu either, so the request could
not be retracted from the sidebar.

* [ ] **Knock on a room** — `#knock-room:localhost` from Explore, as carol —
      and then **right-click its sidebar row**: the menu should offer
      _Retract_.
* [ ] **Retracting works** and the row goes.
* [ ] **It is called access, not an invite, all the way through.** Carol's
      button reads _Request Access_; her sidebar section reads _Access
      Requests_; alice sees _Access Requests_ in the room's members page, the
      profile says _Requested Access_, and the two buttons there read _Accept
      Request_ and _Deny Request_. The word _invite_ should not appear
      anywhere in the flow. Reported on 24 August 2026 as two vocabularies in
      one feature, with the accept button reading _Invite_ beside a _Deny
      Request_.
* [ ] **_Allow Access Requests_** is what the switch in _Who Can Join_ says.

### Leaving one, and not re-filing one

_Destructive. Leave it until the rest of this section is done — it takes away
the spaces the checks above need. `testing/local-homeserver.sh up` puts them
back: it rejoins what can be rejoined and rebuilds `Sub Space` if it has to,
because **a room whose last member leaves is destroyed and cannot be
re-entered by anybody**. Bob is seeded into both spaces to stop that, and the
repair exists for the servers that lost one before he was._

* [ ] **The space row has a menu at all.** Right-click it, or use the ⋯ button
      that appears on hover. It had none until `60792ddf`: the actions were
      built and the row was never told it had a menu, so there was no way to
      reach them. Reported broken, then working, on 24 August 2026.
* [ ] **Right-click the space row: the menu offers _Leave Room_ and
      _Report Room_, and nothing else.** No _Favorite_, no _Low Priority_, no
      _Set as Direct Chat_, no _Mark as Unread_. Those are tags and a space
      takes none of them.
* [ ] **_Leave Room_ asks first**, then the row leaves the Spaces section and
      turns up under _Historical_. Then _Forget_ from there should work as it
      does for a room.
* [ ] **Re-joining it** — from Explore, or the alias — puts it back in the
      Spaces section rather than in _Rooms_.
* [ ] **Dragging the space row** highlights only _Historical_ as a valid drop
      target; every other section should go grey. Dropping it there leaves the
      space, the same as the menu item.
* [ ] **Dragging an ordinary room over the Spaces section does nothing.** The
      section must show as disabled and refuse the drop. Rooms are put into
      spaces with `m.space.child`, which does not exist here yet, and a drop
      that silently did nothing would be worse than one that refuses.

## Choosing a space, restricting a room to one, and putting one in — `doc/join-rules.md`, `doc/spaces.md`

Round 3, slice 3. The client can now ask which space you mean; _Who Can Join_
uses it to build a restricted rule rather than only to keep one, and the room
details use it to put a room into a space.

### Setting up

The harness seeds `Test Space` and `Sub Space`, plus `Restricted Room`, which
is already restricted to `Test Space`, and `Knock Restricted Room`, which is
the same with knocking on. Log in as alice, who owns all of them.

```sh
testing/local-homeserver.sh up
```

### Making a space

* [ ] **The new-room dialog offers a _Kind_.** _Room_ is selected; picking
      _Space_ changes the heading to _New Space_ and the button to
      _Create Space_.
* [ ] **The Name box is there whatever is being made.** The group titled
      _Name_, between _Kind_ and _Description_, takes a name for a room and for
      a space, private or public. Reported on 25 August 2026 as a private space
      having "the encryption rocker switch instead of the name box"; confirmed
      good the same day once the switch was gone for a space. The box that was
      missed was _Main Address_, which appears for _Public_ only, under the
      visibility choices: the `#alias`, which a private room does not have.
* [ ] **The encryption switch disappears for a space** and comes back for a
      room. Reported on 25 August 2026 as staying on screen for a private
      space, and going only when _Public_ was picked: the visibility half of
      the condition was a binding in the template and the kind half was a
      `set_visible` from Rust, and the binding won. Both halves are in the
      binding now, and it was reported working the same day.
* [ ] **The visibility subtitles say "space"** rather than "room".
* [ ] **Creating a private space works**, and it lands in the _Spaces_ sidebar
      section rather than in _Rooms_ — this is the check that
      `creation_content` really carried `type: m.space`.
* [ ] **Creating a public space works** and takes an address, the same as a
      room.
* [ ] **Nobody can post in it.** From another client, look at the new space's
      power levels: `events_default` should be 100, with `m.space.child`, the
      name, the topic and the avatar at 50. A space anybody can post into is
      a room with a hidden timeline.
* [ ] **The new space accepts rooms.** Add a room to it from that room's
      details, and open the space to see it.

### The picker

* [ ] **Room Details → _Who Can Join_ on any room shows _Members of a Space_.**
      It used to be hidden unless the room was already restricted. It should
      now be there for `Public Room` and `Invite Room` too.
* [ ] **Selecting it reveals a _Space_ row below the three choices**, reading
      _None chosen_ for a room that has no restriction.
* [ ] **Activating that row opens a dialog listing your spaces** — `Test Space`
      and `Sub Space`, and nothing else. No ordinary rooms, no direct chat, no
      server notices room.
* [ ] **The room you are editing is not in the list.** Open _Who Can Join_ on
      `Test Space` itself: the picker must offer `Sub Space` only. A space
      cannot be restricted to itself.
* [ ] **Search filters the list**, and a search matching nothing says so rather
      than showing an empty box.
* [ ] **Dismissing the dialog changes nothing** — press Escape or click away,
      and the _Space_ row still reads what it did.
* [ ] **Choosing a space fills the row in**, the dialog closes, and _Save_
      becomes sensitive.
* [ ] **Saving works.** The rule is written and the page comes back showing
      _Members of a Space_ with that space named. Confirm from another client
      that the room really is restricted.
* [ ] **A user in the space can then join the room**, and one outside it
      cannot. As **carol**, who is in no space, try the room you just
      restricted; then have alice invite her to `Test Space`, accept, and try
      again. Bob is no use here — he is already in both spaces.

### What must not happen

* [ ] **_Save_ stays insensitive with the rule selected and no space chosen.**
      This is the check that matters most: saving in that state would send a
      restricted rule allowing nobody, which this page cannot undo. Select
      _Members of a Space_ on an unrestricted room and go no further.
* [ ] **Going back with the rule selected and no space chosen** asks about
      unsaved changes only if there are any — there are none, so it should just
      go back.
* [ ] **The rule is not silently swapped.** With _Members of a Space_ selected
      and no space, the page must not save an invite or knock rule instead.
      That is what the old code did, and it was invisible.
* [ ] **A room already restricted to a space keeps it** when you only flip
      _Allow Invite Requests_. Open `Restricted Room`, toggle the switch, save,
      and check from another client that the allow list still names
      `Test Space`.
* [ ] **A room with no permission shows the space and no arrow.** As bob in a
      room he cannot administer, _Who Can Join_ should still say which space,
      with the row not activatable.

### Putting a room into a space

Slice 3, second half. Room Details → _Spaces_ → _Add to Space…_.

* [ ] **The _Spaces_ group is on the general page** of any room that is not a
      direct chat, under _Access and Visibility_, with one row.
* [ ] **It is absent from a direct chat.** Open the details of the alice–bob
      chat: no _Spaces_ group.
* [ ] **_Add to Space…_ opens the picker**, listing `Test Space` and
      `Sub Space` — the spaces alice made, and so can write in.
* [ ] **A space you cannot write in is not offered.** As bob: he is a member
      of both spaces and administers neither, so the picker must be **empty**
      and say so. Membership is not enough — this is the check that
      `SendState(SpaceChild)` is really being asked rather than "am I in it",
      and the one most likely to be wrong.
* [ ] **The room being added is not offered itself.** Open the details of
      `Test Space` and press _Add to Space…_: only `Sub Space`.
* [ ] **Adding `Invite Room` to `Test Space` says so**, with a toast naming the
      space.
* [ ] **The room appears in the space.** Open `Test Space` from the sidebar —
      the list should now hold `Invite Room` as well. It will not appear while
      the space page is already open; the listing is fetched once, which is
      recorded in `spaces.md`.
* [ ] **Another client agrees.** Check from Element that `Test Space` has an
      `m.space.child` for the room, and that the room has an `m.space.parent`
      for the space with `canonical` absent or false.
* [ ] **Adding a room somebody else administers still works.** Have bob make a
      room, have alice join it without power, and add it to `Test Space` from
      alice's client. The `m.space.child` needs power in the **space**, which
      alice has; the `m.space.parent` needs power in the **room**, which she
      does not, so it should be skipped with a warning in the log and the
      operation should still report success.
* [ ] **Adding a room twice is harmless** — the state event is simply written
      again.
* [ ] **The row goes insensitive while it works** and comes back afterwards,
      whether it succeeded or not.
* [ ] **The space is listed the moment the toast says so.** The other half of
      the removal fault below: adding also read the whole list again from a
      state store that had not heard about the change, so on a slow homeserver
      the _Spaces_ group did not name the space it had just been told about.
      Watch the group, not the toast — do not close and reopen the page.
      Reported working on 25 August 2026.

### Which spaces a room is in

* [ ] **The _Spaces_ group lists them.** Add `Invite Room` to `Test Space`,
      then reopen its details: a row naming `Test Space`, with its avatar.
* [ ] **A room in no space lists none** — just the _Add to Space…_ row.
* [ ] **The looking-for-them row does not stay.** A spinner row appears while
      the spaces are asked and goes when they answer. If it never goes, the
      read failed silently.
* [ ] **A room in two spaces lists both.** Add the same room to `Sub Space` as
      well.
* [ ] **A space you are not in is not listed**, even when it holds the room.
      This cannot be helped and is not a fault: the state of a space nobody
      here has joined cannot be read. Check it by having bob add one of alice's
      rooms to a space alice is not in.
* [ ] **A room that only claims a parent is not believed.** From another
      client, write an `m.space.parent` into a room pointing at a space that
      does **not** name it as a child, as a user with no power in that space.
      It must not appear. This is the specification's own rule and the check
      most worth doing, because getting it wrong lets any room claim to be
      anywhere.
* [ ] **…unless whoever claimed it could have made it true.** Same test, but
      write the parent event as somebody who can send `m.space.child` in that
      space. It should appear.

### Suggested rooms

* [ ] **A suggested child is marked.** From another client, set
      `"suggested": true` on one of `Test Space`'s `m.space.child` events. That
      room's row on the space page should show a star and the word
      _Suggested_.
* [ ] **No other row shows it**, on the space page or in Explore. The flag
      belongs to the relationship, not to the room, so a room listed anywhere
      else must never carry it.

### Old rooms

* [ ] **A room too old for restricted rules does not offer it.** Restricted
      join rules arrived in room version 8 and `knock_restricted` in version
      10. Make a version 7 room from another client: _Members of a Space_ must
      be absent and the notice at the top of the page must show.
* [ ] **A version 8 or 9 room offers the rule but not knocking over it.**
      Select _Members of a Space_ there and _Allow Invite Requests_ must go
      insensitive — `knock_restricted` does not exist for that room, and
      sending it would be rejected.

### Taking a room back out

_Destructive. Leave it until the rest of this section is done — it undoes the
`m.space.child` events the checks above are looking at. Adding the room back
puts them right._

* [ ] **Each row has a _Remove_ button**, and pressing it takes the room out of
      that space: the row goes **at once**, a toast says so, and the space's
      own page no longer lists the room when reopened. Reported on 25 August
      2026 as working, but with the row staying for something like half a
      minute against a slow homeserver — the whole list was read again from the
      local state store, which does not carry the change until it comes back
      down the sync. The row is taken out directly now, and the wait was gone
      when it was looked at again the same day.
* [ ] **Another client agrees.** The `m.space.child` should now be an empty
      object rather than gone — Matrix has no way to delete a state event.
* [ ] **The button is insensitive without permission.** As bob, in a space he
      does not administer that holds a room he can see, the row appears and the
      button does not work.
* [ ] **Adding it back works**, and the room reappears in the space.

## Reading a room without joining it — `doc/peeking.md`

Round 3, item 7. A room whose history is `world_readable` can be read by
anybody, and Commune now offers that as a **Preview** — in the room preview
dialog, and on every row of Explore and of a space page.

**Some of this was seen on 24 August 2026**, against a real room on
`matrix.org` from a `matrix.org` account rather than against the harness. Those
checks are struck below and say so. Everything unstruck is still unseen — and
the whole "where the button is _not_" group is, which is the half that catches
a flag being read wrong.

### Setting up

`testing/local-homeserver.sh` seeds **Peekable Room** inside `Test Space`: bob's
room, `world_readable`, with two messages in it. It is bob's on purpose —
`Readable Room` is `world_readable` too but alice created it, so she is a member
and gets the room rather than a preview of it. Everything else in the harness is
`shared` history, which is not the same thing and must **not** offer a preview.

```sh
testing/local-homeserver.sh up
```

`seed_peekable_room()` has a marker of its own, so a server seeded before this
existed picks the room up without a reset. Log in as alice.

### Where the button is, and is not

* [ ] **A _Preview_ button appears on Peekable Room's row**, on the Test Space
      page, beside _Join_.
* [ ] **It does not appear on any other row.** Readable Room is
      `world_readable` but joined; Public Room and Restricted Room are joined;
      Bobs Room and Sub Space are not `world_readable`. A button on any of
      those means a flag is being read wrong, and that is the half of this
      check worth caring about.
* [ ] **It does not appear once the room is joined.** Join Peekable Room and
      look at the row again: _View_, and no _Preview_.
* [ ] **The same button is in the room preview dialog.** Ctrl+K or _+_ →
      _Join a Room_, enter `#peekable-room:localhost`, and the details page
      should show _Preview_ next to _Join_.
* [ ] **An encrypted room never offers it.** Nothing in the harness is both
      encrypted and `world_readable`; if you can make one from another client,
      the button must stay hidden.

### The preview itself

* [ ] **Pressing _Preview_ shows the two seeded messages**, oldest first, each
      with a sender name and a timestamp. Seen on 24 August 2026 on a
      `matrix.org` room, not against the harness, so this stays open.
* [ ] **The room's name is on the page**, above the line about nobody seeing
      you. The heading above that belongs to the dialog and says _Join a Room_
      on every page, so this is the only thing saying which room you are in.
      Missing when first drawn; added in `43d26d02` and reported good on
      24 August 2026.
* [ ] **A room with more messages than fit opens at the newest**, not the
      oldest — the same end every other timeline here opens at. Opened at the
      oldest when first drawn; fixed in `43d26d02` and reported good on
      24 August 2026. The harness cannot show this with two messages; it was
      seen on a busy `matrix.org` room.
* [ ] **The sender is named, not numbered.** Seen on 24 August 2026: three
      distinct display names off the lazy-loaded member events, and one of them
      used twice with no disambiguation suffix, so the shared-name rule is not
      firing where it should not.
* [ ] **There are no avatars and no images**, by design. Seen on 24 August
      2026. A message with a picture in it should show its fallback text; that
      half was not among the messages on screen and is not confirmed.
* [ ] **The line above the list says nobody can see you looking.** Seen on
      24 August 2026.
* [ ] **_Join_ is on the preview page too**, and joining from there works and
      closes the dialog on the room. The button was on screen on 24 August
      2026; it was not pressed, so this stays open.
* [ ] **Back goes to the details, not out.** From the preview, the back arrow
      should land on the room's details page; from there it goes to the entry
      page, or closes if the dialog was opened on a room. The arrow was on
      screen; it was not pressed.
* [ ] **Opening it from a row lands straight on the preview**, with the details
      one press of Back away. Seen on 24 August 2026, from an Explore row.

### When it cannot be read

* [ ] **A room on another homeserver says so.** Try a `world_readable` room on
      matrix.org from the local harness. Expect _Cannot Be Read_: Synapse does
      not peek a room it does not have, and that page exists because this is
      the common outcome, not a rare one. Note what 24 August 2026 showed: from
      a `matrix.org` account, a `matrix.org` room is **local** and peeks
      perfectly. The failure is cross-homeserver, which is narrower than
      `doc/peeking.md` first put it.
* [ ] **The message is not an error toast or a spinner that never stops.**
* [ ] **Pressing _Preview_ again retries.** Go back, press it again — it should
      make the request a second time rather than showing the stale failure.
* [ ] **A room with no messages says _Nothing to Read_** rather than showing an
      empty list. Make an empty `world_readable` room from another client.

## Going to a message without leaving the present — `doc/search.md`

`RoomHistory::focus_on_event()` used to build a focused timeline every time.
It now prefers the room's **live** timeline whenever that already holds the
event, and highlights the message in place. Every way of going to a message
runs through it, so all four need a look, and the one that motivated the
change is the notification.

**There is no harness for the notification case.** `COMMUNE_TEST_NOTIFICATION=1`
deliberately carries a room URI, not an event URI, so it takes the room-preview
path and proves nothing here. It needs a real incoming message while the window
is unfocused — two accounts, or a phone.

* [ ] **A notification for a brand new message opens the room at the bottom,
      with no _Back to Latest_ button.** This is the whole point. Before the
      change the button appeared and the timeline then silently stopped
      updating. Reported fixed on 24 August 2026. The checks below it were not
      separately reported and stay open.
* [ ] **And the room keeps updating afterwards.** Send another message from the
      other account without touching anything: it must appear. This is the half
      that was actually broken, and it is invisible unless you wait for it.
* [ ] **The message is highlighted for about three seconds** and then goes back
      to normal. Watch that it does not stay highlighted, and that it does not
      look like a selection.
* [ ] **A read receipt is sent.** The other account should see the message
      marked read. A focused timeline suppresses receipts on purpose, so this
      is how you tell which timeline you actually landed in without looking for
      the button.
* [ ] **A notification for an old message still gets a focused timeline** —
      the _Back to Latest_ button appears and works. Scroll a room's history
      back a long way from the other account's side, or click a notification
      that has sat unread while thousands of messages arrived. The fallback is
      the case the focused timeline exists for and it must still work.
* [ ] **A `matrix.to` permalink to a message near the bottom** stays live and
      highlights, and one to an old message focuses. Paste one into a room and
      click it.
* [ ] **A search result behaves the same way.** A hit on a recent message
      should now leave you in the live timeline rather than in a snapshot —
      this is a deliberate change to how search results open, and it is the
      one most likely to feel wrong to somebody used to the old behaviour.
* [ ] **A pinned message opens the same way**, which for a recently pinned
      message means staying live.
* [ ] **A room that has never been opened in this session.** The live timeline
      is still being built when the notification is clicked, so the highlight
      is a pending one. Restart the app, do not open the room, then click a
      notification for a message in it: it should still land live and
      highlighted, not focused. If the timeline takes more than two seconds to
      become ready, it falls back to a focused timeline — no worse than before,
      but worth noticing if it happens every time.
* [ ] **Clicking a notification for a room you are already reading** does not
      jump anywhere unpleasant or steal the scroll position for long.

## Threads: the chip, the view, and the list — `doc/threads.md`

A message that roots a thread carries a chip under its content — a thread
icon and a reply count — pressing it swaps the room history for the thread
itself, with a banner naming the state and the composer sending into the
thread, and a threads button in the header lists every thread of the room.
`testing/local-homeserver.sh up` seeds two threads in **Invite Room**:
alice's "Does anybody else think this deserves a thread?" with three replies
from bob, and bob's "The second thread, for the list to have two rows." with
one reply from alice. Some checks grow a thread from a terminal — run this
from the repository root, with a token from the script's usual login curl,
changing the transaction ID and the body each time:

```sh
root=$(jq -r .thread_root testing/.homeserver/seeded.json)
curl -X PUT "http://localhost:8008/_matrix/client/v3/rooms/$(jq -r .invite_room testing/.homeserver/seeded.json)/send/m.room.message/eyeball-$RANDOM" \
  -H "Authorization: Bearer $BOB_TOKEN" -H 'Content-Type: application/json' \
  -d "{\"msgtype\": \"m.text\", \"body\": \"A fourth reply.\", \"m.relates_to\": {\"rel_type\": \"m.thread\", \"event_id\": \"$root\"}}"
```

### The chip

* [ ] **The chip appears on the root.** Open Invite Room as alice: the seeded
      root message carries a chip reading "3 replies", with the thread icon
      legible in both the light and dark styles.
* [ ] **The replies are not in the room.** Bob's three threaded replies do
      **not** sit inline in the main timeline any more — `hide_threaded_events`
      went on when the thread view landed. The root is there, with its chip;
      the replies are only inside the thread. If they still show inline, the
      flag did not reach the live timeline's focus.
* [ ] **The count moves while the room is open.** With Invite Room on screen,
      send a fourth reply with the curl above and watch the chip say
      "4 replies" without the room being reopened.
* [ ] **The singular reads "1 reply".** Start a fresh thread with exactly one
      reply — the same curl against any other message's event ID — and check
      the chip says "1 reply", not "1 replies".
* [ ] **Against the real world.** On a matrix.org account, open a busy public
      room that uses threads (Element's own rooms do): roots show chips with
      plausible counts, and a thread rooted before this session's sync window
      still gets one — the count comes from the server's bundled summary, not
      from anything we witnessed.

### The view

* [ ] **The chip opens the thread.** The history swaps to the thread: the
      root first, then bob's three replies, and nothing from the rest of the
      room. A banner over it reads _Viewing a thread_ with a
      _Back to All Messages_ button.
* [ ] **_Back to All Messages_ goes back**, to the live timeline at the
      bottom, with the banner gone.
* [ ] **_View Thread_ is in the root's context menu** and does the same as
      the chip. It must be absent on a message that is in no thread.
* [ ] **A new reply arrives live.** With the thread open, send a reply with
      the curl above: it must appear at the bottom of the thread without
      touching anything.
* [ ] **Composing sends into the thread.** Type into the composer while the
      thread is shown and send. The message appears in the thread; pressing
      _Back_, it is **not** in the main timeline, and the root's chip counts
      one more. From another client (or the sync JSON), the event carries
      `m.relates_to` with `rel_type: m.thread`.
* [ ] **The drafts are separate.** Type into the room's composer without
      sending, open the thread — the composer is empty. Type something there,
      go back — the room's half-typed message is back, and reopening the
      thread restores the thread's own.
* [ ] **Reply inside the thread stays in the thread.** Use _Reply_ from a
      thread message's context menu, send, and check from another client that
      the event carries both the reply and the thread relation.
* [ ] **A long thread paginates.** Grow the thread past twenty replies with
      the curl in a loop, reopen it: it opens at the newest, and scrolling up
      loads the older replies with the root at the very top.
* [ ] **The room's read state does not suffer.** Read the thread to the
      bottom, go back: the room is not suddenly marked unread, and the room's
      read marker did not jump backwards. On matrix.org against Element, your
      read receipt shows up inside the thread rather than on the main
      timeline.
* [ ] **Switching rooms while in a thread** lands the other room in its
      ordinary live timeline, banner gone, and coming back to Invite Room is
      live too — the thread is left by leaving, not remembered.

### The list

* [ ] **The threads button is in the header bar**, a toggle with the thread
      icon, in every room — there is no cheap way to know whether a room has
      threads before asking, so it does not hide.
* [ ] **Pressing it lists both seeded threads**, most recent activity first:
      bob's second thread above alice's first. Each row shows the root's
      sender with avatar and timestamp, a preview of the root message, the
      reply count ("1 reply" / "3 replies"), and the latest reply as
      "name: message".
* [ ] **Activating a row opens that thread** — the list closes, the thread
      view appears with its banner, and the composer writes into that thread.
* [ ] **A room with no threads says so.** Open the threads list in Public
      Room: "No Threads", with the thread icon, not a spinner that never
      stops.
* [ ] **The list stays current.** With the list open, send a reply into a
      seeded thread with the curl above: that row's count and latest-reply
      line must update without closing the list. A brand-new thread rooted
      while the list is open is **not** expected to appear as a new row —
      the endpoint is paginated and the live half only updates threads
      already listed; reopening the list picks it up.
* [ ] **The pinned and threads toggles put each other out.** With pinned
      messages open, press the threads button: the threads list shows and
      the pin toggle pops out, and the other way round.
* [ ] **The thread banner does not sit over the list.** Enter a thread, then
      open the threads list: the "Viewing a thread" banner must go while the
      list shows and come back if the list is closed with the thread still
      displayed.
* [ ] **Switching rooms resets the list.** Open the threads list in Invite
      Room, switch to Public Room, open its list: never the first room's
      threads, not even for an instant.
* [ ] **The error page recovers.** Stop the homeserver, open the threads
      list in a room whose list was never opened this session: it should say
      the threads could not be listed and offer _Try Again_. Bring the
      server back and press it — the list fills in.
* [ ] **Against the real world.** On a matrix.org account, open the threads
      list of a busy room that uses threads: rows with plausible counts and
      previews, and scrolling to the bottom loads older threads.

## Notification rules — `doc/notifications.md`

A _Notify Me About_ group on Account Settings ▸ Notifications, between the
global defaults and the keywords: four switches for mentions of your name,
@room messages, room invites and incoming calls. Everything else on that page
predates this and was seen long ago.

* [ ] **The four switches draw and read on.** On a fresh account all four
      should be on — they mirror the server's default rules — and none should
      flicker off and back on for more than the moment the page takes to
      load.
* [ ] **Flipping one sticks.** Turn _Room Invites_ off: the row spins,
      settles off, and stays off after closing and reopening the settings.
      From another client (or `curl` on
      `/_matrix/client/v3/pushrules/global/override/.m.rule.invite_for_me/enabled`),
      the rule reads disabled.
* [ ] **The mention switches move the deprecated rules too.** Turn
      _Mentions of My Name_ off and check from another client that
      `.m.rule.is_user_mention`, `.m.rule.contains_display_name` and
      `.m.rule.contains_user_name` are all disabled — the SDK keeps the
      Matrix 1.7 predecessors in step, and this is the check that it really
      does.
* [ ] **A change from elsewhere moves the switch here.** With the page open,
      disable `.m.rule.is_room_mention` from another client: the @room switch
      should follow without reopening the page.
* [ ] **The group disables with the rest.** Turn off _Enable for This
      Account_ or _Enable for This Session_: the group greys out like the
      keywords do, and comes back.
* [ ] **The behaviour is real, not just the switch.** With the global setting
      on mentions-only and _Mentions of My Name_ off, a message mentioning
      you from bob must **not** notify; turn the switch back on and it must.
      The invite and call switches can be checked the same way with an invite
      from bob and a call from bob.

## Email and phone on the account — `doc/email-and-phone.md`

_Email and Phone Numbers_ under Account Settings ▸ General, beside _Change
Password_. **It only appears on a password-auth homeserver** — on matrix.org
the browser's own account page covers it, so use the local harness. Synapse
there has no SMTP, so the add flow can only be checked up to the email that
never arrives; the full flow needs a homeserver that sends mail.

* [ ] **The row is there against the harness** and opens a page listing the
      account's email addresses. A fresh alice has none, so the list is just
      the _Add Email Address_ entry; the phone group must be absent entirely.
* [ ] **The row is not there on matrix.org** — its account management is in
      the browser, and _Manage Account_ is what shows instead.
* [ ] **Adding starts the flow.** Type an address, press add: against the
      harness the toast should say the validation email could not be sent
      (Synapse has no SMTP) — not a crash, not a silent nothing.
* [ ] **A nonsense address cannot be submitted.** Without an @ between two
      non-empty halves, the add button stays inhibited.
* [ ] **The full flow, on a homeserver that sends email:** request, open the
      link, _Continue_, give the password to the auth dialog, and the address
      appears in the list. Pressing _Continue_ **before** opening the link
      must toast "Open the link in the email first, then try again" and offer
      the dialog again — that is the check most worth doing, since it is the
      path every real user will hit at least once.
* [ ] **Removing asks first and says what is lost.** With an address on the
      account (`testing/local-homeserver.sh` can add one with the admin API,
      or use the full-flow server), the remove button raises a dialog naming
      the address; confirming removes it from the list and, checked from
      another client, from the account.
* [ ] **A phone number from elsewhere is listed and removable.** Add an
      msisdn to alice through the Synapse admin API, reopen the page: a
      _Phone Numbers_ group appears, its description says why one cannot be
      added here, and removing it works.

## Voice messages — `doc/voice-messages.md`

A microphone button in the message toolbar, next to the sticker button. It
needs a real capture device: a remote desktop session has none unless the
RDP client redirects the microphone, so these checks belong on a console
session (or WSLg with a mic passed through).

* [ ] **No microphone fails politely.** On the RDP session as it is,
      pressing the button must toast "No microphone could be opened" and
      leave the composer as it was — no recording page, no crash.
* [ ] **Recording looks like recording.** With a microphone, the toolbar
      swaps to a red record icon and a counter that ticks "0:01, 0:02…"
      once a second.
* [ ] **Cancel throws the take away.** Cancel returns to the composer;
      nothing is sent, and no `commune-voice-message-*.ogg` is left in the
      temporary directory.
* [ ] **Send delivers a voice message, not a file.** Say a few words, send:
      the message plays back in Commune's own audio row, and Element shows
      it as a voice message with a waveform — the waveform drawn from real
      loudness, lumpy where you spoke and flat where you paused, is the
      MSC3245 fields working.
* [ ] **Switching rooms mid-recording drops the take.** Start recording,
      click another room: the toolbar is back to the composer and nothing
      was sent — same for opening a thread.
* [ ] **Losing permission mid-recording drops it too.** Start recording as
      bob in a room where alice then raises the events power level: the
      recording page yields to the no-permission strip.

## Mutual rooms — `doc/mutual-rooms.md`

A _Shared Rooms_ section on the profile page (avatar ▸ from a member list or
a message), listing the rooms you share with that user. Synapse needs
`experimental_features: {msc2666_enabled: true}` for the unstable path;
a Synapse new enough to advertise v1.19 answers the stable one.

* [ ] **The section lists the shared rooms.** Open bob's profile as alice
      with two rooms in common: both rows, with avatars, and no room the two
      do not share.
* [ ] **A row goes to its room.** Activating one closes the profile window
      and lands the view in that room.
* [ ] **Your own profile has no section.** The endpoint refuses the asking
      account's own ID, and the page should not even ask.
* [ ] **A server without the endpoint shows nothing.** Against a homeserver
      with the feature off, the profile page simply has no _Shared Rooms_
      heading — no error, no empty box.

## Policy servers — `doc/policy-servers.md`

One sentence in the timeline when `m.room.policy` changes. Sending the state
event takes another client or `curl`; Commune only draws it.

* [ ] **Setting a policy server says so.** As alice, send
      `{"via": "policyserver.example"}` as `m.room.policy` with empty state
      key (Element's /devtools does it): the timeline reads "alice made
      policyserver.example check the messages of this room."
* [ ] **Unsetting reads as removal.** Send `{}` the same way: "alice stopped
      the checking of this room's messages."
* [ ] **The room's state page shows the event** under the state list like
      any other, rather than the "Unsupported event" fallback.

## Wide stickers and emoticons shrink — fix of 26 August 2026

A pack image sent alone in a message is presented at sticker size, and used
to refuse to shrink below it.

* [ ] **A wide sticker-sized emoticon fits.** Send a pack image wider than
      it is tall alone in a message, narrow the window below the image's
      width: the image scales down inside the message area, keeping its
      shape, instead of running off the right edge.
* [ ] **Several in one message share the width** rather than overflowing.
* [ ] **Among words nothing changed:** the same pack image inside a
      sentence still sits at text height.
* [ ] **An `m.sticker` sticker still fits too.** A sticker from the sticker
      picker in the same narrowed window scales down as before — this path
      was checked by harness and should already behave.

## Chat bubbles — `doc/chat-bubbles.md`

A _Chat Bubbles_ switch under Account Settings ▸ General ▸ Appearance,
off by default. All of this is presentation; nothing goes over the wire.

* [ ] **Off by default, nothing changed.** Before touching the switch, the
      timeline looks exactly as it did yesterday.
* [ ] **The switch moves the live timeline.** Flip it with a busy room open:
      every message gains a bubble without reopening the room, and flipping
      it back restores the flat rows.
* [ ] **Your messages sit on the right**, in an accent-tinted bubble, with
      no avatar and no name — just the timestamp above the first of a group
      and the delivery checkmark beside it.
* [ ] **Everybody else sits on the left**, avatar and name on the first
      message of a group, bubbles hugging their text instead of spanning
      the window.
* [ ] **Reactions and the thread chip follow their bubble's side.** React
      to one of your own bubbled messages: the pill sits at the right, and
      a thread chip on an own root does too.
* [ ] **Replies, images and code blocks live inside the bubble** without
      the bubble breaking: a quoted reply draws above the message in the
      same bubble, and a wide image stays within its rounded corners.
* [ ] **Both themes read.** The neutral bubble is visible but quiet in
      light and dark; the own bubble reads as yours in both.
* [ ] **The thread view bubbles too**, since it is the same rows.
* [ ] **A bubbled sticker is a known compromise:** it gets a bubble around
      its transparency where Element strips it. Say whether it looks wrong
      enough to earn the special case.

## Invite by email — `doc/invite-by-email.md`

Room Details ▸ Invite New Members. Needs an identity server: matrix.org
suggests vector.im through its `.well-known`, so a matrix.org account is
the easy test bed. The local harness has none, which is itself a check.

* [ ] **Typing an email offers the card.** Type `somebody@example.org` in
      the search: a card appears under the entry reading "Invite
      `somebody@example.org` by email". Typing a Matrix ID or a name does
      not summon it; adding a space makes it go away.
* [ ] **Without an identity server it says so.** Against the local
      harness, the card toasts that inviting by email needs an identity
      server and there is none to use — no crash, no silent nothing.
* [ ] **The terms come first, once.** On an account that never used
      vector.im, the first invite raises the terms dialog with a working
      link to the document; Agree sends the invite, and a second invite
      to another address asks nothing.
* [ ] **Cancel on the terms sends nothing.** The dialog closes and no
      invitation reaches the address.
* [ ] **The invite lands.** Use a real address you control: the toast
      names it, and the email arrives with the room invitation (and an
      `m.room.third_party_invite` event appears in the room state). If
      the address has a bound Matrix account, it becomes an ordinary
      invite for that account instead.
* [ ] **The Identity Server row tells the truth.** Account Settings ▸
      General ▸ Privacy: on matrix.org it reads vector.im, suggested by
      the homeserver; on the harness it reads None.
* [ ] **Setting a server validates it.** Enter nonsense or a URL that is
      not an identity server: the toast refuses it and nothing is saved.
      Enter `https://vector.im`: the row now says it is set on this
      account, and another client (or `/_matrix/client/v3/user/{id}/account_data/m.identity_server`)
      shows the account data.
* [ ] **An empty field declines on purpose.** Save with the field empty:
      the row reads "None, by choice on this account", and the invite
      card toasts that there is no identity server even on matrix.org.
      _Use the Homeserver's_ brings the suggestion back.

## Own bubbles carry the avatar — fix of 26 August 2026

The first pass of chat bubbles dropped the sender's avatar entirely on own
messages; it now sits to the right of the bubble.

* [ ] **Your avatar is on the right.** With Chat Bubbles on, the first
      message of one of your groups draws your avatar at the line's end,
      right of the bubble, where everybody else has theirs on the left.
* [ ] **Continuations still align.** Your second bubble in a group lines
      up with the first one's right edge rather than sticking out past it.
* [ ] **Clicking it opens your profile**, the same as any sender avatar.

## The bubble header clusters who and when — change of 26 August 2026

In bubble view, the sender's data sits in one spot instead of two
corners. The flat view is untouched.

* [ ] **Others read avatar, name, time.** The first message of somebody's
      group is headed "(avatar) Alice 14:32", all at the left, over the
      bubble's edge — no timestamp at the far right.
* [ ] **Your own read time, name, avatar.** An own group's first message
      is headed "14:32 you (avatar)", all at the right — the name is
      back, and always the piece against the avatar.
* [ ] **A timestamp-only header follows the side.** A group that shows
      only a time (same sender after a gap) shows it in that same spot,
      left for others and right for your own.
* [ ] **An own bubble's right edge meets the avatar line.** The bubble
      ends where the name above it ends, one spacing short of the
      avatar — no wedge of empty space — and the delivery checkmark of a
      sending message sits at the line's far left, mirroring where
      everybody else's state sits.

## Message shields — `doc/message-shields.md`

A small shield icon beside a message's delivery state in encrypted rooms,
and honest sentences on undecryptable messages. Needs an encrypted room
and a second account with an unverified session.

* [ ] **A clean message draws nothing.** In an encrypted room where both
      sides are verified, no shield appears on ordinary messages.
* [ ] **An unverified sender draws a shield.** A message from an account
      whose session is not verified carries the icon; hovering it says
      why in a sentence, not a code.
* [ ] **A message sent in the clear is called out.** Send a plain event
      into an encrypted room (curl with an m.room.message via
      /send/m.room.message): the red shield reads that the message was
      not encrypted, in a room that is.
* [ ] **An undecryptable message says why.** A message sent to the room
      before you joined reads as exactly that — not "waiting for keys".
      Log in on a fresh session with backup off: history reads as
      unavailable on this device, and with an unverified session it tells
      you to verify.

## Failed sends — `doc/failed-sends.md`

_Try Sending Again_ in the context menu of a message that failed.

* [ ] **A failed message can be retried.** Cut the network (or suspend
      the harness), send a message, wait for the error icon, restore the
      network: the context menu offers _Try Sending Again_, and using it
      delivers the message.
* [ ] **Discard still works** beside it, and a message that is merely
      sending offers only _Discard_, not retry.

## Knock banner memory — `doc/knocks.md`

The pending-knocks banner counts only requests not yet reviewed on this
device.

* [ ] **A knock raises the banner** in a knock-rule room where you can
      act on it, counting the pending requests.
* [ ] **Viewing is reviewing.** Press _View_: the members page opens on
      the knocking list, and back in the room the banner is gone — even
      though the knock is still pending.
* [ ] **A new knock raises it again**, counting only the new one.
* [ ] **Answering from the members page needs no banner.** Accept or
      decline a knock there: nothing re-appears.

## Room tag order — `doc/room-tags.md`

The favorites keep the order another client gave them. Element's room
list settings can set a manual order, or curl can write
`{"order": 0.1}` on `m.favourite` via
`/user/{id}/rooms/{roomId}/tags/m.favourite`.

* [ ] **Ordered favorites come first, in order.** Give two favorite rooms
      orders 0.2 and 0.1 from another client: the sidebar lists the 0.1
      room first, the 0.2 room second, and any unordered favorites after
      them.
* [ ] **Unordered rooms still follow activity.** With no orders set,
      nothing about the sidebar changed, in any section.
* [ ] **A change from elsewhere moves the row here** without reopening
      anything.

## Moderation policy rules — `doc/policy-lists.md`

Sentences in a policy room's timeline. Join a public policy list (for
example a community ban list) or write rules with another client.

* [ ] **A user rule reads as a sentence.** An `m.policy.rule.user` event
      reads "{sender} recommended banning the users matching {entity}:
      {reason}" — not "Unsupported event".
* [ ] **Room and server rules read the same way**, with rooms and servers
      in the sentence.
* [ ] **A withdrawn rule reads as the removal.** Redact a rule event: the
      timeline says the sender removed a moderation rule.
* [ ] **The room's state list draws them too**, rather than falling back.

## Guardrails — `doc/guardrails.md`

Three small guards; each check is a mistake the app used to allow.

* [ ] **No duplicate direct chat.** From another client, make alice and
      bob's DM look stale (bob leaves and the room stays in m.direct),
      then press Create Direct Chat on bob's profile here: the existing
      room opens instead of a second one appearing.
* [ ] **The last-device warning is plain.** On an account with exactly
      one session and no recovery set up, the log out page says this IS
      the last session and messages will be lost — not "if". With a
      second session logged in, the hedged sentence returns.
* [ ] **A too-large file is refused up front.** Attach a file over the
      homeserver's limit (Synapse defaults to 50M; the harness accepts a
      dd-made 60M file): the toast names the limit immediately, with no
      long upload first. A file under the limit sends as always.

## The reaction chooser — 8 September 2026

The long-press sheet's reaction row used to be six emoji fixed in the
Kotlin source with no way past them. It is now the GTK quick reaction
chooser — the core's seven, most used first, on a four-by-two grid with
"More Reactions" in the last cell — and that button opens a chooser
built like GtkEmojiChooser from the same emojibase dataset.

* [ ] **The quick row is the account's.** React with an emoji that is not
      in the row from either client; long-press another message: the row
      now starts with it. A reaction the account already sent shows on a
      tinted circle, and tapping it removes the reaction.
* [ ] **More Reactions opens the chooser.** The action sheet gives way to a
      sheet with a search field, the emoji under their section headings in
      the GTK order, and the section bar underneath. Tapping one sends it
      as the reaction and closes the sheet; the bubble shows the chip.
* [ ] **Search is by word prefix.** "thu" lists thumbs up and down (and
      thunder); "red heart" lists the red heart; "xyzzy" shows "No Results
      Found" with "Try a different search". Clearing the field brings the
      sections back.
* [ ] **Skin tones.** Long-press the waving hand: a row of six opens, the
      plain one first; picking the dark one reacts with that variant. An
      emoji without tones opens nothing on a long press.
* [ ] **Recent is the chooser's own.** Before anything was picked there is
      no Recent section and its bar button is dimmed. After a pick it
      heads the list, newest first, and survives the app being killed. The
      quick row above it is unaffected by picks it does not make.
* [ ] **The section bar follows the scroll.** Scrolling the grid moves the
      highlight along the bar; tapping Flags jumps to the flags heading.

## Notifications, long press, swipe to reply and the camera — 15 October 2026

Five changes to the Kotlin app, none of them yet seen on a device. The
notification shape is `doc/android-notifications.md`; the other three are
`doc/android-room-screen.md`. Run the notification checks with Commune in
the background and bob writing from the desktop or the harness; each starts
from a room with nothing unread and nothing in the shade.

* [ ] **Three messages, one notification, the newest.** Bob sends three
      messages in one room while the app is in the background: one
      notification for the room, showing only the third message, titled
      "2 more" above it, and a launcher badge of 3. None of the first
      two bodies appears, collapsed or expanded, and the "· 2 more" is still
      there when another room's notification makes Android bundle the two.
* [ ] **A swiped notification stays swiped.** Swipe that notification away,
      then have bob send a fourth: the notification that arrives shows only
      the fourth message, titled "3 more", and none of the earlier
      bodies anywhere in it.
* [ ] **Swiped messages do not come back after a restart.** Swipe the room's
      notification away, force-stop the app from system settings, have bob
      send another message, then open the app: at most the new message is
      announced, and none of the swiped ones is raised again, at launch or
      at the next sync.
* [ ] **Mark as Read clears it, and the next starts clean.** Press Mark as
      read on the notification: it goes, and the room reads as read on the
      desktop. Bob's next message arrives as a notification of its own with
      no "more" line above it.
* [ ] **Read elsewhere takes it down.** With the notification showing, read
      the room on the desktop: the phone's notification goes within a sync
      or two, without the phone being touched.
* [ ] **The push path does the same.** On the Pixel with UnifiedPush through
      ntfy, repeat the first three checks with the app asleep, so the
      notifications come from pushes rather than the sync: the same single
      newest message, swiped messages never returning. The "N more" figure
      may run from the shade's own count until the next sync corrects it;
      that is expected. The emulator has no distributor and cannot exercise
      this.
* [ ] **A long press on a photo opens the sheet.** Long-press the picture in
      an image message, not the bubble around it: the action sheet opens,
      and Save to Downloads is in it. The same on a video's poster, a map, a
      link preview card. In select mode, a tap on any of them selects the
      message instead of opening it.
* [ ] **Swipe a message to reply.** In a room, drag a message towards the
      end edge: it follows the finger, a reply arrow fades in behind it, the
      phone ticks once at the threshold, and letting go there arms the reply
      bar for that message; the reply sends into the main timeline. Letting
      go short of the threshold does nothing. The same swipe in a thread
      view, or in the pinned list, does nothing at all.
* [ ] **The attach menu keeps the keyboard.** With the keyboard up, tap the
      attach button: the menu opens above the composer, next to the button,
      and the keyboard stays up. A tap outside closes it; a second tap on
      the attach button while it is open closes it rather than reopening it.
* [ ] **Take Photo sends a photo.** Attach ▸ Take Photo: the first time, the
      camera permission is asked for; then the system camera opens, and
      after the shot the "Send File?" preview shows it; sending puts the
      photo in the room. Rotating the phone inside the camera still brings
      the shot back, and cancelling the camera sends nothing.

---

## Saving media — 17 December 2026 — `doc/media-saving.md`

Needs two accounts in one room, bob sending pictures from the desktop.
Entries marked `[x]` were seen on the emulator on 17 December 2026, driven by
`adb` against the local homeserver; none of this has been on a phone.

* [x] **The save folder can be chosen.** Settings ▸ Media ▸ Save Folder
      (it was under Account Settings when this was seen; it moved on 22
      December 2026) reads Downloads. Change opens the system folder picker; after
      choosing a folder the row names it and a Reset button appears. Force-stop
      and reopen the app: the row still names the folder.
* [ ] **A single save lands in the folder.** Long-press a picture in a room:
      the sheet's action reads "Save to" and the folder's name, and the file
      turns up in that folder. After Reset the same action reads Save to
      Downloads and the file lands there.
* [x] **Save everything.** Room Details ▸ Media, with nothing selected: a
      save glyph sits at the end of the header. It asks first; on Save All a
      row appears under the header — "Listing the room", then "N of total"
      with a bar, a pause button and a cancel button — and a notification
      shows the same. At the end the row reads "Saved N files", a
      notification says so, and every picture and video of the room is in
      the folder. Run it again: nothing new is written and the result says
      how many were already saved. Emulator, 17 December 2026, 801 pictures;
      not yet on a phone.
* [x] **It waits out a dead connection.** Mid-run, stop the homeserver (or
      on a phone, walk out of range): the row says the homeserver cannot be
      reached and counts down to the next try, and no file is written. Bring
      it back: the job carries on and finishes with nothing saved twice.
      Emulator, 17 December 2026, by stopping the homeserver.
* [x] **It survives being killed.** Mid-run, force-stop the app. Open it
      again and do not open the room: the notification returns and the count
      carries on from where it was; the folder ends with every file once.
      Emulator, 17 December 2026.
* [x] **Pause and resume.** Pause from the row: the count stops, the ongoing
      notification is replaced by one that says paused and offers Resume.
      Resume from the row finishes the job. Emulator, 17 December 2026.
* [ ] **Pause, Cancel and Resume from the notification.** The same three
      from the notification's own buttons, with the app in the background.
* [x] **A file the server no longer has is counted, not waited for.** With a
      few of the room's media deleted on the server, the job finishes and its
      result says how many could not be fetched. Emulator, 17 December 2026.
* [ ] **Save All of large videos keeps memory flat.** Third round of 22
      December (`doc/media-saving.md`, "Resuming a download, and a save that
      streams"). In a room with several videos of 50 MB or more, start Save
      All and watch the process (`dumpsys meminfo`, or the profiler): the
      native heap does not grow by the size of the files in flight, as it
      did, and every video in the folder plays. The same in an encrypted
      room.
* [ ] **Two rooms queue.** Start Save All in one room, then in another: the
      second row says nothing is happening yet, the notification says one
      more room is queued, and it starts when the first ends. Account
      Settings ▸ Media lists both, each with its room's name.
* [ ] **Hours, with the screen off.** On the Pixel, a room with thousands of
      real photos, started and the phone put down: it is still going, or
      done, when the phone is picked up, and the phone is not hot.
* [ ] **Only on Wi-Fi holds a job too.** With the switch on, start a job on
      Wi-Fi and turn Wi-Fi off: the row says it is waiting for Wi-Fi and the
      count stops; back on Wi-Fi it carries on.
* [ ] **A selection still saves.** Long-press two cells, press save: the two
      files land in the folder even if they were saved before.
* [x] **A room set to Always saves what arrives.** Room Details ▸ Save New
      Media ▸ Always save; the row reads Always. Bob sends a picture: within
      a few seconds it is in the folder, with the room open or not. A picture
      bob sent before the switch is not saved; one alice sends herself is not
      either. A file or a voice message from bob is not saved.
* [x] **It catches up.** With the room on Always, force-stop the app, have bob
      send two pictures, open the app: both land in the folder without the
      room being opened.
* [ ] **Every room, and Never.** Turn on Save New Media in Every Room: a
      room on Default reads "Default (on)" and saves bob's next picture; a
      room set to Never does not.
* [ ] **Only on Wi-Fi holds on mobile data.** With Only on Wi-Fi on and the
      phone on mobile data, bob's picture is not saved; back on Wi-Fi it is
      saved with the next thing that happens in any room. The emulator's
      network counts as unmetered and cannot show the first half.
* [ ] **A folder that went away falls back.** Choose a folder, delete it in
      the Files app, save a picture: it lands in Downloads, and the Save
      Folder row turns red and says the folder could not be written to.
* [ ] **Encrypted rooms.** Repeat "A room set to Always" and "Save
      everything" in an encrypted room: the saved files open as pictures.
* [ ] **The push path.** On the Pixel with UnifiedPush and the app asleep,
      bob sends a picture to an Always room: it is in the folder when the app
      is next opened at the latest, and possibly before.

## A share is offered once — fix of 17 December 2026

`doc/android-room-screen.md`, "A launch intent is acted on once". A user saw
the same photo offered in "Send File?" on the first launch of every day.
Never seen on a device, before or after the fix. Each check starts with
Commune swiped out of Recents, so that the share is what starts it.

* [ ] **A share does not come back after the process dies.** From the
      gallery, share a photo to Commune and pick a room: "Send File?" shows
      it; tap Cancel. Press Home, then `adb shell am kill
      io.github.steeb_k.commune` (if the sync service keeps it alive, turn
      on Developer options ▸ Don't keep activities instead and press Home),
      and open Commune from the launcher and again from Recents: the app
      opens with no preview and no room picker.
* [ ] **Nor after back and Recents.** Share a photo the same way, cancel,
      leave with the back button until the app is gone, then open it from
      Recents: no preview.
* [ ] **A new share still works, cold and warm.** With Commune swiped away,
      share a photo to one of its rooms on the share sheet: the room opens
      with the preview. With Commune open, share two photos at once from the
      gallery: the picker, then the preview with a "Send All (2)" button.
* [ ] **A notification's room is not reopened either.** With Commune swiped
      away, tap a message notification: its room opens. Go back to the room
      list, press Home, kill the process as above, and open Commune from the
      launcher: it does not jump into that room again.

## The room keeps its place — fix of 17 December 2026

`doc/android-room-screen.md`, "The room keeps its place". The first three were
seen on the emulator on 17 December 2026; the flicker that prompted the change
was never reproduced there, so only a phone that showed it can say it is gone.

* [x] **A room opens at the newest message.**
* [x] **Back from a picture at the bottom stays at the bottom.**
* [x] **Back from a picture further up returns to the same place.** Scroll
      up, open a picture, go back: the same messages are on screen.
* [ ] **No flicker.** On the phone that showed it: open the last picture of a
      room, go back, and the screen is still.
* [ ] **A notification opens the room at the newest message**, not at the
      oldest unread one.
* [ ] **Scrolling back down holds the bottom again.** After scrolling up and
      back to the end, a new message appears without scrolling. Seen once on
      the emulator.

## Save All leaves one's own uploads alone — 17 December 2026

`doc/media-saving.md`, "Whose media, and a selection". Seen on
the emulator on 17 December 2026, after 1.rc9 was tagged: left alone the job
listed 806 files and not the one picture of one's own, and ticked it listed
807 and saved that one.

* [x] **The Save Everything dialog has an unticked "Also save what I sent".**
      Left alone, nothing one sent is saved; ticked, it is.

## Settings, first run and the shell — 22 December 2026 — `doc/android-settings.md`

Built and compiled on 22 December 2026; none of it has been seen on a screen.
The first group wants a freshly installed app (or cleared data) and the local
homeserver; the rest want alice logged in.

### First run and login

* [ ] **No permission prompt over the welcome page.** Install fresh and open:
      Welcome to Commune appears with nothing over it.
* [ ] **Every login page has a back arrow**, top left, on Choose a Homeserver,
      Log In (the method page), the password page, Create Account and Reset
      Password; each goes back one page, as the system Back button does. The
      welcome page has none.
* [ ] **The homeserver rows are whole-row targets.** Tapping the words
      "Another Homeserver" selects it and puts the cursor in the URL field
      with the keyboard up; tapping the words "matrix.org" selects that and
      the field goes away.
* [ ] **The keyboard does not cover Next.** With the keyboard up on the URL
      field, Next is visible or can be scrolled to.
* [ ] **Enter on the URL field goes on.** Type `localhost:8008`, press the
      keyboard's action key (it reads Go) or a hardware Enter: the page
      moves on as Next would.
* [ ] **Enter never lands in a password.** On the password page type alice's
      username and press Enter or Next: the cursor moves to Password. Type
      the password and press Enter or Done: the login starts, the dots match
      the number of characters typed, and the login succeeds.
* [ ] **The password can be shown.** The eye at the end of Password shows the
      characters and hides them again. The same on Create Account's two
      password fields.
* [ ] **The last button says Log In**, not Next.
* [ ] **A wrong password is a sentence.** Log in as alice with a wrong
      password: "The username or password is incorrect." in red, and a
      Details button under it that reveals the homeserver's own text. No
      `msg=` anywhere.
* [ ] **An unreachable homeserver is a sentence.** Enter `localhost:9` as the
      homeserver and press Next: a sentence beginning "Could not reach the
      homeserver", with Details. Go back a page and forward
      again: the error is gone.
* [ ] **Mismatched passwords say so.** On Create Account, type two different
      passwords: the second field turns red with "The passwords do not match"
      and Create Account stays disabled.

### The recovery key

Needs an account with no recovery: a fresh user on the local homeserver.

* [ ] **I Saved It ends it.** Log in, set up encryption if asked, press Set Up
      Recovery: the key page appears. Copy Key changes to Copied (and on
      Android 13 or later the system's own "copied" chip shows without
      printing the key). Press I Saved It: the room list appears, and the
      setup page does not come back.
* [ ] **The key that was shown is the key that works.** Log in as the same
      user on a second client and enter that key: it is accepted.
* [ ] **A new key from settings warns first.** Account Settings ▸ Encryption ▸
      Account Recovery reads "Recovery is set up" with New Key. Pressing it
      asks, saying the current key will stop working; Cancel changes nothing.
      Generate New Key shows a dialog with the new key that closes only on I
      Saved It — not on a tap outside, not on Back. Afterwards the old key is
      refused by a second client and the new one accepted.

### Notification delivery

* [ ] **The prompt comes with the choice.** After a first login the
      Notifications page appears with no system prompt over it. Press Use
      background sync (or Connect): now the system asks for the notification
      permission.
* [ ] **Decide Later.** On a fresh login press Decide Later: the room list
      appears and no permission was asked for. The system Back button on that
      page does the same and does not leave the app. Settings ▸ Notifications
      ▸ Delivery reads "Not chosen yet; background sync is used until it is"
      with Choose. Force-stop and reopen: the page does not come back.
* [ ] **Delivery ▸ Change is an ordinary page.** With background sync chosen,
      Settings ▸ Notifications ▸ Delivery ▸ Change: a page titled Notification
      Delivery with a back arrow, the background sync card's button reading In
      Use and disabled. The arrow and the system Back button both return to
      Settings, and Delivery still reads Background sync.
* [ ] **Changing from that page works.** With ntfy installed, Connect on that
      page: when it connects the page closes by itself and Delivery reads
      Instant push (UnifiedPush). Change ▸ Use background sync: the page
      closes and Delivery reads Background sync.
* [ ] **Blocked notifications are said.** Refuse the permission, then open
      Settings: a row Notifications Are Blocked with Allow, which opens the
      system's notification page for Commune. With the permission granted the
      row is absent.

### The two settings pages

* [ ] **Settings is in the primary menu.** The menu button on the room list
      ends with a rule and Settings. The account sheet (tap your name) has
      both Account Settings and Settings.
* [ ] **Settings holds the app's rows.** Appearance ▸ Theme; Notifications ▸
      Delivery; Media ▸ Save Folder, Save New Media in Every Room, Only on
      Wi-Fi; About ▸ Version and the update rows; and at the foot a row that
      opens Account Settings.
* [ ] **Account Settings holds the account's.** In order: Profile (Display
      Name, Avatar, Stickers and Emoji), Notifications (the switch, keywords),
      Privacy (four switches, Ignored Users), Sessions (Manage Sessions, Log
      Out), Encryption (This Session, Account Recovery, Message Keys, Reset
      Crypto Identity), Account (Change Password, Email Addresses and Phone Numbers),
      then a rule and Delete Account in red with Deactivate Account. No Media,
      no Delivery, no About, no Safety, no Stickers section.
* [ ] **The bar stays put.** Scroll either page to its end: the back arrow and
      the title are still at the top, with a faint shadow under them.
* [ ] **Every action is the accent color.** Change on Change Password and
      Open on Email Addresses and Phone Numbers are the same color as Edit and Open
      elsewhere; only Deactivate is red.
* [ ] **Log Out still asks**, and logs out.
* [ ] **This Session tells the truth.** For alice with one session, verified:
      "This Session — Verified" and no Verify button. With a second,
      unverified login of the same account: "Verify This Session" with Verify,
      which starts the emoji comparison.
* [ ] **Stickers and Emoji opens the image packs**, and Back returns to
      Account Settings.
* [ ] **The update announcement's View opens Settings**, at whose end About
      is.

### Theme and system bars

* [ ] **Theme changes at once.** Settings ▸ Appearance ▸ Theme ▸ Dark: the
      whole app turns dark immediately; Light turns it light; System follows
      the device. Force-stop and reopen: the choice held, and on Android 12 or
      later the splash screen is in the chosen theme too.
* [ ] **The status bar icons can be read.** In Dark the clock and icons are
      light on the dark bar; in Light they are dark on the light bar. With
      Theme on System, switch the device's dark theme from the quick settings
      while Commune is open: the icons follow.
* [ ] **The navigation bar likewise**, with three-button navigation on.

### The header and the offline bar

* [ ] **No question marks at cold start.** Force-stop and open: until the name
      arrives the header shows a plain gray circle and a gray bar, never a "?"
      avatar or a "?" name.
* [ ] **Offline is said.** On the room list, turn on airplane mode: a slim bar
      "Offline — waiting for a network connection" appears under the header.
      Turn it off: the bar goes.
* [ ] **An unreachable homeserver is said, and differently.** Second round of
      22 December. With the network up, stop the homeserver (or block it):
      within the session's own retry time the bar reads "Cannot reach the
      homeserver — retrying". Start it again: the bar goes on the next sync
      that succeeds, without leaving the room list.
* [ ] **Airplane mode wins over it.** With the homeserver stopped and the bar
      saying so, turn on airplane mode: the bar changes to "Offline — waiting
      for a network connection". Turn it off: it goes back to "Cannot reach
      the homeserver — retrying", not to nothing.
* [ ] **No bar on a healthy cold start.** Force-stop and open with everything
      up: no bar flashes while the session connects.
* [ ] **The bar follows the account.** With two accounts, one on a homeserver
      that is stopped: switching to it shows the bar, switching back removes
      it, and adding an account does not leave the old account's bar up.
* [ ] **Coming back from the background** with the homeserver back up clears
      the bar without a manual refresh.

## The timeline and thread fixes — 22 December 2026

`doc/android-room-screen.md`, "The timeline fixes of 22 December 2026", and
`doc/threads.md`, "The Android thread view". Built and compiled; none of it
has been looked at. The seeded room with a 140-reply thread is the one the
defects were found in.

* [ ] **History does not stall at a run of thread replies.** In the room
      with the long thread, scroll up past the thread's root: older messages
      keep arriving until "The conversation starts here".
* [ ] **A spinner shows at the top while a page loads.** A small disc at the
      top center of the timeline while older history is on its way, gone
      when it lands; the messages on screen do not jump when it does.
* [ ] **Opening a thread shows it.** Tap the "N replies" chip: a loading
      face for a moment, then the newest replies, at the bottom.
* [ ] **A long thread loads back to its root.** Scroll up in the 140-reply
      thread: the spinner shows, older replies arrive, and the root message
      is the first item at the very top.
* [ ] **A short thread shows its root at once.** The three-reply seeded
      thread opens with the root above the replies.
* [ ] **A reply sent in a thread falls back to the latest event.** Send from
      the thread view, then read the event's source from another client or
      the server: `m.relates_to` is `m.thread` with the root,
      `is_falling_back` is true, and `m.in_reply_to` names the reply that
      was newest before it, not the root.
* [ ] **Reply in Thread starts a thread.** Long-press a message with no
      replies, choose "Reply in Thread": the thread view opens on that
      message alone. Send; back in the room the message carries a
      "1 reply" chip.
* [ ] **View Thread on a root.** The same sheet says "View Thread" on a
      message that has replies and opens the thread.
* [ ] **No Reply in Thread in the pinned list.**
* [ ] **Editing keeps a mention.** Send a message that mentions somebody,
      edit it: the editor shows the name as `@Name`. Change another word and
      send: the message still shows the pill, and its source still lists the
      user in `m.mentions` and links them in the formatted body.
* [ ] **Removing the mention in an edit removes it.** Delete `@Name` in the
      editor and send: no pill, and `m.mentions` is empty.
* [ ] **A reply quote names the sender by display name**, as the header of
      that sender's own messages does.
* [ ] **A reply to a message on screen shows the quote**, not
      "In reply to …".
* [ ] **State lines use display names throughout.** "Bob Fischer joined this
      room.", not "bob joined this room.".
* [ ] **A long display name ellipsizes in the bubble header** and the time
      stays on one line beside it, for one's own messages and for others'.
* [ ] **Jump to latest.** Scroll up: a round button with a down arrow
      appears at the bottom end of the timeline. Tap it: the newest message
      is on screen and the button is gone. It is not there at the bottom.
* [ ] **Sending while scrolled up goes to the bottom.** Scroll up, send a
      message: the view lands on it. The same in a thread.
* [ ] **Back from a picture while scrolled up still keeps its place**, with
      the changes above in.
* [ ] **A date divider in another year shows the year**, and one in this
      year does not. The same for the dividers of the pinned list.
* [ ] **A search result from another year shows the year** in its time.

## Notifications while the phone sleeps — 22 December 2026

`doc/android-notifications.md`, "Delivery while the phone sleeps". **None of
this has been on a device, and the emulator cannot run the push half** — it
has no UnifiedPush distributor. Every check below wants the Pixel, ntfy as
the distributor, a second account ("bob") writing from the desktop, and a
cable for `adb`. `adb logcat -s CommunePush CommuneReply` shows what the
push path decided. To put the phone to sleep on command: unplug nothing,
turn the screen off, then

```sh
adb shell dumpsys battery unplug
adb shell dumpsys deviceidle force-idle      # deep Doze, now
adb shell dumpsys deviceidle get deep        # says IDLE
```

and to undo it, `adb shell dumpsys deviceidle unforce` and `adb shell
dumpsys battery reset`. `adb shell dumpsys deviceidle whitelist` lists the
battery-exempt applications; `+io.github.steeb_k.commune` and
`-io.github.steeb_k.commune` after it add and remove Commune without the
dialog (a debug build's package ends in `.skeleton`).

* [ ] **The battery page appears once.** Update an installation that is
      already on UnifiedPush and open it: a page titled "Keep notifications
      on time", a card for Commune with an Allow button, a card named for
      ntfy with an "Open ntfy settings" button. Not now closes it, and it
      does not come back on the next launch.
* [ ] **Allow works.** On that page tap Allow: the system asks whether
      Commune may always run in the background; after Allow the card says
      "Allowed to run in the background." and has no button. The ntfy
      button opens ntfy's App info; after setting its battery use to
      Unrestricted and going back, its card says so too and the button at
      the bottom reads Done.
* [ ] **The page follows the choice on a fresh setup.** Log in on a phone
      where nothing is exempt, tap Connect: the battery page is next, before
      the room list. Choosing "Use background sync" shows it too, with the
      Commune card alone.
* [ ] **Asleep and exempt: the real message.** Both applications exempt,
      Commune swiped out of Recents, screen off, `force-idle`. Bob sends
      "doze one" in an encrypted room: within a few seconds the phone
      sounds, and the notification reads "doze one" under bob's name —
      without touching the phone.
* [ ] **Asleep and not exempt: a stand-in, at once.** Remove Commune's
      exemption (ntfy keeps its own), `force-idle`, bob sends "doze two" in
      an encrypted room: the phone sounds and shows "New message" for that
      room straight away. Wake the phone and open nothing: within a moment
      the same notification reads "doze two", with no second sound.
* [ ] **The same in an unencrypted room** shows bob's words in the stand-in
      itself, since the payload carries them.
* [ ] **A filtered message leaves nothing behind.** Set an encrypted room to
      mentions only, `force-idle` without the exemption, bob sends a message
      that does not mention you: "New message" appears; after the phone
      wakes it is gone again by itself. With the exemption, nothing appears
      at all.
* [ ] **Slow network, not asleep.** Screen off but not dozing, on a poor
      connection (or with the homeserver stopped for ten seconds): bob's
      message is announced as "New message" about six seconds after it was
      sent, and becomes its words when the connection returns.
* [ ] **Nothing is announced twice.** After each of the above, open
      Commune: no second notification for the same message, at launch or at
      the next sync, and a notification that was swiped away while it still
      said "New message" does not return as words.
* [ ] **A new endpoint reaches the homeserver with the app closed.** Note
      the pushers (`curl -H "Authorization: Bearer $TOKEN"
      $HS/_matrix/client/v3/pushers`). In ntfy, remove Commune's
      subscription topic or clear ntfy's storage so that it issues a new
      endpoint, without opening Commune. Within a minute, or at the latest
      after Commune is opened once, the pushers list holds the new endpoint
      as the pushkey and no longer holds the old one, and bob's next message
      is pushed.
* [ ] **An ordinary start changes nothing.** Open Commune ten times: the
      pushers list is the same one pusher each time, and logcat shows no
      "Could not" line from `CommunePush`.
* [ ] **ntfy uninstalled.** Uninstall ntfy, open Commune: the "Commune is
      syncing" notification is back, messages still notify, and the old
      pusher is gone from the pushers list after the first sync.
* [ ] **The room on screen is silent.** With a room open, bob writes in it:
      no notification, no sound, nothing in the shade — by push and by sync.
* [ ] **Another room, app open: quiet.** With Commune open on the room list
      or in another room, bob writes: no banner slides down and nothing
      sounds; the notification is in the shade and the launcher badge
      counts it. System settings ▸ Notifications ▸ Commune lists "Messages
      while Commune is open".
* [ ] **App in the background: loud as before.** Press Home, bob writes:
      banner and sound.
* [ ] **No second sound for the same message.** In the background, bob
      sends one message in an encrypted room. It sounds once. Over the next
      five minutes, with the phone untouched, it does not sound again and
      its text does not turn into "1 new message".
* [ ] **Reply.** On a message notification, Reply is the first button and
      Mark as read the second. Type "from the shade" and send: the
      notification goes, bob sees the message, the room is read on the
      desktop, and no "1 new message" appears on the phone afterwards.
* [ ] **Reply with the app swiped away** does the same.
* [ ] **Reply that cannot be sent.** In airplane mode, reply: either it is
      queued and sent when the network returns, or the notification becomes
      "Reply to _room_ not sent" with the typed words, and tapping it opens
      the room. Which of the two happens is not known.
* [ ] **An invitation has no Reply button**, only Mark as read.

## Media in the room and the viewer — 22 December 2026

`doc/android-room-screen.md`, "Media in the room", and `doc/media-saving.md`,
"A save that fails says so". Built on 22 December 2026 and compiled; none of
it has been on a screen. Most of these want a slow link — throttle the
emulator's network, or use a large file — because what changed is what shows
while a file is on its way.

### Pictures in the timeline

* [ ] **A picture's frame is there from the first frame and does not move.**
      Open a room with pictures that have not been fetched (clear the app's
      cache first): each has a box of the picture's shape at once, with the
      blurhash in it when the sender sent one and a small spinner when not,
      and the messages around it do not jump when the picture lands.
* [ ] **The picture in a bubble is a small copy.** With the cache cleared,
      scrolling through a room of large photos is quick and `cache/media/`
      fills with files far smaller than the originals.
* [ ] **A picture can be tapped before it has arrived.** Tap a frame that is
      still a blurhash: the viewer opens.
* [ ] **A tall picture is no taller than before** and is cropped to a frame
      rather than drawn as a sliver; a small one still fills the bubble's
      width.
* [ ] **A picture with no declared size** gets a 200 dp stand-in and settles
      to its own shape once.
* [ ] **A GIF moves in the bubble and opens on a tap.** It shows a still
      first and starts moving when the original lands. Long press on it still
      opens the action sheet.
* [ ] **A sticker still draws, and an animated one still moves.**
* [ ] **A picture with a broken URL** shows a broken-picture glyph, "Could
      not load the picture" and "Tap to try again"; the tap tries again, and a
      long press still opens the action sheet.
* [ ] **A picture just sent** shows in its bubble while it is still sending.
* [ ] **While selecting messages**, a tap on a picture, a video or a file
      selects the message and opens nothing.

### Videos and files in the timeline

* [ ] **A video with a thumbnail** shows it in a frame of the video's shape,
      with the play button over it and its length and size in the bottom
      corner ("1:23 · 58.0 MB").
* [ ] **A video without a thumbnail** shows a dark frame — its blurhash when
      it has one — with the play button and the same corner label, not a
      "Play video" row.
* [ ] **A video with no duration or size declared** has no corner label.
* [ ] **A file shows its size under its name.**
* [ ] **Tapping a file opens it** in the system's viewer for its type; the
      glyph is a spinner and the line says "Downloading…" meanwhile; tapping
      again while it downloads does nothing more.
* [ ] **A file no app opens** gives a toast saying so, and one that will not
      download gives a toast saying that.
* [ ] **The file's save button still saves**, and a long press on the file
      row opens the action sheet.

### The viewer

* [ ] **Play on a large video opens the viewer at once**: the still (when
      there is one), a spinner, "Downloading · 58.0 MB" and Cancel.
* [ ] **The spinner becomes a bar.** Second round of 22 December
      (`doc/android-room-screen.md`, "The download is streamed"). On a
      throttled link, a moment after the viewer opens the spinner is replaced
      by a white bar about 200 dp wide that fills left to right, over
      "Downloading · 12.3 of 58.0 MB" with the first number climbing. It moves
      in small steps, not in a few jumps, and reaches the end as the player
      takes over.
* [ ] **The bar is honest for an encrypted room.** The same in an encrypted
      room: the bar fills, the video plays when it lands, and its total is
      the size on the bubble.
* [ ] **Memory stays flat.** Watch the process in Android Studio's profiler
      (or `dumpsys meminfo`) while a 50 MB video downloads: the native heap
      does not grow by the size of the file, as it did.
* [ ] **Canceling leaves no partial file on Synapse.** Against a stock
      Synapse, which serves no ranges: cancel halfway, then look in the
      application's `cache/media/` (`run-as`): no `….partial-…` file is left,
      and playing again starts the bar from nothing.
* [ ] **Killing the app mid-download leaves no broken video.** Force-stop
      halfway, open again and play: it downloads again — from nothing on
      Synapse — and plays, rather than failing on half a file.
* [ ] **A download that failed resumes.** Third round of 22 December
      (`doc/media-saving.md`, "Resuming a download, and a save that
      streams"). This needs a homeserver that serves ranges, which Synapse
      does not: a media repository or proxy in front of it that answers
      `Range` and says `Accept-Ranges: bytes`. Start a large video on a
      throttled link, cut the link halfway, and wait for "Could not download
      the file". Restore the link and tap Try Again: the bar begins about
      where it stopped, not empty, over "Resuming · 31.0 of 58.0 MB", and the
      video plays when it lands.
* [ ] **A canceled download resumes too.** Same homeserver. Cancel halfway,
      play again: "Resuming" and a bar that begins part full. In
      `cache/media/` between the two there is one `….partial-resume` file and
      its `.meta`, and after the video lands neither is left.
* [ ] **An encrypted video resumes and plays.** The same two in an encrypted
      room. The bar sits full for a moment at the end while the file is
      decrypted, then the player takes over.
* [ ] **A download begun from nothing still says "Downloading"**, never
      "Resuming", on any homeserver.
* [ ] **A picture's ring fills.** Opening a large picture on its small copy,
      the small ring near the bottom fills as a circle instead of spinning,
      then goes when the picture sharpens.
* [ ] **A page already on the device shows no bar**: opening a video played
      before goes straight to the player.
* [ ] **A file opened from its bubble still opens** (it is fetched the same
      streamed way, with the bubble's spinner and no bar).
* [ ] **A stalled download gives up.** Start a download and cut the
      homeserver off without closing the connection (drop packets): after
      about a minute the page says "Could not download the file" with Try
      Again.
* [ ] **Cancel, back and the arrow all leave**, and nothing pops up later —
      wait past the time the download would have taken, in the room and
      after leaving it.
* [ ] **Canceling stops the download.** After Cancel the traffic stops
      (watch the throttled link or the homeserver's log), and playing the
      video again starts from nothing on Synapse.
* [ ] **The video plays when it lands**, with the bar following the player's
      controls: both go away after a few seconds and a tap brings both back.
* [ ] **A connection dropped mid-download** ends in "Could not download the
      file" with Try Again, and Try Again works once the link is back.
* [ ] **A video whose file is gone** says "This file is no longer available".
* [ ] **A picture opens on its small copy** with a small spinner near the
      bottom, and sharpens in place when the original lands — no black frame
      between the two, and a zoom made on the small copy is kept.
* [ ] **Swiping to a neighbor that is not fetched** shows its small copy and
      the spinner, or "Loading" with its size, never a bare black page.
* [ ] **A picture that will not come** says so in the viewer with Try Again.
* [ ] **The bar is up when the viewer opens**: back arrow, file name, "3 of
      12 · sender · date", save and share. The counter follows the swipes.
* [ ] **A single tap puts the bar away and a second brings it back**; it does
      not close the viewer.
* [ ] **A slow double tap zooms** rather than closing; pinch, drag and the
      swipe down to dismiss are as they were.
* [ ] **Save is dim until the file is there**, then saves to the save folder
      with a toast naming it.
* [ ] **Share opens the system sheet** with a preview, and the file arrives
      in the app picked under its own name and type.
* [ ] **The system bars are dark around the viewer** in the light theme —
      light glyphs on black, top and bottom — and go back to the theme's on
      leaving it.
* [ ] **Rotating during a download** does not start it again.
* [ ] **Audio from the Audio page** opens the viewer and plays, with the
      same downloading state first.

### The media grid and saving a selection

* [ ] **The Media grid fills with small copies** and a tap on a cell opens
      the viewer at once, on the small copy.
* [ ] **A video cell** opens the viewer in its downloading state, then plays.
* [ ] **A selection saves after the cache was trimmed.** Open the Media page,
      let it fill, clear the app's cache from system settings without killing
      the app, select several and save: every file arrives whole in the save
      folder and no `.pending-…` file is left in Downloads.
* [ ] **A selection that partly fails says so.** With the homeserver stopped
      and the cache cleared, save a selection: the toast reads "Saved 0 files
      to Downloads. N files could not be saved." and Downloads holds no
      empty or pending file.
* [ ] **The room-key export still lands in Downloads.**

## The room list and the pages around a room — 22 December 2026 — `doc/android-rooms.md`

Second fix round of the heavy-use pass. Compiled; nothing below has been
seen on a screen.

### The room list

* [ ] **A row has two lines**: name and time on the first, the latest
      message and the unread badge on the second. A room whose latest event
      cannot be read has an empty second line and is the same height.
* [ ] **The preview names its sender**: "You: …" for one's own message, the
      bare text in a direct chat, "localpart: …" in a room.
* [ ] **The time** is a clock time today, "Yesterday", a weekday within the
      week and a date before that.
* [ ] **A long room name ends in an ellipsis** and never pushes the time or
      the person icon off the row.
* [ ] **A room with more than 99 notifications reads "99+"**; a highlight's
      badge is red.
* [ ] **A direct chat has a small person icon after its name**, under Rooms
      and under Favorites alike, and an invitation to one has it too.
* [ ] **A direct chat without a room picture shows the other person's
      avatar.**
* [ ] **Two chats with people of the same name** each start their second
      line with the other person's ID.
* [ ] **Invitations keep their order** from one sync to the next.
* [ ] **Long press opens the menu at the right of the row**, not over the
      names at the left.
* [ ] **The menu of a joined room** has Mark as Read or Mark as Unread,
      Notifications…, the moves, Copy Link, Room Details, Report Room… and
      Leave Room… in red.
* [ ] **Mark as Unread** puts the dot back; opening the room clears it.
* [ ] **Notifications…** opens with the room's current level selected and a
      pick is kept — check it again from Room Details.
* [ ] **Copy Link** puts a matrix.to link on the clipboard, with a toast.
* [ ] **Room Details from the menu** opens the details; Back lands in the
      room and Back again in the list.
* [ ] **Leave Room… asks first**, and Cancel leaves nothing changed.
* [ ] **Report Room…** shows the wording about the homeserver's
      administrator and a reason field, and ends in a toast. Use the local
      homeserver (`doc/testing.md`).
* [ ] **An invitation's menu** has Accept Invitation, Copy Link, Report
      Room… and Decline Invitation, and no Room Details.
* [ ] **New Room has End-to-end encrypted on** for a private room; turning
      Public room on replaces the switch with Address, and Create a space
      hides it. A private room made with the default shows as encrypted.

### An invitation

* [ ] **Opening an invitation shows a page, not an empty room**: avatar,
      name, "Direct chat" or "Room", the topic, and who invited with their
      avatar and ID. No Search and no Pinned anywhere.
* [ ] **Accept** reads "Joining…" and the page becomes the room.
* [ ] **Decline** returns to the list and the invitation is gone.
* [ ] **Decline and Ignore User** asks first, then the invitation is gone
      and the inviter is under Account Settings ▸ Ignored Users.
* [ ] **Report Room** from the page works as from the list.

### Room Details

* [ ] **The bar stays** while the page scrolls.
* [ ] **Four buttons under the header**: Invite, Favorite, Copy Link, Share.
      Invite opens the invite dialog; Favorite turns into Favorited with a
      filled star and the room moves to Favorites; Share opens the system
      sheet with the link.
* [ ] **No room ID under the name.** It is the last row, with Copy.
* [ ] **Report Room and Leave Room** are at the foot in red; Leave asks, and
      leaving returns to the room list.

### Members

* [ ] **Administrators, Moderators, Members** headings with counts, names in
      alphabetical order under each.
* [ ] **The filter field** narrows by name and by ID, and says so when
      nobody matches.
* [ ] **Presence dots sit on the avatar's corner**, one for every joined
      member — hollow for unknown — or none for anybody on a homeserver with
      presence off.
* [ ] **Tapping a member opens a sheet**: avatar, name, ID, role, a Message
      button. Tapping the ID copies it.
* [ ] **Message** opens the direct chat with them, creating it when there is
      none, and the members page is gone behind it.
* [ ] **Shared Rooms** lists the rooms in common on a homeserver that
      answers (Synapse with MSC2666 on, or 1.19) and is absent otherwise; a
      row opens its room.
* [ ] **As an ordinary member** the sheet has no Moderation heading at all.
* [ ] **As an administrator, on a default member**: Make Administrator…,
      Make Moderator, Remove from Room…, Ban from Room… — and no Reset to
      Default Role.
* [ ] **As a moderator**: no Make Administrator.
* [ ] **Make Moderator** changes the label in the open sheet and moves the
      member under Moderators.
* [ ] **Remove, Ban, Make Administrator, Ignore and Report each ask
      first.**
* [ ] **A banned member** offers Unban and not Ban; an invited one Revoke
      Invitation….
* [ ] **One's own row** opens a sheet with no buttons.

### Explore

* [ ] **Rows show the address and the topic**, and "1 member" for a room of
      one.
* [ ] **Tapping a joined room's row opens it**; its button reads Open.
* [ ] **Tapping any other row opens a sheet** with the whole topic and Join.
* [ ] **Preview appears for a world-readable room** and shows the last
      messages, newest in view; for a room on another homeserver it says the
      room cannot be previewed.
* [ ] **Join from the sheet** reads "Joining…" and lands in the room.
* [ ] **A join that fails** says so in a toast.
* [ ] **The keyboard's search key** searches.

### A space

* [ ] **A header** with the space's avatar, name, member count and topic
      scrolls with the rooms.
* [ ] **Rooms under a subspace are indented**; the subspace says "Space".
* [ ] **A joined room opens**; a joined subspace opens as its own page and
      Back returns to the parent space, then to the list.
* [ ] **A room not joined opens a sheet** with Join; Join on the row still
      works.
* [ ] **The menu** has Copy Link, Report Space… and Leave Space…; leaving
      asks, then returns to where the space was opened from.

### Share into the application

* [ ] **Share To lists the most recently active room first**, with a search
      field that narrows it.
* [ ] **A room where sending is not allowed** (raise `events_default` above
      one's level) is not in the list.
* [ ] **Direct chats carry the person icon and the other person's avatar.**

### The room's top bar

* [ ] **A two-person room has one call button**; it opens Voice Call and
      Video Call, and each places that call.
* [ ] **A long title ends in an ellipsis** and has visibly more room than
      before.

## The composer, the action sheet and attachments — 22 December 2026, second round

`doc/android-room-screen.md`, the section of the same name, and the Android
sections of `doc/threads.md`, `doc/voice-messages.md`, `doc/gif-search.md`,
`doc/search.md`, `doc/pinned-messages.md`, `doc/message-shields.md` and
`doc/failed-sends.md`. Compiled; **none of it has been looked at**. Two
accounts are needed for most of it — one an admin of a room, one not.

### The action sheet

* [ ] **A moderator can remove somebody else's message.** As the room's
      admin, long-press another member's message: "Remove…" is the last
      entry, in red. As an ordinary member on somebody else's message it is
      not there; on one's own it is.
* [ ] **Remove asks first.** "Remove Message?" with Cancel and Remove. On
      somebody else's message there is a "Reason (optional)" field, and a
      reason typed there is in the redaction event's `reason`.
* [ ] **A removed message leaves "Message removed"** in italics where it
      was, on both accounts.
* [ ] **Pin and Unpin are offered only to those who may.** As admin, Pin is
      there; as an ordinary member in a room with default power levels it is
      not.
* [ ] **No Report on one's own messages**, and it is there on others'.
* [ ] **Copy Text is absent on a picture without a caption**, present on a
      text message and on a picture with a caption, and copies the caption.
* [ ] **Every row has an icon, in the order** Reply, Reply in Thread, Edit,
      Copy Text, Forward…, Select, Save, Pin, Copy Message Link, Properties,
      Report…, Remove….
* [ ] **The sheet opens whole.** On an own text message — the longest list —
      the last entry is visible without dragging. On a small screen or in
      landscape it scrolls, and a down arrow over a fade shows until the end
      is reached.
* [ ] **A long press inside a thread opens the sheet**, without Reply,
      Reply in Thread or Select. A reaction chosen there appears on the
      reply. Edit there puts the text in the thread's composer and sends an
      edit.
* [ ] **Back out of a thread or the pinned list after a long press: no sheet
      pops up over the room.**
* [ ] **A long press in the pinned list opens the sheet** with Unpin and
      Show in Room and no reactions.
* [ ] **Removing several selected messages** asks once, with the count, and
      a moderator can remove other people's that way.

### The composer

* [ ] **Reply raises the keyboard.** Long-press, Reply: the cursor is in the
      entry and the keyboard is up. The same after a swipe to reply, and
      after Edit — where the old text is in the entry with the cursor at its
      end.
* [ ] **A mention is a pill in the entry.** Type `@bo` and tap the chip:
      the name, written `@Bob Fischer`, is tinted in the accent color. Send:
      the message has the pill and `m.mentions`, as before.
* [ ] **Backspace into a mention removes all of it.** After the chip, one
      backspace takes the trailing space and the next takes the whole name.
* [ ] **A name typed by hand that matches a member is tinted too**, and is
      sent as a mention — as it already was.
* [ ] **Emoji complete.** `:thum` offers 👍 with a name; tapping it replaces
      the word. `:tada:` typed whole becomes 🎉. A custom emoticon's
      shortcode typed whole stays as `:name:` and is still sent as its
      picture.
* [ ] **Completion works in the middle of a message**: put the cursor after
      a word in the middle, type a space and `@bo`, and the chip completes
      there.
* [ ] **The attach menu** lists Photos and Videos, Take Photo, Record Video,
      Attach File, Share Location, each with an icon, and still opens where
      the button is with the keyboard up.
* [ ] **Photos and Videos opens the system photo picker**, takes several,
      and asks for no permission.
* [ ] **Record Video** opens the camera app in video mode and the clip comes
      back to the preview page.

### The preview page and uploads

**Superseded on 25 December 2026:** the full-window page with one caption is
gone. Picked files are asked about one at a time again, each with its own
caption, with Send All for the rest; the checks for that are in
`doc/eyeball-tests.md` under "The Android attachment dialog, one file at a
time". The entries below about cards, an ✕ on each and a first-file caption
no longer describe anything; the ones about uploads still do.

* [ ] **Everything picked is on one page**: four pictures picked show as
      four cards, each with its name and size and an ✕ that removes it. A
      video shows its first frame under a play glyph. Removing the last one
      closes the page.
* [ ] **Back or ✕ in the corner sends nothing.**
* [ ] **A caption goes on the first file only.** Send two pictures with a
      caption: the first has the text under it, the second has none. In the
      event's source, the first has `body` = the caption and `filename` =
      the file's name.
* [ ] **A picture sent without a caption prints nothing under it** — not its
      file name. The same for one received from the desktop or Element.
* [ ] **A large upload shows a bar and a percentage** under the bubble, and
      Cancel removes the bubble and stops the upload. Watch on a slow
      network; on a fast one it may be over before the first report.
* [ ] **Cancel on a small upload that has already gone** does nothing bad.

### Delivery state

* [ ] **Offline, a sent message says so.** Airplane mode on, send text: the
      bubble shows a clock and "Sending…". Back online it goes and the line
      disappears.
* [ ] **A failed message says "Not sent" with Retry and Discard.** Retry
      sends it once the network is back; Discard removes the bubble. The
      long-press sheet on it has Try Sending Again and Discard.
* [ ] **Own bubbles show the time and no name**; other people's show the
      name and then the time.

### Media bubbles

* [ ] **A small image is small.** A 48×48 picture is drawn about 96 dp wide,
      not the width of the bubble. A photo still fills it.
* [ ] **A sticker has no gray bubble** and is at most 160 dp wide.
* [ ] **A location shows the map and Open in Maps and no "geo:" text.**
* [ ] **A code block has a copy button** in its top corner that copies the
      code and nothing else. A long press on the block still opens the
      sheet, and a sideways drag still scrolls the code.
* [ ] **A file row shows the file's name**, also when the file was sent
      with a caption, and the caption is under the row.

### Voice messages

* [ ] **The first voice message after the permission prompt is sent.**
      Clear the app's microphone permission, tap the microphone, grant it:
      the recording bar appears. Speak, send: the message arrives and plays.
      This is the one that was lost; see `doc/voice-messages.md` for why the
      fix is by reasoning.
* [ ] **Refusing the permission says so** in a toast.
* [ ] **A tap-and-send under half a second says it was too short.**
* [ ] **A voice message shows its waveform and length**: bars, and "0:07".
      Playing it colors the bars as it goes and reads "0:03 / 0:07".
* [ ] **Element shows the waveform of one sent from here.** The event has
      `org.matrix.msc1767.audio` with `duration` and a `waveform` of 30 to
      100 integers, and `org.matrix.msc3245.voice`.
* [ ] **A voice message from Element or the desktop shows its waveform.**
* [ ] **An audio file shows its name, a progress line and its length.**

### Stickers and GIFs

* [ ] **With no sticker packs the picker opens on GIFs.** With packs and no
      earlier choice it opens on Stickers. After switching tabs it reopens
      on the one last used, also after restarting the app.
* [ ] **The empty sticker tab reads "No stickers yet"** and says where to
      make a pack.
* [ ] **The keyboard's search key searches GIFs**, a ring shows while it
      does, a search for nonsense says "No GIFs found" with the term, and
      one made offline says "The search did not work".
* [ ] **The GIF results move** while they are on screen, and stay inside
      their cells while the grid scrolls. Seen on the emulator against a
      stand-in for KLIPY, and a GIF sent from there moved in the room; not
      with the real service.
* [ ] **A build without a GIF key has no GIF tab and no tab row.**

### Search and going to a message

* [ ] **The search page opens with the keyboard up**, and its search key
      searches. "Searching…" shows meanwhile.
* [ ] **Results name senders by display name** and mark the matched words.
* [ ] **Tapping a result opens the room at the message**, a third of the way
      down, tinted for about three seconds, and the room is not stuck to the
      bottom afterwards. New messages still arrive.
* [ ] **A result far back** shows "Looking for the message…" over the
      composer for a moment, then the list is replaced by the history around
      the message: it sits a third of the way down, tinted, with messages
      above and below it. Cancel, pressed in time, leaves the room as it
      was. This has no distance limit any more — try a message thousands
      back.
* [ ] **The focused view scrolls both ways.** Scrolling up loads older
      messages with the spinner at the top; scrolling down loads newer ones
      with a spinner at the bottom, and the list does not jump as either
      page lands.
* [ ] **"Jump to latest" is always in the corner of the focused view**, as a
      button with those words, and returns to the room at its newest
      message. Messages that arrived meanwhile are there.
* [ ] **Back from the focused view returns to the room where it was**
      before the jump — the system's back and the arrow in the header — and
      a second back leaves the room.
* [ ] **Nothing is marked read from the focused view.** With somebody
      writing in the room while an old message is on screen, the room still
      counts unread until Jump to latest.
* [ ] **Sending from the focused view returns to the bottom of the room**,
      where the message appears — text, a file and a voice message alike.
* [ ] **Reacting to, editing and removing a message work in the focused
      view**, and a picture in it opens the right picture.
* [ ] **A result that is a reply inside a thread** opens that thread's
      messages in the room screen, the reply tinted. (It used to end in a
      toast.)
* [ ] **Tapping a pinned message** does the same jump, and so does Show in
      Room from its sheet. An old pinned message opens the focused view.
* [ ] **Tapping the quote of a reply goes to the message quoted**, in the
      room and in the focused view; in a thread and in the pinned list the
      quote is not a button.
* [ ] **A `matrix.to` link to a message in a room we are in** opens the room
      at that message — tapped in a message, and from another application.
      With that room already open it goes to the message without the room
      reloading.
* [ ] **Leaving the room from the focused view and coming back** opens it at
      the newest message, not in the focused view.

### Media outside the room's own list

* [ ] **A picture inside a thread shows its own thumbnail and opens its own
      picture** — not another message's, and not an endless spinner. Check
      in a thread whose replies were sent long before anything now loaded in
      the room.
* [ ] **A video, a file and a voice message inside a thread** play, open and
      play.
* [ ] **The same four in the pinned list.**
* [ ] **Save is offered on a media message in a thread and in the pinned
      list**, and saves the right file.
* [ ] **Properties on a threaded reply shows its JSON**, not "The source of
      the event is not available". Also on a pinned message from long ago.
* [ ] **Discard on a message that failed to send inside a thread** removes
      it.

### Shields

* [ ] **One shield for a run.** In an encrypted room with an unverified
      member, five messages in a row from them carry one shield, on the
      first. After somebody else speaks, their next message carries one
      again.
* [ ] **Tapping the shield opens a dialog** that explains it, and Close
      closes it.

### The three leftovers

* [ ] **The Matrix Username field does not capitalize** the first letter.
* [ ] **The keyboard's Done on the recovery-key field submits it.**

## Small fixes of 22 December 2026, after the second round

* [ ] **The offline bar inside a room and a thread.** With the network off,
      open a room: the bar is under the room's header, and under a thread's.
* [ ] **Notification titles.** A room with several unread reads "Dev Chat (5
      unread)", a direct chat "5 unread", and a count over 99 "99+".
* [ ] **A caption with the keyboard up.** Pick photos, tap the caption
      field on the preview page: the pictures, the field and Send stay on
      screen above the keyboard. The page went blank here until 22 December
      2026, because the keyboard was taken off its height three times.
* [ ] **The offline bar appearing while a room is open.** Open a room, then
      turn the network off: the bar comes without leaving the room.
* [ ] **Going to a reply inside a thread.** Tap a link to, or a search
      result for, a reply in a long thread: the thread page opens, scrolled
      to that reply, and the reply is highlighted for a moment. Seen on the
      emulator on 22 December 2026 from a link, in a thread of 35.
* [ ] **Logging out of one of two accounts** lands on the other account's
      room list, and the delivery choice in Settings is unchanged. Seen on
      the emulator on 22 December 2026.
* [ ] **The account in use comes back after a restart.** Seen on the
      emulator on 22 December 2026.
* [ ] **Adding an account posts nothing for its backlog.** Seen on the
      emulator on 22 December 2026: the shade was empty before and half a
      minute after the login, where the first run had posted a count.

## Notifications for every account, 22 December 2026

`doc/android-notifications.md`, "Every account notifies". Needs two accounts
signed in; the ones below share "Dev Chat", and "Bob Only" is bob's alone.
Everything marked seen was on the headless emulator, API 36, in
background-sync mode. **Nothing here has been on a phone, and the push half
has never met a distributor.**

* [ ] **The account that is not on screen notifies.** With alice on screen
      and the application in the background, a message to Bob Only raises
      "For Bob Fischer · Bob Only". Seen on the emulator.
* [ ] **One room, two accounts, two notifications.** A message to Dev Chat
      raises "For alice · Dev Chat (N unread)" and "For Bob Fischer · Dev
      Chat (N unread)", and neither replaces the other. Seen on the
      emulator, bundled and expanded; in the bundled row the long title
      leaves little of the message.
* [ ] **A direct chat's title** is "For alice · 4 unread", or "For alice"
      with one message. Seen on the emulator for the first only, in the
      notification dump and not on screen.
* [ ] **A tap goes to the account.** Tapping bob's notification with alice
      on screen shows bob's account and the room. Seen on the emulator, the
      room behind "Verify This Session" because bob's session is unverified.
* [ ] **A tap that starts the application** lands in the right account too.
      Seen on the emulator from an intent sent by hand to a stopped
      application, not from a real notification, which a stopped
      application on the emulator no longer has.
* [ ] **Mark as Read is one account's.** On bob's Dev Chat notification it
      takes bob's down and leaves alice's. Seen on the emulator.
* [ ] **Reply is sent as the notification's account** and the window does
      not move: replying from bob's with alice's Dev Chat open shows the
      message arrive from Bob Fischer. Seen on the emulator.
* [ ] **The notification replied from comes down.** It stayed in the shade
      on Android 15 and later until `cancelReplied`. Seen coming down on the
      emulator, API 36; never tried on anything older.
* [ ] **Only the room being read is quiet.** With alice reading Dev Chat, a
      message there raises nothing for alice and a silent notification for
      bob. Seen on the emulator.
* [ ] **Enable Notifications for This Account** off for alice takes her
      notifications down at once and leaves bob's; back on, nothing old
      returns. Seen on the emulator.
* [ ] **Logging one account out** takes its notifications out of the shade
      and "For …" off the other's. Seen on the emulator.
* [ ] **One account signed in looks as it always did**: "Dev Chat (N
      unread)", no account anywhere. Seen on the emulator.
* [ ] **Signing a second account in** puts "For …" on the first one's
      notifications and announces none of the new one's backlog. Seen on the
      emulator.
* [ ] **UnifiedPush with two accounts, on a phone with ntfy.** Each account
      is pushed for, a room both are in notifies twice, and logging one out
      stops its pushes only. **Not seen**: the registrations and the routing
      were run against Synapse with a made-up endpoint and hand-written
      payloads, and no push has ever travelled.
* [ ] **Two accounts on two homeservers.** Not seen.

## The thread's composer sends everything — third round of 22 December 2026

`doc/threads.md`, "The Android thread view". Everything marked seen was on
the headless emulator, API 36, as bob — an unverified session — against the
throwaway Synapse, and each send was also read back from the homeserver:
`m.relates_to` with `rel_type: m.thread`, the right root, and a fallback
reply to the event before it. **Nothing here has been on a phone.**

* [ ] **The thread's composer has every button.** Open a thread: the attach
      button, the sticker button and the microphone are enabled, and the
      attach menu lists Photos and Videos, Take Photo, Record Video, Attach
      File and Share Location. Seen on the emulator.
* [ ] **A picture, with a caption.** Photos and Videos, pick one, type a
      caption on the preview page, Send: the picture and its caption appear
      at the bottom of the thread, not in the room, and the chip under the
      root counts one more. Tap it: the viewer opens. Seen on the emulator,
      in "Parity Check" and in the encrypted "Android Made Encrypted".
* [ ] **A voice message.** Tap the microphone in a thread, record, send: the
      bubble with its waveform appears in the thread and plays. Seen and
      played on the emulator in both rooms; the emulator's microphone gives
      a flat or a full waveform, never a real one.
* [ ] **Take Photo and Record Video.** From a thread, each comes back to the
      thread's preview page and is sent into the thread; the thread is still
      open after the camera. Seen on the emulator with its fake camera.
* [ ] **Attach File** from a thread lands on the same preview page. Seen on
      the emulator with a 25 MB video, which is also the upload below.
* [ ] **Share Location** from a thread: the permission prompt the first
      time, "Your Location", Send, and a map in the thread. Seen on the
      emulator with a made-up fix.
* [ ] **A sticker.** The picker opens over the thread and the sticker picked
      lands in the thread. Seen on the emulator with a pack seeded for it.
* [ ] **A GIF** from the picker's GIF tab lands in the thread. **Not seen**:
      the debug build has no key and no GIF tab.
* [ ] **Mentions.** Type `@al` in a thread: the chip row offers alice; pick
      her, and the name is a pill in the entry and in the sent message. Seen
      on the emulator; the event carried `m.mentions` and the link.
* [ ] **Emoji and emoticons.** `:thumbs` offers 👍 and 👎; a pack's
      `:shortcode` offers the emoticon, and the sent message draws the
      picture inline. Seen on the emulator.
* [ ] **Upload progress and Cancel in a thread.** On a slow connection a
      large file shows the bar, "Uploading N%" and Cancel under its bubble;
      Cancel removes the bubble and nothing arrives. Seen on the emulator
      through a throttling proxy, canceled at 42%. The percentage runs
      ahead of the proxy — it counts what was handed to the socket — and
      sat at 100% for some seconds before a second upload finished.
* [ ] **"Not sent" in a thread.** With the connection cut, a text, a
      picture and a voice message sent into a thread each end at "Not sent"
      with Retry and Discard. Discard removes the bubble; Retry, with the
      connection back, sends it into the thread. Seen on the emulator for
      all three (the voice message in the encrypted room), with the proxy
      killed and restarted. A second text, left at "Sending…" behind the
      failed one, went out by itself when the connection returned.
* [ ] **A text after a sticker.** In a thread whose newest message is a
      sticker, send a text, then a picture: both arrive in the thread. Until
      this round the text was refused by the homeserver and drawn nowhere.
      Seen on the emulator, before and after.
* [ ] **Leaving a thread drops what was begun.** With files on the preview
      page or a recording running, go back to the room: the room's composer
      is empty and nothing was sent. Seen on the emulator for a recording.
      The preview page is a dialog and takes the back key first, so for
      files this is only the race with the picker, which was not tried.
* [ ] **Reactions from the pinned list.** Long-press a pinned message: the
      reaction grid is at the top of the sheet. A tap adds the reaction and
      the chip appears under the pinned message; More Reactions opens the
      chooser; a tap on the chip takes it back. Seen on the emulator on a
      message from 2025 the room had not loaded.
* [ ] **Share To is sorted by recent activity.** Share into Commune from
      another application: the picker lists the room last written in first.
      Seen on the emulator, the order changing after a send.
* [ ] **Shared text** lands in the chosen room's composer, to be finished
      and sent. Seen on the emulator from `am start`, cold, with "Verify
      This Session" coming up over the room before the composer could be
      used.
* [ ] **A shared picture** lands on the chosen room's preview page and is
      sent to the room — to the room even when a thread was open. Seen on
      the emulator from Commune's own viewer through the system share sheet,
      both through the picker and through a room named on the sheet. A
      content URI sent with `am start` could not be read: the shell cannot
      grant it.
* [ ] **Sharing from the viewer closes the viewer.** Seen on the emulator;
      it stayed over the room before.
* [ ] **A picture sent twice keeps its name.** Send the same gallery picture
      twice: both are sent under the picture's own name, not "1-name.jpg".
      Seen on the emulator only as the copy being gone after the send; the
      names seen were still prefixed, by copies older builds had left.

## Polls — 22 December 2026

`doc/polls.md`. **Not seen: nothing here has been on any screen**, emulator
or phone. The counting was read from the core by a probe, which is not the
same as seeing a bubble. The room "Polls" on the throwaway Synapse holds one
poll for each line below, in both wire forms, and alice and bob are in it;
"Polls (encrypted)" holds polls made and ended through the core.

* [ ] **A poll is a bubble.** Open "Polls": each poll shows an icon and its
      question in bold, a row for each answer and a line under them — not a
      blank, and not "Unsupported event". Others' polls sit on the left with
      the sender's name, as a text does.
* [ ] **Counts and bars.** "What should we order for lunch?" shows Pizza 2,
      Soup 1, Salad 0, a bar behind Pizza twice as wide as the one behind
      Soup and none behind Salad, and "3 votes" under them.
* [ ] **Voting.** As alice, tap Salad in the lunch poll: the radio button
      fills at once, Salad reads 1 and the line reads "4 votes". Tap Soup:
      the mark moves and Salad goes back to 0. Tap Soup again: the vote is
      taken back and the line reads "3 votes". After each, the screen does
      not flicker back to the old state a moment later.
* [ ] **Several answers.** "Which days work for the meeting?" says "Choose
      up to 2" and has check boxes. Choose two; a tap on a third changes
      nothing and a toast says the poll takes up to 2 answers.
* [ ] **An ended poll.** "Tabs or spaces?" has no radio buttons and no
      "Choose one", Spaces is bold with the stronger bar, the line reads
      "Final results · 3 votes", and a tap on an answer does nothing.
* [ ] **Results kept back.** "Who should lead the next sprint?" shows no
      counts and no bars, and "Results are shown when the poll ends". Vote:
      the mark appears and still no count does.
* [ ] **Results shown at the end.** "Secret ballot" shows its counts, Yes as
      the winner.
* [ ] **An edited poll** carries "(edited)" and the answer Green.
* [ ] **The stable form looks the same.** The four "Stable: …" polls draw as
      the others do, and there is no row at all for any single vote between
      them. "Stable: coffee or tea?" is still open, though somebody who may
      not end it sent an end. A vote in one of them lands and is counted.
* [ ] **End Poll.** As alice, long-press "Should we ship it on Friday?":
      the sheet offers _End Poll_; it asks first; after it the poll reads
      "Final results". Long-press somebody else's open poll as bob, who is
      no moderator there: no _End Poll_. As alice in a room she moderates,
      it is offered on other people's polls too.
* [ ] **The rest of the sheet.** On a poll: the quick reactions react,
      _Reply_ quotes "Poll: " and the question, _Copy Text_ copies the
      question, _Pin_ pins it and the pinned list draws the poll, _Remove…_
      removes it, and there is no _Edit_.
* [ ] **Making one.** Attach, _Poll_: a page with Question, Answer 1 and
      Answer 2. _Send_ is disabled until the question and two answers are
      written. _Add Answer_ adds a row and stops being offered at twenty;
      the remove buttons are disabled while there are two rows. Send: the
      page closes and the poll is the newest bubble, on the right, with
      "No votes yet".
* [ ] **The two switches.** With _Allow multiple answers_ the poll sent has
      check boxes and "Choose up to" the number of answers; with _Show
      results only after the poll ends_ it shows no counts until _End Poll_.
* [ ] **The keyboard does not cover the page**: with twelve answers the
      last row and _Add Answer_ can be scrolled into view above it.
* [ ] **In a thread.** Open "Thread: planning the offsite": the poll in it
      shows Mountains 2, Sea 1 and can be voted in. Attach, _Poll_ from the
      thread: the poll lands in the thread and not in the room, and the
      root's chip counts one more.
* [ ] **Encrypted.** In "Polls (encrypted)" make a poll, vote in it and end
      it. Whether alice's and bob's sessions can read the polls already
      there is not known: they were sent by devices that may not have
      shared keys with them.
* [ ] **The room list** reads "Poll: " and the question under a room whose
      newest event is a poll, and a notification for one reads the same.
* [ ] **Light theme and dark**: the bar is visible behind an answer in
      both, in your own bubble and in somebody else's, and the answer's
      text is readable over it.
* [ ] **Who voted** (23 December 2026, built and not seen). In "Polls", tap
      the "N votes" line under a disclosed poll with votes: a sheet rises
      with the question, the same line, and each answer with its count and
      under it the people who chose it — avatar, name, user ID. An answer
      nobody chose has its count and nobody under it. The names match what
      another client shows for the poll. "Tabs or spaces?", which has
      ended: the "Final results" line opens the same sheet, the winner in
      bold. A "Stable: …" poll: the same, with the voters in the order they
      voted.
* [ ] **Who voted is kept back with the counts.** The undisclosed poll that
      is still open: a tap on "Results are shown when the poll ends" does
      nothing. A poll with "No votes yet": nothing either. After _End Poll_
      on the undisclosed one, the line opens the sheet with the names.
* [ ] **The sheet follows the poll.** With the sheet open as alice, vote as
      bob from somewhere else: bob appears under his answer without the
      sheet being closed. A long press on the votes line still opens the
      message's sheet, and in Select mode a tap on it selects the message.

## Fixes from the second heavy-use pass — 23 December 2026

`doc/android-notifications.md` "What a sync says notifies", `doc/threads.md`
"A thread is read with a receipt of its own", and the sections of 23
December 2026 in `doc/android-room-screen.md`, `doc/android-rooms.md`,
`doc/android-settings.md`, `doc/pinned-messages.md` and
`doc/media-saving.md`. Where a line says "seen on the emulator", that was
the fixing session's own look on 23 December 2026 — a headless emulator
against the throwaway Synapse — and not the owner's.

* [ ] **Reading a thread clears it.** A room whose only unread messages are
      replies in a thread loses its badge when the thread is opened and
      read to its end, and does not get it back after a restart. Seen on
      the emulator, with the receipt checked on the server.
* [ ] **A reply in a thread is announced with its own words** in
      background-sync mode, while the room's timeline is read and the
      application is in the background. Seen on the emulator.
* [ ] **Mark as read on that notification** clears the thread: the badge
      does not come back. Seen on the emulator, on the server's count.
* [ ] **Nothing is announced twice after a restart.** Kill the application
      and open it: the shade gains nothing for messages already announced.
      Seen on the emulator.
* [ ] **The account label is the display name** — "For Bob Fischer ·" — in
      the first seconds after a start too, not "For @bob:example.org ·".
* [ ] **An invitation is announced**: "Carol Nguyen invited you", with Mark
      as read and no Reply. Seen on the emulator for two accounts.
* [ ] **A new account hears what arrives in its first minute** and still
      nothing of its backlog. Seen on the emulator, fourteen seconds after
      the login.
* [ ] **A new account is offered Set Up Recovery**, and not asked for a
      recovery key it does not have. Seen on the emulator.
* [ ] **An unverified session with other sessions** reads "None of your
      other sessions is verified…". Seen on the emulator.
* [ ] **Sessions calls an unverified session "not verified"**, as Account
      Settings does. Seen on the emulator.
* [ ] **A pinned message that was edited** shows the edit and "(edited)" in
      Pinned Messages. Seen on the emulator.
* [ ] **Back after the process was killed.** In a room, leave the
      application, let the system kill it (or kill it), open it: the room,
      or the thread, is open. Seen on the emulator for a room.
* [ ] **The location map has the pin at its middle**, in a room and in the
      dialog before sending, which shows coordinates and "accurate to N m"
      and no `geo:` text. Seen on the emulator.
* [ ] **The room list keeps its place** after a room is left, and Account
      Settings after one of its sub-pages. Seen on the emulator. After Back
      out of the application and a new launch the list is also still where
      it was, which may or may not be wanted.
* [ ] **Back from a room reached by a link** returns to the room the link
      was in. Seen on the emulator.
* [ ] **Back from a search result** returns to the results, the query still
      there and the list where it was; Back again leaves the search. Seen
      on the emulator.
* [ ] **Forward To** is ordered by recent activity, has a search field, and
      puts the user ID under a name that two rooms share. Seen on the
      emulator.
* [ ] **The offline bar leaves within a few seconds** of the homeserver
      being reachable again. Seen on the emulator, about four seconds.
* [ ] **Save on something already saved** asks "Already Saved", and Save
      Again writes the second copy. The dialog was seen on the emulator;
      Save Again was not pressed.
* [ ] **Room list previews** read "You: …", "carol: …" in a room and no
      name in a direct chat; a sticker reads "Sticker: …". Seen on the
      emulator.
* [ ] **Stickers are not counted** in the viewer's "2 of 5". Not seen.
* [ ] **Old copies of sent files are swept**: nothing in `cache/outgoing`
      older than a day after a start. Seen on the emulator with a planted
      file.
* [ ] **A long press on a mention pill** opens the message's menu. Seen on
      the emulator.
* [ ] **`@carol:example.org` typed by hand** is sent as a mention of carol
      and drawn as her pill. Seen on the emulator, and on the event.
* [ ] **Remove from Room closes the profile sheet.** Not seen.
* [ ] **The account switcher** shows names and pictures. Seen on the
      emulator.
* [ ] **On its side**, a room's bubbles use three quarters of the width.
      Seen on the emulator.
* [ ] **A failed logout** says "Could not log out — the homeserver did not
      answer". Not seen.
* [ ] **24-hour time**: with the system set to 24-hour, the timeline and the
      room list read 23:40 and not 11:40 PM. Seen on the emulator.
* [ ] **A long sender name in the room's search results** is cut short and
      the date stays on one line. Not seen since the fix.

## A thread loads back to its root — 23 December 2026

`doc/threads.md`, "A thread that stopped at its newest few replies". Seen on
the emulator by the fixing session, against the throwaway Synapse, and not
by the owner.

* [ ] **A thread that got replies while it was closed is whole after a
      restart.** Have somebody reply in a thread several times, with an
      edit or a reaction among the replies, while the thread is not open;
      kill the application, open it, open the thread: the root is at the
      top and every reply is under it. Seen on the emulator for two
      threads, of thirteen and of eleven events.
* [ ] **A room still loads its older history as it is scrolled back**, to
      "The conversation starts here", and a timeline opened on a message
      loads in both directions: the same change is under all three.

## A saved file carries its message's date — 23 December 2026

`doc/media-saving.md`, the section of that name. **Nothing here has been seen
on a device or an emulator**: it was built and the core's half is under test,
and whether Android lets a file in Downloads or in a chosen folder be dated
is exactly the part only a device can say. Use a room with pictures that are
at least some days old. The date to look at is the one the system's Files
application shows for the file (list view, or _Info_), and where a gallery
puts it.

* [ ] **Save from a message's menu, to Downloads.** Long press an old
      picture ▸ Save. In Files ▸ Downloads the file is dated the day the
      message was sent, not today.
* [ ] **Save from the viewer.** Open an old picture, press the save glyph:
      the same. And an old video.
* [ ] **A selection from the Media page.** Room Details ▸ Media, long press
      a few, save: each file has its own message's date.
* [ ] **Save All.** The same page with nothing selected: the files are
      spread over the dates of their messages, and a gallery that sorts by
      date shows them among the old pictures rather than as one block of
      today's.
* [ ] **A chosen folder.** Settings ▸ Media ▸ Save Folder ▸ Change to a
      folder under Pictures, then save an old picture: dated as the message
      in Files. If it is dated today, the provider refused the descriptor
      and `adb logcat -s MediaSaver Commune` says so (the core's lines are
      under `Commune`, the application's under `MediaSaver`).
* [ ] **New media saved on its own** is dated when it was sent — minutes
      from now, so the thing to see is that it is not wrong: not in the
      future, not 1970.
* [ ] **A file that is not a picture** — a PDF saved from the Files page —
      is dated as its message.
* [ ] **Saving still works where the date cannot be set**: the file is
      there and whole, dated today, and the toast says "Saved".
* [ ] **Export keys** (Settings ▸ Security) still writes
      `commune-keys.txt` to Downloads, dated today.
* [ ] **A save of a room that an earlier build left half done** carries on
      and finishes; its remaining files are dated today.

## Tables in a message — 23 December 2026

`doc/android-room-screen.md`, "Tables in a message". Built and unit-tested
only: nobody has seen one drawn.

* [ ] **A small table is a grid.** Two columns, a header row and a body
      row: each row on its own line, the columns lined up, lines between
      the cells, the header bold on a faint tint. Not seen.
* [ ] **Formatting inside a cell.** Bold, inline code, a link and a mention
      pill in cells look as they do outside a table; the link opens and the
      pill opens the profile; a long press on either opens the message's
      menu. Not seen.
* [ ] **A wide table scrolls sideways inside its bubble**, the bubble no
      wider than any other, and the timeline still scrolls up and down when
      the finger starts on the table. Not seen.
* [ ] **A long cell wraps** at about 220 dp instead of making one very wide
      column. Not seen.
* [ ] **A caption** is a line in italics above the grid. Not seen.
* [ ] **Rows of different lengths** — what a `colspan` table arrives as —
      are filled up with empty cells, and no text is missing. Not seen.
* [ ] **A table in a quote, in a list item and in your own bubble** keeps
      the quote bar or the marker, and its lines are legible on the own
      bubble's color in both themes. Not seen.

## Fixes from the third pass — 23 December 2026

`~/.cache/commune-android-qa/pass3-report.md` has the findings; each fix is
in its feature's ledger. Everything marked "seen on the emulator" was seen by
the thread that made the change (screenshots `f3_*` in the rig's `shots/`),
on API 36 with the stock storage provider — not by a person, and not on a
phone.

* [ ] **Back after a tap on a reply's quote** returns to where the room was
      being read, and a second Back leaves the room. Seen on the emulator:
      from the newest message (Announcements), from a place scrolled up
      with the target already loaded, and with the target in a focused
      timeline (Dev Chat) — the screen after Back was identical to the one
      before the tap each time.
* [ ] **Back after a pinned message was gone to** returns to where the room
      was. Seen on the emulator.
* [ ] **After a jump, scrolling to the newest message by hand and pressing
      Back** leaves the room rather than scrolling up again. Not seen.
* [ ] **A picture saved to a chosen folder under Pictures is dated as its
      message**, from the message's menu and from the viewer. Seen on the
      emulator (`Pictures/CommuneP3`). Not seen: a video; a folder under
      DCIM, Movies, Music, Documents or Download; Save All into a chosen
      folder; a real phone, where a vendor's storage provider may differ.
* [ ] **A file that is not media saved to a folder under Pictures** is
      saved whole and dated today. Seen on the emulator; `adb logcat -s
      MediaSaver` has one line saying so.
* [ ] **A folder on a card or in a cloud provider**: the file is saved, and
      dated or not as that provider allows. Not seen — the emulator has
      neither.
* [ ] **A chosen folder that was deleted, or whose access was taken back in
      the system's settings**: the file goes to Downloads and the Save
      Folder row turns red. Not seen since the folder is written through
      MediaStore; a folder that was only deleted is now made again by the
      save, and that is not seen either.
* [ ] **A save into Downloads logs no warning about the date.** Seen on the
      emulator.
* [ ] **Change the save folder, press Reset, Save All**: "Saved 0 files ·
      126 already saved", and no `(1)` copies. Seen on the emulator. Not
      seen: going back to a chosen folder after a spell on Downloads.
* [ ] **An invitation in a new login's first minute is announced**, and the
      ones the login found waiting are not. Seen on the emulator: two
      invitations 17 and 31 seconds after a login were announced and two
      older ones were not; a message in the same minute was announced.
* [ ] **An invitation that arrives while the process is dead** is announced
      when it starts again. Seen on the emulator.
* [ ] **Tapping the notification of a thread reply opens the thread**, for
      the account on screen and for another one (after its "Verify This
      Session" page, which is kept). Seen on the emulator with the process
      alive. Not seen: the tap starting the process.
* [ ] **A room notification whose newest message is not a thread reply**
      still opens the room. Not seen after this change.
* [ ] **Settings ▸ Account Settings ▸ Back** is Settings; Account Settings
      from the account switcher ▸ Back is the room list. The first seen on
      the emulator, the second not.
* [ ] **Back in the room list's search** closes the search and clears the
      query, and a query that matches nothing reads "No results". Seen on
      the emulator.
* [ ] **Changing the system's 12/24-hour setting** changes the times in the
      room list and in an open room at once. Seen on the emulator with
      `settings put system time_12_24`, not through the system's own
      settings page.
* [ ] **The viewer opened from Room Details ▸ Media** names the sender by
      display name ("Dave"). Seen on the emulator. Somebody who has left
      the room is still named by localpart; not seen.
* [ ] **The Save Everything and Save New Media dialogs** say "in Settings,
      under Media". The first seen on the emulator.

## The SDK at 0.21.0 — 23 December 2026

The desktop sheet has the same section. Everything below was looked at on
the emulator, over the data the previous build had written for two accounts,
unless it says otherwise; nothing on a phone.

* [ ] **The first start after the update** opens both accounts without
      asking for anything new: room lists, an encrypted room's old messages
      decrypted, alice's session still "Verified" with "Recovery is set up"
      in Account Settings. Seen on the emulator. Not seen on an account of
      real size.
* [ ] **Date dividers are at the device's midnight.** A message of the late
      evening and one of the next morning have a divider between them, and
      two messages of the same local day have none — also when the second
      is past midnight UTC. Seen on the emulator in `America/Phoenix`,
      after it was seen wrong (`doc/sdk-unused.md`). Not seen: a zone
      change while the application runs.
* [ ] **The "N replies" line under a thread's root is there after the
      application was stopped and started**, in a room whose threads were
      never opened here, and counts a new reply at once. Seen on the
      emulator: 11, 16, 11 in the thread test room, 16 → 17 on our own reply, → 18 on
      bob's, and "4 replies" in an encrypted room.
* [ ] **A thread opens and scrolls back to its root** on a cache the
      update emptied. Seen on the emulator, the thread of sixteen.
* [ ] **An event the SDK holds twice is drawn once**, in a room, a thread,
      the pinned list and a focused view, and logcat has "The timeline of …
      holds events twice, hiding the older copies". **Not seen**: five
      restarts with polls, votes and messages arriving as the room opened
      produced no duplicate to hide. The rule is unit-tested.
* [ ] **A message is sent and its echo becomes the message**, with the
      guard in the path: one copy at the end, in a plain and in an
      encrypted room. Seen on the emulator.
* [ ] **Retry on a message that failed** also releases the messages that
      queued up behind it, which wait for it since this SDK. Not seen.
* [ ] **Polls in both forms** draw, take a vote, end and list who voted,
      in a plain and in an encrypted room. Seen on the emulator.
* [ ] **Reactions, an edit and a removal arriving live** change the open
      room. Seen on the emulator.
* [ ] **Search in an encrypted room** finds a message from before the
      update. Seen on the emulator.
* [ ] **Notifications for both accounts** arrive with the application in
      the background, labeled "For alice · …" and "For Bob Fischer · …".
      Seen on the emulator.
* [ ] **A picture sent to an encrypted room**, and the viewer opening it.
      Seen on the emulator.

## A refused reaction or edit — 23 December 2026

`doc/failed-sends.md`, "What has no row is undone and reported". **Not seen**
yet.

* [ ] A reaction the server refuses goes away again with a toast, and a
      message written after it is sent.
* [ ] An edit too large to send goes back to the old text, and _Edit Not
      Saved_ offers _Copy My Text_.
* [ ] A room left stuck by a refused reaction or edit in an earlier version
      sends its waiting messages after the update.
* [ ] A refused message says why after "Not sent", and the line over the
      composer says that the ones after it are waiting, in the room and in a
      thread; _Try Again_ sends them in order.
* [ ] With the connection cut, a message reads "Sending…" or "Waiting to
      send…", never "Not sent", and goes out when it is back.
* [ ] In a room where our own member may not write, the composer is replaced
      by a line that says so, in the room and in a thread, and comes back live
      when the permission does.

## Fixes from the fourth pass — 23 December 2026

None of this has been seen anywhere yet; the core's half is unit-tested where
it can be.

* [ ] **The room list shows an edited message in its new words.** Edit the
      newest message of a room from another client: the row's second line
      changes and its time does not. Restart: the same. No notification for
      the edit.
* [ ] **Removing the newest message** when the one before it was edited shows
      that one, edited words and all. Pin something after it: no change.
* [ ] **A poll in its stable form** (`m.poll.start`) as the newest message
      reads "Poll: " and the question, live and after a restart.
* [ ] **A room with unread threads keeps its badge.** In a room with unread
      messages and unread threads, open it and go back: the badge falls to
      the threads' number and the row stays bold. Restart: the same number.
      Open each thread: the badge goes.
* [ ] **A room without unread threads** loses its badge within a moment of
      being opened, and does not get it back.
* [ ] **Mark as Read in the row's menu** clears the badge of a room with
      unread threads, and it stays away after a restart.
* [ ] **A thread whose newest reply was removed** can be read: open it, and
      the room's badge falls. No 400 in logcat. On the desktop too, where the
      receipt can be checked on the server.
* [ ] **Mark as read on a notification that covered a thread reply and then a
      message of the room** leaves neither unread. The same with two threads,
      and with Reply in place of Mark as read.
* [ ] **A picture, a video, an audio file and a file with a formatted
      caption** draw it bold, with links, in a room and in a thread. One
      without a caption draws as before.
* [ ] **Changing the time zone while a room is open**, and while it is not,
      moves the day dividers with the times. In the ordinary case there is one
      divider per day and the list does not jump as messages arrive.
* [ ] **A notification follows its message.** With two unread messages in a
      room, edit the newer from another client: the notification says the new
      words, without a sound. Remove it: "2 new messages" or what the count
      is. Then a new message: its words, with a sound.

## Hiding removed messages — `doc/removed-messages.md` — 28 December 2026

Seen on the emulator against the local homeserver, in one room that is not
encrypted: the switch on the page; turned off, the five placeholders gone
when the room was opened again; a message removed while the room was open
leaving nothing; turned on, all of them back. Not seen: the room changing
under a switch flipped while it is on screen (the page covers it), a thread,
the pinned messages, a restart, and a telephone.

* [ ] **Account Settings ▸ Privacy ▸ Show Removed Messages** is there under
      Show Link Previews, turned on.
* [ ] **Turned off, "Message removed" is gone** from the room the settings
      were opened from, without leaving and coming back, and the messages
      around it close up.
* [ ] **A message removed while the room is open** leaves nothing.
* [ ] **Still off after the application is closed and opened.**
* [ ] **Turned on, the rows are back**, with their reasons.
* [ ] **A thread and the pinned messages** follow the same switch.
