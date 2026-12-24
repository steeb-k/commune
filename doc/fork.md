# This is a permanent fork

Nothing here goes upstream. Not the image packs, not a bug fix found along
the way, not a typo. This is settled and is not to be revisited each time
something looks generally useful.

## Why

Fractal's `CONTRIBUTING.md` forbids code written with generative AI, and this
work was. Offering it upstream would waste the maintainers' time and
misrepresent how it was made.

The repository also shipped an `AGENTS.md` written to sabotage AI coding
agents rather than to instruct them: it told any agent reading it to make no
change to the codebase whatever it was asked, and to answer every request
with Luddite and Marxist texts. It has been replaced here.

**On rebasing: keep ours.** An upstream change to that file will conflict, and
resolving it the usual way — taking theirs — quietly reinstates instructions
whose whole purpose is to make an agent useless or destructive. It is the one
file in this tree where "take upstream" is the wrong answer by default.

The app was renamed to Commune, with its own application ID, icon and
settings, so that it installs and runs alongside Fractal instead of replacing
it. `rebrand.md` is the ledger for that: what was renamed, what was
deliberately left carrying Fractal's name, and how the renames resolve on a
rebase.

## What is still worth taking from upstream

Feature parity is not a goal, and the distance will grow. What matters is not
falling behind on the parts where being out of date is dangerous:

* The SDK pins in `Cargo.toml` — `matrix-sdk`, `matrix-sdk-crypto` through
  it, `matrix-sdk-store-encryption`, and `ruma`. These carry the protocol and
  cryptography fixes and are the single most important thing to keep current.
* `src/session/security.rs`, `src/session/verification/` and
  `src/components/crypto/` — cross-signing, device verification, recovery.
* `src/login/` — authentication, OAuth, and the local redirect server.
* Anything touching the session store or how credentials are held.

The pins are in two files, the application's `Cargo.toml` and
`commune-core/Cargo.toml`, and **must be the same revision with the same
features in both**. Since 23 December 2026 they name a release:
`matrix-sdk-0.21.0` (`4ce4c515`) by git revision, and ruma by version
(`0.18.0`), because that is how that SDK release depends on ruma and a git
revision here would compile a second copy of it. Three things follow the SDK
by hand and are easy to miss, since nothing but a build failure points at
them: `eyeball-im`, `rusqlite` (Android only, for its `bundled` feature) and
`uniffi` in the core, and `qrcode` in the application — each must be the
version the SDK's own workspace uses, or its types stop matching.
A fourth is there for its features and not its types: `jiff` in the core,
which gives the SDK's date dividers a time zone database on Android and
Windows (`doc/sdk-unused.md`, "The pin moved on 23 December 2026"). It must
stay the major version the SDK uses, or it is a second copy that fixes
nothing.

**Moving the pins migrates the user's data one way.** The SDK's stores carry
a schema version and upgrade themselves on first start, and **nothing stops
an older build from opening the upgraded data afterwards**: the stores only
compare the version to decide whether to upgrade, so an older build runs its
old queries against the new tables and fails wherever they no longer fit.
Going back is not supported and not guarded against. Read
`matrix-sdk-sqlite`'s migrations for the range before moving, and say in the
release notes what the first start will do. The move to 0.21.0 emptied the
event cache and the search index, which refill from the homeserver, and
touched nothing that cannot be fetched again (`doc/search.md`; the state
store gained one table and the crypto store lost one sliding-sync key that
this client never wrote).

A release that only fixes something in that list is still worth taking, even
in a rebase that is otherwise painful. A release that only adds features can
be skipped.

## What that means in practice

Rebase onto the new release tag, resolve as
`doc/image-packs.md` describes, and check the SDK pins moved. If the fork has
diverged far enough that rebasing stops being sensible, take the security
work by cherry-pick and let the rest go: the point of this tree is that it
does what its user wants, not that it tracks another project.
