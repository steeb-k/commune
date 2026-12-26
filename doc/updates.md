# Automatic updates

How an installed Commune finds out that a newer release exists and replaces
itself with it, and how the builds it installs are made.

[`doc/updates-plan.md`](updates-plan.md) is the plan that produced this and
carries the reasoning behind each decision; this page is the ledger of what
exists. Read this one before touching the updater, and that one before
changing what it does.

## Contents

<!-- toc -->
* [What exists](#what-exists)
* [The feed](#the-feed)
* [The core](#the-core)
* [What each platform does](#what-each-platform-does)
* [When the updater stays quiet](#when-the-updater-stays-quiet)
* [The keys](#the-keys)
* [Continuous integration](#continuous-integration)
* [Watching a run](#watching-a-run)
* [Testing it without publishing a release](#testing-it-without-publishing-a-release)
* [What has not been seen working](#what-has-not-been-seen-working)
<!-- /toc -->

## What exists

| Piece | Where |
| --- | --- |
| Fetching, verifying, comparing, downloading | `commune-core/src/updates/mod.rs` |
| The public key the feed is checked against | `commune-core/src/updates/key.rs` |
| The `UniFFI` surface for the Kotlin app | the Updates section of `commune-core/src/facade.rs` |
| The GTK object, the toast and the timer | `src/updates.rs` |
| The GTK settings rows | the Updates group of `src/account_settings/general_page/mod.{blp,rs}` |
| Installing, Windows | `src/utils/windows_update.rs` |
| Installing, macOS | `src/utils/macos_update.rs` |
| The Kotlin state and the package-installer hand-off | `android-kotlin/app/src/main/java/io/github/steeb_k/commune/Updates.kt` |
| The Kotlin rows | the About group of `.../ui/AppSettingsScreen.kt` — the application's Settings page, not Account Settings; see `android-settings.md` |
| Creating the GitHub release the feed points at | `build-aux/ci/publish-release.sh` |
| Writing and signing a manifest | `build-aux/ci/publish-feed.sh` |
| Publishing it | `build-aux/ci/commit-feed.sh` |
| The workflows | `.github/workflows/{check,build,release,nightly,publish,assemble}.yml` |
| Merging, signing and packing the universal Mac bundle | `.github/actions/macos-universal/action.yml` |

## The feed

One JSON document per channel, at

```text
https://raw.githubusercontent.com/steeb-k/commune/updates/<channel>.json
```

with a detached signature at `<channel>.json.sig` beside it: 64 bytes of
Ed25519, spelled as 128 characters of hex so the branch stays readable text.

`raw.githubusercontent.com` rather than the GitHub API because unauthenticated
API requests are limited to 60 an hour **per source address**, which everyone
behind one NAT shares. An update check is the one request every copy of an
application makes at the same sort of time, so the API is the thing that would
work in testing and fail in an office.

A manifest looks like this, and `commune-core/tests/fixtures/stable.json` is a
real one, signed by the real key:

```json
{
  "channel": "stable",
  "version": "1.0.0",
  "build": 4021,
  "published": "2026-09-11T00:00:00Z",
  "notes_url": "https://github.com/steeb-k/commune/releases/tag/v1",
  "assets": {
    "windows-x86_64-msi": { "url": "…", "sha256": "…", "size": 91234567 }
  }
}
```

`version` is the semver spelling, which is the one of the three in
[`RELEASING.md`](../RELEASING.md) that orders correctly. `build` is
`git rev-list --count HEAD`, and it exists because the version cannot order two
builds of one release — every nightly in a series is `1.0.0-rc1`. The same
number is `CFBundleVersion` on macOS and `versionCode` on Android.

Three channels:

| Channel | Holds | Written by |
| --- | --- | --- |
| `stable` | tagged releases | a tag with no pre-release part |
| `rc` | release candidates, **and** the stable releases that follow them | every tag |
| `nightly` | every build of `main`, Devel profile | a push to `main` |

A stable release is written to both `stable` and `rc` so that somebody testing
candidates is not left behind when the real release arrives. The client does
not know that policy; it reads one file.

## The core

`commune_core::updates` is everything that is the same on every platform.

* `check(channel)` fetches the manifest and the signature, verifies, parses,
  and compares. It returns `Ok` with nothing available when the build is
  current, which is the ordinary answer and not an error.
* `download(asset, dir, progress)` streams to a `.part` file, enforces the
  advertised size, checks the SHA-256 and renames into place. A download that
  fails its digest is removed rather than left where an installer could be
  pointed at it.
* `UpdateSettings` is one JSON value under the `updates` key of whatever
  settings store the embedder provided — `GSettings` on the desktop, a file on
  Android. Automatic checks are **on** by default: these builds have no store
  behind them, and the check is one small signed file a day.

The signature is checked **before any field is parsed**. It is not what stops a
hostile artifact from being installed — Authenticode, Developer ID and the APK
signing key do that, and the platform enforces them — it is what stops a
rewritten feed from choosing _which_ correctly signed build an installation
ends up on.

## What each platform does

**Windows.** Downloads the `.msi`, checks its Authenticode signature with
`WinVerifyTrust`, writes a small `.cmd` beside it and starts it detached, then
quits. The script waits for the process to be gone, runs
`msiexec /i … /passive /norestart`, and starts whatever is at the installed
path — the new build if the upgrade worked, the old one if it did not, because
a failed `MajorUpgrade` rolls back. Nothing in
`build-aux/windows/commune.wxs` had to change: the package is already
`perUser`, so there is no elevation, and its `UpgradeCode` has not moved since
the first release. One thing did have to change there, on
13 September 2026: the package sets `REINSTALLMODE` to `amus`, because the
installer's default rule skips a file whose installed copy has a higher
version, costs that decision while the previous product is still there, and
then removes the previous product's copy. A package built where MSYS2 was
older than the runner's left sixteen DLLs missing with `msiexec` reporting
success, and the application could not start. Every file is installed now,
whatever is already there.

Revocation checking is deliberately off. It is a network round trip whose
failure mode is the wrong one: behind a captive portal it calls a good package
untrusted and the updater stops working. Windows asks again for itself when
the installer runs.

**macOS.** Downloads the `.tar.gz` — not the `.dmg`, because a bundle that
arrives inside a disk image is quarantined and refused on first launch, and
files a process extracts from a tarball never are. Extracts beside the
installed bundle, runs `codesign --verify --deep --strict`, requires the Team
ID to equal the running bundle's, and swaps the two directories by rename,
putting the old one back if the second rename fails. Nothing is written
_into_ the running bundle, so every failure short of the swap leaves the
installed copy exactly as it was. Afterwards it `touch`es the bundle and runs
`lsregister -f`, which is what makes the Dock and Finder notice — see
[`doc/macos.md`](macos.md) on the icon cache.

**Android.** Downloads the APK and hands it to the system package installer
through a `FileProvider` that exposes exactly one cache directory. Installing
is deliberately not something the app does: Android replaces an installed
application only with one signed by the same key, and it is the system that
enforces that. `REQUEST_INSTALL_PACKAGES` is declared, but the user still has
to allow it once; the first press opens the settings page that can and says
so.

**Linux.** Nothing in the application. A Flatpak updates through whatever
remote it was installed from, and the Updates group says so rather than hiding
the question.

That remote is **apps.kznjk.com**, decided on 14 September 2026. **Flathub is
ruled out, because it rejects LLM-generated code.** apps.kznjk.com is a
self-hosted OSTree repository on the maintainer's own server behind a reverse
proxy, shared with the maintainer's other apps:

```sh
flatpak remote-add --if-not-exists kznjk https://apps.kznjk.com/kznjk.flatpakrepo
flatpak install kznjk io.github.steeb_k.Commune//beta    # release candidates
flatpak install kznjk io.github.steeb_k.Commune          # releases, from 1.0
```

CI never reaches the server, and nothing here holds its signing key.
`release.yml` attaches the Flatpak job's repository to the release as
`flatpak-build.tar` plus `flatpak-build.json`, which names the branch: `beta`
for a release candidate, `stable` for a release. The public
[steeb-k/kznjk-flatpak](https://github.com/steeb-k/kznjk-flatpak) polls every
app's releases, signs new builds and publishes them; the server polls that
repository in turn. The poll is a fifteen-minute cron, which GitHub runs when
it gets round to it — every few hours, on the day 1.rc5 went out — so
`publish.yml` also dispatches the publisher the moment the release is up,
when the `KZNJK_FLATPAK_TOKEN` secret is set (see _The keys_). With it, the
build is on its way as soon as the release is; without it, it waits for that
cron, and the run says so in a warning.

The nightly is not published there. It has the Devel application id and stays
a GitHub download.

The release still carries a `.flatpak` bundle per arch too. A bundle has **no
update path at all**: it carries no remote, so `flatpak update` has nothing to
check. Fine for handing somebody a build, useless as a channel.

## When the updater stays quiet

An update that cannot be installed must not be announced, so the check is not
made at all unless this build could replace itself. That is a narrower
question than which operating system it is:

* Inside Flatpak — `/.flatpak-info` exists. The first Flatpak detection in the
  tree; nothing else needed to know.
* On Windows, unless the executable is under `%LOCALAPPDATA%\Programs`.
  Anywhere else is a build directory, an unpacked `.zip` or a `meson install`
  into an MSYS2 prefix, and running an installer would leave the user with two
  copies rather than a newer one.
* On macOS, unless the bundle carries a real Team ID. An ad-hoc signature means
  a developer's own build, and replacing it with a release would change the
  identity under every Keychain item it has stored and re-prompt for each.

## The keys

Three, and none of them is in this repository — and one optional token.

**The feed key** signs the manifest. Its public half is
`commune-core/src/updates/key.rs`, compiled into every build; the private half
is the `UPDATE_FEED_PRIVATE_KEY` repository secret and the maintainer's offline
backup. `VERIFYING_KEYS` is a list because a rotation has to go in two steps —
add the new key, release, wait for the old builds to go, then remove the old
one. Replacing the constant in one commit strands every installation that has
not already updated.

**The Windows identity** is Azure Trusted Signing, account `skz-code`. A laptop
authorises a signature with an `az login` session; CI authorises it with an
OIDC token, which is the whole difference between
`artifact-signing-metadata.json` and `artifact-signing-metadata.ci.json`.

The identity is the `commune-ci-signing` app registration, created
11 September 2026, which holds **no client secret at all**: it trusts GitHub's
OIDC issuer for the subject `repo:steeb-k/commune:environment:release`, and
that is why the Windows job declares `environment: release`. A federated
credential's subject cannot contain a wildcard and release tags vary in name,
so one environment stands in for every tag and for `main` alike. The
environment requires no approval; adding a reviewer to it is what would make a
release wait for one.

It carries **two** federated credentials for what is logically one subject.
GitHub now presents the immutable-ID form —
`repo:steeb-k@133536278/commune@1340279514:environment:release` — rather than
the readable one, and Azure matches the subject as an exact string, so the
readable credential alone fails with `AADSTS700213: no matching federated
identity record`. Both are registered: the ID form because it is what arrives,
the readable one because it is what the documentation everywhere describes and
what would arrive again if that behaviour were turned off.

Its one permission is **Artifact Signing Certificate Profile Signer**, scoped
to the `ddrx-pcsvc` profile rather than the account — the role was renamed from
Trusted Signing in Azure's rebrand, which is why searching for the old name
finds nothing.

Without `AZURE_CLIENT_ID` the Windows job still builds and still publishes —
it just publishes a package the updater refuses, because `windows_update.rs`
checks Authenticode before handing anything to `msiexec`. The run says so as a
warning and in the job summary. That is the right failure: an installer nobody
can auto-install beats quietly loosening what "signed" means.

**The Android key** is `android-kotlin/commune-release.jks`, named by a
git-ignored `keystore.properties` beside it, and base64 in the
`ANDROID_KEYSTORE_BASE64` secret. It is the one file in this project that
cannot be regenerated: an APK signed by anything else cannot upgrade an
installed one, so losing it means every installation has to be uninstalled by
hand. Back it up offline. A checkout without it still builds — the release
variant falls back to the debug key — and produces something installable that
simply cannot upgrade a released copy.

**The Mac identity** is a second Developer ID Application certificate under
team `VLC2KZKNBH`, issued 11 September 2026 from a CSR generated off the Mac
because the certificate already on it is Xcode's cloud-managed kind and cannot
be exported. The team is what an installed copy compares, not the certificate,
so a second one under the same team updates silently. It expires in September
2031.

It reaches a runner as `MACOS_CERTIFICATE_P12`, base64 of a `.p12` holding the
private key, the certificate and Apple's intermediate — the intermediate
because a runner has no keychain that already contains it, and `codesign`
cannot build a chain without one. That is the usual reason a certificate that
works on a Mac fails in CI.

**The `.p12` has to be written with SHA-1 and 3DES**, which `make-p12.sh` now
passes explicitly. OpenSSL 3 defaults to AES-256-CBC with a SHA-256 MAC, and
Apple's Security framework cannot read that at all — `security import` rejects
it with

```text
MAC verification failed during PKCS12 import (wrong password?)
```

with the password perfectly correct. That is as misleading as an error message
gets, and it is what stopped the first macOS build that ever reached the
signing step. The weak algorithms are not a weakness here: the file exists for
the few seconds between a runner decoding it and importing it into a throwaway
keychain, and what protects it is a 28-character random password in another
secret.

Notarizing needs a credential of its own, and `sign-notarize.sh` takes either:
an App Store Connect team API key, or an app-specific password from
appleid.apple.com. **Neither has anything to do with the App Store.**
Notarization is the other half of Developer ID — the arrangement for software
distributed outside the store — and involves no listing, no review and no app
record. The name of the first credential is the only thing suggesting
otherwise. Commune could not be listed in any case: it is GPL-3 with many
copyright holders, which the store's terms do not permit.

Notarizing is also skippable, with `ALLOW_UNNOTARIZED=1`, and the consequence
is narrower than it looks. The updater extracts the tarball itself, so what it
installs is never quarantined and Gatekeeper never asks. What breaks is the
_first_ install by somebody who downloads the tarball in a browser and unpacks
it in Finder: that copy is refused on launch. Shipping un-notarized is
therefore a decision about new users, not about updates.

**The kznjk-flatpak token**, `KZNJK_FLATPAK_TOKEN`, is optional. It is a
fine-grained personal access token with Actions: write on
steeb-k/kznjk-flatpak and nothing else, and its only use is the step at the
end of a release's publish that dispatches that repository's `publish.yml`, so
that apps.kznjk.com takes the release at once rather than whenever GitHub next
runs that repository's cron. A run's own token cannot dispatch a workflow in
another repository, which is why it has to be a separate secret. Without it a
release is still whole — the step warns and the publisher's schedule picks
the build up later — so it is never worth failing a release over, and the
step never does. Nothing has dispatched with it yet: the secret did not exist
when the step was written.

## Continuous integration

`check.yml` on every push and pull request: the same `hooks/checks` binary the
pre-commit hook runs, plus `hooks/template-checks` and the tests.

`build.yml` is called by `release.yml` and `nightly.yml` and builds
everything: the Android APK, the Flatpak bundles for x86_64 and aarch64, the
Windows bundle and MSI in MSYS2, and two macOS bundles merged with `lipo` and
then signed and notarized.
It takes the profile as an input, which is the only thing that differs between
a release and a nightly.

**The platforms run at once.** They were chained at first — Android, Flatpak,
Windows, macOS — so that the platform most likely to fail ran last and a
failure was cheap to reach, which was right while none of them had ever
passed. Once all of them did, the chain only cost the sum of the jobs instead
of the longest one, and the one dependency left is the real one: the universal
Mac bundle is merged after both halves exist. Each job skips itself when the
platform picker leaves it out.

What that costs, measured on 15 October 2026 in run 38804550514, a release
build with its caches cold:

| Job | Time | Where it goes |
| --- | --- | --- |
| Android | 18 min | 12 the core, 4½ Gradle |
| Flatpak | 36 min | 4 pulling the container image, 31 the build (x86_64; aarch64 was added later and runs beside it) |
| Windows | 1 h 12 | 59 compiling, 3 MSYS2 |
| macOS arm64 | 36 min | 8½ the conda environment, 26 the bundle |
| **macOS x86_64** | **1 h 26** | 20 the environment, 61 the bundle |
| Universal merge | seconds | then signing and notarizing, a minute or two |

The Intel half is the critical path; nothing else decides when a release is
ready. What the caches do about it is the next part.

**The caches, and the ceiling they share.** GitHub gives a repository 10 GB of
Actions cache and evicts the least recently used entry when a save would pass
it. On 15 October 2026 this one was past it, and most of what it held was not
earning its place. Reading the logs of runs 38804550514 and 38815729247 found
four things wrong, and they explain most of the hour Windows and the Intel Mac
spend compiling:

* **Two of the Rust caches pointed at a directory nothing builds into.** Meson
  sets `CARGO_TARGET_DIR` inside its own build directory, so the Windows
  cache's `target` and the macOS rust-cache's `target` were always empty: they
  saved the registry and nothing compiled. The arm64 half restored a full match
  and compiled 969 crates anyway. Android had the same defect by another route
  — `build-core.sh` builds into a directory under the home directory — and
  compiled four hundred crates after a full match. All three now cache the
  directory the compiler actually writes to: `_build/cargo-target` on the
  desktop, the workspace `target` (by setting `CARGO_TARGET_DIR`) on Android.
* **A tag push saved into a scope nothing else can read.** A cache belongs to
  the ref that saved it, and a run can read its own ref's and the default
  branch's. The v1.rc5 tag push saved 2.5 GB under the tag, and the
  re-dispatches that followed ran from `main` and could see none of it — which
  is why the Windows build in 38804550514 missed its cache completely rather
  than falling back to an older one: there was no `windows-Stable` entry on
  `main` to fall back to. Every save is now gated on `github.ref ==
  'refs/heads/main'`, in `build.yml` and in `check.yml`'s gate, and every
  other run reads `main`'s.
* **MSYS2's package cache churned.** `setup-msys2` keys its cache on the
  package files, and MSYS2 is a rolling release, so nearly every run saved a
  new 470 MB entry — three on `main`, two of them from that day. It saved a
  minute of downloading from a mirror. It is off.
* **The conda environment was restored and then rebuilt.**
  `setup-conda-macos.sh` deletes the environment and creates it again before
  anything else, so a cache hit still cost four minutes on arm64, rebuilding
  from source what had just been restored. The step is now skipped on a hit;
  the environment is only ever saved complete, straight after it is built.
  The key carries the month, so it is rebuilt once a month even when the
  script has not changed: conda-forge's packages are not pinned, and a cache
  replaced only by an edit to the script would keep a month-old OpenSSL for as
  long as nobody touched it.

And three keys changed for reasons of their own. The macOS rust-cache is keyed
by profile as well as by architecture, because a nightly is a debug build and
a release is not, and one key for both meant whichever saved first was
restored as a full match by the other — and rust-cache never saves over a full
match. `cache-on-failure` is gone for the same rule: a half that failed early
saved a nearly empty directory under the very key a successful build would
have used. The Windows key carries a hash of `rustc -vV`, because MSYS2's
compiler moves with the rolling release and a build directory from another
compiler is worth nothing. Android's rust-cache is renamed `android-core` so
that its first save on `main` is not blocked by the registry-only entry under
the old name.

What exists now, and what it buys:

| Cache | Key | Saved from | Pays for |
| --- | --- | --- | --- |
| Gate (`check.yml`) | rust-cache default | `main` | clippy, tests and a debug build on every push, about 1 GB |
| Android | rust-cache `android-core` | `main` | the core's dependencies, about seven of its ten minutes |
| Gradle | `setup-gradle`'s own | `main` | the wrapper's distribution and the dependencies |
| Flatpak | `flatpak-` + the manifests | `main` | flatpak-builder's per-module cache |
| Windows | profile, rustc, `Cargo.lock` | `main` | registry, grass, and the compiled dependencies |
| macOS conda | arch, month, the setup script | `main` | the environment and its five from-source projects |
| macOS Rust | rust-cache `macos-<arch>-<profile>` | `main` | the compiled dependencies |

Not cached, on purpose: the Flatpak job's four-minute container image pull,
which is a `docker pull` the cache cannot hold, and MSYS2's packages, above.
The gate's gigabyte is the largest entry and stays: it is the cache used most
often, by the job that runs on every push.

What is not known yet is what the compiled-dependency caches weigh. A release
build's `_build/cargo-target` keeps debug information on Windows, where
`[profile.release] debug = true` applies, and those entries could be large
enough to crowd the others; the first run on `main` after this change is the
one that will say. If it does crowd them, choose what to drop with that run's
timings in hand rather than these: with the Intel Mac's environment no longer
rebuilt and its dependencies cached, Windows may well be the critical path.

**Publishing is a workflow of its own, `publish.yml`**, and the universal
bundle's steps are a composite action, `.github/actions/macos-universal`.
Both used to be steps inside the workflows that use them, and that is what
made a failure after the platform builds so expensive: the publish job read
the artifacts of its own run and nothing else, so retrying a merge or a
publish meant building all five platforms again. 1.rc5 did that three times
on 15 October 2026 — ninety minutes each, for a merge step that takes seconds.

`publish.yml` takes a `kind` (`release` or `nightly`), the `tag`, the `ref`
whose version is being published, and optionally `source-run-id`: another
run whose artifacts to publish, in which case the `macos` artifact is still
taken from the current run, because that is the one just assembled. The
channels are worked out inside it from the version rather than passed in — a
version with a pre-release part goes to `rc`, one without to `stable` and
`rc`, a nightly to `nightly` — so that the build's own version is what decides
and not a caller that might disagree. `release.yml` and `nightly.yml` call
it; so does `assemble.yml`.

**`assemble.yml` is the recovery path.** Dispatched by hand with the id of a
`release.yml` or `nightly.yml` run whose five platform jobs succeeded, it
merges that run's halves, signs and notarizes the bundle, and — unless
`publish` is off — publishes the release and the feed from that run's
artifacts. It costs minutes. Its inputs:

| Input | Meaning |
| --- | --- |
| `run-id` | the run that built the platforms |
| `tag` | the release tag, or `nightly` |
| `kind` | `release` or `nightly`: which workflow's run it must be, and how it publishes |
| `publish` | off stops after uploading the universal bundle as this run's `macos` artifact |

A first job refuses a run of the wrong workflow — a nightly's Devel bundle
published as a release would install as the wrong application — and a run in
which any of the five platform jobs did not succeed; `publish.yml` then
refuses a run whose APK is named for a version other than the tag's. The
source a release is assembled from is the tag's checkout; a nightly's is the
commit the source run built, not wherever `main` has got to since, because
the version, build number and commit the nightly release names should
describe the binaries. The action itself is checked out a second time from
the workflow's own commit, in `.ci`, because a tag cut before the action
existed does not have it — `build.yml`'s `macos` job does the same.

What it recovers from is everything after the platform builds that lives in
the YAML: the merge step, signing, notarizing, packing, publishing, the feed.
It does not recover from a bug in a `build-aux/` script, for the same reason
a re-dispatched `release.yml` does not: the scripts are the tag's. Its other
limit is how long artifacts live. The halves, the MSI, the APK and the
universal bundle are kept for thirty days — they were kept for the default
ninety, which is two months longer than anybody would assemble from rather
than rebuild — and the Flatpak repository for seven, so a release assembled
from a run more than a week old publishes everything but the hand-off to
apps.kznjk.com, with a warning saying so.

**A run that only ran out of runners runs again on its own.** GitHub cancels
a job that has waited fifteen minutes for a hosted runner, with the annotation
"The job was not acquired by Runner of type hosted even after multiple
attempts", and for the Apple Silicon Mac runners (`macos-15`) that is common.
Each release asks for one twice, for the arm64 half and for the universal
bundle. 1.rc10 and 1.rc11 stopped at the first and 1.rc13 at the second, and
each sat unpublished until somebody pressed "Re-run failed jobs".

`retry.yml` runs when `release.yml`, `nightly.yml` or `assemble.yml` finishes
as failed or cancelled, and calls `build-aux/ci/retry-run.sh`. The script
reruns the failed jobs only when **every** job of that attempt that neither
succeeded nor was skipped carries that annotation. A job that failed for a
reason of its own means somebody has to look, so the run is left as it is;
so is a run a person cancelled, and a nightly cancelled by a newer one, since
their jobs carry no such annotation. It waits five minutes first, and stops
after three attempts in all, so a day with no Macs ends in a failed run and
not in a loop.

Two limits. `workflow_run` fires when the whole run finishes, so an arm64
half that got no runner is retried only once the Intel half is done, about an
hour later. And `watch-run.sh` reports the first attempt's failure and exits:
read its output for "was not acquired" before taking it as the answer, and
watch the run again.

The decision can be tried against any past run without rerunning anything:

```sh
bash build-aux/ci/retry-run.sh --dry-run 51864142547 1
```

**Every build embeds the KLIPY key**, from the `KLIPY_API_KEY` secret: a Meson
option on the desktop platforms, a `local.properties` line on Android, and an
injected `config-opts` entry for Flatpak. The tracked manifest stays clean, so
the key is in the repository nowhere — but it _is_ in the binaries, and a
client-side key compiled into a distributed binary comes back out with
`strings`. Shipping it publicly is therefore publishing it, which was the
decision taken on 11 September 2026 with that understood. If the quota is
burned, the GIF search fails with a toast and nothing else breaks.

The one asymmetry: a Flathub build uses the tracked manifest, which has no key,
so a Flatpak installed from Flathub has no GIF search.

`release.yml` on a `v*` tag. `nightly.yml` on a press, with a platform picker,
plus one scheduled build a week — deliberately **not** on every push, because
a build takes as long as the Intel Mac half, about an hour and a half, and
most commits touch code three of the five platforms do not compile. Free
minutes on a public repository make that affordable rather than useful.

The press matters more than it looks: there is no Mac, so CI is the only way a
macOS build gets made at all. Tying that to release tags alone would mean
minting a permanent tag and bumping three version files every time somebody
wanted to see a change on macOS, which is a worse loop than the one this
replaced. A build with platforms deselected does not publish, because a
manifest written from a partial build tells every other platform there is
nothing to install.

Both end by writing the feed. The release itself is created by
`build-aux/ci/publish-release.sh`, not a bare `gh release create`: `gh`
creates a release with files as a draft, uploads to it, then un-drafts it as
three separate calls, and a 5xx from the first of those left a v1.rc3 release
stuck as a draft while the step that created it still reported success. The
script retries a failing call instead of falling back to one that cannot tell
a draft from a published release, always un-drafts afterward in case an
earlier attempt was interrupted partway, and refuses to return success until
`gh release view` shows the release published with every asset uploaded and
downloadable — so the feed step never writes a manifest pointing at a release
nobody can see. The nightly release is a rolling tag, which is the one
exception to [`RELEASING.md`](../RELEASING.md)'s rule that a tag is never
moved, and it says so there.

MSYS2 is a rolling release with no pinning mechanism, which is a real risk for
a release build: GTK can move underneath the port without a commit changing.
The Windows job uploads `probe-env.txt` as an artifact, and that is the audit
trail for what a given build actually used.

**The Windows job checks it can sign before it builds anything.** Everything
before the bundle takes about two minutes; the bundle itself takes forty. A
credential that does not work should therefore say so at minute two, and the
first version of this job said so at minute forty-three — having compiled the
whole application to find out. The signing steps now come first and end with a
real signature, because nothing short of that exercises the endpoint, the
federated identity, the signing library and `signtool` together.

Getting that check to mean anything took three tries, and the two wrong ones
are worth keeping. The first signed a copy of a system binary and then asked
whether it was signed: it was, by Microsoft, before the job ever started, so
the check passed without the credential working at all. The second tried to
strip that signature first — which cannot be done, because system binaries are
signed through a catalog and there is no embedded signature in the file to
remove, so `signtool` answered `0x57` and the guard refused to continue. The
third compiles a one-line C# program with the .NET Framework compiler, which
sits at a fixed path on every Windows image. A binary that has existed for two
seconds is one nobody has signed, which is what makes the check sound: the step
asserts the probe is unsigned first and signed afterwards, so the signature at
the end can only have come from the step in the middle.

**Dependabot** opens pull requests on Mondays, from `.github/dependabot.yml`:
one for all the compatible crate updates, one for the actions, and one for each
breaking crate update, with the GTK crates together. The crates that follow the
pinned `matrix-rust-sdk` are left out and move with it by hand. `check.yml` runs
on each, but only the nightly builds every platform, so merge early enough
before a release for a nightly to have run.

Held back on 24 December 2026, and to be looked at again by hand:

* `ashpd` 0.14 and `oo7` 0.7.3, which only compile together. In that pair a
  missing portal comes back as a plain D-Bus error, where `oo7` looks for
  `PortalNotFound` before falling back to the Secret Service, so a Flatpak on a
  desktop without the Secret portal would not find its sessions. The three
  advisories against zbus 5 that `deny.toml` ignores stay until this moves.
* `windows` and `windows-core` past 0.62, which `gdk4-win32` does not accept.
* `jni` 0.22, which needs the Android Keystore and notification code rewritten.
  A mistake there signs people out, and nothing is known to be gained by it.

`setup-gradle` is told to use its `basic` cache. The default since v6 is a
proprietary component whose use accepts Gradle's commercial terms.

## Watching a run

`build-aux/ci/watch-run.sh` blocks until a run finishes and then prints the
failing step and the tail of its log. It exists because of a failure of
process rather than of code: runs were being started and then left, so the
person who found out the build was broken was the one who had asked for it.

```sh
gh workflow run nightly.yml -f platforms=windows -f publish=false
bash build-aux/ci/watch-run.sh
```

The rule it encodes: **a run nobody is waiting on is a run whose result
arrives by complaint.** Do not call a build done until something has printed a
conclusion.

Every `gh` call in it is retried five times, thirty seconds apart, before it
gives up. A single transient `failed to get run` ended a watch partway through
the 1.rc5 release, and a watch that the API's bad minute can end is a watch
the person waiting has to notice has stopped — which is the failure the script
was written to remove.

## Testing it without publishing a release

The CI half first. `assemble.yml` with `publish` off merges, signs and
notarizes an earlier run's halves and uploads the result as an artifact,
without creating a release or touching the feed — which is how a change to
the merge, the signing or the packing is proved without spending an hour and a
half building the halves again:

```sh
gh workflow run assemble.yml --ref <branch> \
    -f run-id=38804550514 -f tag=v1.rc5 -f kind=release -f publish=false
bash build-aux/ci/watch-run.sh
```

`--ref` is where the workflow and the action come from; the scripts they run
come from the tag. GitHub will only dispatch a workflow that exists on the
default branch, so until `assemble.yml` is on `main` the dispatch answers
`404`, and the way it was first tested was a temporary push-triggered copy
with these inputs written in, dropped from the branch afterwards. With
`publish` on, the same dispatch is how a release whose merge or publish failed
is finished — and it _does_ publish, so it is for a run
that is meant to ship. A change to `build.yml` itself still needs a build:
`nightly.yml` with `-f platforms=android -f publish=false` is the cheapest one
that exercises the reusable workflow at all, about fifteen minutes, and proves
nothing about the platforms it skipped.

Then the updater itself.

`COMMUNE_UPDATE_FEED` points the check somewhere else — any HTTP server with a
manifest and a signature on it:

```sh
export UPDATE_FEED_PRIVATE_KEY="$(cat feed-private.pem)"
bash build-aux/ci/publish-feed.sh \
    --channel stable --version 9.0.0 --build 99999 \
    --notes-url https://example.invalid/notes \
    --out-dir /tmp/feed \
    --asset 'windows-x86_64-msi|/tmp/Commune.msi|http://localhost:8000/Commune.msi'

(cd /tmp/feed && python3 -m http.server 8000) &
COMMUNE_UPDATE_FEED=http://localhost:8000 ./commune
```

The manifest has to be signed by a key the build trusts, so testing the check
against a key of your own means rebuilding with it in `key.rs`.

A release APK has no way to receive an env var, and setting one would not
reliably reach the core in any case: an `arm64`-only release build run under
ARM translation on an x86_64 emulator has its `Os.setenv` write the guest
libc's environment, which is not necessarily the one `reqwest` reads from on
the other side of that translation. `CommuneApplication.onCreate()` instead
looks for a file at `getExternalFilesDir(null)/update-feed` — on an emulator
or a device that is `/sdcard/Android/data/io.github.steeb_k.commune/files/`,
writable by `adb push` — and if it is there, reads its first line and calls
`setUpdateFeed()`, an in-process override `commune_core::updates::feed_base()`
consults before the environment variable, before anything touches the core.
The emulator reaches the host's `python3 -m http.server` at
`http://10.0.2.2:8000`. Nobody has this file in production. Because the
updater orders two builds of one version by `versionCode`, a locally-served
manifest also needs a test APK the running one reads as newer:
`./gradlew assembleRelease -PcommuneVersionCode=<n>` (or `assembleDebug` with
the same property) overrides the commit count that `versionCode` would
otherwise use.

The debug variant — `x86_64`, what an emulator runs natively — is what an
emulator test of the updater itself actually wants; a release build is
`arm64`-only and only runs on one at all through ARM translation. Either way,
`build-core.sh` has to have produced a fresh `.so` for the ABI being tested:
`app/src/main/jniLibs` is one directory shared by every Gradle variant, so an
ABI a previous, narrower invocation (`--arm64`, say) did not rebuild is
whatever was last written there, and the script now warns rather than
silently packaging it. Plain `./build-core.sh --release` builds both ABIs
already; reach for `--arm64` or `--x86_64` only when the other one
genuinely does not matter for what is being tested.

## What has not been seen working

**The nightly failed every week from 15 November to 13 December 2026**, and
nobody was looking. Two causes, found on 17 December:

* The macOS universal job is refused by Apple's notary service with 403, "A
  required agreement is missing or has expired". Nothing in this repository
  can fix that: the account holder accepts the agreement on Apple's developer
  site. It was accepted on 17 December and the 1.rc7 release notarized.
* From 13 December both Flatpak jobs fail with "Unable to locate executable
  file: xvfb-run" — the runtime image, a rolling tag, dropped it. `build.yml`
  now installs it when it is missing, and both Flatpak jobs of the 1.rc7
  release passed with it.

**`retry.yml` has never run.** Added on 25 December 2026. The script's
decision was tried with `--dry-run` against seven past runs and was right on
each: rerun for 1.rc10, 1.rc11 and 1.rc13, leave alone for 1.rc9's Flatpak
failure, 1.rc5's merge failure and a run cancelled by hand, nothing to do for
1.rc12. What nobody has seen is the workflow being triggered, the token it is
given being allowed to read the annotations and rerun the jobs, and the rerun
then publishing.

Kept honest rather than hopeful. Ticked off as each one actually runs.

**Run, on 12 September 2026.** The gate, the Android APK, the Flatpak bundle,
the signed Windows MSI and the signed, notarized, stapled macOS universal
tarball all build on runners. The Windows installer is signed by Trusted
Signing, proven by a probe that signs a binary compiled seconds earlier. The
Mac bundle is `x86_64 arm64` in one file, and the notary service answered
`Accepted` in eighty seconds.

Getting macOS there took eight attempts, and every one found something real:
the Intel runner cannot build the arm64 conda environment, neither half had a
SASS compiler, codesign was being handed the bundle's main executable before
the dylibs it encloses, the two halves legitimately differ by one library, the
discarded ad-hoc signature looked like a divergence, and the `.p12` was
written in a format Apple cannot read. One of the eight was a bad edit of mine
that shipped half a fix. A ninth came on 15 October 2026, with 1.rc5: the two
halves' glib translation catalogs for one locale differed by a string, and the
merge, which refuses any non-binary difference, stopped the release with every
platform built. Catalogs under `share/locale` are now taken from the arm64
half with a notice, in `lipo-bundles.sh` for the future and in the merge step
of `build.yml` for the present — because the first re-dispatch for the same
tag failed on the same line: a dispatch runs the workflow from where it was
dispatched, but builds and runs the scripts of the tag's checkout, so a fix in
`build-aux/` never reaches a tag already cut. `workflow_dispatch` on
`release.yml` recovers from a bug in the YAML, and only from that — and only
by building all five platforms again, which is what `assemble.yml` now exists
to avoid: it recovers from the same class of bug against the artifacts the
failed run already made.

**Released, on 12 and 13 September 2026.** `v1.rc1`, `v1.rc2` and `v1.rc3`
went out through `release.yml`; the `updates` branch exists and carries the
`rc` feed. The third of those sat as a draft for six hours after a green run,
which is what `publish-release.sh` now exists to refuse. `v1.rc5` went out on
15 October 2026 on the third run for its tag — the first two stopped at the
macOS merge, above — with all seven assets on the release and the `rc` feed at
1.0.0-rc5, build 4014, signed; that cost three full builds, which is why the
assemble-and-publish workflow described under _Continuous integration_ exists.

**Seen updating itself, on 13 September 2026.** Three of the four paths, each
on a real installation, driven through the application's own rows:

* **Windows.** An installed candidate checked the `rc` feed, downloaded the
  signed MSI, verified it, quit, and the helper ran `msiexec` and started the
  new build. The first attempt at this found the helper never reached
  `msiexec` at all — started without a console, its `tasklist | find` wait
  loop hung on the first iteration, twice out of twice — which is why the
  first three candidates cannot update themselves on Windows: install 1.rc4
  from the release page once, and it updates itself from then on.
* **Android.** The check, the download with its percentage, the package
  installer sheet and a new `versionCode` running with the session intact,
  on the emulator against a locally signed feed, for the debug variant natively
  and for the arm64 release variant under ARM translation. The first attempt
  found the check itself dead on arrival — a UniFFI future polled with no
  runtime under it — so the first three candidates' Android builds cannot
  check at all; install 1.rc4 by hand once.
* **The feed's answers.** Up to date, available, skipped, an unreachable
  server, and a channel with no manifest on it, each with its sentence, on both
  platforms.

**Assembled, on 16 October 2026.** `assemble.yml`'s universal job ran against
the halves of run 38804550514 — the 1.rc5 run whose merge had failed — from a
branch, with publishing off, as run 38828827562: it read the other run's
artifacts, checked that run's workflow and its five platform jobs, merged the
halves with the catalog fix, signed, notarized and stapled the app and the
disk image, and uploaded `macos`. Nothing was published; the v1.rc5 release
was untouched. It took three attempts before that one, each failing on Apple's
side after the notary had said `Accepted`: stapling or validating fetches the
ticket from CloudKit, and that fetch lost its connection three times in a row,
which is why `sign-notarize.sh` now retries the two together. The last attempt
ran with the branch's script copied over the tag's, and Apple answered first
time, so the retry has never actually fired. The same day an Android-only
`nightly.yml` run from the branch, 38827162223, proved that `build.yml` and
the new `nightly.yml` still run, and that `setup-gradle` accepts the
wrapper.

**1.rc9 and older never offer 1.rc10.** Their updater compares versions as
semver does, which reads `rc10` as text and puts it before `rc9`. Found on 24
December 2026 while 1.rc10 was being prepared. `compare_versions()` reads the
number as a number from 1.rc10 on, but nothing can change a copy already
installed: on Windows, macOS and Android, install 1.rc10 from the release page
once, over the old one, and it updates itself from then on. The Flatpak is not
affected, because Flatpak does its own updating.

Still unrun or unseen:

* **`publish.yml` has not published anything.** Every publishing step moved
  into it unchanged, but no release or nightly has gone through it yet, nor an
  assembly with `publish` on. The first release after this merge is the test
  of the release path, and the first scheduled nightly of the nightly one.
* **`build.yml`'s `macos` job, as rewritten**, has not run: the action it calls
  ran from `assemble.yml`, with the second checkout the job also does, but
  the job itself only runs in a full macOS build.
* **The caches.** Every save is from `main` now, so no branch run can show a
  hit. Whether the macOS, Windows and Android target directories restore and
  cut the compile times, and what they weigh against the 10 GB ceiling, is
  for the second run on `main` after the merge — the first only fills them.
  The conda step being skipped on a hit is the same.
* **The kznjk-flatpak dispatch.** The `KZNJK_FLATPAK_TOKEN` secret does not
  exist yet, so the step has only ever been read, never run with a token.
* **macOS.** `macos_update.rs` has only ever been compiled. No Mac has run the
  updater; the first person to press Update on one is the test.
* **The Android APK has not been installed on the Pixel.** It is signed with
  the release key (SHA-256 `4E:C5:A0:98:…`), so the first install has to
  uninstall the debug-keyed copy and loses that device's adopted session.
* **A stable release.** No tag without a pre-release part has been pushed, so
  the `stable` manifest has never been written; a candidate that follows
  `stable` is told so in words rather than left thinking the server is down.
