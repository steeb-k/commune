// A pending invitation: who is asking and into what, before anything is
// joined. The room screen used to stand in for this, with an empty
// timeline and a header offering to search and to list the pins of a room
// nobody had entered yet.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiInvite
import io.github.steeb_k.commune.core.FfiRoom

/// Which question the invitation page is asking.
private enum class InviteQuestion { None, Ignore, Report }

@Composable
fun InviteScreen(state: CommuneState, room: FfiRoom) {
    // Read from the store's copy of the invite; the page stands without it
    // and fills the inviter in when it arrives.
    val invite by produceState<FfiInvite?>(null, room.roomId) {
        value = try {
            state.app.roomInvite(room.roomId)
        } catch (_: Exception) {
            null
        }
    }
    var accepting by remember(room.roomId) { mutableStateOf(false) }
    var dialog by remember { mutableStateOf(InviteQuestion.None) }

    val inviterId = invite?.inviterId
    val inviterName = invite?.inviterName
        ?: inviterId?.removePrefix("@")?.substringBefore(':')

    SettingsPage(title = "Invitation", onBack = { state.closeRoom() }) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 24.dp, vertical = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            RoomListAvatar(state, room, size = 96.dp)
            Spacer(Modifier.height(16.dp))
            Text(
                roomName(room),
                style = MaterialTheme.typography.headlineSmall,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                listOfNotNull(
                    if (room.isDirect) "Direct chat" else "Room",
                    room.joinedMembersCount.takeIf { it > 0uL }?.let { memberCount(it) },
                    "Encrypted".takeIf { room.isEncrypted },
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            room.topic?.takeIf { it.isNotBlank() }?.let { topic ->
                Spacer(Modifier.height(12.dp))
                Text(
                    topic,
                    style = MaterialTheme.typography.bodyMedium,
                    textAlign = TextAlign.Center,
                    maxLines = 8,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            Spacer(Modifier.height(24.dp))
            if (inviterId != null) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    MxcAvatar(
                        state,
                        identifier = inviterId,
                        name = inviterName ?: inviterId,
                        avatarUrl = invite?.inviterAvatarUrl,
                        size = 40.dp,
                    )
                    Spacer(Modifier.size(12.dp))
                    Column {
                        Text(
                            if (room.isDirect) {
                                "$inviterName wants to chat with you"
                            } else {
                                "$inviterName invited you"
                            },
                            style = MaterialTheme.typography.bodyLarge,
                        )
                        Text(
                            inviterId,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            } else {
                Text(
                    "You have been invited to this room",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Spacer(Modifier.height(24.dp))
            Row {
                OutlinedButton(enabled = !accepting, onClick = { state.declineInvite() }) {
                    Text("Decline")
                }
                Spacer(Modifier.size(16.dp))
                Button(
                    enabled = !accepting,
                    onClick = {
                        // The page is replaced by the room when the room
                        // list reports the invite as joined.
                        accepting = true
                        state.acceptInvite(onFailed = { accepting = false })
                    },
                ) { Text(if (accepting) "Joining…" else "Accept") }
            }
        }

        HorizontalDivider()
        if (inviterId != null) {
            SettingsActionRow(
                title = "Decline and Ignore User",
                caption = "Also hides every other invitation and message from $inviterName",
                action = "Ignore…",
                danger = true,
                onClick = { dialog = InviteQuestion.Ignore },
            )
        }
        SettingsActionRow(
            title = "Report Room",
            caption = "Tell your homeserver's administrator about this room",
            action = "Report…",
            danger = true,
            onClick = { dialog = InviteQuestion.Report },
        )
    }

    when (dialog) {
        InviteQuestion.None -> {}
        InviteQuestion.Ignore -> ConfirmDialog(
            title = "Ignore $inviterName?",
            body = "The invitation is declined, and you will no longer see messages or " +
                "invitations from $inviterId. You can stop ignoring them in Account Settings.",
            confirm = "Decline and Ignore",
            danger = true,
            onConfirm = { inviterId?.let { state.declineInviteAndIgnore(it) } },
            onDismiss = { dialog = InviteQuestion.None },
        )
        InviteQuestion.Report -> ReportRoomDialog(
            state,
            room,
            onDismiss = { dialog = InviteQuestion.None },
        )
    }
}
