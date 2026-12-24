package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Person
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiRoomCategory

/// Something shared from another app without a room chosen on the share
/// sheet: pick the room it goes to, whatever page is open — the share sheet
/// said nothing about where, so nothing is assumed. Files then queue for
/// the room like any picked attachment; text lands in its composer.
///
/// The rooms are the ones a message can be sent to, the most recently
/// active first, with a field to narrow them: somebody sharing a picture
/// is nearly always sending it to a room they were just in.
@Composable
fun SharePickerDialog(state: CommuneState) {
    if (!state.sharePickerNeeded) return

    RoomPickerDialog(
        state,
        title = "Share To",
        empty = "No rooms to share to",
        onPick = { state.shareTo(it) },
        onDismiss = { state.cancelShare() },
    )
}

/// Pick one room a message can be sent to: where something shared from
/// another application goes, and where a message is forwarded.
///
/// One list for both. Forwarding had a list of its own, in the order the
/// core happened to hand the rooms over and with nothing to narrow it by,
/// next to this one, which had both; and two direct chats with people of
/// one name were two rows that read the same. A name more than one room
/// goes by now has the other person's ID beside it, as the room list does.
@Composable
internal fun RoomPickerDialog(
    state: CommuneState,
    title: String,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
    empty: String = "No rooms to send to",
) {
    var filter by remember { mutableStateOf("") }
    // The joined rooms whose power levels refuse us a message — an
    // announcement room, a read-only bridge. Empty until the core has
    // answered, so the list is on screen at once and loses rows, if it
    // loses any, a moment later.
    val refusing by produceState<Set<String>>(emptySet()) {
        value = try {
            state.app.roomsRefusingMessages().toSet()
        } catch (_: Exception) {
            emptySet()
        }
    }

    val term = filter.trim()
    val sendable = remember(state.rooms, refusing) {
        state.rooms
            .filter {
                it.category == FfiRoomCategory.NORMAL ||
                    it.category == FfiRoomCategory.FAVORITE ||
                    it.category == FfiRoomCategory.LOW_PRIORITY
            }
            .filter { it.roomId !in refusing }
    }
    val sharedNames = remember(sendable) {
        sendable.groupingBy { roomName(it) }.eachCount().filterValues { it > 1 }.keys
    }
    val rooms = remember(sendable, term) {
        sendable
            .filter {
                term.isEmpty() || roomName(it).contains(term, ignoreCase = true) ||
                    it.directMemberId?.contains(term, ignoreCase = true) == true
            }
            .sortedWith(
                compareByDescending<io.github.steeb_k.commune.core.FfiRoom> { it.latestActivity }
                    .thenBy { roomName(it).lowercase() }
            )
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                OutlinedTextField(
                    value = filter,
                    onValueChange = { filter = it },
                    placeholder = { Text("Search rooms") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (rooms.isEmpty()) {
                    Text(
                        if (term.isEmpty()) empty else "No room matches",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 16.dp),
                    )
                }
                LazyColumn(modifier = Modifier.heightIn(max = 400.dp).padding(top = 8.dp)) {
                    items(rooms.size, key = { rooms[it].roomId }) { index ->
                        val room = rooms[index]
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { onPick(room.roomId) }
                                .padding(vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RoomListAvatar(state, room, size = 36.dp)
                            Spacer(Modifier.size(12.dp))
                            Column(modifier = Modifier.weight(1f, fill = false)) {
                                Text(
                                    roomName(room),
                                    style = MaterialTheme.typography.bodyLarge,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                val other = room.directMemberId
                                if (other != null && roomName(room) in sharedNames) {
                                    Text(
                                        other,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                            if (room.isDirect) {
                                Spacer(Modifier.size(6.dp))
                                Icon(
                                    Icons.Filled.Person,
                                    contentDescription = "Direct chat",
                                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.size(16.dp),
                                )
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

/// Asked when Save is pressed on something that was saved before.
@Composable
fun SaveAgainDialog(state: CommuneState) {
    if (state.saveAgain == null) return

    AlertDialog(
        onDismissRequest = { state.cancelSaveAgain() },
        title = { Text("Already Saved") },
        text = {
            Text(
                "This file was saved to ${state.mediaSaver.folderLabel} before. " +
                    "Saving it again makes a second copy."
            )
        },
        confirmButton = {
            TextButton(onClick = { state.confirmSaveAgain() }) { Text("Save Again") }
        },
        dismissButton = {
            TextButton(onClick = { state.cancelSaveAgain() }) { Text("Cancel") }
        },
    )
}
