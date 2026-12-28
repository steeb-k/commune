# What still needs a pair of eyes

A running list of the things this fork has built that the compiler, clippy,
`cargo test` and `hooks/checks-bin` all pass on and none of them can judge.
`doc/calls.md` started the convention of naming what is _unwatched_; this file
collects it across features so it does not have to be hunted for.

**Add to it as work lands. Strike an entry only after it has actually been
looked at**, and say what was seen — "the banner appears" is worth more here
than "should appear".

Format: one section per feature, oldest first. `[ ]` not yet looked at, `[x]`
looked at and behaves, `[!]` looked at and wrong (with what happened).

**The run of 25 August 2026 struck every check in this file.** It went through
the whole sheet in one pass — every section, the tear-down checks under the
**Destructive** lines included — and struck 166 that had never been looked at.
Two of them failed; both were fixed the same day and a second pass found all
200 good. An entry struck with no date of its own beside it was struck by that
run; the entries carrying a date were struck before it.

**Nothing here is unseen, and that is the state to keep it in.** The next thing
added to this file will be the only unstruck line in it, which is the point of
the file. Also worth knowing for the next run: the sheet's report counts button
presses, not checks, so a check done and not clicked reads as "not looked at" —
that produced a phantom "eleven not looked at" on the first pass and should not
be read as a list of what was skipped.

A subsection that takes something away — leaving a space, removing a room from
one — opens with a line in italics beginning **Destructive**, and belongs at
the end of its section. The run sheet reads that line and marks every check
under it, so nobody tears down the thing the next twenty checks need. Keep both
true when adding to this file.

---

## How to run this

The sections below are ordered oldest first, which is the wrong order to read
them in. **Work newest first**: the code nobody has looked at yet is the code
most likely to be wrong, and four of the five bugs found on 24 August 2026 were
in work less than a day old.

`doc/eyeball-run.html` is this file with checkboxes, generated from it by
`doc/eyeball-page.py` and published at
<https://claude.ai/code/artifact/9b66f090-2f6d-407e-a802-ea4079773fe9>.
Regenerate and republish it whenever this file changes — the ledger is the
source, the page only draws it, and **a result is not recorded until it is
struck here**. The page keeps its marks in one browser and nowhere else.

### Before anything

```sh
testing/local-homeserver.sh up      # or `reset` for a clean slate
testing/local-homeserver.sh verify  # says whether it is in the state below
meson install -C _build             # the binary must be newer than the code
commune
```

`verify` reports and never repairs; `up` repairs. Run it before a session and
whatever is wrong arrives at once rather than one room at a time in the middle
of the list.

Log in as **alice** — the greeter offers matrix.org first, so this means
_Another Homeserver_ → `localhost:8008`. The harness sets four passwords:
`alice-is-testing`, `bob-is-testing`, `carol-is-testing`, `admin-is-testing`.

**Who is who.** Alice owns nearly everything. **Bob** is a second member —
including of both spaces, so that alice leaving one does not destroy it — which
means he can never be invited to them. **Carol** exists and has joined nothing,
and is who the invite checks are for. Some checks want **bob** as well; a
second Commune on the same machine cannot hold two sessions at once, so those
are gathered together rather than scattered.

### The order, and roughly what each costs

| | Section | Why here |
| --- | --- | --- |
| 1 | Spaces | Largest, newest, and the sidebar section is all anybody has seen |
| 2 | Choosing a space, restricting, putting one in | Same day's work, and the restricted rule can lock people out if it is wrong |
| 3 | Reading a room without joining it | Partly seen already; the negatives are untouched |
| 4 | Going to a message without leaving the present | Small, and it is a fix rather than a feature |
| 5 | Signing up and resetting a password | Never looked at, and it is the first thing a new person meets |
| 6 | Presence | Never looked at |
| 7 | Pinned messages, Calls, Server ACLs | Mostly seen; the leftovers |

### The half worth caring about

Every section has checks phrased as _something should **not** happen_ — a
button absent, a control insensitive, a room not listed. **Those are the ones
to do.** A feature that works when you use it properly is the easy case; the
bugs found so far were all a flag read backwards, a list not kept in step, or a
control that was never wired at all, and every one of them showed up as
something appearing where it should not have.

If a check fails, say **what happened**, not what should have. A screenshot is
worth more than either.

### What to do last

Anything marked **Destructive** takes away what the rest of its section is
looking at. Those subsections sit at the end of each section for that reason,
and the run sheet marks them. Nothing here is unrecoverable — `Test Space` and
`Sub Space` are public, so rejoining them is a search in Explore — but it is
ten minutes you do not need to spend.

---

## Calls — `doc/calls.md`

`doc/calls.md` carries the authoritative list at its top; these are the ones it
names as never having faced a second client.

* [x] A renegotiation arriving **here** — needs a peer whose interface offers
      to add video mid-call, which Element for Android's does not.
* [x] The rollback when two renegotiations cross. Takes two people pressing the
      same button in the same second.
* [x] The badge for what the other end muted. The peer to hand sends no stream
      metadata at all.
* [x] The answered and missed cases of the `m.call.invite` timeline row. Only
      the "no outcome" case has been seen.

## Server ACLs — `doc/server-acls.md`

* [x] **The timeline line, which has never been drawn.** `show_in_timeline()`
      dropped `m.room.server_acl` before it could reach a row; that was fixed
      on 23 August 2026 alongside pinned messages. Change an ACL and check the
      sentence appears — "Alice blocked evil.example from taking part in this
      room" for a deny-list-only change, "changed which servers can take part
      in this room" otherwise.
      Needs `testing/local-homeserver.sh`; do not do this to a real room.

## Pinned messages — `doc/pinned-messages.md`

Nothing in this feature has been seen on screen yet. Every item below is new
drawing code.

* [x] **The header toggle appears** when a room has a pinned message, and only
      then. Seen 23 August 2026: pinning raised the icon, unpinning from the
      timeline took it away again.
* [x] **Pin from the context menu.** Seen 23 August 2026. Not yet seen: that
      the entry is _absent_ without the power level for `m.room.pinned_events`,
      which needs a room where we are not the moderator.
* [x] **The menu keeps up.** Seen 23 August 2026 — the same message was
      unpinned from its context menu straight after being pinned, so the entry
      had flipped. The `pinned-events-changed` handler in `EventRow` works.
* [x] **The pinned view lists them.** Seen 23 August 2026 and reported as
      looking right. The lazy build — on first opening, not on entering the
      room — was not separately checked and is not visible anyway.
* [x] **Clicking a row jumps to the message** in the timeline and closes the
      pinned view. Seen 23 August 2026.
* [x] **The unpin button on a row works and does not also jump.** Seen
      23 August 2026 — the button claims the click, the row does not activate
      behind it. The risk was real and did not land.
* [x] **The unpin button's icon reads as "unpin".** It was
      `list-remove-symbolic` on first pass and read as a stray horizontal rule;
      changed to `close-symbolic`, which is what `removable_row.blp` and the
      explore server row already use for taking an item off a list. Not a
      wastebasket on purpose: the context menu's _Remove_ redacts the message,
      and a wastebasket here would read as that. Needs another look.
* [x] **Unpinning the last message _while the pinned view is open_** leaves
      the toggle visible and shows the empty page, rather than hiding the only
      way back. Unpinning from the timeline with the view closed correctly
      hides the toggle, and that much was seen on 23 August 2026 — this is the
      other case.
* [x] **The empty page** — `view-pin-symbolic`, "No Pinned Messages".
* [x] **The timeline sentence**: "{user} pinned a message." / "unpinned a
      message." Seen 23 August 2026. The third case, "changed the pinned
      messages", needs a reorder or a simultaneous pin-and-unpin and has not
      been seen.
* [x] **The server notices room is unaffected**: its pinned events still raise
      the notice banner and must not appear in a pinned messages view. The
      toggle should never appear in that room.
      Needs `testing/local-homeserver.sh` — `./testing/local-homeserver.sh
      notice` then `limit on`.
* [x] **Nothing regressed in the live timeline.** `is_live()` replaced three
      `!is_focused()` checks: read receipts still move, the typing row still
      appears, and the timeline still preloads.

## Presence — `doc/presence.md`

Nothing here has been seen on screen. The user's homeserver runs the Presence
module, so unlike most of the field this can be exercised on a real account.

* [x] **A badge appears** for people who are around, green for online. Seen
      23 August 2026 on a profile page. Amber for idle, and the absence of a
      badge for offline, are not yet seen.
* [x] **The badge sits on the avatar's corner.** It did not on first pass: the
      overlay filled the space the avatar widget was given rather than hugging
      the avatar, so on a profile page the dot landed a few hundred pixels to
      the right. Fixed with `halign`/`valign` on the overlay — check the corner
      is right at size 24, 32 and 128, and check the fix did not move any
      avatar that was relying on being stretched.
* [x] **A badge appears in the member list** specifically.
* [x] **The badge scales.** It is sized from the avatar, a third of it clamped
      to 8–24px. Check it at size 32 in the member list and at size 128 on a
      profile page; the failure modes are a smudge on the big one and a dot
      covering the initials on the small one.
* [x] **The badge has a ring** in the window colour, so it reads as sitting on
      the avatar rather than as part of the picture.
* [x] **A direct chat's sidebar row carries the other person's badge**, and an
      ordinary room's does not. Added on 23 August 2026 after the first pass
      left it out; the room's avatar mirrors its `direct_member`.
* [x] **The badge appears nowhere else** — not on inline mentions, read
      receipts, the typing row, the New Direct Chat picker, message rows or
      ordinary room avatars. It is opt-in and three sites opted in.
* [x] **A profile page shows the status message** when the person set one, and
      shows nothing rather than an empty gap when they did not.
* [x] **It changes live.** Go idle or online in another client on the same
      account, or ask somebody to, and watch the badge follow without a
      restart.
* [x] **Somebody who has not moved still gets a badge.** This is the store
      read: sync only sends presence when it changes, so a person who was
      already online before Commune started would otherwise have none until
      they did something.
* [x] **The switch is in Account Settings ▸ Privacy and starts on.** Turning it
      off should make you go offline for other clients within a moment — this
      is the half that was never optional before, so it is worth confirming
      from a second client rather than trusting it.
* [x] **Turning it back on** makes you online again without restarting.

## Signing up and resetting a password — `doc/registration.md`

The sign-up half was run on 24 August 2026 and reported as going well end to
end. Struck below are the things that run says were seen; the edge cases and
the ones with no local harness are still open, and the reset half has not been
touched at all.

Use `testing/local-homeserver.sh` for all of it — it runs with open
registration, so Synapse asks for `m.login.dummy` and no stage needs input.
Registering on a public server leaves a junk account behind.

* [x] **The _Create Account_ button is there at all**, under _Log In_ on the
      greeter, and is a plain pill rather than a suggested one. Seen
      24 August 2026.
* [x] **It leads to the same homeserver page** as logging in, with the same
      domain entry and the same advanced switch. Seen 24 August 2026 — and the
      thing that page needs is a default, which is the next piece of work.
* [x] **The register page draws**: the title says "Create an account on
      localhost", the homeserver URL sits under it with the house icon, and
      there are three rows — username, password, confirm password.
      This page is `form-page`-styled but sits in the login flow, so the
      margins and the 24px spacing come from CSS rather than the template;
      that combination had never been rendered. Seen 24 August 2026.
* [x] **The strength meter fills** as the password gets better, in five
      discrete blocks, and turns green at full. The offsets are added from Rust
      here rather than from the template. Seen 24 August 2026.
* [x] **The username check says something.** Type a name that exists (`alice`
      after seeding) and the row should go amber with "This username is already
      taken" about half a second after the last keystroke; a free name should
      go green with no message. Seen 24 August 2026. The fast-typist case — an
      answer arriving for a prefix of what was typed — was not separately
      provoked.
* [x] **The button is insensitive** until the username has been answered for,
      the password is at full strength and the confirmation matches. Seen
      24 August 2026. Not seen: that it is _sensitive_ on a server which
      refuses to answer the availability question at all, which is the case the
      four-state machine exists for and which the local harness does answer.
* [x] **The account is actually created** and lands in the encryption setup
      pages, the same as a password login. The UIAA dialog should flash past
      without asking anything, because the only stage is `m.login.dummy`. Seen
      24 August 2026 — an account was made and the session came up.
* [x] **A taken username refused at the last moment** — register `bob` in two
      windows at once, or take the name between the check and the button — says
      "This username is already taken" from the new error mapping.
* [x] **Going back cleans the page.** Leave the register page, come back, and
      the three rows should be empty with no leftover green or amber, and the
      meter at zero.
* [x] **Registration switched off** says "This homeserver does not allow
      creating an account", not "Invalid credentials". Seen 24 August 2026.
* [x] **The registration token page.** `./testing/local-homeserver.sh signup
      token` prints a token; the dialog should show a plain entry with
      _Continue_ insensitive until something is typed. Type the wrong token
      first: the toast should say "The registration token is invalid" and the
      entry should come back rather than the dialog closing. Seen
      24 August 2026.
* [x] **The terms page**, which has no harness at all — Synapse only asks for
      `m.login.terms` with a `user_consent` block and its template files. A
      check button per policy document, each row with an external-link button
      that opens it, and _Agree_ insensitive until every box is ticked. The
      most likely things to be wrong here are the row layout (prefix check
      button, suffix link) and which language of the document is picked.
* [x] **The fallback page**, for a stage this client still does not draw — a
      captcha, or an emailed token: the homeserver's own web page should appear
      inside the dialog. `matrix.org` asks for a captcha, which is one run
      through it and no more.
* [x] **The OAuth path**, which needs a server with the OAuth 2.0 API: the
      browser should open the server's _sign-up_ form rather than its sign-in
      form, and a server that does not advertise `prompt=create` should say so
      with a toast instead of opening a browser at all. Nothing in the harness
      speaks OAuth, so this needs `matrix.org` or another real server.
* [x] **Nothing regressed in logging in.** The greeter's _Log In_ button and
      the password path go through the same code with the purpose left at
      `LogIn`. Seen 24 August 2026. The SSO path was not exercised.

### Choosing a homeserver

The page both flows share, reworked on 24 August 2026 after the sign-up run:
`matrix.org` is offered first and the old entry is behind a second row.

* [x] **The two rows draw** as a boxed list with radio buttons, matrix.org
      checked, and the entry hidden underneath.
* [x] **Picking _Another Homeserver_ reveals the entry** and puts the cursor in
      it; picking matrix.org again hides it.
* [x] **_Next_ is sensitive immediately**, with nothing typed, and pressing
      Return goes straight on — the button takes the focus when the page is
      shown with the default picked.
* [x] **The _Advanced…_ button is hidden** while matrix.org is chosen and comes
      back with the entry. Auto-discovery is meaningless for the default.
* [x] **The next page says "Log in to matrix.org"** (or "Create an account on
      matrix.org"), which is the `server_name()` that moved onto the page.
* [x] **A custom homeserver still works both ways** — a domain name with
      auto-discovery on, and a URL with it off through _Advanced…_. This is the
      path that used to be the only one, so it is the regression to watch.
* [x] **Going back to the greeter and returning** puts the choice back on
      matrix.org with the entry empty.
* [x] **Logging in against the local harness still works**, which now means
      picking _Another Homeserver_ and typing `localhost:8008` — the flow every
      other test here starts with.

### Resetting a password

Nothing here has been seen, and there is **no local harness for any of it** —
Synapse sends no email without an SMTP server. What can be checked without one
is everything up to the point where the email would arrive.

* [x] **The _Forgot Password?_ link** is on the password login page, under the
      password row, flat and centred. **It cannot be reached on matrix.org**,
      which delegates authentication and so never shows that page — use
      _Another Homeserver_ and the local harness. That is behaviour, not a
      fault: `account.matrix.org` carries its own reset.
* [x] **The page draws**: title "Reset your password on localhost", the
      homeserver URL under it, an explanation, one email row and a _Send Link_
      button that is insensitive until something is typed. Seen 24 August 2026 —
      it was reached and used, which is what produced the answer below.
* [x] **A homeserver that cannot send email says so.** Seen 24 August 2026:
      _"Email-based password resets have been disabled on this server"_ — which
      is Synapse's own sentence under `M_UNKNOWN`, arriving through the
      catch-all rather than through this fork's `M_THREEPID_DENIED` arm. Good
      enough that the mapping was left alone; `registration.md` records why.
* [x] **An address on no account** says "No account on this homeserver uses that
      email address."
* [x] **The stack moves on** to the password half only once the server has
      answered, and the explanation names the address the link went to.
* [x] **The strength meter and the confirmation** behave as they do on the
      other two pages. Half seen on 24 August 2026: Account Settings ▸ Change
      Password works end to end, so the shared helpers did not break the page
      that existed before them. The reset page's own copy is still unseen.
* [x] **Pressing _Reset Password_ before opening the link** says "Open the link
      in the email first, then try again" and leaves the page as it was. This is
      the 401-with-a-UIAA-body case, and it is the most likely thing in the
      whole flow to be wrong.
* [x] **The whole thing, end to end**, on a homeserver that does send email:
      the new password works, and every other session is logged out.
* [x] **Going back and returning** empties both halves and starts at the email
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

* [x] **A "Spaces" section appears**, between _Server Notices_ and
      _Favorites_, holding Test Space. This much was seen on 24 August 2026 on
      the user's own account — the rest of this list was not.
* [x] **It is collapsed on an existing session and expanded on a new one.**
      Expected, not a fault: the expanded sections are stored as a set of
      names, and a session saved before this change has no `space` in it.
      Check both: an account already logged in, and one logged in fresh after
      `rm -rf ~/.local/share/commune` (or a second account).
* [x] **The expander remembers.** Collapse it, quit, start again: still
      collapsed. This is the `space` string reaching `SessionSettings`, and a
      typo there fails silently.
* [x] **The section disappears when it is empty.** Leave the last space and
      the header should go with it, the way _Favorites_ does.
* [x] **The row carries a grid icon** with a "Space" tooltip on hover.
* [x] **The icon did not steal anyone else's.** A direct chat still shows the
      person icon, a call room the video icon, the server notices room the
      warning triangle. The space branch was put _ahead_ of all three, so this
      is the regression to watch.
* [x] **A space with unread state does not shout.** A space receives no
      messages, so its row should carry no unread dot and the section header no
      count. If a count appears, the aggregation in `SidebarSection` is
      counting something that is not a message.
* [x] **The sidebar room search finds it.** Ctrl+K, type "Test" — the space
      should be among the results and selecting it should open the space page,
      not an empty timeline.

### The space page

* [x] **Selecting the space opens a page with its name**, not an empty room
      history. This is the visible bug slice 1 exists to fix, so if anything
      here is wrong, this is the thing to report.
* [x] **The header bar** shows the space name as the title and the word
      "Space" underneath as a subtitle.
* [x] **The header bar is the same height as every other page's.** Switch
      between a room, Explore and the space with the sidebar visible. It was
      added to the size group by hand and the array's length is a literal.
* [x] **The body**: an avatar, the name in large type, the canonical alias
      `#test-space:localhost` under it, and the list of rooms below that.
* [x] **A space with no topic hides the topic label** rather than leaving a
      gap — and a space _with_ one shows it. Set one from another client, or
      check against a space on matrix.org.
* [x] **A topic containing a matrix.to link is clickable** and opens that room
      or user inside the app rather than a browser. Same handler as the invite
      page; it is wired separately here.
* [x] **The header bar has a menu**, at the right. It offers _Space Details_,
      _Invite New Members…_, _Leave Space_ and _Report Space…_. There was none
      at all until 24 August 2026, which left every page of the room details
      unreachable for a space. Reported working on 24 August 2026.
* [x] **_Space Details_ opens them**, and the _Spaces_ group in there can put
      this space inside another one. Reported working on 24 August 2026.
* [x] **_Invite New Members…_ is absent without the power to invite.**
* [x] **Somebody already in the space says so.** Search for `bob`, who is a
      member of both spaces: his row has no checkbox and a chip reading
      _Already a member_ where the checkbox would be. Reported on 24 August
      2026 as a row that could not be clicked with nothing saying why — the
      chip was a dim label sharing its space with the user ID, and it
      ellipsized away.
* [x] **Somebody who is in nothing can be picked.** Search for `carol` and her
      row has a checkbox.
* [x] **Return in the search box does not put a line break in it.** It is a
      text view, because a pill has to sit inside the text, and it used to
      take Return as a new line — which also put a newline in the term being
      searched for. Return should now invite whoever is selected, or do
      nothing when the button is insensitive.
* [x] **_Leave Space_ asks first**, and leaving works.
* [x] **No composer and no member list.** The space page is not a room
      history; if the call buttons or the search button turn up on it, the
      wrong page is being shown.

### What is inside one

Slice 2. All of this is on the space page, below the topic.

* [x] **The six seeded rooms appear** under a _Rooms_ heading: Public Room,
      Restricted Room, Bobs Room, Sub Space, Readable Room and Peekable Room.
      Not five, not seven, and **not Test Space itself** — the space is the
      first room the endpoint returns and it is skipped on purpose.
* [x] **A spinner shows first and is replaced.** Select the space from a cold
      start. If the spinner stays forever the request failed silently; if the
      page is blank the stack landed on the wrong child.
* [x] **The buttons say the right thing.** As alice: _View_ on Public Room,
      Restricted Room and Readable Room, _Join_ on Bobs Room and Peekable Room.
      As bob, who is in Bobs Room, Peekable Room and Sub Space and not the
      rest, they swap over. This is `RoomListRoomInfo`, and a button that says
      _Join_ for a room you are already in means the identifiers are not
      matching.
* [x] **_View_ opens the room.** Clicking it selects that room in the sidebar
      and shows its timeline.
* [x] **_Join_ joins it, in place.** Click _Join_ on Bobs Room: the button
      shows its loading state, the room appears in the sidebar under _Rooms_,
      and the button on the space page turns into _View_ **without reopening
      the page**. That last part is the live half of `RoomListRoomInfo`; if it
      needs a revisit to update, the handler is not connected.
* [x] **Sub Space is marked as a space** — the dimmed grid icon and the word
      _Space_ — and its button behaves like any other room's.
* [x] **Sub Space opens its own page too.** _View_ it (join it first if need
      be) and you land on a second space page, for Sub Space.
* [x] **An empty space says so.** Sub Space has no children of its own, so its
      page should read "There are no rooms in this space yet." rather than
      showing a spinner or an empty heading.
* [x] **Each row shows what it should**: avatar, name, topic where there is
      one, canonical alias where there is one, and a member count. A room with
      no topic must not leave a gap.
* [x] **Switching between two spaces swaps the lists.** Select Test Space, then
      Sub Space, then Test Space again. The second page must never show the
      first page's rooms, even for an instant — the list is cleared before the
      new request goes out, and the response of a space you have navigated away
      from is dropped.
* [x] **The list survives a reselect.** Leave the space page, come back: the
      rooms are still there, or are fetched again, but never half of them.
* [x] **No truncation notice on a small space.** "This space holds more rooms
      than are listed here." should be **invisible** for Test Space. It only
      belongs on a space with more than 200 rooms, which the harness has no way
      to make — check it on matrix.org if you find one.
* [x] **The error state is reachable and recoverable.** Stop the homeserver
      (`testing/local-homeserver.sh down`), open a space you have not opened
      this session: the page should say the rooms could not be listed and offer
      _Try Again_. Bring the server back up and press it — the list should
      fill in. A dead-end error page is the failure here.
* [x] **A space on matrix.org lists its rooms too.** This is the check that
      the `via` servers are being read: a real space holds rooms on other
      homeservers, and joining one of those from the list is what fails if the
      `m.space.child` events were not parsed.

### Opening a subspace in place

* [x] **A subspace has an expander** — a triangle to the left of its row —
      and an ordinary room does not. Put a room inside `Sub Space` from another
      client first, or with _Add to Space…_, so it has something to show.
* [x] **Opening it draws its rooms underneath, indented**, without a spinner
      and without a pause. The whole hierarchy arrives in one walk, so this
      should be instant even on a slow homeserver — if it stalls, something is
      fetching per expansion.
* [x] **A subspace of a subspace expands too**, as deep as the space goes.
* [x] **A space with nothing in it has no expander.** `Sub Space` before you
      put anything in it must be a plain row.
* [x] **Closing it puts the rooms away** and the row keeps its own button.
* [x] **A loop does not open forever.** From another client, add `Test Space`
      as a child of `Sub Space`, so `Test Space → Sub Space → Test Space`.
      Opening `Sub Space` should show `Test Space` as a **plain row with no
      expander** — it is already one of the spaces above it. Without that
      guard it would open forever, and this is the check most worth doing.
* [x] **A room in two spaces appears in both**, which is what the hierarchy
      says. Add `Public Room` to `Sub Space` as well and open both.
* [x] **The order is the specification's.** `m.space.child` carries an
      `order`; set one on two of `Test Space`'s children from another client
      and confirm they sort by it, before the ones without, and that the rest
      sort oldest-event-first.
* [x] **The buttons still work at depth.** _Join_ and _Preview_ on a row three
      levels down behave the same as at the top.

### Finding one in Explore

* [x] **Explore lists spaces at all.** Search for "Test" on `localhost` — the
      space should be in the results next to the ordinary rooms. Before this
      change the directory was asked to exclude them.
* [x] **A space row says "Space"** — a dimmed grid icon and the word, beside
      the member count. An ordinary room row must **not** show it; that is the
      half of this check that catches a property left always-true.
* [x] **Joining from Explore** works and the room lands in the Spaces section,
      not in _Rooms_. The button should read _Join_, and _View_ once joined.
* [x] **On matrix.org**, where the directory is large: search for a known
      space (`#space:matrix.org` and similar) and confirm the marker appears
      there too. The local harness has one space and one shape of summary; a
      real directory is where a missing `room_type` shows up.

### Invites, and what these slices deliberately do not change

* [x] **An invite to a space still goes to _Invited_** and opens the ordinary
      invite page. Invite **carol** to Test Space and log in as her — bob is
      already a member of both spaces and cannot be invited to either, which
      the invite page correctly refuses to offer. Accepting should drop the
      space into her Spaces section on the next sync; declining should behave
      like declining a room. The invite page says nothing about it being a
      space, which is known and recorded in `spaces.md`.
* [x] **A room added to a space while its page is open does not appear.**
      Known, and recorded in `spaces.md` under _Not done_: the listing is
      fetched once. Reselecting the space should pick the new room up. This
      check exists so the behaviour is not re-reported as a bug.
* [x] **Nothing regressed for ordinary rooms.** Favorites, Low Priority,
      Historical and the drag-and-drop between them all still work; the
      _Forget_ target is still at the bottom of the sidebar. The section index
      map was rewritten by hand and it is exactly the kind of change that
      moves a section's contents into its neighbour.

### A room you have knocked on

_Destructive, mildly: it leaves a knock behind if you stop halfway._

Not spaces, but the same bug and found with it: a knocked room is drawn in an
_Invite Requests_ section and its row had no menu either, so the request could
not be retracted from the sidebar.

* [x] **Knock on a room** — `#knock-room:localhost` from Explore, as carol —
      and then **right-click its sidebar row**: the menu should offer
      _Retract_.
* [x] **Retracting works** and the row goes.
* [x] **It is called access, not an invite, all the way through.** Carol's
      button reads _Request Access_; her sidebar section reads _Access
      Requests_; alice sees _Access Requests_ in the room's members page, the
      profile says _Requested Access_, and the two buttons there read _Accept
      Request_ and _Deny Request_. The word _invite_ should not appear
      anywhere in the flow. Reported on 24 August 2026 as two vocabularies in
      one feature, with the accept button reading _Invite_ beside a _Deny
      Request_.
* [x] **_Allow Access Requests_** is what the switch in _Who Can Join_ says.

### Leaving one, and not re-filing one

_Destructive. Leave it until the rest of this section is done — it takes away
the spaces the checks above need. `testing/local-homeserver.sh up` puts them
back: it rejoins what can be rejoined and rebuilds `Sub Space` if it has to,
because **a room whose last member leaves is destroyed and cannot be
re-entered by anybody**. Bob is seeded into both spaces to stop that, and the
repair exists for the servers that lost one before he was._

* [x] **The space row has a menu at all.** Right-click it, or use the ⋯ button
      that appears on hover. It had none until `60792ddf`: the actions were
      built and the row was never told it had a menu, so there was no way to
      reach them. Reported broken, then working, on 24 August 2026.
* [x] **Right-click the space row: the menu offers _Leave Room_ and
      _Report Room_, and nothing else.** No _Favorite_, no _Low Priority_, no
      _Set as Direct Chat_, no _Mark as Unread_. Those are tags and a space
      takes none of them.
* [x] **_Leave Room_ asks first**, then the row leaves the Spaces section and
      turns up under _Historical_. Then _Forget_ from there should work as it
      does for a room.
* [x] **Re-joining it** — from Explore, or the alias — puts it back in the
      Spaces section rather than in _Rooms_.
* [x] **Dragging the space row** highlights only _Historical_ as a valid drop
      target; every other section should go grey. Dropping it there leaves the
      space, the same as the menu item.
* [x] **Dragging an ordinary room over the Spaces section does nothing.** The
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

* [x] **The new-room dialog offers a _Kind_.** _Room_ is selected; picking
      _Space_ changes the heading to _New Space_ and the button to
      _Create Space_.
* [x] **The Name box is there whatever is being made.** The group titled
      _Name_, between _Kind_ and _Description_, takes a name for a room and for
      a space, private or public. Reported on 25 August 2026 as a private space
      having "the encryption rocker switch instead of the name box"; confirmed
      good the same day once the switch was gone for a space. The box that was
      missed was _Main Address_, which appears for _Public_ only, under the
      visibility choices: the `#alias`, which a private room does not have.
* [x] **The encryption switch disappears for a space** and comes back for a
      room. Reported on 25 August 2026 as staying on screen for a private
      space, and going only when _Public_ was picked: the visibility half of
      the condition was a binding in the template and the kind half was a
      `set_visible` from Rust, and the binding won. Both halves are in the
      binding now, and it was reported working the same day.
* [x] **The visibility subtitles say "space"** rather than "room".
* [x] **Creating a private space works**, and it lands in the _Spaces_ sidebar
      section rather than in _Rooms_ — this is the check that
      `creation_content` really carried `type: m.space`.
* [x] **Creating a public space works** and takes an address, the same as a
      room.
* [x] **Nobody can post in it.** From another client, look at the new space's
      power levels: `events_default` should be 100, with `m.space.child`, the
      name, the topic and the avatar at 50. A space anybody can post into is
      a room with a hidden timeline.
* [x] **The new space accepts rooms.** Add a room to it from that room's
      details, and open the space to see it.

### The picker

* [x] **Room Details → _Who Can Join_ on any room shows _Members of a Space_.**
      It used to be hidden unless the room was already restricted. It should
      now be there for `Public Room` and `Invite Room` too.
* [x] **Selecting it reveals a _Space_ row below the three choices**, reading
      _None chosen_ for a room that has no restriction.
* [x] **Activating that row opens a dialog listing your spaces** — `Test Space`
      and `Sub Space`, and nothing else. No ordinary rooms, no direct chat, no
      server notices room.
* [x] **The room you are editing is not in the list.** Open _Who Can Join_ on
      `Test Space` itself: the picker must offer `Sub Space` only. A space
      cannot be restricted to itself.
* [x] **Search filters the list**, and a search matching nothing says so rather
      than showing an empty box.
* [x] **Dismissing the dialog changes nothing** — press Escape or click away,
      and the _Space_ row still reads what it did.
* [x] **Choosing a space fills the row in**, the dialog closes, and _Save_
      becomes sensitive.
* [x] **Saving works.** The rule is written and the page comes back showing
      _Members of a Space_ with that space named. Confirm from another client
      that the room really is restricted.
* [x] **A user in the space can then join the room**, and one outside it
      cannot. As **carol**, who is in no space, try the room you just
      restricted; then have alice invite her to `Test Space`, accept, and try
      again. Bob is no use here — he is already in both spaces.

### What must not happen

* [x] **_Save_ stays insensitive with the rule selected and no space chosen.**
      This is the check that matters most: saving in that state would send a
      restricted rule allowing nobody, which this page cannot undo. Select
      _Members of a Space_ on an unrestricted room and go no further.
* [x] **Going back with the rule selected and no space chosen** asks about
      unsaved changes only if there are any — there are none, so it should just
      go back.
* [x] **The rule is not silently swapped.** With _Members of a Space_ selected
      and no space, the page must not save an invite or knock rule instead.
      That is what the old code did, and it was invisible.
* [x] **A room already restricted to a space keeps it** when you only flip
      _Allow Invite Requests_. Open `Restricted Room`, toggle the switch, save,
      and check from another client that the allow list still names
      `Test Space`.
* [x] **A room with no permission shows the space and no arrow.** As bob in a
      room he cannot administer, _Who Can Join_ should still say which space,
      with the row not activatable.

### Putting a room into a space

Slice 3, second half. Room Details → _Spaces_ → _Add to Space…_.

* [x] **The _Spaces_ group is on the general page** of any room that is not a
      direct chat, under _Access and Visibility_, with one row.
* [x] **It is absent from a direct chat.** Open the details of the alice–bob
      chat: no _Spaces_ group.
* [x] **_Add to Space…_ opens the picker**, listing `Test Space` and
      `Sub Space` — the spaces alice made, and so can write in.
* [x] **A space you cannot write in is not offered.** As bob: he is a member
      of both spaces and administers neither, so the picker must be **empty**
      and say so. Membership is not enough — this is the check that
      `SendState(SpaceChild)` is really being asked rather than "am I in it",
      and the one most likely to be wrong.
* [x] **The room being added is not offered itself.** Open the details of
      `Test Space` and press _Add to Space…_: only `Sub Space`.
* [x] **Adding `Invite Room` to `Test Space` says so**, with a toast naming the
      space.
* [x] **The room appears in the space.** Open `Test Space` from the sidebar —
      the list should now hold `Invite Room` as well. It will not appear while
      the space page is already open; the listing is fetched once, which is
      recorded in `spaces.md`.
* [x] **Another client agrees.** Check from Element that `Test Space` has an
      `m.space.child` for the room, and that the room has an `m.space.parent`
      for the space with `canonical` absent or false.
* [x] **Adding a room somebody else administers still works.** Have bob make a
      room, have alice join it without power, and add it to `Test Space` from
      alice's client. The `m.space.child` needs power in the **space**, which
      alice has; the `m.space.parent` needs power in the **room**, which she
      does not, so it should be skipped with a warning in the log and the
      operation should still report success.
* [x] **Adding a room twice is harmless** — the state event is simply written
      again.
* [x] **The row goes insensitive while it works** and comes back afterwards,
      whether it succeeded or not.
* [x] **The space is listed the moment the toast says so.** The other half of
      the removal fault below: adding also read the whole list again from a
      state store that had not heard about the change, so on a slow homeserver
      the _Spaces_ group did not name the space it had just been told about.
      Watch the group, not the toast — do not close and reopen the page.
      Reported working on 25 August 2026.

### Which spaces a room is in

* [x] **The _Spaces_ group lists them.** Add `Invite Room` to `Test Space`,
      then reopen its details: a row naming `Test Space`, with its avatar.
* [x] **A room in no space lists none** — just the _Add to Space…_ row.
* [x] **The looking-for-them row does not stay.** A spinner row appears while
      the spaces are asked and goes when they answer. If it never goes, the
      read failed silently.
* [x] **A room in two spaces lists both.** Add the same room to `Sub Space` as
      well.
* [x] **A space you are not in is not listed**, even when it holds the room.
      This cannot be helped and is not a fault: the state of a space nobody
      here has joined cannot be read. Check it by having bob add one of alice's
      rooms to a space alice is not in.
* [x] **A room that only claims a parent is not believed.** From another
      client, write an `m.space.parent` into a room pointing at a space that
      does **not** name it as a child, as a user with no power in that space.
      It must not appear. This is the specification's own rule and the check
      most worth doing, because getting it wrong lets any room claim to be
      anywhere.
* [x] **…unless whoever claimed it could have made it true.** Same test, but
      write the parent event as somebody who can send `m.space.child` in that
      space. It should appear.

### Suggested rooms

* [x] **A suggested child is marked.** From another client, set
      `"suggested": true` on one of `Test Space`'s `m.space.child` events. That
      room's row on the space page should show a star and the word
      _Suggested_.
* [x] **No other row shows it**, on the space page or in Explore. The flag
      belongs to the relationship, not to the room, so a room listed anywhere
      else must never carry it.

### Old rooms

* [x] **A room too old for restricted rules does not offer it.** Restricted
      join rules arrived in room version 8 and `knock_restricted` in version
      10. Make a version 7 room from another client: _Members of a Space_ must
      be absent and the notice at the top of the page must show.
* [x] **A version 8 or 9 room offers the rule but not knocking over it.**
      Select _Members of a Space_ there and _Allow Invite Requests_ must go
      insensitive — `knock_restricted` does not exist for that room, and
      sending it would be rejected.

### Taking a room back out

_Destructive. Leave it until the rest of this section is done — it undoes the
`m.space.child` events the checks above are looking at. Adding the room back
puts them right._

* [x] **Each row has a _Remove_ button**, and pressing it takes the room out of
      that space: the row goes **at once**, a toast says so, and the space's
      own page no longer lists the room when reopened. Reported on 25 August
      2026 as working, but with the row staying for something like half a
      minute against a slow homeserver — the whole list was read again from the
      local state store, which does not carry the change until it comes back
      down the sync. The row is taken out directly now, and the wait was gone
      when it was looked at again the same day.
* [x] **Another client agrees.** The `m.space.child` should now be an empty
      object rather than gone — Matrix has no way to delete a state event.
* [x] **The button is insensitive without permission.** As bob, in a space he
      does not administer that holds a room he can see, the row appears and the
      button does not work.
* [x] **Adding it back works**, and the room reappears in the space.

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

* [x] **A _Preview_ button appears on Peekable Room's row**, on the Test Space
      page, beside _Join_.
* [x] **It does not appear on any other row.** Readable Room is
      `world_readable` but joined; Public Room and Restricted Room are joined;
      Bobs Room and Sub Space are not `world_readable`. A button on any of
      those means a flag is being read wrong, and that is the half of this
      check worth caring about.
* [x] **It does not appear once the room is joined.** Join Peekable Room and
      look at the row again: _View_, and no _Preview_.
* [x] **The same button is in the room preview dialog.** Ctrl+K or _+_ →
      _Join a Room_, enter `#peekable-room:localhost`, and the details page
      should show _Preview_ next to _Join_.
* [x] **An encrypted room never offers it.** Nothing in the harness is both
      encrypted and `world_readable`; if you can make one from another client,
      the button must stay hidden.

### The preview itself

* [x] **Pressing _Preview_ shows the two seeded messages**, oldest first, each
      with a sender name and a timestamp. Seen on 24 August 2026 on a
      `matrix.org` room, not against the harness, so this stays open.
* [x] **The room's name is on the page**, above the line about nobody seeing
      you. The heading above that belongs to the dialog and says _Join a Room_
      on every page, so this is the only thing saying which room you are in.
      Missing when first drawn; added in `43d26d02` and reported good on
      24 August 2026.
* [x] **A room with more messages than fit opens at the newest**, not the
      oldest — the same end every other timeline here opens at. Opened at the
      oldest when first drawn; fixed in `43d26d02` and reported good on
      24 August 2026. The harness cannot show this with two messages; it was
      seen on a busy `matrix.org` room.
* [x] **The sender is named, not numbered.** Seen on 24 August 2026: three
      distinct display names off the lazy-loaded member events, and one of them
      used twice with no disambiguation suffix, so the shared-name rule is not
      firing where it should not.
* [x] **There are no avatars and no images**, by design. Seen on 24 August
      2026. A message with a picture in it should show its fallback text; that
      half was not among the messages on screen and is not confirmed.
* [x] **The line above the list says nobody can see you looking.** Seen on
      24 August 2026.
* [x] **_Join_ is on the preview page too**, and joining from there works and
      closes the dialog on the room. The button was on screen on 24 August
      2026; it was not pressed, so this stays open.
* [x] **Back goes to the details, not out.** From the preview, the back arrow
      should land on the room's details page; from there it goes to the entry
      page, or closes if the dialog was opened on a room. The arrow was on
      screen; it was not pressed.
* [x] **Opening it from a row lands straight on the preview**, with the details
      one press of Back away. Seen on 24 August 2026, from an Explore row.

### When it cannot be read

* [x] **A room on another homeserver says so.** Try a `world_readable` room on
      matrix.org from the local harness. Expect _Cannot Be Read_: Synapse does
      not peek a room it does not have, and that page exists because this is
      the common outcome, not a rare one. Note what 24 August 2026 showed: from
      a `matrix.org` account, a `matrix.org` room is **local** and peeks
      perfectly. The failure is cross-homeserver, which is narrower than
      `doc/peeking.md` first put it.
* [x] **The message is not an error toast or a spinner that never stops.**
* [x] **Pressing _Preview_ again retries.** Go back, press it again — it should
      make the request a second time rather than showing the stale failure.
* [x] **A room with no messages says _Nothing to Read_** rather than showing an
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

* [x] **A notification for a brand new message opens the room at the bottom,
      with no _Back to Latest_ button.** This is the whole point. Before the
      change the button appeared and the timeline then silently stopped
      updating. Reported fixed on 24 August 2026. The checks below it were not
      separately reported and stay open.
* [x] **And the room keeps updating afterwards.** Send another message from the
      other account without touching anything: it must appear. This is the half
      that was actually broken, and it is invisible unless you wait for it.
* [x] **The message is highlighted for about three seconds** and then goes back
      to normal. Watch that it does not stay highlighted, and that it does not
      look like a selection.
* [x] **A read receipt is sent.** The other account should see the message
      marked read. A focused timeline suppresses receipts on purpose, so this
      is how you tell which timeline you actually landed in without looking for
      the button.
* [x] **A notification for an old message still gets a focused timeline** —
      the _Back to Latest_ button appears and works. Scroll a room's history
      back a long way from the other account's side, or click a notification
      that has sat unread while thousands of messages arrived. The fallback is
      the case the focused timeline exists for and it must still work.
* [x] **A `matrix.to` permalink to a message near the bottom** stays live and
      highlights, and one to an old message focuses. Paste one into a room and
      click it.
* [x] **A search result behaves the same way.** A hit on a recent message
      should now leave you in the live timeline rather than in a snapshot —
      this is a deliberate change to how search results open, and it is the
      one most likely to feel wrong to somebody used to the old behaviour.
* [x] **A pinned message opens the same way**, which for a recently pinned
      message means staying live.
* [x] **A room that has never been opened in this session.** The live timeline
      is still being built when the notification is clicked, so the highlight
      is a pending one. Restart the app, do not open the room, then click a
      notification for a message in it: it should still land live and
      highlighted, not focused. If the timeline takes more than two seconds to
      become ready, it falls back to a focused timeline — no worse than before,
      but worth noticing if it happens every time.
* [x] **Clicking a notification for a room you are already reading** does not
      jump anywhere unpleasant or steal the scroll position for long.
* [ ] **A search result from months back in a busy room lands at once, and
      the room does not scroll itself into the past.** Before 3e35dc0c the
      view's "fill the screen" rule ran before the jump had landed and loaded
      the history batch after batch up to the message until the app froze.
      Now the message should appear highlighted within a second or two, with
      a screen or so of history above and below it and _Back to Latest_
      showing; scrolling up from there loads more as usual. Verified on the
      harness (a jump over 1500 messages cost 14 batches, then stopped) but
      not yet on a real room with real dates. Also check that a search hit no
      longer shows twice in the results list.
* [ ] **A room read on the phone leaves the desktop shade.** With a message
      notification showing on the desktop, open that room on the phone (or
      press its Mark as Read): the desktop notification withdraws within a
      sync or two, without the desktop window being touched. Since ba284741
      the room's unread count reaching zero withdraws what was shown for it;
      only notifications shown since the desktop app started are known.

### Esc in the search — fix of 16 October 2026

Before this, Esc with the focus on a result closed the room and left the
search open behind it.

* [ ] **Open the search (`<primary>F`), type something, click a result row
      without activating it or Tab into the results, press Esc once.** The
      timeline comes back, the composer has the focus, and you are still in
      the room.
* [ ] **Press Esc again.** The room closes as it always did.
* [ ] **Esc with the focus still in the search field** does the same: one Esc
      closes the search, the composer gets the focus, and it takes a second Esc
      to leave the room.
* [ ] **Open the search, switch to another room, come back.** The timeline is
      showing, not the search. Then the same with closing the room from the
      sidebar (or Esc from the sidebar) and opening it again.
* [ ] **With a reply set in the composer, open the search, close it, press
      Esc.** The reply is cancelled, the room stays open.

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

* [x] **The chip appears on the root.** Open Invite Room as alice: the seeded
      root message carries a chip reading "3 replies", with the thread icon
      legible in both the light and dark styles.
* [x] **The replies are not in the room.** Bob's three threaded replies do
      **not** sit inline in the main timeline any more — `hide_threaded_events`
      went on when the thread view landed. The root is there, with its chip;
      the replies are only inside the thread. If they still show inline, the
      flag did not reach the live timeline's focus.
* [x] **The count moves while the room is open.** With Invite Room on screen,
      send a fourth reply with the curl above and watch the chip say
      "4 replies" without the room being reopened.
* [x] **The singular reads "1 reply".** Start a fresh thread with exactly one
      reply — the same curl against any other message's event ID — and check
      the chip says "1 reply", not "1 replies".
* [ ] **Against the real world.** On a matrix.org account, open a busy public
      room that uses threads (Element's own rooms do): roots show chips with
      plausible counts, and a thread rooted before this session's sync window
      still gets one — the count comes from the server's bundled summary, not
      from anything we witnessed.

### The view

* [x] **The chip opens the thread.** The history swaps to the thread: the
      root first, then bob's three replies, and nothing from the rest of the
      room. A banner over it reads _Viewing a thread_ with a
      _Back to All Messages_ button.
* [x] **_Back to All Messages_ goes back**, to the live timeline at the
      bottom, with the banner gone.
* [x] **_View Thread_ is in the root's context menu** and does the same as
      the chip. It must be absent on a message that is in no thread.
* [x] **A new reply arrives live.** With the thread open, send a reply with
      the curl above: it must appear at the bottom of the thread without
      touching anything.
* [x] **Composing sends into the thread.** Type into the composer while the
      thread is shown and send. The message appears in the thread; pressing
      _Back_, it is **not** in the main timeline, and the root's chip counts
      one more. From another client (or the sync JSON), the event carries
      `m.relates_to` with `rel_type: m.thread`.
* [x] **The drafts are separate.** Type into the room's composer without
      sending, open the thread — the composer is empty. Type something there,
      go back — the room's half-typed message is back, and reopening the
      thread restores the thread's own.
* [x] **Reply inside the thread stays in the thread.** Use _Reply_ from a
      thread message's context menu, send, and check from another client that
      the event carries both the reply and the thread relation.
* [x] **A long thread paginates.** Grow the thread past twenty replies with
      the curl in a loop, reopen it: it opens at the newest, and scrolling up
      loads the older replies with the root at the very top.
* [x] **The room's read state does not suffer.** Read the thread to the
      bottom, go back: the room is not suddenly marked unread, and the room's
      read marker did not jump backwards. On matrix.org against Element, your
      read receipt shows up inside the thread rather than on the main
      timeline.
* [x] **Switching rooms while in a thread** lands the other room in its
      ordinary live timeline, banner gone, and coming back to Invite Room is
      live too — the thread is left by leaving, not remembered.

### The list

* [x] **The threads button is in the header bar**, a toggle with the thread
      icon, in every room — there is no cheap way to know whether a room has
      threads before asking, so it does not hide.
* [x] **Pressing it lists both seeded threads**, most recent activity first:
      bob's second thread above alice's first. Each row shows the root's
      sender with avatar and timestamp, a preview of the root message, the
      reply count ("1 reply" / "3 replies"), and the latest reply as
      "name: message".
* [x] **Activating a row opens that thread** — the list closes, the thread
      view appears with its banner, and the composer writes into that thread.
* [x] **A room with no threads says so.** Open the threads list in Public
      Room: "No Threads", with the thread icon, not a spinner that never
      stops.
* [x] **The list stays current.** With the list open, send a reply into a
      seeded thread with the curl above: that row's count and latest-reply
      line must update without closing the list. A brand-new thread rooted
      while the list is open is **not** expected to appear as a new row —
      the endpoint is paginated and the live half only updates threads
      already listed; reopening the list picks it up.
* [x] **The pinned and threads toggles put each other out.** With pinned
      messages open, press the threads button: the threads list shows and
      the pin toggle pops out, and the other way round.
* [x] **The thread banner does not sit over the list.** Enter a thread, then
      open the threads list: the "Viewing a thread" banner must go while the
      list shows and come back if the list is closed with the thread still
      displayed.
* [x] **Switching rooms resets the list.** Open the threads list in Invite
      Room, switch to Public Room, open its list: never the first room's
      threads, not even for an instant.
* [x] **The error page recovers.** Stop the homeserver, open the threads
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

## The Android merge, seen from the desktop — 27 August 2026

The merge that brought the Android port and main back together resolved
conflicts in shared code, and a few of those resolutions change what desktop
draws or does. The Android half of the same merge has its own sheet,
`doc/eyeball-android.md`; these are the desktop-visible seams.

* [ ] **Room details is a dialog now.** The port converted `RoomDetails` from
      `Adw.PreferencesWindow` to `Adw.PreferencesDialog`, and the merge brings
      that to desktop: it opens as a sheet over the window rather than as a
      window of its own. Open it from a room's header and from a space's menu
      — the space path is the merge's own wiring — and check both open, both
      close, and nothing modal is left stuck.
* [ ] **The composer looks exactly as it did.** The port rebuilt the
      composer's blueprint around a second, phone-only button row, and on
      desktop that row must stay invisible and everything else must stay
      put: attach, emoji, sticker, voice, More and Send all beside the
      entry, and a voice recording still counts its elapsed seconds where
      it always did.
* [ ] **A file with no local path sends instead of erroring.** The resolution
      removed the up-front "file does not have a path" bail from the send
      path: such a file is now read through GIO and sent, which is what
      Android's pickers need and desktop should never notice. Attach an
      ordinary file (unchanged), and on macOS paste a file copied from Finder
      — the pasteboard repair still runs first.
* [ ] **The homeserver entry names itself a URL.** `input-purpose: url` rode
      along from the port onto the redesigned first page. On-screen keyboards
      and input methods that read it change layout; a hardware keyboard should
      notice nothing.
* [ ] **Image fallbacks still fall back.** The pixbuf path gained a named-MIME
      second try for HEIC/HEIF/AVIF containers whose loaders declare no
      sniffing signature. On Windows, where MSYS2 ships those loaders with
      signatures, the second try should never fire: an SVG, an AVIF and a HEIC
      all still draw, and a corrupt file still reads as unsupported rather
      than looping.

## The secret store moved into the core — `doc/track3-convergence.md`

Phase 2, leaf 1. Nothing about this is meant to be visible, which is exactly
why it is here: the five backends that read and write the account are now the
core's copies, and an account that cannot be read is an account that is gone.
The compiler cannot see any of this — the store's contents are on the machine,
not in the source.

* [ ] **An existing session still restores.** Start the build over an
      installation that already has one, and the account comes back with no
      login: same rooms, same history, same device. Nothing in the store's
      format changed, so a session written by the old build is read by this
      one. **This is the one that matters** — if it fails, every other line
      here is moot.
* [ ] **A new login is still stored.** Log in, quit, start again. It comes
      back. The passphrase, the tokens and the OAuth client ID all travel the
      same path they did.
* [ ] **Logging out empties it.** Log out, restart, and the greeter is what
      comes up rather than a broken session — the delete path runs through the
      core now, including the token file beside the databases.
* [ ] **Two sessions still both restore, in the order they were in.** The
      sidebar order comes from settings and the sessions come from the store,
      and the wrapper the application puts around each one sits between them.
* [ ] **On Linux, the keyring entry reads in the user's language.** Open
      Seahorse (or `secret-tool search`) and look at the label of a Commune
      item — in a translated locale it must be that translation, not English.
      The sentence is the application's and the writing is the core's, and
      this is the only place the seam between them shows.
* [ ] **On macOS, the same in Keychain Access.** One item per session under
      the application ID, labelled with the Matrix ID.
* [ ] **On Linux, a locked keyring says so in the user's language.** Lock the
      login keyring and start the application: the error under "Could not
      restore previous sessions" must be the translated "The collection or
      item is locked.", not English. Fifteen sentences take this path; one is
      enough to prove the wiring.

## Search finds what was decrypted after it arrived — `doc/search.md`

Two reports from the same pane. The first is the index: in an encrypted room,
old messages were never searchable even after scrolling back to them, because
they arrive undecryptable, are decrypted a moment later from the key backup,
and the SDK never tells its search index about the decryption. The first page
of every search now hands the room's loaded events to the index itself. The
second is paint: the pane was tinted with the accent colour edge to edge,
because a stylesheet rule meant for the drop target matched the search pane's
status pages too.

* [ ] **An old message in an encrypted room is found without Re-index.** Pick
      an encrypted room whose history shows "Unable to decrypt" when first
      loaded — a fresh login on a second device, with key backup enabled, is
      the easiest way to get one. Scroll back until those messages decrypt,
      then open search (`<primary>F`) and search for a word that is only in
      one of them. It must come up as a result **without pressing Re-index
      This Room**. Before this change it came back empty.
* [ ] **The search itself is not visibly slower.** In the same room, with a
      few hundred messages loaded, the first page of results should arrive in
      about the time it did before. Every search now re-offers the loaded
      events to the index first; on a long-scrolled room that is the cost to
      watch for.
* [ ] **Re-index This Room still works.** On the empty page of an encrypted
      room, press it: the spinner runs and stops, and nothing errors.
* [ ] **The search pane is not accent-tinted.** Open message search in any
      room. The background behind the "Search Messages" status page — and
      behind the no-results and error pages — is the plain view background,
      not a wash of the accent colour.
* [ ] **The drop target still is.** Drag a file over the room: the "Drop Here
      to Send" page is still accent-tinted, with accent-coloured text, as it
      was.

## Saving media — `doc/media-saving.md` — 17 December 2026

Every entry here was driven once on 17 December 2026 in a headless compositor
with its own session bus, keyring and data folders, against the local
homeserver and a room of 801 pictures, and did what it says. That is a
machine reading the accessibility tree and a screenshot, not a person at a
desktop, so none of them is struck.

* [ ] **Account Settings has a Media group.** General ▸ Media: a Save Folder
      row naming the downloads folder with a Choose… button, and a "Save New
      Media in Every Room" switch that is off.
* [ ] **Choosing a folder sticks.** Choose…, pick a folder: the row names it,
      and an undo button appears beside Choose… that goes back to the
      downloads folder. Both survive a restart.
* [ ] **Save All on the Media page.** Room details ▸ Media: a save button in
      the header bar. It asks "Save Everything?" and names the folder; Save
      All puts a row under the header bar with a progress bar, "N of M", a
      pause button and a cancel button, and the files appear in the folder.
* [ ] **The same on Files and on Audio**, each saving only its own kind.
      Files was pressed in a later headless run and saved the room's two
      files; Audio never was.
* [ ] **A finished save says what it did.** "Saved 798 files · 3 could not be
      fetched" with a Dismiss button, here and in Account Settings.
* [ ] **A second Save All saves nothing twice.** "Saved 0 files · 798 already
      saved", and the folder has no `name (1).png`.
* [ ] **Pause holds and Carry On finishes.** While paused the row reads
      "Paused · N of M", the count of files in the folder stops moving, and
      Carry On takes it to the end.
* [ ] **Closing the app mid-save loses nothing.** Close it (or kill it) part
      way: at the next start the save carries on without the room being
      opened, Account Settings ▸ Media shows it, and the folder ends with
      every file once.
* [ ] **Save New Media in room details.** A row under Media/Files/Audio with
      Default, Always and Never. On Always, a picture somebody else sends
      appears in the folder within half a minute; a file they send and a
      picture of one's own do not.
* [ ] **The switch for every room** does the same for every room that is on
      Default. Driven in a later headless run.
* [ ] **The connection dropping mid-save.** The row should read that the
      homeserver cannot be reached and count down to the next try, then
      carry on. Seen in the engine through the driver, never in the window.

## Saving media: whose, and a selection — 17 December 2026

`doc/media-saving.md`, "Whose media, and a selection".

* [ ] **Save All is a button that says so**, on Media, Files and Audio, with
      the save icon beside the words.
* [ ] **Save All leaves one's own uploads alone.** The dialog has an unticked
      "Also save what I sent"; left alone, nothing one sent is in the folder,
      and ticked, it is.
* [ ] **Select on the Media page.** Press Select: a click on a media marks it
      with a check instead of opening it, and a second click lets go. The
      save button reads "Save N Selected" and is greyed at none.
* [ ] **Save N Selected saves those and only those**, shows a "Saving the
      Selection" row, and turns the selection mode off.
* [ ] **Leaving the selection mode lets go of everything**: no check is left
      on any media, and a click opens the viewer again.

## Animated avatars and a GIF shown twice — fix of 22 December 2026

`doc/macos.md`, "One decoder, several handles". On Linux the first two of
these used to abort the process: the headless rig did it on the first switch
away from a room showing the avatar, and after the fix went through eighty
switches with the avatar and two copies of one GIF still moving. That was a
rig under the Cairo renderer, driven by a script; nobody has watched it on a
real desktop.

* [ ] **An animated avatar in a busy room.** Give an account a GIF for an
      avatar and open a room where it has sent several messages and read the
      last one: the app stays up while scrolling up and down for a minute,
      and the avatar moves wherever it is drawn — beside each group of
      messages, in the read receipts, in the member list.
* [ ] **Leaving and coming back.** With that room open, switch to another
      room and back several times, quickly: no crash, and the avatar picks up
      moving rather than sitting on one frame.
* [ ] **The same GIF twice in one timeline.** Send one animated GIF file
      twice in a row and re-open the room so both load together: both play,
      at the same speed as the file does in an image viewer, neither at
      double speed nor dropping every other frame.
* [ ] **A GIF in the timeline and in the media viewer.** Click one of them:
      it plays in the viewer, and the one in the timeline is still playing
      when the viewer closes.

## New Room starts encrypted

* [ ] **The switch is on when the dialog opens.** New Room, Private: End-to-End
      Encryption is on before anything is clicked. Seen in the hidden rig on 22
      December 2026; not on a real desktop.

## Fixes from the desktop pass — 22 December 2026

`doc/guardrails.md`, "From the desktop pass of 22 December 2026", and the
ledgers it points to. Everything here was seen in the hidden rig, under the
Cairo renderer and driven by a script; none of it on a real desktop.

* [ ] **Switching rooms with videos on screen.** Media Previews on _Show in
      all rooms_, a room with several videos and GIFs: switch between it and
      other rooms as fast as the list allows, for a minute. The window never
      stops answering. The rig went through 220 switches.
* [ ] **Opening videos in the viewer does not add up.** Open a video in the
      viewer and close it, ten times, with a system monitor beside it:
      memory settles instead of climbing by a couple of hundred megabytes
      each time, and each video plays with its controls.
* [ ] **A video that is gone says so.** Click a video whose file the server
      no longer has: the viewer shows an icon and _Video not Playable_ in
      light text, not a black page.
* [ ] **An event link opens in the application.** Click a `matrix.to` link
      to a message of a room you are in: the room opens on that message,
      highlighted, and no browser starts. Try one to a message in another
      room, and one to a reply inside a thread.
* [ ] **The message one jumps to is not under _Back to Latest_.** From a
      search result, a pinned message and an event link: the target row sits
      clear above the button, including when it is the last thing loaded.
* [ ] **Text and a file into a thread that ends in a sticker.** Open a
      thread whose newest message is a sticker, send a text and then a file:
      both appear in the thread, and neither is refused.
* [ ] **New Room, Space.** Choose _Space_: the heading reads _New Space_,
      the group _Space Visibility_ and the button _Create Space_; back on
      _Room_ all three change back.
* [ ] **The menu of one's own message has no _Report…_**, somebody else's
      has, and inside a thread no message offers _View Thread_ or _Reply in
      Thread_.
* [ ] **Backing out of Add Account.** Log in to a second account and press
      Back on the verification page: the device is gone from the account's
      session list as another client shows it.

## Polls on the desktop — `doc/polls.md` — 22 December 2026

Seen in the hidden rig, under the Cairo renderer and driven by a script;
none of it on a real desktop.

* [ ] **A poll is a poll.** A room with polls from Element: each shows an
      icon and its question, "Choose one" or "Choose up to N", its answers
      with a radio or check mark, a count and a bar, and "N votes" under
      them. Nothing reads "Unsupported event", and a poll that others voted
      in keeps its sender's avatar and name.
* [ ] **The bars read well.** Light and dark, the bubble layout on and off,
      a narrow window: the bar is as wide as the answer's share, the count
      sits at the row's end, a long answer wraps without pushing the count
      out, and hovering a row tints it like a flat button.
* [ ] **Voting.** Click an answer: the mark and the count move at once and
      stay. Click another in a single-choice poll: the vote moves. Click your
      own vote: it is taken back. In a "Choose up to 2" poll a third click
      toasts "This poll takes up to 2 answers". Element shows the same
      counts.
* [ ] **Voting with the keyboard.** Tab reaches each answer, Space or Enter
      votes, and a screen reader says "radio button, Tea, your vote,
      3 votes".
* [ ] **A secret poll.** One made with results after the end: no counts and
      no bars, "Results are shown when the poll ends", your own mark still
      shows; once ended the counts appear.
* [ ] **An ended poll.** "Final results · N votes", the winner bold, the
      other bars paler, nothing reacts to a click, and the cursor does not
      suggest it would.
* [ ] **End Poll.** The menu of your own open poll has _End Poll_ in a
      section of its own; somebody else's has it only where you moderate. It
      asks "End Poll?" with a red button, and afterwards the entry is gone.
* [ ] **Making one.** The composer's menu has _Poll_ above _Location_. The
      dialog: the question has the cursor, Enter in an answer moves on and
      adds a third, the remove buttons are disabled at two answers, _Add
      Answer_ at twenty, _Send_ until there is a question and two answers.
      Sent, the dialog closes and the poll is in the room. The same from
      inside a thread puts it in the thread.
* [ ] **Around a poll.** A reply to one quotes "Poll: " and the question, in
      the bar while writing and in the sent message. _Copy Text_ copies the
      question. A pinned poll reads "Poll: question" in the pinned list.
      _Remove_ removes it. A right click on the question opens the message's
      menu, not a Cut/Copy one.
* [ ] **A notification for a poll** reads "Poll: " and the question.

## Who voted in a poll, on the desktop — `doc/polls.md` — 23 December 2026

Built and not seen anywhere, the hidden rig included.

* [ ] **The votes line is a button when there are names to show.** Under a
      disclosed poll with votes, the "3 votes" line highlights under the
      pointer, has the tooltip _View Votes_ and takes Tab focus. Under a
      poll with "No votes yet" and under a secret poll that is still open it
      is a plain line: no highlight, no tooltip, no focus.
* [ ] **The line is where it was.** It sits under the answers, lined up
      with the answers' text or near it, not pushed out of the row; a poll
      does not look taller or wider for it in a way that reads as wrong.
* [ ] **The popover.** A click on the line: a popover pointing at it, a
      heading an answer with its count ("Tea · 3 votes"), under each the
      people who chose it with avatar and name, as in the popover of who
      sent a reaction. An answer nobody chose has its heading and no rows.
      With many voters it scrolls rather than growing off the window. The
      names match what Element shows for the poll.
* [ ] **A voter opens their profile.** A click on one: the popover closes
      and the user's profile dialog opens.
* [ ] **An ended poll**, and a secret one once it has ended: "Final
      results · N votes" opens the popover with the names.
* [ ] **Keyboard.** Tab to the line, Enter opens the popover, the rows can
      be walked with the arrow keys, Escape closes it.

## A reply's quote, a search result at the bottom, and a caption — 22 December 2026

`doc/search.md`, "A jump in place has to switch off the stick to the bottom"
and "A reply's quote goes to the message it quotes"; `doc/threads.md` for the
caption. Seen in the hidden rig only.

* [ ] **A click on a reply's quote goes to the quoted message.** One a
      screen up: the view scrolls and the message is highlighted, with no
      _Back to Latest_. One from months ago: the room opens around it, with
      _Back to Latest_. Inside a thread, a quote of another reply in it:
      highlighted, still in the thread. The pointer is a hand over the
      quote, and a link inside the quote still opens as a link.
* [ ] **A search result for a message that is already loaded.** With the
      room at the bottom, search for a word from a message a few screens up
      and click the result: the search closes on that message, highlighted —
      not on the bottom of the room. After Esc or scrolling to the bottom,
      new messages still keep the view at the bottom.
* [ ] **A pinned message, the same.** With the room at the bottom, open the
      pinned list and click one that is loaded: the view lands on it.
* [ ] **A caption.** Attach a picture, or paste one: the preview has an
      _Add a caption…_ entry under it; Enter sends. The message shows the
      picture with the words under it, and Element shows them as its
      caption with the file's own name kept. The same with a file, and
      inside a thread. Left empty, the message is as it always was. A voice
      message has no such entry.

## A saved file carries its message's date — `doc/media-saving.md` — 23 December 2026

Not seen in the application at all, hidden rig included; the core's
`set_file_time` is under test. The date to look at is the file's
modification time, in a file manager's list view or with `ls -l`.

* [ ] **Save on a message.** Right-click an old picture ▸ Save, pick a
      place: the file is dated the day the message was sent. The same for a
      file and for an audio message.
* [ ] **Save in the media viewer.** Open an old picture, Save from the
      viewer's menu: dated as the message. Opened from Room Details ▸ Media
      as well as from the room.
* [ ] **Save on a row of the Files page** in Room Details: dated as the
      message.
* [ ] **Save All and a selection** from the Media page, into the save
      folder: each file has its own message's date, and no `.commune-…part`
      file is left.
* [ ] **New media saved on its own** is dated when it was sent, not in the
      future and not 1970.
* [ ] **In the Flatpak**, a save through the file chooser: dated as the
      message, or — if the portal refuses — dated now, with the file whole
      either way.

## Tables in a message — 23 December 2026

`doc/android-room-screen.md`, "Tables in a message". Built and unit-tested
only: the grid has never been drawn, not even in the hidden rig.

* [ ] **A small table is a grid.** Two columns, a header row and a body
      row: the columns line up, there is a line around every cell, and the
      header is bold on a faint tint.
* [ ] **Formatting inside a cell.** Bold, inline code, a link, a mention
      pill and a list inside cells look as they do outside a table, and the
      link and the pill can be clicked.
* [ ] **A wide table stays inside its message.** Eight columns, or a cell
      with a long sentence: the cells wrap, nothing is cut off at the
      bottom of a row, and the bubble is no wider than any other. Narrow
      the window and the table narrows with it.
* [ ] **A caption** is a line in italics above the grid.
* [ ] **Rows of different lengths** are filled up with empty cells, with
      whole lines, and a table inside a cell is a smaller grid inside it.
* [ ] **A reply to a table message** quotes one line: the caption, or the
      first row with ` │ ` between its cells.
* [ ] **Both layouts and both color schemes**: the lines are visible in a
      bubble of one's own, in somebody else's, and with bubbles off.

## Fixes from the second desktop pass — 23 December 2026

`doc/guardrails.md` ("From the desktop pass of 23 December 2026"),
`doc/android-room-screen.md` ("Tables in a message") and `doc/polls.md`.
Each of these was seen in the hidden rig, on a 1100×900 window that never
has the focus, driven by pointer clicks; none has been seen on a real
screen, and the list above under "Tables in a message" was written for the
grid this replaces — its "narrow the window and the table narrows with it"
is now "…and scrolls once its columns are a dozen characters wide".

* [ ] **A screen reader survives a room switch.** With Orca running, read a
      message that has a link in it, switch rooms a few times, and read
      again: the application is still there. The links of a message are
      still announced or reachable.
* [ ] **A wide table scrolls sideways.** Eight columns in a narrow window:
      no word is broken in the middle, a scrollbar appears under the table,
      and it moves with the scrollbar, a sideways swipe and Shift with the
      wheel, while a plain wheel scrolls the room. Nothing below the table
      is overlapped and no row is cut off.
* [ ] **The table and a touchpad.** A two-finger vertical scroll that starts
      over a wide table scrolls the room, kinetic scrolling included.
* [ ] **A table that fits is as wide as its content**, not as wide as the
      message, and the column with the long text is the wide one.
* [ ] **A table inside a quote** has its own left line beside the quote's
      bar.
* [ ] **The message quoted above a reply** shows a table as one line — the
      caption, or `a │ b…` — and the rest of the quoted text whole.
* [ ] **Who voted, while it is open.** Somebody votes: the open list moves
      them without closing, and stays scrolled where it was.
* [ ] **Who voted, one press.** With the poll's row partly above the top of
      the view, one press on the votes line opens the list; one press on an
      answer votes.
* [ ] **A voter's name** is level with the middle of the avatar, and the
      reaction and read-receipt lists, which have a second line, look as
      they did.
* [ ] **A caption with Markdown** arrives formatted, and with the Markdown
      switch off arrives as typed.
* [ ] **After Create Room**, typing goes into the new room's composer.
* [ ] **Names with `&` or `<`**: a shared room, a space in the space picker
      and under "Member of" in Room Details, somebody typing, and a
      verification request from a user so named all show the name.
* [ ] **Bubbles on**, in a room with replies and long messages: every
      bubble is as wide as its text and as high as it needs, a reply's
      quote is inside its bubble, a picture's bubble is the picture's size,
      and nothing is drawn over the row below.
* [ ] **Two maps at once.** A room with two location messages, and the
      media viewer opened on one of them: each shows its own place, and
      zooming one does not move the other.
* [ ] **An event drawn twice** has not been seen again; if it is, the log
      has "The timeline holds events twice" and the room shows one copy.

## The SDK at 0.21.0 — `doc/fork.md`, `doc/sdk-unused.md` — 23 December 2026

The pin moved from August's revision to the `matrix-sdk-0.21.0` release, and
with it the format of what is on disk. Everything below was looked at in the
hidden rig (`testing/headless/`), on a profile the previous build had
written, unless it says otherwise; none of it on a real profile.

* [ ] **The first start after the update** opens the existing session
      without asking for anything: the room list is there, an encrypted room
      shows its old messages decrypted, and the device is still verified
      with recovery set up (Account Settings ▸ Encryption). The log has
      "Recreating the search index" once a room and nothing else new. Seen
      in the rig, on a profile with 35 rooms. **Not seen on a profile of
      real size, where the emptied event cache has more to fetch back.**
* [ ] **An older build after the newer one** is not supported and was not
      tried: `doc/fork.md`, "Moving the pins migrates the user's data one
      way".
* [ ] **The chip under a thread's root is there after a restart**, with the
      homeserver's number, in a room whose threads were never opened on this
      device, and goes up by one when a reply arrives — ours, somebody
      else's, and one sent from another device. Seen in the rig: 11, 18 and
      11 in the thread test room, 18 becoming 19, and "4 replies" in an encrypted
      room. Not seen: a room with more than a hundred threads, and a
      homeserver that has no `/threads`.
* [ ] **Reactions** are under their messages as before, and one arriving
      live is added. Seen in the rig.
* [ ] **A search in an encrypted room** finds a message from before the
      update and one from after it, and results are newest first. Seen in
      the rig ("timeline", "update" in P2 Enc Room).
* [ ] **A message that cannot be decrypted because it is not a valid
      encrypted message** reads "This message cannot be decrypted, what was
      sent is not a valid encrypted message." Not seen; nothing on the test
      server sends one.
* [ ] **Resetting the crypto identity**, with a password and on a
      homeserver that uses OAuth, still asks what it asked and finishes.
      Not seen: the test accounts' identities are not to be reset. Built
      against the new `CrossSigningResetHandle::auth()` and nothing more.
* [ ] **Inviting by email** and the identity-server lookups under it
      (`doc/invite-by-email.md`) still work. Not seen; the requests are
      built against ruma 0.18's `IdentityServiceToken` and compile.
* [ ] **Two messages sent while the homeserver refuses the first**: since
      this SDK the second waits for the first, and Retry or Discard on the
      first lets it go (`doc/failed-sends.md`). Not seen.
* [ ] **An event drawn twice** was not seen in five restarts with polls,
      votes and messages arriving as the room opened; if it is, the log has
      "The timeline holds events twice" and the room shows one copy.

## A long paragraph in the composer — 23 December 2026

`doc/guardrails.md`, "A long paragraph does not freeze the composer". The
fix was seen in the hidden rig on 23 December 2026: 70 KB pasted in 3.9 s,
with the test tool's own 0.7 s in it.

* [ ] After a long paste the box is full of text, down to the cursor, and
      not two lines at the top of an empty box.

* [ ] Paste 70 KB with no line break: the window answers again at once.
* [ ] Type in the middle and at the end of a 4000-character paragraph: no
      stutter.
* [ ] `@`, `#` and `:` completion still open, filter and insert, including a
      name with an accent.
* [ ] A mention between two pieces of text is still sent as a mention, and
      is still there after leaving the room and coming back.

## A refused reaction or edit — 23 December 2026

`doc/failed-sends.md`, "What has no row is undone and reported". **Not seen**
yet. In a throwaway room, raise the level for `m.reaction` or for messages
from another client while the room is open.

* [ ] A reaction the server refuses goes away again, a toast says that you do
      not have permission to react, and a message written after it is sent.
* [ ] An edit too large to send goes back to the old text, the toast stays
      with _Copy Text_, and the button copies the new text.
* [ ] A room left stuck by a refused reaction or edit in an earlier version
      sends its waiting messages after the update.
* [ ] A refused message shows the error icon with the reason in its tooltip,
      and the banner "A message was not sent, and the ones after it are
      waiting"; _Try Again_ sends them in order, _Discard_ takes the banner
      away.

## Fixes from the third desktop pass — 23 December 2026

`doc/guardrails.md`, "From the third desktop pass". **None of these was seen
in the application.**

* [ ] **The Media grid in an encrypted room.** Open Room Details ▸ Media in an
      encrypted room with many pictures among its messages, right after
      starting the application: every row is full but the last one under each
      heading, and stays so while scrolling down loads more.
* [ ] **The date headings on the Media page**, "This Week" and the like, are
      white on the black page in the light style and in the dark one.
* [ ] **The Files page** of a room with more files than fit opens at the
      newest file, the first time after opening Room Details. The same for
      Audio. Scrolling down while the spinner row is there is not undone.
* [ ] **A thread follows its newest reply.** Restart, open a thread with a
      captioned picture and a reaction in it, several times over: no
      scroll-to-bottom button at the bottom, and a reply sent then is on screen.
* [ ] **A history that was scrolled up stays there** when a message arrives,
      in a room and in a thread, even after a single notch of the wheel or a
      short touchpad swipe.
* [ ] **After New Direct Chat**, typing goes into the new chat's composer.
* [ ] **Escape in the New Direct Chat search** closes the dialog, with and
      without text in the entry.
* [ ] **A sender's name with a screen reader**: a button for somebody who can
      be mentioned, a disabled one for oneself, and it follows a change of the
      room's permissions while the room is open.

## GIF search on by default — 24 December 2026

`doc/gif-search.md`. The tab was seen in the hidden desktop with a profile that
never touched the setting.

* [ ] **The sticker picker has a GIFs tab** in a new installation of a release
      build, and turning off _GIF Search_ in the settings takes it away.

## Why a message is unreadable, and why one was removed — `doc/message-shields.md` — 25 December 2026

Items 3 and 4 of `doc/sdk-0.21-plan.md`. Seen in the hidden desktop and on the
emulator against the local homeserver; not on a telephone and not with a real
account. What was seen there: removals with a short reason, a reason of two
paragraphs and 400 characters, no reason and a blank one, both made while the
room was open and found after a restart, each under its sender's name; and on
Android "what was sent is not a valid encrypted message" for an event that is
not one. No other cause could be provoked.

* [ ] A removed message leaves "This message was removed." where it was, under
      its sender's name, when it is removed and after a restart. It used to
      vanish. A removed reaction still leaves nothing.
* [ ] A room with many removals in a row — a moderated public room — is still
      readable: the placeholders group under one name and do not swamp it.

* [ ] Android: a message that cannot be decrypted says why in the desktop's
      words — "it was sent before you joined the room" for history from before
      the join — and no longer "Could not decrypt this message" for every one.
* [ ] A message removed with a reason reads "This message was removed: spam"
      on the desktop and "Message removed: spam" on Android; one removed
      without a reason reads as before.
* [ ] A reason of several paragraphs is one line, and a very long one ends in
      an ellipsis and does not push the row out of shape.
* [ ] Removing somebody's message with a reason from this client shows the
      reason on the row at once, before the server has answered.

## Old messages are searchable — `doc/search.md` — 25 December 2026

Item 1 of `doc/sdk-0.21-plan.md`: the sweep that pages every encrypted room
back three months so that a search finds what the device never loaded. Seen
in the hidden desktop and on the emulator against the local homeserver, and
through the probe on a device signed in seconds earlier: a word from 60 and
from 85 days back found, one from 110 days back not. Not seen with a real
account, on a telephone, on mobile data or in a release build — and the
numbers in the ledger are a debug build's.

* [ ] After the update, leave the application open a few minutes, then search
      an encrypted room that has not been scrolled back for a word from about
      two months ago. It is found.
* [ ] The search pane of an encrypted room says how far back it reaches —
      "Messages since … can be found" — before a term is typed and when
      nothing is found, and the date is about three months ago, or "Every
      message of this room can be found" for a room younger than that.
* [ ] Right after a first sign-in the sentence says older messages are still
      being fetched, and stops saying it a few minutes later.
* [ ] An unencrypted room's search pane says none of this.
* [ ] Account Settings has **Search → Make Older Messages Searchable**, on.
      Switching it off and searching still works for what is already there.
* [ ] The application is no slower to use in the first minutes after a start,
      and scrolling a busy room while the sweep runs does not stutter.
* [ ] Memory: the desktop's use after the first sweep of a real account is not
      alarming, and it does not keep growing over a day.
* [ ] Android: the settings have **Search** with the same switch and **Also on
      Mobile Data** under it, off.
* [ ] Android, on mobile data with that switch off: nothing is fetched — the
      sentence in an encrypted room's search stays at "still being fetched" —
      and joining Wi-Fi starts it.
* [ ] Android: the telephone is not warm and the battery is not visibly
      shorter on the day of the first sweep.
* [ ] The disk: the cache folder grows by something like 5 KB a message
      fetched. On a real account, how much is that?

## Blocking all invitations — `doc/invite-blocking.md` — 25 December 2026

Item 5 of `doc/sdk-0.21-plan.md`. Seen in the hidden desktop and on the
emulator against the local homeserver: the row shows, switching it on makes
an invitation from another account fail, switching it off lets one through.
Not seen on our own homeserver or with another client in the picture.

* [ ] Account Settings ▸ Safety has **Block All Invitations** on our
      homeserver, off.
* [ ] With it on, somebody inviting the account from another client is told
      that it failed, and nothing arrives here.
* [ ] With it off again, an invitation arrives as before.
* [ ] Switching it on one device moves the switch on the other within a
      moment.
* [ ] Android: Account Settings ▸ Privacy has the same row, and it does the
      same.
* [ ] An account on a homeserver that does not support this (matrix.org at
      the time of writing?) shows no such row.

## Edit history — `doc/edit-history.md` — 25 December 2026

Item 2 of `doc/sdk-0.21-plan.md`. Seen in the hidden desktop and on the
emulator, in a room that is not encrypted, on a message another account
edited twice. Not seen: an encrypted room, a thread, the pinned list, a
version that cannot be decrypted, our own homeserver.

* [ ] Desktop: the menu of an edited message has **Edit History**; a message
      that was never edited does not.
* [ ] The dialog lists Original, each Edit and Current, oldest first, with
      times that are right.
* [ ] The same in an encrypted room, for a message edited before this
      session signed in.
* [ ] Android: a tap on "(edited)" opens the sheet with the same list.
* [ ] Android: **Edit History** in the long-press sheet does the same, from a
      thread and from the pinned list too.
* [ ] An edited caption under a picture lists its captions.

## The Android attachment dialog, one file at a time — 25 December 2026

`doc/android-room-screen.md`, "The attachment dialog". Compiled only: none of
it has been on a screen. It replaces the full-window preview page, so the
entries under "The preview page and uploads" in `doc/eyeball-android.md` that
describe cards, an ✕ on each and one caption for the first file no longer
describe anything.

* [ ] **One picture picked** opens a dialog, not a page: the picture, its
      name and size, a caption field, _Cancel_ and _Send_. There is no
      _Send All_.
* [ ] **Four pictures picked** open the same dialog on the first with
      _Send All (4)_. _Send_ moves to the second, the caption field is empty
      again, and the button reads _Send All (3)_; on the last one it is gone.
* [ ] **A caption for each**: send three pictures with _Send_, typing a
      different caption under each. They arrive in the order picked, each
      with its own caption.
* [ ] **Send All with a caption**: the file on screen carries the caption and
      the ones behind it have none.
* [ ] **Cancel on the second of three** leaves the first sent and sends
      nothing more. So does the back key. Picking the same pictures again
      sends them under their own names, not `1-name.jpg`.
* [ ] **A touch outside the dialog** does not close it.
* [ ] **Typing a caption** with the keyboard up: the field and the buttons
      stay visible and the dialog is not blank; on a short screen the picture
      is what shrinks or scrolls. Also with the phone on its side.
* [ ] **A video** shows its first frame under a play glyph; **a PDF** shows
      only the row with its name and size.
* [ ] **Order under haste**: pick a long video and then a small picture,
      press _Send_ twice quickly. The video's message is above the picture's.
* [ ] **In a thread**, files picked from the thread's composer open the same
      dialog and each is sent into the thread with its caption.
* [ ] **Take Photo, Record Video and a share from another app** open the same
      dialog; a share of several files offers _Send All_.
* [ ] **Leaving the room** with the dialog open — it takes the back key
      first, so through a notification — drops the files; they are not
      offered in the next room.
* [ ] **A file that cannot be sent** toasts "Could not send" with its name
      and the dialog still moves on to the next.

## Replacing an attachment — `doc/replace-attachment.md` — 25 December 2026

Item 6 of `doc/sdk-0.21-plan.md`. Seen in the hidden desktop (a picture for
a picture, caption changed) and on the emulator (a picture for a zip file,
caption kept), in a room that is not encrypted. Not seen: an encrypted room,
a video, a large file, what another client draws, our own homeserver.

* [ ] Desktop: **Replace File…** is in the menu of a file or picture you
      sent, and not in anybody else's.
* [ ] The dialog shows the new file, the caption the message had, and the
      line about the old file; **Replace** swaps it in place.
* [ ] In an encrypted room the new picture opens, here and on the phone.
* [ ] Clearing the caption in the dialog leaves the message without one.
* [ ] Android: **Replace File** in the long-press sheet, the picker, then
      the same dialog.
* [ ] Android: backing out of the picker and then attaching a file the
      ordinary way sends a new message, not a replacement.
* [ ] Element shows the new file after the replacement, not the old one.
* [ ] Edit History on a replaced message lists the captions.

## Storage — `doc/storage.md` — 25 December 2026

Item 7 of `doc/sdk-0.21-plan.md`. Seen in the hidden desktop on the test
account: measured, cleared (the media store from 2.2 MB to 41 kB), and a
room and a picture loaded afterwards; two databases set back to the old
mode by hand were converted at the next start. Seen on the emulator:
measured and cleared. The Compact button that was here for a day is gone
(`doc/storage.md`, "No compaction"). Not seen: a real account, a store of
several gigabytes, a device short of room, how long the first start after
the update takes while the old databases are converted.

* [ ] Desktop: Account Settings ▸ General ▸ Storage ▸ **Used on This
      Device** fills its rows when opened, in a time that is bearable on
      the real account.
* [ ] The total is about what a file manager says the application's
      folders take.
* [ ] **Clear…** asks first, then Cached Media drops to almost nothing and
      pictures come back when looked at.
* [ ] The first start after this update: is it noticeably slower than
      usual, once? That is the databases being converted.
* [ ] A message that was waiting to be sent with a file is still sent after
      a Clear.
* [ ] Android: Settings ▸ Storage ▸ **Measure** shows the same rows, and
      Clear does the same.

## Scheduled messages — `doc/scheduled-messages.md` — 25 December 2026

Item 9 of `doc/sdk-0.21-plan.md`. Seen in a hidden desktop signed in to a
throwaway Synapse 1.167: the two menu entries, the Send Later dialog, a
message scheduled for five days on and one for an hour on in an encrypted
room, both in the list with their words, Send Now delivering the encrypted
one readable, Cancel dropping the other. Seen on the emulator against the
same homeserver: the two entries, the system's date and time dialogs, the
composer emptied, the list, Send Now and Cancel. Seen on the rigs' ordinary
homeserver, which is too old: no entries on the desktop. Not seen: the
user's own homeserver, a message arriving by itself after hours or days
with the application closed, a refusal for being too far ahead, the entries
staying hidden on Android against a homeserver without the feature, a
message scheduled from another client showing in the list.

* [ ] Desktop, on your homeserver: the composer's ⋯ menu has **Send
      Later…** and **Scheduled Messages…**.
* [ ] Send Later with a few words written schedules them, empties the
      composer and says "Message scheduled".
* [ ] The message arrives at the time that was picked, with the desktop
      closed in between.
* [ ] Scheduled Messages lists it with the room and the time, and **Send
      Now** and **Cancel Message** each do what they say.
* [ ] A message scheduled in an encrypted room arrives readable, on the
      other side too.
* [ ] Send Later while replying, or with nothing written, says why not.
* [ ] The Send Later dialog reads well; its hour is always 0 to 23. Is that
      acceptable, or should it follow the clock setting?
* [ ] Android: the attach menu ends with **Send Later** and **Scheduled
      Messages**; the date dialog offers today to thirty days on.
* [ ] Android: the system's date and time dialogs look at home beside the
      rest of the application, in the light and the dark theme.
* [ ] A message scheduled on the phone shows on the desktop's list, with
      its words if the room is not encrypted.

## The round after the list — 25 December 2026

What the user asked for on reading the report of `doc/sdk-0.21-plan.md`.
Seen in the hidden desktop: the How Far Back row and its five choices, One
Year saved. Seen on the emulator: the same choice as a dialog, saved by the
application and by the core; Skip leaving out the first of three pictures
and not offered on the last; the SVG in the test room drawn in its bubble.
Not seen: a room actually filled deeper after the depth was raised, on any
account; an SVG from the wild.

* [ ] Desktop: Account Settings ▸ General ▸ Search ▸ **How Far Back** shows
      the whole name of the depth that is chosen, not a cut-off one.
* [ ] After choosing One Year, a search in a busy encrypted room finds a
      message from more than three months ago that this device never
      loaded. How long did that take to become true?
* [ ] Storage ▸ Used on This Device grows by an amount you can live with
      after that.
* [ ] Android: Settings ▸ Search ▸ **How Far Back** ▸ Change offers the
      same five.
* [ ] Android: with several files picked, **Skip** leaves one out and the
      rest still go in order.
* [ ] Android: an SVG somebody sends shows as a picture, sharp, and opens
      in the viewer.

## Verification and the camera — 25 December 2026

`doc/verification.md` and item 1 of the last list in `doc/calls.md`. Seen in
the hidden desktop against the emulator: both directions of a session
verification with emoji, and the sidebar empty afterwards. Not seen: the QR
code scanned, and anything at all of the camera in a Flatpak.

* [ ] Phone, new session ▸ Verify with Another Session; desktop accepts;
      phone ▸ **Scan QR** scans the desktop's code and then says to confirm
      on the other session; confirming there finishes both.
* [ ] The same with **Compare Emoji** pressed on the phone.
* [ ] A new desktop session ▸ Verify With Another Session; the phone accepts
      and offers Compare Emoji and Scan QR, and does neither by itself.
* [ ] After any of them, no **Login Request** is left in the desktop's
      sidebar.
* [ ] Flatpak: a video call asks for the camera once, and the other end
      sees the camera and not colored bars. The self-view shows it too.
* [ ] Flatpak: turning the camera on in the middle of a voice call does the
      same.
* [ ] Flatpak: refusing the camera gives a call with no picture from this
      end, and no bars.

## Hiding removed messages — `doc/removed-messages.md` — 28 December 2026

Seen in the hidden desktop against the local homeserver, in one room that is
not encrypted: the switch turned off took the three placeholders away at once
and grouped the messages around them under one name; a message removed while
the room was open left nothing; the switch turned on brought all four back
with their reasons. Not seen: the row itself on the settings page, a thread,
the pinned list, an encrypted room, a restart, and a real account.

* [ ] Account Settings ▸ General ▸ Messages has **Removed Messages** under
      Link Previews, turned on, and its three lines of explanation fit.
* [ ] Turned off, the removed messages of the room behind the dialog are
      gone when the dialog closes, and the messages around them close up
      under one name with no gap.
* [ ] It is still off after a restart, and the rooms open without the
      placeholders.
* [ ] A message somebody removes while you are looking at it disappears
      and leaves nothing.
* [ ] Turned on again, every placeholder is back where it was.
* [ ] With two accounts, turning it off for one leaves the other's rooms
      as they were.
* [ ] Android: Account Settings ▸ Privacy ▸ **Show Removed Messages** does
      the same, to the room it was opened from and to a thread. Seen on the
      emulator for a room; the rest is in `doc/eyeball-android.md`.
