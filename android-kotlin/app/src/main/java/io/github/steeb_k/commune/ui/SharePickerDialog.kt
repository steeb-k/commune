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
    val rooms = remember(state.rooms, refusing, term) {
        state.rooms
            .filter {
                it.category == FfiRoomCategory.NORMAL ||
                    it.category == FfiRoomCategory.FAVORITE ||
                    it.category == FfiRoomCategory.LOW_PRIORITY
            }
            .filter { it.roomId !in refusing }
            .filter { term.isEmpty() || roomName(it).contains(term, ignoreCase = true) }
            .sortedWith(
                compareByDescending<io.github.steeb_k.commune.core.FfiRoom> { it.latestActivity }
                    .thenBy { roomName(it).lowercase() }
            )
    }

    AlertDialog(
        onDismissRequest = { state.cancelShare() },
        title = { Text("Share To") },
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
                        if (term.isEmpty()) "No rooms to share to" else "No room matches",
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
                                .clickable { state.shareTo(room.roomId) }
                                .padding(vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RoomListAvatar(state, room, size = 36.dp)
                            Spacer(Modifier.size(12.dp))
                            Text(
                                roomName(room),
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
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
            TextButton(onClick = { state.cancelShare() }) { Text("Cancel") }
        },
    )
}
