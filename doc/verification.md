# Verifying a session

The verification of a session or a person is Fractal's, and since
`doc/track3-convergence.md` it is `commune-core/src/session/verification.rs`
with two faces: the desktop's pages in `src/identity_verification_view/`, and
on Android one dialog, `ui/VerificationDialog.kt`, fed by the facade's
`VerificationListener`. This file is the record of what the fork changed in
it, which began on 25 December 2026 with two faults the user found on their
own devices.

## Nothing starts the emoji comparison but a person

The facade's follower used to start SAS by itself as soon as a request this
side had accepted was ready, because the Android dialog had no way to choose
a method. A request says it is ready before the event that says so has left
the device, so the start could reach the other session first. That session
drops a start for a request it does not yet know to be ready (`Received a key
verification start event but we're not yet in the ready state`, in its log),
and from then on:

* the phone waited for an answer to a start nobody had kept;
* the desktop's **Compare Emoji** spun for good, its own start meeting a
  request that was already busy;
* pressing **Scan Theirs** on the phone ended in the emoji instead, whenever
  the race went the other way.

Reproduced on the hidden desktop against the emulator with a throwaway
account: a new desktop session asked, the phone accepted, and both sat there.

Now the follower starts nothing. The dialog that follows Accept offers
**Compare Emoji** and **Scan QR** side by side (`CommuneState.compareEmoji()`,
the facade's `start_sas_verification()`), and the dialog of a request this
device sent offers the same two; Compare Emoji before the other session has
accepted says so in a toast. A scan that is taken moves to a dialog that asks
for the confirmation on the other session, and one that is refused says so,
where it used to be swallowed.

The core still starts SAS by itself in one case, as Fractal does: when emoji
is the only method both sides have and the other side asked. That is the
desktop without a camera, and it has the same race in principle. It was left
alone because it is upstream's and was not what failed.

The phone shows no QR code of its own. Its methods are emoji and scanning;
the dialog used to promise a code and poll for one that could never come.

## A verification the setup view finished stayed in the sidebar

The desktop's setup view — the page a new session verifies itself on — stops
the verification short of its last state, to show its own last page, and
then tells it to leave the list. The telling was a signal,
`remove-from-list`, that the list stopped listening for when it became a
view over the core's list. So the verification stayed: a **Login Request**
row in the sidebar that opened on the emoji page with no emoji, since the
comparison was over. `IdentityVerification::remove_from_list()` now removes
it from the core's list, which is what the row follows.

## Checked, and not

Checked on the hidden desktop and the emulator, both directions, with emoji:
the phone asking a verified desktop, and a new desktop asking a verified
phone. The row is gone after the second.

Not checked: **the QR code.** The emulator's camera cannot be pointed at the
hidden desktop's window, so scanning — the path the user reported — has
only the reasoning above behind it. It is in `doc/eyeball-tests.md`.

## Rebase guide

* `commune-core/src/facade.rs`: the `Ready` arm of `VerificationBridge::
  follow` is gone on purpose; `start_sas_verification()` is new.
* `src/session/verification/identity_verification.rs`:
  `remove_from_list()` reaches into the core's list.
* `android-kotlin`: `VerificationDialog.kt`, and `verificationScanned`,
  `compareEmoji()` and `submitScannedQr()` in `CommuneState.kt`.
