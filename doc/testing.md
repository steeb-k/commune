# The throwaway homeserver

`testing/local-homeserver.sh` runs a Synapse in podman, seeds it with the rooms
and accounts needed to exercise the parts of Commune that a normal account
cannot reach, and prints what to click.

It exists because some features cannot honestly be tested against a homeserver
anyone else uses:

* **Reporting** sends a real report to a real administrator. On a public server
  that is noise someone has to read. Here the administrator is an account you
  own and delete afterwards.
* **The restricted join rule** only appears on a room already restricted to a
  space. Making one by hand means an account that can create a space, a room
  inside it, and the `m.room.join_rules` state to bind them.
* **Link previews** need `url_preview_enabled`, which Synapse ships switched
  off and which most servers leave that way. Turning it on somewhere real is a
  security decision about that server, not a testing convenience — the endpoint
  makes the homeserver fetch URLs on a user's say-so.
* **Server notices** come from the homeserver itself, and Synapse ships them
  off. Getting one on a real account means waiting for that server to have
  something official to say; getting an _active_ one means the server actually
  crossing a limit, which is not a state to wish on a server people use.

None of them is a thing to try on other people.

## Using it

```sh
./testing/local-homeserver.sh up       # start and seed; prints credentials
./testing/local-homeserver.sh notice   # send alice a server notice
./testing/local-homeserver.sh limit on # cross the MAU limit, so Synapse pins one
./testing/local-homeserver.sh limit off
./testing/local-homeserver.sh signup token # make signing up ask for a token
./testing/local-homeserver.sh signup open  # back to nothing to answer
./testing/local-homeserver.sh signup off   # refuse registration altogether
./testing/local-homeserver.sh check    # confirm the server accepts what we send
./testing/local-homeserver.sh reports  # show every report that arrived
./testing/local-homeserver.sh down     # stop, keep the data
./testing/local-homeserver.sh clean    # stop and delete everything
```

Then point Commune at `http://localhost:8008` and log in as `alice` or `bob`;
`up` prints the passwords. Everything lives under `testing/.homeserver`, which
is git-ignored, and `clean` removes it.

Needs `podman`, `curl`, `jq` and `python3`. The Synapse image is about 200 MB
on first run.

The configuration is only written when there is none, so a homeserver created
before a setting was added to the script keeps the old one. If `check` says
previews are off on a server you have used before, run `clean` and then `up`.

Previews also need the container to reach the internet, since the homeserver is
what fetches the page.

## What gets seeded

| Room | Why |
| --- | --- |
| Test Space | the space the restricted rooms point at, and the one with rooms in it |
| Sub Space | a space inside Test Space, which is where the one-level nesting limit shows |
| Readable Room | `world_readable`, with a message in it, but **alice's own** — so the client offers her the room and not a preview |
| Peekable Room | `world_readable` and **bob's**, with two messages — the case peeking is actually for |
| Bobs Room | inside the space and **not** joined by alice, so its row offers to join rather than to view |
| Restricted Room | `restricted` to the space — the case the join rule row is for |
| Knock Restricted Room | the same with `knock_restricted`, so both switch positions are visible without changing anything first |
| Invite Room | plain `invite`, for comparison, with a message in it to report |
| Knock Room | plain `knock` |
| Public Room | plain `public` |
| Link Room | seven messages covering what does and does not get a preview card |
| Encrypted Room | where a link must never get one, whatever the setting says |
| Server Notices | created by the homeserver on `notice`, and tagged `m.server_notice` |
| (a direct chat) | alice and bob, in `m.direct` on both sides — where the call buttons are |

Four accounts. `alice` owns the rooms. `bob` is a second member to report and
be reported, and is inside both spaces so that alice leaving one cannot destroy
it — which means **he can never be invited to them**, and the invite subpage
correctly refuses to offer somebody who is already a member. `carol` exists and
has joined nothing, and is who the invite checks are for. `admin` is a Synapse
admin so reports can be read back.

**Naming a space in a join rule is not the same as being in it.** Until
24 August 2026 nothing wrote `m.space.child`, so Test Space existed and was
empty, and the restricted rooms only referred to it. `seed_space_children()`
now puts five rooms in it — Public Room and Restricted Room, which alice has
joined, plus Sub Space, Readable Room and Bobs Room — which is the set a space
browser has to draw: somewhere to view, somewhere to join, a subspace, and
something readable without joining. `seed_peekable_room()` adds a sixth,
Peekable Room, because **a room alice made is a room alice is in**: previewing
one is pointless, so the only room that exercises peeking is one she has
nothing to do with.

The direct chat, the space's children and the peekable room are each made
outside the `seeded.json` gate and behind a marker of their own, so a
homeserver seeded before any of them existed gets them on the next `up`.

### Two things about the directory that cost an evening

**`preset: public_chat` does not publish a room.** It sets the join rule.
Whether a room appears in the directory is `visibility`, a different field on
the same request, defaulting to `private` — so every room here was joinable by
alias and none was ever listed, and **Explore had nothing to show on this
homeserver from the day the script was written**. That is not something the
client can be tested for, and the checks that ask you to find a space in
Explore were untestable as written.

**Synapse refuses to publish anything unless a rule says otherwise.** With no
`room_list_publication_rules`, `PUT /directory/list/room/{id}` answers
`Not allowed to publish room` whoever asks. `ensure_publication_config` adds
the rule and restarts, the way the TURN and server-notices repairs do.

`seed_directory` publishes the six rooms that should be findable, and rejoins
alice to everything she owns on the way past — the checks ask for rooms to be
left, and the seed step only ever creates. It writes its marker only when
every call succeeded, so a partial run is tried again rather than remembered
as finished.

### `verify` before a session

```sh
./testing/local-homeserver.sh verify
```

It reports and never repairs — `up` repairs. It checks every account can log
in, every room has the join rule and the directory visibility the checks
assume, that both spaces hold bob as well as alice, that carol is in no space,
and that `Test Space` still holds its six rooms.

It exists because the faults arrived one at a time in the middle of somebody
else's testing session — rooms never published, a space with nobody left in it,
no account free to be invited — each a minute to fix and an hour of patience.
Run it first and they all arrive at once.

**A room has to be published to be found, and finding it is half the point.**
The first pass published the six rooms whose join rule was public and stopped
there, which left out the two knock rooms and the restricted one. Those exist
to be found and then knocked on, or refused — a knock room the directory will
not admit to cannot be knocked on by anybody.

### Leaving a room you are alone in destroys it

There is no way back into a room whose last member has left: not by alias, not
by ID, not through the admin API, because no server is in it to ask. The
eyeball checks ask for spaces to be left, and `Sub Space` had one member, so
the first run through them took it for good.

Bob is seeded into both spaces now, which is what stops it. `repair_sub_space`
handles a server that has already lost it: it notices the room cannot be
joined, releases the alias — which still points at the room nobody is in —
builds it again and puts it back inside `Test Space`. It is not needed for
the call buttons — those go by the member count, so every room alice and bob
share has them — but it is where anybody testing calls looks first.

## What the hooks check, and what they cannot

`hooks/checks-bin` is upstream's fifteen checks: formatting, spelling,
dependencies, the two `POTFILES` lists, the blueprint resource list. It knows
nothing about whether the code works.

`hooks/doc-freshness` warns when a commit touches `src/` and no `doc/`, and
when the HTML mastheads have fallen behind. It never blocks.

`hooks/template-checks` is the fork's own, added on 24 August 2026 after the
fourth bug in two days that none of the above could see. A `.blp` and the `.rs`
that loads it are two halves of one class joined by nothing: the compiler sees
the template as a string, and a disagreement lands at runtime, on the widget's
first construction, as an abort or a panic. It looks for four:

* a `=> $handler()` with no `#[template_callback] fn handler`;
* a template with handlers whose `class_init` never calls
  `Self::bind_template_callbacks` — either spelling;
* a template using one of `TemplateCallbacks`' global closures whose
  `class_init` never calls `TemplateCallbacks::bind_template_callbacks`;
* a `#[template_child]` naming an object the template does not declare.

The third of those is what stopped `ContentSpace` being drawn at all, and it
passed clippy, the tests and all fifteen checks on the way in. The script was
tested by putting each of the four faults back and confirming it says so.

The `.blp` is paired with its `.rs` through the resource path each declares,
rather than through the file name, because several templates are loaded by a
file of another name. A `.blp` with no `template` block — a bare menu — is
skipped.

`doc/eyeball-page.py` turns `doc/eyeball-tests.md` into a run sheet with
checkboxes, ordered newest first. The ledger is the source and the page only
draws it, so a result is not recorded until it is struck in the markdown. The
page keeps its marks in the browser it was ticked in; it can hand back a report
and the screenshots attached to failures, and nothing else leaves that browser.

**It still cannot tell you a widget looks right.** It answers "will this
construct", not "is this correct", and the eyeball ledger is still the only
answer to the second.

## `check` versus the app

`check` drives the endpoints with `curl`, not through Commune. It answers one
question only — _does this homeserver accept what we intend to send_ — so that
a failure in the app is known to be the app's. It covers the room report
endpoint, the user report endpoint, a `knock_restricted` round trip that
asserts the allow list survives unchanged, an `m.room.server_acl` round trip,
the server notices room's tag and whether anything is pinned in it,
the TURN credentials plus a real relay allocation made with them,
and the URL preview endpoint — which also prints whether the image really came
back as an `mxc:` URI, since that is the one difference from OpenGraph the spec
names and the one thing the card refuses to render without.

It is not a test of Commune. The GUI still has to be driven by hand, which is
what `up` prints a checklist for.

## Server notices, and why pinning needs `limit`

`notice` sends one through Synapse's `send_server_notice` admin endpoint and
joins alice to the room it lands in. That covers everything the client keys off
the tag: the sidebar section, the room icon, and the rule that an
`m.server_notice` msgtype anywhere else must be ignored.

It does not cover the banner, because the banner is driven by the _pinned_
events and the notice cannot be pinned from outside. `@notices:localhost` is
not a registered user — Synapse speaks as it without giving it an account, so
the admin login API answers `M_NOT_FOUND` — and the recipient of a notice sits
at `users_default: -10` in a room whose `state_default` is 50. Only Synapse can
pin in there.

`limit on` makes it do so, by putting the server over its monthly active user
limit. Synapse then sends a `m.server_notice.usage_limit_reached` notice of its
own and pins it, which is exactly the state the banner is for. The cost is that
nobody on that server can send a message or register while it is on, so it is
its own command rather than part of `up`. `limit off` reverses it; Synapse
unpins the notice the next time it looks at the account, so the banner goes a
beat later rather than at once.

See `server-notices.md` for what the client does with all of it.

## `signup`, and the stages a new account has to pass

`up` leaves registration open and unverified, which is the friendliest thing for
the rest of the harness and the least interesting thing for testing sign-up: the
only stage Synapse asks for is `m.login.dummy`, and the authentication dialog
answers that without drawing anything at all. The whole of what Commune shows
during registration is therefore invisible on a server in that state.

`signup token` turns on `registration_requires_token` and mints a token through
the admin API, printing it — good for three accounts, because getting a token
wrong is one of the things worth watching. That is the stage Commune draws
itself, and the only way to see it without a public homeserver.

`signup off` refuses registration. Synapse answers `POST /register` with
`M_FORBIDDEN`, which everywhere else in this app means bad credentials and here
means the door is shut; the register page says so in its own words, and that
sentence is what this mode is for.

The terms stage, `m.login.terms`, is deliberately absent. Synapse only asks for
it when `user_consent` is configured with template files it renders itself,
which is more homeserver configuration than anything else here needs. Commune
draws that stage — a check button per policy document, with a link to each — and
it has never been seen against a real server. `registration.md` says so too.

## `reports`

Synapse has an admin API for event reports and none for the other two, so
`reports` reads all three tables — `room_reports`, `user_reports`,
`event_reports` — straight out of the SQLite database, read-only, with the
server still running.

This is where to confirm that a report Commune sent actually arrived, and that
the reason travelled with it.

## Running the desktop where nobody is looking

`testing/headless/` starts the development build in a headless compositor with
its own session bus, keyring and data folders, and drives it through AT-SPI, a
virtual pointer and screenshots. It is how the desktop half of
`doc/media-saving.md` was run on 17 December 2026 without touching the desktop
of the person at the machine. Its `README.md` has the commands and the five
things that had to be found out the hard way.

It has no microphone, speaker or camera, so `run.sh` sets
`COMMUNE_CALL_TEST_MEDIA` and a call there carries a tone and a bouncing ball
(`doc/calls.md`, "Made-up media for the hidden desktop").

## The streamed media fetch, against the server

`commune-core/src/matrix/media.rs` has one test that is ignored unless asked
for, `streamed_fetch_against_a_homeserver`. It borrows a session — a homeserver
URL, a user ID, a device ID and an access token from a login made with `curl` —
and fetches one media the server already holds, so it reads and sends nothing.
It checks what no unit test can: that the request the core builds itself is
answered, that the length the homeserver announces is the length of the file,
that the bytes are the ones the SDK's own fetch returns, that a fetch stopped
halfway leaves no file and no partial file, and that a media the server does
not have is `Gone`. The variables it wants are in the comment above it.

It cannot check an encrypted media: a session borrowed by token has none of
the room's keys. The decryption is covered by the unit tests beside it, which
encrypt with the SDK's own `AttachmentEncryptor`.

## A second homeserver for one feature

Scheduled messages (`doc/scheduled-messages.md`) need Synapse 1.164 or newer
with `max_event_delay_duration` set, and the homeserver the rigs share may
be older than that and cannot be replaced under them. A second one beside it
takes a minute and touches nothing of the first:

```sh
D=/some/scratch/folder; U="$(id -u):$(id -g)"; I=ghcr.io/element-hq/synapse:v1.167.0
docker run --rm --user $U -v $D:/data -e SYNAPSE_SERVER_NAME=sched.test \
  -e SYNAPSE_REPORT_STATS=no $I generate
printf '\nmax_event_delay_duration: 30d\n' >> $D/homeserver.yaml
docker run -d --name commune-sched-probe --user $U -p 127.0.0.1:8019:8008 -v $D:/data $I
docker exec commune-sched-probe register_new_matrix_user -u sched -p sched-is-testing \
  --no-admin -c /data/homeserver.yaml http://localhost:8008
```

The generated file does not end with a newline, which is what the `\n` in
front is for. The desktop rig signs in to `http://localhost:8019` with
auto-discovery switched off, in a `COMMUNE_HEADLESS` folder of its own; the
emulator reaches it as `http://10.0.2.2:8019`, as a second account beside
the one that is there. `docker rm -f commune-sched-probe` when done.
