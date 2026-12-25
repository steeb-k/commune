// Settings: what belongs to the application and the device, and is the same
// whichever account is selected — the theme, how notifications are
// delivered, where media is saved, and the version and its updates.
// Everything that belongs to an account is on Account Settings
// (SettingsScreen.kt). doc/android-settings.md has the split and the reason
// for each row's side of it.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.AppPrefs
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.PushManager
import io.github.steeb_k.commune.UpdateState
import io.github.steeb_k.commune.Updates

@Composable
fun AppSettingsScreen(state: CommuneState) {
    SettingsPage("Settings", onBack = { state.closeAppSettings() }) {
        Text(
            "These apply to the whole app, whichever account is selected.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )

        SettingsGroup("Appearance")
        ThemeRow()

        SettingsGroup("Notifications")
        SettingsActionRow(
            title = "Delivery",
            caption = when (state.pushMode) {
                PushManager.MODE_UNIFIEDPUSH -> "Instant push (UnifiedPush)"
                PushManager.MODE_SYNC -> "Background sync"
                else -> "Not chosen yet; background sync is used until it is"
            },
            action = if (state.pushMode == PushManager.MODE_UNSET) "Choose" else "Change",
            onClick = { state.openPushSettings() },
        )
        if (state.pushMode != PushManager.MODE_UNSET) {
            // The battery question (PushBattery.kt) is asked once after a
            // delivery is chosen; this is the way back to it.
            SettingsActionRow(
                title = "Battery Restrictions",
                caption = "Let notifications arrive on time while the phone sleeps",
                action = "Review",
                onClick = { state.showPushBatteryPrompt() },
            )
        }
        NotificationPermissionRow()
        FullScreenCallRow()

        SettingsGroup("Media")
        MediaRows(state)

        SettingsGroup("Search")
        SettingSwitch(
            title = "Make Older Messages Searchable",
            subtitle = "Fetch the older messages of every encrypted room in the " +
                "background, so that a search finds messages this device never loaded",
            checked = state.searchFill.enabled,
            onChange = { state.searchFill.changeEnabled(it) },
        )
        if (state.searchFill.enabled) {
            SearchDepthRow(state)
            SettingSwitch(
                title = "Also on Mobile Data",
                subtitle = "Otherwise the older messages are fetched only on a " +
                    "connection that is not metered",
                checked = state.searchFill.onMobileData,
                onChange = { state.searchFill.changeOnMobileData(it) },
            )
        }

        SettingsGroup("Storage")
        StorageRows(state)

        SettingsGroup("About")
        UpdateRows()

        SettingsDivider()
        SettingsActionRow(
            title = "Account Settings",
            caption = "Profile, privacy, sessions and encryption" +
                (state.ownUserId?.let { " for $it" } ?: ""),
            action = "Open",
            onClick = {
                state.closeAppSettings()
                state.openSettings(fromAppSettings = true)
            },
        )
    }
}

/// Light, dark, or whatever the device is doing.
@OptIn(ExperimentalMaterial3Api::class)
/// How far back the search index is filled: the row names the depth
/// there is and its button opens the five to choose from.
@Composable
private fun SearchDepthRow(state: CommuneState) {
    var choosing by remember { mutableStateOf(false) }
    val depths = io.github.steeb_k.commune.SearchIndexFill.DEPTHS
    val current = state.searchFill.depthWeeks

    SettingsActionRow(
        title = "How Far Back",
        caption = depths.firstOrNull { it.first == current }?.second ?: "Three Months",
        action = "Change",
        onClick = { choosing = true },
    )

    if (choosing) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { choosing = false },
            title = { Text("How Far Back") },
            text = {
                Column {
                    for ((weeks, name) in depths) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .selectable(
                                    selected = weeks == current,
                                    role = androidx.compose.ui.semantics.Role.RadioButton,
                                    onClick = {
                                        state.searchFill.changeDepthWeeks(weeks)
                                        choosing = false
                                    },
                                )
                                .padding(vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            androidx.compose.material3.RadioButton(
                                selected = weeks == current,
                                onClick = null,
                            )
                            Spacer(Modifier.width(12.dp))
                            Text(name)
                        }
                    }
                    Spacer(Modifier.height(8.dp))
                    Text(
                        "A room with more than 12,000 messages in that time is covered " +
                            "for its newest 12,000. Going further back takes more room " +
                            "on this device.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = { choosing = false }) {
                    Text("Cancel")
                }
            },
        )
    }
}

@Composable
private fun ThemeRow() {
    val context = LocalContext.current
    val modes = AppPrefs.ThemeMode.entries

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Text("Theme", style = MaterialTheme.typography.bodyLarge)
        Text(
            "System follows the device's dark theme setting",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        SingleChoiceSegmentedButtonRow(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 8.dp),
        ) {
            modes.forEachIndexed { index, mode ->
                SegmentedButton(
                    selected = AppPrefs.themeMode == mode,
                    onClick = { AppPrefs.changeThemeMode(context.applicationContext, mode) },
                    shape = SegmentedButtonDefaults.itemShape(index = index, count = modes.size),
                ) {
                    Text(mode.label)
                }
            }
        }
    }
}

/// Said only when it is true: the system is not letting this application
/// post notifications at all, whatever the delivery above is set to.
///
/// The permission is asked for when a delivery method is chosen. Somebody
/// who refused it there, or who put the choice off, has no other place
/// that tells them why nothing arrives.
@Composable
private fun NotificationPermissionRow() {
    val context = LocalContext.current
    val manager = context.getSystemService(android.app.NotificationManager::class.java)
    var allowed by remember { mutableStateOf(manager.areNotificationsEnabled()) }
    LaunchedEffect(Unit) { allowed = manager.areNotificationsEnabled() }
    if (allowed) return

    SettingsActionRow(
        title = "Notifications Are Blocked",
        caption = "Android is not letting Commune show notifications.",
        action = "Allow",
        onClick = {
            context.startActivity(
                android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, context.packageName)
            )
        },
    )
}

/// What version this is, and whether there is a newer one.
///
/// The Kotlin application never showed its own version before, which made
/// "which build is on the phone?" a question only `adb` could answer. It is
/// the first row here for that reason, and it is shown whatever the rest of
/// the group can do.
@Composable
private fun UpdateRows() {
    val context = LocalContext.current
    val activity = context as? android.app.Activity

    LaunchedEffect(Unit) { Updates.start() }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Version", style = MaterialTheme.typography.bodyLarge)
            Text(
                "${Updates.version} (build ${Updates.buildNumber})",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    val settings = Updates.settings ?: return

    // No channels means a build with nowhere to update from — nothing to
    // offer, and saying so beats a switch that does nothing.
    if (settings.availableChannels.isEmpty()) {
        return
    }

    SettingSwitch(
        title = "Check for Updates Automatically",
        checked = settings.checkAutomatically,
        onChange = { Updates.setCheckAutomatically(it) },
        subtitle = "Ask once a day whether a newer version has been released. " +
            "Nothing is downloaded or installed without you choosing to.",
    )

    if (settings.availableChannels.size > 1) {
        UpdateChannelRow(settings.channel, settings.availableChannels)
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Updates", style = MaterialTheme.typography.bodyLarge)
            if (Updates.status.isNotEmpty()) {
                Text(
                    Updates.status,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        val notesUrl = Updates.releaseNotesUrl
        if (Updates.state == UpdateState.Available && notesUrl != null) {
            TextButton(onClick = {
                context.startActivity(
                    android.content.Intent(
                        android.content.Intent.ACTION_VIEW,
                        android.net.Uri.parse(notesUrl),
                    ),
                )
            }) { Text("What's New") }
        }

        when (Updates.state) {
            UpdateState.Available -> {
                // The GTK app's equivalent (src/updates.rs:249) leaves this
                // release out of what an automatic check announces once
                // skipped, but a manual "Check Now" still reports it — see
                // `Updates.check()`. Skipping here is what makes that
                // possible to ask for again later.
                TextButton(onClick = { Updates.skip() }) { Text("Skip This Version") }
                TextButton(
                    onClick = { activity?.let { Updates.install(it) } },
                ) { Text("Update") }
            }
            UpdateState.Checking, UpdateState.Downloading, UpdateState.Installing ->
                TextButton(onClick = {}, enabled = false) { Text("Working…") }
            else -> TextButton(
                onClick = { Updates.check(userInitiated = true) },
            ) { Text("Check Now") }
        }
    }
}

/// Which series of releases to follow.
///
/// Only shown when there is more than one to choose between, which on a
/// release build means stable or release candidates; a Devel build follows
/// nightly and has no choice to offer.
@Composable
private fun UpdateChannelRow(current: String, channels: List<String>) {
    var open by remember { mutableStateOf(false) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Update Channel", style = MaterialTheme.typography.bodyLarge)
            Text(
                channelLabel(current),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = { open = true }) { Text("Change") }
    }

    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text("Update Channel") },
            text = {
                Column {
                    channels.forEach { channel ->
                        TextButton(onClick = {
                            open = false
                            Updates.setChannel(channel)
                        }) { Text(channelLabel(channel)) }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { open = false }) { Text("Cancel") }
            },
        )
    }
}

/// The name a channel goes by on screen.
private fun channelLabel(channel: String): String = when (channel) {
    "stable" -> "Stable"
    "rc" -> "Release Candidates"
    "nightly" -> "Nightly"
    else -> channel
}

/// Ringing on a locked screen needs a permission the system does not hand
/// out on its own.
///
/// From Android 14 an application only gets `USE_FULL_SCREEN_INTENT`
/// granted at install if the system already believes it is a calling or
/// alarm application. Declaring the permission is not enough: without the
/// grant the incoming call is refused the screen and becomes one more line
/// in the shade, which is no use to a phone lying face down on a table.
/// Nothing can grant it from here, so this row says so and opens the page
/// that can. It stays out of the way once there is nothing to ask for.
///
/// (Android's own affair — the GTK application has no counterpart.) It is
/// the device's permission, so it sits in the application's settings, with
/// the other notification rows.
@Composable
private fun FullScreenCallRow() {
    if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        return
    }
    val context = androidx.compose.ui.platform.LocalContext.current
    val manager = context.getSystemService(android.app.NotificationManager::class.java)
    // Re-read whenever this screen comes back, so granting it makes the
    // row disappear.
    var permitted by androidx.compose.runtime.remember {
        androidx.compose.runtime.mutableStateOf(manager.canUseFullScreenIntent())
    }
    androidx.compose.runtime.LaunchedEffect(Unit) {
        permitted = manager.canUseFullScreenIntent()
    }
    if (permitted) return

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Full-Screen Call Alerts", style = MaterialTheme.typography.bodyLarge)
            Text(
                "Android is not letting calls take over a locked screen. " +
                    "Without this a call arrives as a quiet notification.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = {
            context.startActivity(
                android.content.Intent(
                    android.provider.Settings
                        .ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT,
                    android.net.Uri.parse("package:" + context.packageName),
                )
            )
        }) { Text("Allow") }
    }
}

/// Where saved media goes, and whether new media saves itself.
@Composable
private fun MediaRows(state: CommuneState) {
    val saver = state.mediaSaver
    val pickFolder = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree()
    ) { uri -> if (uri != null) saver.setFolder(uri) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Save Folder", style = MaterialTheme.typography.bodyLarge)
            Text(
                if (saver.folderFailed) {
                    "${saver.folderLabel} could not be written to; saving to Downloads"
                } else {
                    saver.folderLabel
                },
                style = MaterialTheme.typography.bodySmall,
                color = if (saver.folderFailed) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
        }
        if (saver.folder != null) {
            TextButton(onClick = { saver.setFolder(null) }) { Text("Reset") }
        }
        TextButton(onClick = { pickFolder.launch(null) }) { Text("Change") }
    }
    SettingSwitch(
        title = "Save New Media in Every Room",
        subtitle = "Pictures and videos other people send, as they arrive; " +
            "each room can say otherwise in its details",
        checked = saver.autoAll,
        onChange = { saver.changeAutoAll(it) },
    )
    SettingSwitch(
        title = "Only on Wi-Fi",
        subtitle = "Saving new media, and saving a whole room, wait for a " +
            "connection that is not metered",
        checked = saver.wifiOnly,
        onChange = { saver.changeWifiOnly(it) },
    )
    for (job in state.saveJobs.jobs) {
        SaveJobRow(state.saveJobs, job, showRoom = true)
    }
}

/// What the account keeps on this device, measured when asked, with the
/// two ways of giving room back: `doc/storage.md`.
@Composable
private fun StorageRows(state: CommuneState) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val usage = state.storageUsage
    val busy = state.storageBusy
    var confirm by androidx.compose.runtime.remember {
        androidx.compose.runtime.mutableStateOf<String?>(null)
    }
    fun size(bytes: ULong?): String =
        bytes?.let { android.text.format.Formatter.formatFileSize(context, it.toLong()) }
            ?: "Unknown"

    SettingsActionRow(
        title = "Used on This Device",
        caption = busy ?: usage?.let { size(it.totalBytes) }
            ?: "Everything except the encryption keys can be fetched from the homeserver again",
        action = if (usage == null) "Measure" else "Measure Again",
        enabled = busy == null,
        onClick = { state.measureStorage() },
    )
    if (usage == null) return

    SettingsActionRow(
        title = "Cached Media",
        caption = size(usage.mediaStoreBytes),
        action = "Clear",
        enabled = busy == null,
        onClick = { confirm = "clear" },
    )
    SettingsRow(
        title = "In the Messages Kept Here",
        caption = listOf(
            "Pictures" to usage.images,
            "Videos" to usage.videos,
            "Audio" to usage.audio,
            "Files" to usage.files,
        ).joinToString("\n") { (name, kind) ->
            "$name: ${kind.count}, ${size(kind.bytes)} cached"
        },
    ) {}
    SettingsRow(title = "Messages", caption = size(usage.eventCacheBytes)) {}
    if (usage.searchIndexBytes != null) {
        SettingsRow(title = "Search Index", caption = size(usage.searchIndexBytes)) {}
    }
    SettingsRow(title = "Rooms and Account", caption = size(usage.stateStoreBytes)) {}
    SettingsRow(title = "Encryption Keys", caption = size(usage.cryptoStoreBytes)) {}
    when (confirm) {
        "clear" -> androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text("Clear the Cached Media?") },
            text = {
                Text(
                    "Pictures, videos and files that were fetched are removed from this " +
                        "device. Nothing is lost: each is fetched from the homeserver again " +
                        "when you next look at it.",
                )
            },
            confirmButton = {
                androidx.compose.material3.TextButton(
                    onClick = {
                        confirm = null
                        state.clearMediaCache()
                    },
                ) { Text("Clear") }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { confirm = null }) {
                    Text("Cancel")
                }
            },
        )
    }
}
