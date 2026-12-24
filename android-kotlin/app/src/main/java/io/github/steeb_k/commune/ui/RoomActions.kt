// What the room list, Room Details, the invite page, the member profile,
// Explore and the space page share: the dialogs that confirm, report and
// pick a notification level, the avatars of a person and of a remote room,
// the sheet that shows a room before it is joined, and the words for a
// count and a time.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiPeekedMessage
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiRoomNotificationMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/// "1 member", "2 members".
internal fun memberCount(count: ULong): String =
    if (count == 1uL) "1 member" else "$count members"

/// The text of an unread badge: the count, capped where another digit
/// would only make the badge wider.
internal fun unreadBadge(count: ULong): String = if (count > 99uL) "99+" else count.toString()

/// When something happened, as short as a room row has space for: the time
/// today, "Yesterday", the weekday within the last week, the date before.
internal fun shortTime(timestamp: ULong, now: Long = System.currentTimeMillis()): String {
    if (timestamp == 0uL) return ""
    val then = java.util.Calendar.getInstance().apply { timeInMillis = timestamp.toLong() }
    val today = java.util.Calendar.getInstance().apply { timeInMillis = now }
    val startOfToday = (today.clone() as java.util.Calendar).apply {
        set(java.util.Calendar.HOUR_OF_DAY, 0)
        set(java.util.Calendar.MINUTE, 0)
        set(java.util.Calendar.SECOND, 0)
        set(java.util.Calendar.MILLISECOND, 0)
    }.timeInMillis
    val day = 24L * 60 * 60 * 1000
    val date = java.util.Date(then.timeInMillis)

    return when {
        then.timeInMillis >= startOfToday ->
            Clock.time(date.time)
        then.timeInMillis >= startOfToday - day -> "Yesterday"
        then.timeInMillis >= startOfToday - 6 * day ->
            java.text.SimpleDateFormat("EEE", java.util.Locale.getDefault()).format(date)
        then.get(java.util.Calendar.YEAR) == today.get(java.util.Calendar.YEAR) ->
            java.text.SimpleDateFormat("MMM d", java.util.Locale.getDefault()).format(date)
        else -> java.text.DateFormat.getDateInstance(java.text.DateFormat.SHORT).format(date)
    }
}

/// The picture behind an `mxc:` URI as a circle, or initials while there
/// is none — a person's avatar, or that of a room this session is not in.
@Composable
internal fun MxcAvatar(
    state: CommuneState,
    identifier: String,
    name: String,
    avatarUrl: String?,
    size: Dp,
    // The account to fetch the picture as, when it is not the one on
    // screen: another account's avatar lives on that account's homeserver.
    account: String? = null,
) {
    var bitmap by remember(avatarUrl) { mutableStateOf<android.graphics.Bitmap?>(null) }
    LaunchedEffect(avatarUrl) {
        if (avatarUrl == null) return@LaunchedEffect
        val path = try {
            if (account == null) {
                state.app.getAvatar(avatarUrl, 96u)
            } else {
                state.app.getAvatarAs(account, avatarUrl, 96u)
            }
        } catch (_: Exception) {
            null
        }
        if (path != null) {
            bitmap = withContext(Dispatchers.IO) { android.graphics.BitmapFactory.decodeFile(path) }
        }
    }

    val loaded = bitmap
    if (loaded == null) {
        InitialsAvatar(identifier = identifier, name = name, size = size)
    } else {
        Image(
            loaded.asImageBitmap(),
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(size).clip(CircleShape),
        )
    }
}

/// The other person's avatar URL in each direct chat that has no picture
/// of its own, by room ID. A row scrolls in and out many times; the store
/// is asked once.
private val directAvatarUrls = HashMap<String, String?>()

/// A room's avatar for a list: its own picture, and for a direct chat
/// without one the other person's, as the GTK sidebar draws it. Two direct
/// chats with people of the same name are told apart by this before
/// anything else.
@Composable
internal fun RoomListAvatar(state: CommuneState, room: FfiRoom, size: Dp) {
    val other = room.directMemberId
    if (room.avatarUrl != null || other == null) {
        RoomAvatar(state, room, size)
        return
    }

    val avatarUrl by produceState(directAvatarUrls[room.roomId], room.roomId, other) {
        if (directAvatarUrls.containsKey(room.roomId)) return@produceState
        val url = try {
            state.app.roomMember(room.roomId, other)?.avatarUrl
        } catch (_: Exception) {
            null
        }
        directAvatarUrls[room.roomId] = url
        value = url
    }
    MxcAvatar(state, identifier = other, name = roomName(room), avatarUrl = avatarUrl, size = size)
}

/// A question with one answer that does something and one that does not.
@Composable
internal fun ConfirmDialog(
    title: String,
    body: String,
    confirm: String,
    danger: Boolean = false,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(body, style = MaterialTheme.typography.bodyMedium) },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    onConfirm()
                },
            ) {
                if (danger) {
                    Text(confirm, color = MaterialTheme.colorScheme.error)
                } else {
                    Text(confirm)
                }
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/// Leave a room, or a space, after being asked. A room that cannot be
/// found again without an invitation says so.
@Composable
internal fun LeaveRoomDialog(state: CommuneState, room: FfiRoom, onDismiss: () -> Unit) {
    val isSpace = room.category == io.github.steeb_k.commune.core.FfiRoomCategory.SPACE
    ConfirmDialog(
        title = if (isSpace) "Leave Space?" else "Leave Room?",
        body = if (isSpace) {
            "You will leave ${roomName(room)}. The rooms inside it that you have joined " +
                "stay joined."
        } else {
            "You will leave ${roomName(room)}. If it is not public, you will need a new " +
                "invitation to come back."
        },
        confirm = "Leave",
        danger = true,
        onConfirm = { state.leaveRoom(room.roomId) },
        onDismiss = onDismiss,
    )
}

/// Ask for an optional reason and report. The body says what is actually
/// sent, and to whom (doc/reporting.md).
@Composable
internal fun ReportReasonDialog(
    title: String,
    body: String,
    onReport: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var reason by remember { mutableStateOf("") }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                Text(body, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = reason,
                    onValueChange = { reason = it },
                    label = { Text("Reason (optional)") },
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    onReport(reason.trim())
                },
            ) { Text("Report", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/// Report a room, in the words of the GTK dialog.
@Composable
internal fun ReportRoomDialog(state: CommuneState, room: FfiRoom, onDismiss: () -> Unit) {
    ReportReasonDialog(
        title = "Report Room?",
        body = "Reporting ${roomName(room)} will send its unique ID to the administrator " +
            "of your homeserver. The administrator will not be able to see the content of " +
            "the room if it is encrypted.",
        onReport = { reason -> state.reportRoom(room.roomId, reason) },
        onDismiss = onDismiss,
    )
}

/// Report a user, in the words of the GTK dialog.
@Composable
internal fun ReportUserDialog(
    state: CommuneState,
    userId: String,
    name: String,
    onDismiss: () -> Unit,
) {
    ReportReasonDialog(
        title = "Report User?",
        body = "Reporting $name will send their Matrix ID to the administrator of your " +
            "homeserver. Only the reason you give here tells them what this user did.",
        onReport = { reason -> state.reportUser(userId, reason) },
        onDismiss = onDismiss,
    )
}

/// Pick how a room notifies. `current` is null while it is being read.
@Composable
internal fun RoomNotificationDialog(
    current: FfiRoomNotificationMode?,
    onPick: (FfiRoomNotificationMode) -> Unit,
    onDismiss: () -> Unit,
) {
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
                                onPick(mode)
                                onDismiss()
                            }
                            .padding(vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(
                            selected = current == mode,
                            onClick = {
                                onPick(mode)
                                onDismiss()
                            },
                        )
                        Text(label, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Done") } },
    )
}

/// A room this session is not in, as much as the directory or a space's
/// hierarchy said about it.
internal class RemoteRoomInfo(
    val roomId: String,
    val name: String,
    val alias: String?,
    val topic: String?,
    val members: ULong,
    val avatarUrl: String?,
    val isSpace: Boolean,
    /// World-readable and not encrypted, which is when a preview is worth
    /// asking the homeserver for (doc/peeking.md).
    val canPeek: Boolean,
)

/// What the preview of a room has come to.
private sealed interface Peek {
    data object Closed : Peek
    data object Loading : Peek
    data object Refused : Peek
    data class Read(val messages: List<FfiPeekedMessage>) : Peek
}

/// A room before it is joined: its picture, name, address, whole topic and
/// size, with Join, and with Preview when the room can be read without
/// joining it. The preview is the last messages as plain text — no media
/// is fetched out of a room that was not joined.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun RemoteRoomSheet(
    state: CommuneState,
    room: RemoteRoomInfo,
    onJoin: () -> Unit,
    onDismiss: () -> Unit,
) {
    var peek by remember(room.roomId) { mutableStateOf<Peek>(Peek.Closed) }
    var joining by remember(room.roomId) { mutableStateOf(false) }

    LaunchedEffect(peek) {
        if (peek != Peek.Loading) return@LaunchedEffect
        peek = try {
            Peek.Read(state.app.peekRoom(room.roomId))
        } catch (_: Exception) {
            Peek.Refused
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 24.dp)
                .padding(bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            MxcAvatar(state, room.roomId, room.name, room.avatarUrl, size = 72.dp)
            Spacer(Modifier.height(12.dp))
            Text(
                room.name,
                style = MaterialTheme.typography.titleLarge,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            room.alias?.let { alias ->
                Text(
                    alias,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Text(
                (if (room.isSpace) "Space · " else "") + memberCount(room.members),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            room.topic?.takeIf { it.isNotBlank() }?.let { topic ->
                Spacer(Modifier.height(8.dp))
                Text(
                    topic,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier
                        .heightIn(max = 120.dp)
                        .verticalScroll(rememberScrollState()),
                )
            }
            Spacer(Modifier.height(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (room.canPeek && peek == Peek.Closed) {
                    OutlinedButton(onClick = { peek = Peek.Loading }) { Text("Preview") }
                    Spacer(Modifier.size(16.dp))
                }
                Button(
                    enabled = !joining,
                    onClick = {
                        joining = true
                        onJoin()
                    },
                ) { Text(if (joining) "Joining…" else "Join") }
            }

            when (val current = peek) {
                Peek.Closed -> {}
                Peek.Loading -> LoadingRing(modifier = Modifier.padding(top = 16.dp))
                Peek.Refused -> Text(
                    "This room cannot be previewed from your homeserver. Joining still works.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 16.dp),
                )
                is Peek.Read -> PeekedMessages(current.messages)
            }
        }
    }
}

/// The last messages of a room that was not joined, newest at the bottom
/// and in view, as every other timeline here opens.
@Composable
private fun PeekedMessages(messages: List<FfiPeekedMessage>) {
    if (messages.isEmpty()) {
        Text(
            "Nothing readable in the last messages of this room.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 16.dp),
        )
        return
    }

    val scroll = rememberScrollState()
    LaunchedEffect(messages) { scroll.scrollTo(scroll.maxValue) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 16.dp)
            .heightIn(max = 320.dp)
            .verticalScroll(scroll),
    ) {
        for (message in messages) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    message.senderName,
                    style = MaterialTheme.typography.labelLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    shortTime(message.timestamp),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                message.body,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 6,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(bottom = 10.dp),
            )
        }
    }
}
