# Settings, first run and the app shell on Android — downstream implementation notes

This file is the ledger for how the Kotlin application's settings are divided
between the application and the account, and for the first-run and shell fixes
that were made in the same round: the login pages, the recovery-key page, the
notification delivery page, the theme, the system bars, the header placeholder
and the offline bar. The GTK application's settings are a different shape
(`src/account_settings/`) and nothing here describes them. See `fork.md` for
why none of this goes upstream.

**Status: built on 22 December 2026 and compiled, never seen on a screen.** The
checks are in `doc/eyeball-android.md` under the section dated 22 December
2026.

## Two pages, and what decides a row's side

Until this round there was one page, _Account Settings_, reached by tapping
one's own name and then a row of a sheet. It held everything, including rows
that were never about an account: where media is saved, how notifications
reach the device, the application's version. The primary menu had no settings
entry at all.

There are now two pages, and **where a setting is stored decides which page it
is on**:

| Stored in | Page | Rows |
| --- | --- | --- |
| `SharedPreferences` `"app"` (`AppPrefs.kt`) | Settings | Appearance ▸ Theme |
| `SharedPreferences` `"push"` (`Push.kt`) | Settings | Notifications ▸ Delivery |
| The system | Settings | Notifications ▸ Notifications Are Blocked, Full-Screen Call Alerts (each shown only when the system is refusing) |
| `SharedPreferences` `"media_save"` (`MediaSaver.kt`) | Settings | Media ▸ Save Folder, Save New Media in Every Room, Only on Wi-Fi, and the running save jobs |
| `SharedPreferences` `"search_fill"` (`SearchIndexFill.kt`) | Settings | Search ▸ Make Older Messages Searchable, Also on Mobile Data. The core keeps the first with the session as well, and is told this value at every start |
| Nothing: measured from the device when asked | Settings | Storage ▸ Used on This Device, Cached Media (`doc/storage.md`) |
| The core's update settings | Settings | About ▸ Version, Check for Updates Automatically, Update Channel, Updates |
| The session's local settings (the core, per session) | Account Settings | Notifications ▸ Enable Notifications for This Account; Privacy ▸ Send Read Receipts, Send Typing Notifications, Show Link Previews, Show Removed Messages (`doc/removed-messages.md`) |
| The homeserver (account data, profile, devices) | Account Settings | everything else |

_Settings_ is `ui/AppSettingsScreen.kt`, opened by `CommuneState.openAppSettings()`
from the primary menu's last entry and from the account sheet. _Account
Settings_ is `ui/SettingsScreen.kt`, opened by `openSettings()` from the
account sheet as before, and from a row at the foot of _Settings_. Both are
built from `ui/SettingsCommon.kt`: `SettingsPage` (a bar that stays put over a
scrolling column — the bar used to be the first row of the scroll), and
`SettingsRow`, `SettingsActionRow`, `SettingSwitch`, `SettingsGroup`.

Account Settings, in order: **Profile** (Display Name, Avatar, Stickers and
Emoji — the image packs, which were a section of one row called Stickers);
**Notifications** (the per-account switch, keywords); **Privacy** (the five
switches and Ignored Users; the section was called Safety); **Sessions**
(Manage Sessions, Log Out); **Encryption** (This Session, Account Recovery,
Message Keys, Reset Crypto Identity); **Account** (Change Password, Email
Addresses and Phone Numbers); then a rule and **Delete Account**, in the error color, holding
Deactivate Account alone.

Decisions that are easy to undo by accident:

* **Log Out is under Sessions**, not Account. It ends a session, and it was
  the row directly under Deactivate Account.
* **An action is the accent color everywhere, and red only where it
  destroys.** `AccountManagement.kt`'s rows drew their action in the title's
  color, which made "Change" and "Open" black. Every row goes through
  `SettingsAction` now.
* **"This Session" replaces "Verify This Session".** The action is offered
  only to an unverified session whose account has another verified session
  (`FfiCryptoIdentityState.OTHER_SESSIONS`). A verified session says so; one
  with nothing to compare against says to use the recovery key. The state is
  `CommuneState.securityState`, re-read by `openSettings()` through
  `refreshSecurityState()`, which deliberately does not touch `setupNeeded` —
  the settings page must not be replaced by the setup page for having looked.
* **The update announcement's "View" opens Settings**, where About now is.
* **Nothing was added that has no implementation.** Theme is the only new
  setting.

## Theme

`AppPrefs.themeMode` — System, Light or Dark — is read by `CommuneTheme`
(`ui/Theme.kt`) in place of `isSystemInDarkTheme()` alone. On Android 12 and
later `AppPrefs.changeThemeMode` also calls
`UiModeManager.setApplicationNightMode`, which is what makes everything that
reads resources follow: the splash screen, the `values-night` window theme,
and the View-library progress indicators in `Common.kt`. On Android 10 and 11
there is no such call, and those three keep following the device while the
Compose tree follows the choice.

`LocalCommuneDark` carries the answer down the tree for a page that draws its
own system bars and has to put them back.

## System bar icons

The activity handles `uiMode` changes itself (`configChanges` in the
manifest), so the window theme's `windowLightStatusBar` was applied once, from
the resources the activity was created with, and never again: switch the
device to dark with the application open and the icons stayed dark on a
near-black bar. `CommuneTheme` now sets
`isAppearanceLightStatusBars`/`isAppearanceLightNavigationBars` in a
`SideEffect` every time the palette is decided. The media viewer's bars are
its own affair.

## The login pages

`ui/LoginFlow.kt`. Every field is a `LoginField`: one line, no
auto-correction, a keyboard action — Next moves the focus, Done or Go presses
the page's button — and a hardware Enter is taken as that action in
`onPreviewKeyEvent` before the field sees it. That last part is the fix for a
password that gained a trailing newline from Enter and was then refused; a
line break that arrives another way is stripped in `onValueChange`. Password
fields have a show/hide toggle.

`LoginColumn` takes an optional `onBack` and draws the arrow; every page after
the greeter passes one, and the greeter does when it is adding an account to a
running session. It also applies `imePadding()`, so the page scrolls clear of
the keyboard. The homeserver choices are whole-row `selectable`s. The last
button of a password login says Log In.

`LoginErrors.kt` turns a failure into a sentence. `describeLoginFailure` looks
for the Matrix error code first, then for the shape of a transport failure,
and the stage (`Discover`, `Login`, `Register`) decides what a code means — a
403 is a wrong password at login and a closed homeserver at registration. The
core's own text is kept as `CommuneState.loginErrorDetail` and shown under a
Details button. A sentence the core wrote itself is passed through. Moving
between pages clears the error (`clearLoginError()`).

## The recovery key

`dismissRecoveryKey()` only cleared the key. The setup page, still holding the
security state from before the key existed, came back and offered "Set Up
Recovery" again; pressing it made a second key and the first — the one just
written down — stopped working. Three changes:

* `recoveryJustEnabled` is set when `enableRecovery()` returns a key, and
  `checkSessionSetup()` counts it as recovery being enabled. The SDK settles
  its recovery state a moment after the key exists, so a check made at once
  can still read "not set up".
* `dismissRecoveryKey()` closes the setup page when the session is verified
  and then re-runs `checkSessionSetup()`.
* The setup page offers Enter Recovery Key, not Set Up Recovery, when
  recovery is `INCOMPLETE`.

Copy Key goes through `copyRecoveryKey()`, which marks the clip sensitive, and
the button reads Copied afterwards.

**Account Recovery ▸ New Key** in Account Settings calls the same
`enable_recovery`. On a session whose recovery is already enabled the SDK's
`Recovery::enable()` skips the backup step, creates a new secret store under a
new key and moves the secrets into it, which is what the core's
`reset_recovery_key` does; that function has no FFI caller
(`track3-convergence.md`), and none was added. The dialog warns first that the
old key stops working. The dialog that then shows the key closes only on I
Saved It.

## Notification delivery, and the permission

The notification permission was requested in `MainActivity.onCreate`, so a new
installation showed the system prompt over the welcome page. It is requested
now by `CommuneState.ensureNotificationPermission`, a hook the activity sets,
called when a delivery method is pressed on the delivery page. An installation
that chose its delivery before this has no page to ask from, so
`MainActivity` also asks once per window when a session exists, a delivery is
chosen and the permission is missing.

The first-run page has **Decide Later** (`deferPushOnboarding()`, stored as
`AppPrefs.pushOnboardingDeferred`); the system Back button does the same. The
mode stays `MODE_UNSET`, under which `MainActivity` starts `SyncService` as it
always did. A new login clears the deferral.

From Settings the same composable is an ordinary page
(`pushSettingsOpen`, `PushOnboardingScreen(state, onBack = …)`): a top bar,
Back returns to Settings, and opening it changes nothing. It used to be
reached through `reopenPushOnboarding()`, which tore the delivery down and set
the mode to unset before showing the page, so the only way out was to choose
again and Back left the application. Choosing background sync from there goes
through `useBackgroundSync()`, which removes the pusher and restarts the sync
when it is leaving UnifiedPush. `reopenPushOnboarding()` is still in
`CommuneState` and has no caller.

## The header and the offline bar

Between the window appearing and the session saying who it is, the room
list's header drew a "?" avatar and a "?" name. It draws a plain circle and a
bar now (`SidebarHeader`).

**Offline.** `OfflineBanner` in `SidebarScreen.kt` says one of two things.
"Offline — waiting for a network connection" while `ConnectivityManager`
reports no default network: that is the device's answer. "Cannot reach the
homeserver — retrying" while the device has a network and the session says it
is offline: that is the core's, and it was added in the second round of 22
December 2026. The device is asked first, because a session without a network
is offline too and the first sentence is the more useful one.

The core's answer crosses the facade as `FfiConnectionState` — `Connecting`,
`Online` or `Offline` — from `connection_state()` and, on every change, from
the listener given to `set_connection_listener`. It is made of two things the
session already had, `Session::is_offline()` and `Session::state()`: offline
wins, a session that is `Ready` and not offline is online, anything else is
connecting. Nothing in the session changed; the facade only subscribes. Like
the room-list listener, the task follows the session that is active when it
is set, so `CommuneState.watchConnection()` is called at the same three places
`setRoomListListener` is — start, and both account changes — and puts
`connection` back to `CONNECTING` first.

`Connecting` shows no bar. The room list has its own state for a session
that has not delivered yet, and a bar that appeared on every cold start and
left a second later would teach nobody anything. The state is on the facade
for whoever wants a "Connecting…" later.

The bar is `OfflineBanner` in `ui/SidebarScreen.kt`, and it is drawn under the
header of the room list, of an open room and of a thread. It was on the room
list alone at first, so a message typed in a room sat at "Sending" with nothing
on the page saying why.

How soon "Cannot reach the homeserver" appears is the session's timing, not
the bar's: `is_offline` turns true when the reachability probe fails or after
missed syncs, and false on the next sync that succeeds.

How soon it goes was the session's timing too, and that was the trouble: a
sync that keeps failing is retried on a backoff that reaches thirty seconds,
and nothing told the session the homeserver was back before the wait was
over, so the bar said "retrying" for half a minute after the link returned.
Since 23 December 2026, while the bar is up and a window is on screen,
`CommuneState.retryConnection()` calls the facade's `retry_connection()`
every four seconds. That asks the homeserver `whoami` with a five-second
limit — the session's own probe is a TCP dial, which a proxy in front of a
dead homeserver answers — and on an answer calls
`Session::recheck_connectivity()`, the same thing a return to the foreground
does, which starts the sync again at once. Seen on the emulator: the bar came
ten seconds after the link was cut, stayed for a minute, and was gone within
about four seconds of the link coming back.

## More than one account

`first_ready_session()` in `facade.rs` is, despite the name,
`session_list.active_session()`: the session chosen with
`set_active_session`, and the first ready one only when none was chosen. Every
settings call on Account Settings therefore acts on the selected account. What
does not hold up with two accounts signed in:

* The choice is in memory only. After the process restarts, the first account
  is the selected one again.
* `set_push_gateway` registers the pusher for the selected account alone, so
  Delivery — a device-wide row — gives instant push to whichever account was
  selected when Connect was pressed. `remove_push_gateway` likewise asks the
  selected account, which may not be the one that registered.
* `CommuneState.logout()` and `deactivateAccount()` set the delivery mode to
  unset, stop `SyncService` and show the login pages even when another account
  is still signed in.
* The room-list listener, and with it `Notifier`, is bound to the selected
  account; the other one's messages raise nothing while the application syncs.

None of these was changed here.

## Back from Account Settings

Finding C8 of the third pass (23 December 2026). Account Settings is opened
from two places — the account switcher and the row at the bottom of
Settings — and Back went to the room list from both, because opening it
from Settings closes Settings first: the two pages are flags in a
first-match chain and not a stack. `openSettings(fromAppSettings = true)`
notes where it came from and `settingsBack()`, which the system's Back and
the page's arrow both call, opens Settings again in that case.
`closeSettings()` is still what everything else calls — a notification
tapped, Verify — and goes nowhere.

The wording that sent people to the wrong page went with it (C12): the Save
Everything dialog and the Save New Media dialog said their rows were "in
Account Settings"; both say "in Settings, under Media" now, which is where
`doc/media-saving.md` has always had them.

## Rebase guide

All of this is in `android-kotlin/`, which upstream does not have. Inside the
fork the files most likely to be edited by something else at the same time are
`CommuneState.kt` (the hunks are around `loginError`, `checkSessionSetup`,
`finishLogin`, `switchAccount`, `enableRecovery` and `dismissRecoveryKey`) and
`PushOnboardingScreen.kt`, whose body was left in place inside
`PushOnboardingContent` so that a row added to it merges.

## Two accounts on one device

Run on the emulator on 22 December 2026 with a second account added beside
the first. The facade's `first_ready_session()` is misnamed, not wrong: it
returns `SessionList::active_session()`, so what is set and sent follows the
account on screen. A message went out as the second account, and Show Link
Previews switched off under it stayed on under the first.

Three things did not follow, and were fixed:

* **Logging out of one of two accounts** reset the delivery choice, stopped
  the sync service the other account's notifications came from,
  disconnected the distributor, and showed the Welcome page as if nobody
  were signed in. `CommuneState.leftSession()` is now the tail of both
  `logout()` and `deactivateAccount()`: with another session on the device
  it calls `switchAccount()` and leaves what is the device's alone, and only
  the last account leaving tears those down.
* **The account on screen was forgotten at every restart**, because the core
  keeps the choice in memory. `AppPrefs.activeSession` stores the session ID
  on a switch and on a login; start names it to the core before anything
  asks for a session, and arms the room-list and connection listeners a
  second time once `restoreSessions()` has returned, since the first arming
  follows whichever session was ready first.
* **A new account's backlog was announced.** See "A new account's first
  minute" in `doc/android-notifications.md`.

**Every account notifies**, since later the same day: the notifier used to
be fed by the room-list listener, which follows the active session, so a
message for the other account said nothing until that account was switched
to. Each notification now belongs to an account, says which when there is
more than one, and opens in it; "Enable Notifications for This Account" is
honored account by account; and logging out of one takes its notifications
and its pusher and leaves the other's. `doc/android-notifications.md`,
"Every account notifies", is the ledger for it.

The verify page and Sessions were wrong in three ways until 23 December
2026. A brand-new account was shown "Verify This Session … Enter your
recovery key", for a key it had never made: straight after a login the core
reads "unverified, no other session" for a moment before the session's own
cross-signing settles, and the page was decided on that first reading. After
a login `checkSessionSetup()` now asks again, up to three times a second and
a half apart, before it believes an unverified answer, and while the page is
up it asks every four seconds, so a page that was right when it was shown
and is not any more goes away. A new account then gets the existing "Set Up
Recovery" page. The sentence for a session with nothing to compare against
said "This is your only session" to an account with four; it says "None of
your other sessions is verified" now. And Sessions called the session in use
"verified" whatever it was, because the device list's flag for one's own
device is true by construction; it reads the same verification state Account
Settings does. That an unverified session is shown the verify page at every
launch and every switch is kept, on purpose.

Account Settings keeps its scroll position across its sub-pages
(`CommuneState.settingsScroll`), and the clock everywhere follows the
system's 12- or 24-hour setting (`Clock` in `ui/Common.kt`, refreshed at each
activity start and, since the third pass, whenever the setting changes —
`doc/android-room-screen.md`, "Back after a jump inside the room"); it was
12-hour in the timeline and the locale's in other places.

Known and left: a login made while a delivery choice is `unset` is asked for
one again. A switch to an account whose session is unverified raises "Verify
This Session" every time, which is what a notification tapped for that
account lands on before its room. And calls and verification requests are
still heard for the account on screen only.
