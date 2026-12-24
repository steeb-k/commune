// Room details: the avatar header with the room's name, the things done
// to a room most often as a strip of buttons, then rows to the detail
// pages — Members first, as the GTK details sheet has it — and at the foot
// the ways out and the room's ID.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material3.HorizontalDivider
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.FfiTargetRoomCategory
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Block
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.Tag
import androidx.compose.material.icons.filled.Upgrade
import androidx.compose.material.icons.filled.Visibility
import io.github.steeb_k.commune.core.FfiHistoryKind
import io.github.steeb_k.commune.core.FfiRoomNotificationMode
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.MediaSaver
import io.github.steeb_k.commune.R
import androidx.compose.ui.res.painterResource
import io.github.steeb_k.commune.core.FfiRoom

/// Which dialog of the details page is open.
private enum class DetailsDialog { None, Edit, Invite, Leave, Report }

@Composable
fun RoomDetailsScreen(state: CommuneState, room: FfiRoom) {
    var dialog by remember { mutableStateOf(DetailsDialog.None) }
    val isFavorite = room.category == FfiRoomCategory.FAVORITE

    // The bar stays put and the page scrolls under it; it used to be the
    // first row of the scroll.
    SettingsPage(title = "Room Details", onBack = { state.closeRoomDetails() }) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 16.dp, bottom = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            RoomListAvatar(state, room, size = 88.dp)
            Spacer(Modifier.size(12.dp))
            Text(
                roomName(room),
                style = MaterialTheme.typography.titleLarge,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(horizontal = 24.dp),
            )
            room.topic?.let { topic ->
                Text(
                    topic,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 24.dp),
                )
            }
            TextButton(onClick = { dialog = DetailsDialog.Edit }) { Text("Edit Details") }
        }

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp),
        ) {
            QuickAction(Icons.Filled.PersonAdd, "Invite") { dialog = DetailsDialog.Invite }
            QuickAction(
                if (isFavorite) Icons.Filled.Star else Icons.Filled.StarBorder,
                if (isFavorite) "Favorited" else "Favorite",
            ) {
                state.changeRoomCategory(
                    room.roomId,
                    if (isFavorite) FfiTargetRoomCategory.NORMAL else FfiTargetRoomCategory.FAVORITE,
                )
            }
            QuickAction(Icons.Filled.Link, "Copy Link") { state.copyRoomLink(room.roomId) }
            QuickAction(Icons.Filled.Share, "Share") { state.shareRoomLink(room.roomId) }
        }
        HorizontalDivider(modifier = Modifier.padding(top = 8.dp))

        when (dialog) {
            DetailsDialog.None -> {}
            DetailsDialog.Edit ->
                EditDetailsDialog(state, room, onDismiss = { dialog = DetailsDialog.None })
            DetailsDialog.Invite -> InviteDialog(state, onDismiss = { dialog = DetailsDialog.None })
            DetailsDialog.Leave ->
                LeaveRoomDialog(state, room, onDismiss = { dialog = DetailsDialog.None })
            DetailsDialog.Report ->
                ReportRoomDialog(state, room, onDismiss = { dialog = DetailsDialog.None })
        }

        DetailsRow(
            icon = { Icon(Icons.Filled.Person, contentDescription = null) },
            title = "Members",
            value = room.joinedMembersCount.toString(),
            onClick = { state.openMembers() },
        )
        var notifOpen by remember { mutableStateOf(false) }
        DetailsRow(
            icon = { Icon(Icons.Filled.Notifications, contentDescription = null) },
            title = "Notifications",
            value = when (state.roomNotifMode) {
                FfiRoomNotificationMode.DEFAULT -> "Default"
                FfiRoomNotificationMode.ALL -> "All messages"
                FfiRoomNotificationMode.MENTIONS_ONLY -> "Mentions only"
                FfiRoomNotificationMode.MUTE -> "Muted"
            },
            onClick = { notifOpen = true },
        )
        if (notifOpen) {
            NotificationModeDialog(state, onDismiss = { notifOpen = false })
        }
        var autoSaveOpen by remember { mutableStateOf(false) }
        val saver = state.mediaSaver
        DetailsRow(
            icon = {
                Icon(painterResource(R.drawable.ic_save_symbolic), contentDescription = null)
            },
            title = "Save New Media",
            value = when (saver.roomMode(room.roomId)) {
                MediaSaver.RoomMode.DEFAULT -> if (saver.autoAll) "Default (on)" else "Default (off)"
                MediaSaver.RoomMode.ALWAYS -> "Always"
                MediaSaver.RoomMode.NEVER -> "Never"
            },
            onClick = { autoSaveOpen = true },
        )
        if (autoSaveOpen) {
            AutoSaveDialog(saver, room.roomId, onDismiss = { autoSaveOpen = false })
        }
        DetailsRow(
            icon = { Icon(Icons.Filled.Image, contentDescription = null) },
            title = "Media",
            value = "",
            onClick = { state.openHistory(FfiHistoryKind.MEDIA) },
        )
        DetailsRow(
            icon = { Icon(Icons.AutoMirrored.Filled.InsertDriveFile, contentDescription = null) },
            title = "Files",
            value = "",
            onClick = { state.openHistory(FfiHistoryKind.FILE) },
        )
        DetailsRow(
            icon = { Icon(Icons.Filled.MusicNote, contentDescription = null) },
            title = "Audio",
            value = "",
            onClick = { state.openHistory(FfiHistoryKind.AUDIO) },
        )

        Text(
            "Room Settings",
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )
        var avatarOpen by remember { mutableStateOf(false) }
        DetailsRow(
            icon = { Icon(Icons.Filled.Image, contentDescription = null) },
            title = "Avatar",
            value = "",
            onClick = { avatarOpen = true },
        )
        if (avatarOpen) {
            RoomAvatarDialog(state, onDismiss = { avatarOpen = false })
        }
        var joinRuleOpen by remember { mutableStateOf(false) }
        DetailsRow(
            icon = { Icon(Icons.Filled.Lock, contentDescription = null) },
            title = "Who Can Join",
            value = "",
            onClick = {
                state.loadJoinRule()
                joinRuleOpen = true
            },
        )
        if (joinRuleOpen) {
            JoinRuleDialog(state, onDismiss = { joinRuleOpen = false })
        }
        var historyVisibilityOpen by remember { mutableStateOf(false) }
        DetailsRow(
            icon = { Icon(Icons.Filled.Visibility, contentDescription = null) },
            title = "History Visibility",
            value = "",
            onClick = {
                state.loadHistoryVisibility()
                historyVisibilityOpen = true
            },
        )
        if (historyVisibilityOpen) {
            HistoryVisibilityDialog(state, onDismiss = { historyVisibilityOpen = false })
        }
        DetailsRow(
            icon = { Icon(Icons.Filled.Tag, contentDescription = null) },
            title = "Addresses",
            value = "",
            onClick = { state.openAddresses() },
        )
        DetailsRow(
            icon = { Icon(Icons.Filled.Block, contentDescription = null) },
            title = "Server ACL",
            value = "",
            onClick = { state.openServerAcl() },
        )
        DetailsRow(
            icon = { Icon(Icons.Filled.Shield, contentDescription = null) },
            title = "Permissions",
            value = "",
            onClick = { state.openPermissions() },
        )
        EncryptionRow(state, room)
        if (!room.isDirect) {
            SpacesRows(state, room)
        }
        var upgradeOpen by remember { mutableStateOf(false) }
        DetailsRow(
            icon = { Icon(Icons.Filled.Upgrade, contentDescription = null) },
            title = "Upgrade Room",
            value = "",
            onClick = {
                state.loadUpgradeInfo()
                upgradeOpen = true
            },
        )
        if (upgradeOpen) {
            UpgradeRoomDialog(state, onDismiss = { upgradeOpen = false })
        }

        SettingsDivider()
        SettingsActionRow(
            title = "Report Room",
            caption = "Tell your homeserver's administrator about this room",
            action = "Report…",
            danger = true,
            onClick = { dialog = DetailsDialog.Report },
        )
        SettingsActionRow(
            title = "Leave Room",
            caption = null,
            action = "Leave…",
            danger = true,
            onClick = { dialog = DetailsDialog.Leave },
        )
        // What a room is called is its name and its address. The ID is for
        // a bug report or a bridge's configuration: last, and one tap to
        // copy.
        SettingsActionRow(
            title = "Room ID",
            caption = room.roomId,
            action = "Copy",
            onClick = { state.copyText("Room ID", room.roomId, "Room ID copied to clipboard") },
        )
    }
}

/// One of the buttons under the header: an icon over a word, a quarter of
/// the width each.
@Composable
private fun RowScope.QuickAction(icon: ImageVector, label: String, onClick: () -> Unit) {
    Column(
        modifier = Modifier
            .weight(1f)
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.size(4.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/// Name and topic, saved together — the GTK Edit Details page's core.
@Composable
private fun EditDetailsDialog(state: CommuneState, room: FfiRoom, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf(roomName(room)) }
    var topic by remember { mutableStateOf(room.topic.orEmpty()) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Edit Details") },
        text = {
            Column {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Room name") },
                    singleLine = true,
                )
                Spacer(Modifier.size(8.dp))
                OutlinedTextField(
                    value = topic,
                    onValueChange = { topic = it },
                    label = { Text("Topic") },
                )
                state.detailsError?.let { error ->
                    Text(
                        error,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { state.setRoomDetails(name, topic) { onDismiss() } }) {
                Text("Save")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@Composable
private fun DetailsRow(
    icon: @Composable () -> Unit,
    title: String,
    value: String,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        icon()
        Spacer(Modifier.size(16.dp))
        Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        Text(
            value,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Icon(
            Icons.AutoMirrored.Filled.KeyboardArrowRight,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}


/// Pick whether this room's new pictures and videos save themselves.
@Composable
private fun AutoSaveDialog(saver: MediaSaver, roomId: String, onDismiss: () -> Unit) {
    val options = listOf(
        MediaSaver.RoomMode.DEFAULT to
            if (saver.autoAll) "Default (save)" else "Default (do not save)",
        MediaSaver.RoomMode.ALWAYS to "Always save",
        MediaSaver.RoomMode.NEVER to "Never save",
    )

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Save New Media") },
        text = {
            Column {
                Text(
                    "Pictures and videos other people send here from now on are saved " +
                        "to ${saver.folderLabel} as they arrive. The folder and the " +
                        "default are in Settings, under Media.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                for ((mode, label) in options) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                saver.setRoomMode(roomId, mode)
                                onDismiss()
                            }
                            .padding(vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        androidx.compose.material3.RadioButton(
                            selected = saver.roomMode(roomId) == mode,
                            onClick = {
                                saver.setRoomMode(roomId, mode)
                                onDismiss()
                            },
                        )
                        Text(label, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Done") }
        },
    )
}

/// Pick how this room notifies.
@Composable
private fun NotificationModeDialog(state: CommuneState, onDismiss: () -> Unit) {
    val options = listOf(
        FfiRoomNotificationMode.DEFAULT to "Default",
        FfiRoomNotificationMode.ALL to "All messages",
        FfiRoomNotificationMode.MENTIONS_ONLY to "Mentions and keywords only",
        FfiRoomNotificationMode.MUTE to "Mute",
    )

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Notifications") },
        text = {
            Column {
                for ((mode, label) in options) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                state.setRoomNotificationMode(mode)
                                onDismiss()
                            }
                            .padding(vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        androidx.compose.material3.RadioButton(
                            selected = state.roomNotifMode == mode,
                            onClick = {
                                state.setRoomNotificationMode(mode)
                                onDismiss()
                            },
                        )
                        Text(label, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Done") }
        },
    )
}