// Account Settings: what belongs to the selected account — its profile, its
// notification rules, what it tells other people, its sessions, its
// encryption, and the account itself. What belongs to the application or
// the device is on Settings (AppSettingsScreen.kt); doc/android-settings.md
// has the split.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiCryptoIdentityState
import io.github.steeb_k.commune.core.FfiRecoveryState
import io.github.steeb_k.commune.core.FfiVerificationState

@Composable
fun SettingsScreen(state: CommuneState) {
    val settings = state.settings

    SettingsPage("Account Settings", onBack = { state.settingsBack() }, scroll = state.settingsScroll) {
        val userId = state.ownUserId
        if (userId != null) {
            Text(
                userId,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }

        SettingsGroup("Profile")
        ProfileRows(state)
        // The account's own packs: part of what it presents to a room,
        // and one row was not a section.
        SettingsActionRow(
            title = "Stickers and Emoji",
            caption = "Your own image packs",
            action = "Open",
            onClick = { state.openImagePacks() },
        )

        SettingsGroup("Notifications")
        SettingSwitch(
            title = "Enable Notifications for This Account",
            subtitle = "How they are delivered is in the app's Settings",
            checked = settings?.notificationsEnabled == true,
            onChange = { state.setNotificationsEnabled(it) },
        )
        KeywordRows(state)

        SettingsGroup("Privacy")
        SettingSwitch(
            title = "Send Read Receipts",
            subtitle = "Turned off, receipts are still sent privately",
            checked = settings?.publicReadReceiptsEnabled == true,
            onChange = { state.setPublicReadReceiptsEnabled(it) },
        )
        SettingSwitch(
            title = "Send Typing Notifications",
            checked = settings?.typingEnabled == true,
            onChange = { state.setTypingEnabled(it) },
        )
        SettingSwitch(
            title = "Share Presence",
            subtitle = "Let others see when you are online",
            checked = settings?.sharePresence == true,
            onChange = { state.setSharePresence(it) },
        )
        SettingSwitch(
            title = "Show Link Previews",
            subtitle = "In rooms that are not encrypted; the homeserver reads the page",
            checked = settings?.urlPreviewsEnabled == true,
            onChange = { state.setUrlPreviewsEnabled(it) },
        )
        SettingSwitch(
            title = "Show Removed Messages",
            subtitle = "Leave a line where a message was removed",
            checked = settings?.showRemovedMessages == true,
            onChange = { state.setShowRemovedMessages(it) },
        )
        // Only where the homeserver does the refusing: elsewhere the wish
        // would be stored and nothing would act on it.
        if (state.inviteBlocking?.supported == true) {
            SettingSwitch(
                title = "Block All Invitations",
                subtitle = "Your homeserver refuses every invitation to a room or a chat, " +
                    "from anybody. The people inviting you are told that it failed.",
                checked = state.inviteBlocking?.blocked == true,
                onChange = { state.setInvitesBlocked(it) },
            )
        }
        SettingsActionRow(
            title = "Ignored Users",
            caption = "Users whose messages are hidden everywhere",
            action = "Open",
            onClick = { state.openIgnoredUsers() },
        )

        SettingsGroup("Sessions")
        SettingsActionRow(
            title = "Manage Sessions",
            caption = "Rename or sign out your other sessions",
            action = "Open",
            onClick = { state.openDevices() },
        )
        LogoutRow(state)

        SettingsGroup("Encryption")
        VerifyRow(state)
        RecoveryRow(state)
        KeyBackupRows(state)
        ResetIdentityRow(state)

        SettingsGroup("Account")
        ChangePasswordRow(state)
        ThirdPartyIdsRow(state)

        // Set apart, and the only red on the page: it cannot be undone.
        SettingsDivider()
        SettingsGroup("Delete Account", danger = true)
        DeactivateAccountRow(state)
    }
}

/// Whether this session is verified, and the way to verify it when there
/// is one. "Verify This Session" used to be offered always — to a session
/// that was already verified, and to an account with no other session to
/// compare emoji with, where pressing it did nothing at all.
@Composable
private fun VerifyRow(state: CommuneState) {
    val security = state.securityState
    val verified = security?.verification == FfiVerificationState.VERIFIED
    val unverified = security?.verification == FfiVerificationState.UNVERIFIED

    when {
        verified -> SettingsRow(
            title = "This Session",
            caption = "Verified",
        )
        unverified && security?.identity == FfiCryptoIdentityState.OTHER_SESSIONS ->
            SettingsActionRow(
                title = "Verify This Session",
                caption = "Compare emoji with one of your other sessions",
                action = "Verify",
                onClick = {
                    state.requestVerification()
                    state.closeSettings()
                },
            )
        unverified && security?.identity == FfiCryptoIdentityState.LAST_MAN_STANDING ->
            SettingsRow(
                title = "This Session",
                caption = "Not verified, and there is no other verified session to " +
                    "compare with." +
                    if (security?.recovery == FfiRecoveryState.DISABLED) ""
                    else " Enter your recovery key under Account Recovery.",
            )
        unverified && security?.identity == FfiCryptoIdentityState.MISSING -> SettingsRow(
            title = "This Session",
            caption = "Encryption has not been set up for this account",
        )
        else -> SettingsRow(title = "This Session", caption = "Checking…")
    }
}

/// The keywords that trigger notifications: the GTK notifications
/// page's list, with an add row at the end.
@Composable
private fun KeywordRows(state: CommuneState) {
    androidx.compose.runtime.LaunchedEffect(Unit) { state.loadNotificationKeywords() }
    var newKeyword by remember { mutableStateOf("") }

    Text(
        "Keywords that trigger notifications",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
    )
    for (keyword in state.notificationKeywords) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                keyword,
                style = MaterialTheme.typography.bodyLarge,
                modifier = Modifier.weight(1f),
            )
            IconButton(onClick = { state.removeNotificationKeyword(keyword) }) {
                Icon(
                    Icons.Filled.Close,
                    contentDescription = "Remove “$keyword”",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = newKeyword,
            onValueChange = { newKeyword = it },
            placeholder = { Text("Add a keyword") },
            singleLine = true,
            modifier = Modifier.weight(1f),
        )
        TextButton(
            enabled = newKeyword.isNotBlank(),
            onClick = {
                state.addNotificationKeyword(newKeyword.trim())
                newKeyword = ""
            },
        ) { Text("Add") }
    }
}

/// Display name (tap to edit) and avatar.
@Composable
private fun ProfileRows(state: CommuneState) {
    var editOpen by remember { mutableStateOf(false) }
    androidx.compose.runtime.LaunchedEffect(Unit) { state.loadProfile() }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Display Name", style = MaterialTheme.typography.bodyLarge)
            Text(
                state.profileName ?: state.ownUserId.orEmpty(),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = { editOpen = true }) { Text("Edit") }
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Avatar", style = MaterialTheme.typography.bodyLarge)
            Text(
                "Pick a new profile picture",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = { state.pickAvatar?.invoke() }) { Text("Change") }
    }

    if (editOpen) {
        var name by remember { mutableStateOf(state.profileName.orEmpty()) }
        var error by remember { mutableStateOf<String?>(null) }
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { editOpen = false },
            title = { Text("Display Name") },
            text = {
                Column {
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it },
                        singleLine = true,
                    )
                    error?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = name.isNotBlank(),
                    onClick = {
                        state.setDisplayName(name) { failure ->
                            if (failure == null) editOpen = false else error = failure
                        }
                    },
                ) { Text("Save") }
            },
            dismissButton = {
                TextButton(onClick = { editOpen = false }) { Text("Cancel") }
            },
        )
    }
}

/// Reset the crypto identity: new cross-signing keys, which every other
/// session will have to verify again. The GTK recovery setup offers it
/// when the old identity is lost.
@Composable
private fun ResetIdentityRow(state: CommuneState) {
    var open by remember { mutableStateOf(false) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Reset Crypto Identity", style = MaterialTheme.typography.bodyLarge)
            Text(
                "New cross-signing keys; other sessions must verify this one again",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = {
            // A fresh dialog each time: nothing typed before survives it.
            password = ""
            error = null
            open = true
        }) { Text("Reset") }
    }

    if (open) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { open = false },
            title = { Text("Reset Crypto Identity?") },
            text = {
                Column {
                    Text(
                        "Your other sessions will no longer trust this one until you " +
                            "verify it again. Enter your password to confirm.",
                    )
                    androidx.compose.material3.OutlinedTextField(
                        value = password,
                        onValueChange = { password = it },
                        label = { Text("Password") },
                        singleLine = true,
                        visualTransformation =
                            androidx.compose.ui.text.input.PasswordVisualTransformation(),
                    )
                    error?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = !busy && password.isNotEmpty(),
                    onClick = {
                        busy = true
                        error = null
                        state.resetCrossSigning(password) { failure ->
                            busy = false
                            if (failure == null) {
                                state.toast("Crypto identity reset")
                                open = false
                            } else {
                                error = failure
                            }
                        }
                    },
                ) { Text(if (busy) "…" else "Reset", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { open = false }) { Text("Cancel") }
            },
        )
    }
}

/// Log out, behind a confirmation. It sits with the sessions, which is
/// what it ends one of — and well away from Deactivate Account, which it
/// used to be the next row down from.
@Composable
private fun LogoutRow(state: CommuneState) {
    var confirmOpen by remember { mutableStateOf(false) }

    SettingsActionRow(
        title = "Log Out",
        caption = "End this session on this device",
        action = "Log Out",
        onClick = { confirmOpen = true },
    )

    if (confirmOpen) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmOpen = false },
            title = { Text("Log Out?") },
            text = {
                Text(
                    "Make sure your recovery key is saved: without another " +
                        "verified session, it is the only way back into your " +
                        "encrypted messages."
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmOpen = false
                    state.logout()
                }) { Text("Log Out", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { confirmOpen = false }) { Text("Cancel") }
            },
        )
    }
}

/// The recovery row: where recovery stands, and the action that moves it
/// forward — set it up, complete it with the key, or replace the key.
@Composable
private fun RecoveryRow(state: CommuneState) {
    var keyDialog by remember { mutableStateOf(false) }
    var newKeyDialog by remember { mutableStateOf(false) }

    val (label, action) = when (state.recoveryState) {
        FfiRecoveryState.ENABLED -> "Recovery is set up" to "New Key"
        FfiRecoveryState.DISABLED -> "Recovery is not set up" to "Set Up"
        FfiRecoveryState.INCOMPLETE -> "Recovery key needed" to "Enter Key"
        FfiRecoveryState.UNKNOWN -> "Checking recovery…" to null
    }

    SettingsRow(
        title = "Account Recovery",
        caption = state.recoveryError ?: label,
        captionIsError = state.recoveryError != null,
    ) {
        if (action != null) {
            SettingsAction(
                label = if (state.recoveryBusy) "…" else action,
                enabled = !state.recoveryBusy,
                onClick = {
                    when (state.recoveryState) {
                        FfiRecoveryState.DISABLED -> state.enableRecovery()
                        FfiRecoveryState.ENABLED -> newKeyDialog = true
                        else -> keyDialog = true
                    }
                },
            )
        }
    }

    // Replacing the key. The core's `enable_recovery` on a session whose
    // recovery is already enabled makes a new secret store under a new key
    // and moves the secrets into it — the same thing its
    // `reset_recovery_key` does, which the facade does not carry — so the
    // old key opens nothing from then on. That has to be said before, not
    // discovered after.
    if (newKeyDialog) {
        AlertDialog(
            onDismissRequest = { newKeyDialog = false },
            title = { Text("Generate a New Recovery Key?") },
            text = {
                Text(
                    "Your current recovery key will stop working as soon as the " +
                        "new one is made. Anywhere you saved the old key — a " +
                        "password manager, a piece of paper — will need the new " +
                        "one instead.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    newKeyDialog = false
                    state.enableRecovery()
                }) { Text("Generate New Key", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { newKeyDialog = false }) { Text("Cancel") }
            },
        )
    }

    state.recoveryKey?.let { key ->
        var copied by remember(key) { mutableStateOf(false) }
        AlertDialog(
            // Only "I Saved It" closes this: the key is shown once, and a
            // stray tap outside the dialog used to be enough to lose it.
            onDismissRequest = {},
            properties = androidx.compose.ui.window.DialogProperties(
                dismissOnBackPress = false,
                dismissOnClickOutside = false,
            ),
            title = { Text("Your Recovery Key") },
            text = {
                Column {
                    Text(
                        "Write this key down somewhere safe. It is the only way " +
                            "to regain your message history on a new device, and " +
                            "it is not shown again.",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Spacer(Modifier.size(12.dp))
                    Text(
                        key,
                        style = MaterialTheme.typography.bodyLarge,
                        fontFamily = FontFamily.Monospace,
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = { state.dismissRecoveryKey() }) { Text("I Saved It") }
            },
            dismissButton = {
                TextButton(onClick = {
                    state.copyRecoveryKey(key)
                    copied = true
                }) { Text(if (copied) "Copied" else "Copy Key") }
            },
        )
    }

    if (keyDialog) {
        var input by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { keyDialog = false },
            title = { Text("Enter Recovery Key") },
            text = {
                OutlinedTextField(
                    value = input,
                    onValueChange = { input = it },
                    placeholder = { Text("EsT3 ...") },
                    singleLine = true,
                )
            },
            confirmButton = {
                TextButton(
                    enabled = input.isNotBlank() && !state.recoveryBusy,
                    onClick = {
                        state.recover(input)
                        keyDialog = false
                    },
                ) { Text("Recover") }
            },
            dismissButton = {
                TextButton(onClick = { keyDialog = false }) { Text("Cancel") }
            },
        )
    }
}

/// Export the room keys to Downloads, or import an export — each behind
/// a passphrase dialog.
@Composable
private fun KeyBackupRows(state: CommuneState) {
    var exportOpen by remember { mutableStateOf(false) }
    var importOpen by remember { mutableStateOf(false) }
    var exportResult by remember { mutableStateOf<String?>(null) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Message Keys", style = MaterialTheme.typography.bodyLarge)
            Text(
                exportResult ?: state.importResult
                    ?: "Export or import the keys to your encrypted messages",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = { exportOpen = true }) { Text("Export") }
        TextButton(onClick = { importOpen = true }) { Text("Import") }
    }

    if (exportOpen) {
        PassphraseDialog(
            title = "Export Keys",
            explainer = "The export is encrypted with this passphrase; " +
                "it lands in Downloads as commune-keys.txt.",
            confirm = "Export",
            onConfirm = { passphrase, done ->
                state.exportKeys(passphrase) { failure ->
                    done(failure)
                    if (failure == null) {
                        exportResult = "Keys exported to Downloads"
                        exportOpen = false
                    }
                }
            },
            onDismiss = { exportOpen = false },
        )
    }
    if (importOpen) {
        PassphraseDialog(
            title = "Import Keys",
            explainer = "Enter the passphrase of the export, then pick the file.",
            confirm = "Pick File",
            onConfirm = { passphrase, done ->
                state.clearImportResult()
                state.pendingImportPassphrase = passphrase
                state.pickKeyFile?.invoke()
                done(null)
                importOpen = false
            },
            onDismiss = { importOpen = false },
        )
    }
}

@Composable
private fun PassphraseDialog(
    title: String,
    explainer: String,
    confirm: String,
    onConfirm: (String, (String?) -> Unit) -> Unit,
    onDismiss: () -> Unit,
) {
    var passphrase by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                Text(
                    explainer,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = passphrase,
                    onValueChange = { passphrase = it },
                    label = { Text("Passphrase") },
                    singleLine = true,
                    visualTransformation =
                        androidx.compose.ui.text.input.PasswordVisualTransformation(),
                )
                error?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = passphrase.isNotBlank() && !busy,
                onClick = {
                    busy = true
                    onConfirm(passphrase) { failure ->
                        busy = false
                        if (failure != null) error = failure
                    }
                },
            ) { Text(confirm) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}
