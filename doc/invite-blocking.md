# Blocking all invitations — downstream implementation notes

Item 5 of `doc/sdk-0.21-plan.md`, built 25 December 2026: one switch that
makes the homeserver refuse every invitation to the account. Until now the
only defense against invitations was to ignore the people sending them, one
at a time and after the fact.

## What it is on the wire

Global account data, `m.invite_permission_config`, with
`"default_action": "block"`. In the specification since version 1.18
(MSC4380). **The homeserver does the refusing**: an invitation to a blocking
account fails for the inviter with `M_INVITE_BLOCKED`, and nothing reaches
this client at all. There is no list of what was refused and nothing to
review afterwards.

It is all or nothing. Blocking only strangers — people one shares no room
with — is MSC4494, which is still a proposal, and is not built.

## Only where the homeserver does it

The setting is account data, so a homeserver that has never heard of it
stores it and goes on delivering invitations. A switch that does that is
worse than no switch, so **the row is hidden unless the homeserver says it
acts on it** — `invite_blocking_is_supported()` in
`commune-core/src/session/global_account_data.rs`:

* it advertises version 1.18 or later, **or**
* it lists `org.matrix.msc4380.stable` among its unstable features, which is
  how Synapse says it knows the final name before it claims the version.

`org.matrix.msc4380` alone, the proposal's own name, does not count: the SDK
writes the final event type, which such a homeserver would ignore. If
`/versions` cannot be asked, the row stays hidden.

Our homeserver (Synapse 1.167) and the test homeserver (1.163) both list the
stable flag.

## Writing it without losing what else is there

`GlobalAccountData::set_invites_blocked()` does not use the SDK's
`set_invite_permission_config()`, which writes a content that has one field
and so drops every other key. It reads the raw account data, sets or removes
`default_action`, and writes the rest back as it was
(`invite_permission_content()`). Another client's keys, or a later
version's, survive this client's switch.

Reading is the SDK's `observe_invite_permission_config()`, so a change made
on another device moves the switch here. Anything in `default_action` other
than `block` reads as "not blocking", as the specification says.

## Where it shows

* **Desktop:** Account Settings ▸ Safety, under Show Avatars for Invites:
  **Block All Invitations**. The row goes busy while the homeserver is asked,
  and a refusal puts it back and says so in a toast.
* **Android:** Account Settings ▸ Privacy, above Ignored Users, the same
  words. It is on that page and not in the application's settings because it
  is stored on the homeserver (`doc/android-settings.md`).

Invitations already received are not touched: they stay in the room list
until answered.

## Files

| File | What |
| --- | --- |
| `commune-core/src/session/global_account_data.rs` | The two observables, `set_invites_blocked()`, the support test and the unit tests |
| `commune-core/src/facade.rs` | `invite_blocking()`, `set_invites_blocked()`, `FfiInviteBlocking` |
| `src/session/global_account_data.rs` | The two properties mirrored from the core |
| `src/account_settings/safety_page/mod.rs`, `.blp` | The row |
| `android-kotlin/.../CommuneState.kt`, `ui/SettingsScreen.kt` | The row and its state |

## Rebase guide

* The safety page is upstream's. The row is one `SwitchLoadingRow` after the
  invite avatars row, one property, two handlers and two functions; take
  theirs for anything else on the page and put these back.
* If the SDK grows a call that says whether the homeserver supports this,
  prefer it to `invite_blocking_is_supported()`.
* `doc/spec-gaps.html` listed "Invite permission" among the conformant
  modules from 23 August 2026, four months before anything here did it. It
  is true as of this commit.

## Not done

* Blocking only strangers (MSC4494, a proposal).
* Telling the user what was refused. The homeserver does not say.
* A per-user or per-server allow list. The proposal that had them, MSC4155,
  was not the one accepted.
