// The public room directory — the GTK Explore page: a search field over
// the homeserver's directory, rows that open a joined room or a sheet
// about one that is not, and a Join button that flips to Open when the
// server confirms.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.R
import io.github.steeb_k.commune.core.FfiPublicRoom

@Composable
fun ExploreScreen(state: CommuneState) {
    var query by remember { mutableStateOf("") }
    // The room whose sheet is open, by ID, so that the sheet follows the
    // row when a join flips it.
    var detailsOf by remember { mutableStateOf<String?>(null) }
    state.exploreRooms.find { it.roomId == detailsOf }?.let { room ->
        if (room.isJoined) {
            // Joined from the sheet: the room is what was asked for.
            LaunchedEffect(room.roomId) {
                detailsOf = null
                state.openRoomById(room.roomId)
            }
        } else {
            RemoteRoomSheet(
                state,
                RemoteRoomInfo(
                    roomId = room.roomId,
                    name = room.name ?: room.alias ?: room.roomId,
                    alias = room.alias,
                    topic = room.topic,
                    members = room.joinedMembers,
                    avatarUrl = room.avatarUrl,
                    isSpace = false,
                    canPeek = room.canPeek,
                ),
                onJoin = { state.joinExploreRoom(room) { detailsOf = null } },
                onDismiss = { detailsOf = null },
            )
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { state.closeExplore() }) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
            }
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Search the room directory") },
                singleLine = true,
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                    imeAction = androidx.compose.ui.text.input.ImeAction.Search,
                ),
                keyboardActions = androidx.compose.foundation.text.KeyboardActions(
                    onSearch = { state.searchExplore(query.trim()) },
                ),
                modifier = Modifier.weight(1f),
            )
            IconButton(
                enabled = !state.exploreBusy,
                onClick = { state.searchExplore(query.trim()) },
            ) {
                Icon(
                    painterResource(R.drawable.ic_system_search_symbolic),
                    contentDescription = "Search",
                )
            }
        }

        when {
            state.exploreRooms.isEmpty() && state.exploreBusy ->
                LoadingFace(modifier = Modifier.fillMaxSize())

            state.exploreRooms.isEmpty() -> Text(
                "No public rooms found.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )

            else -> LazyColumn(modifier = Modifier.fillMaxSize()) {
                items(state.exploreRooms.size, key = { state.exploreRooms[it].roomId }) { index ->
                    val room = state.exploreRooms[index]
                    PublicRoomRow(state, room, onDetails = { detailsOf = room.roomId })
                    if (index == state.exploreRooms.size - 1) {
                        LaunchedEffect(index) { state.loadMoreExplore() }
                    }
                }
            }
        }
    }
}

/// One room of the directory. The whole row is pressed: a room already
/// joined opens, and any other shows what the directory knows about it,
/// with Join and, where the room can be read without joining, Preview.
@Composable
private fun PublicRoomRow(state: CommuneState, room: FfiPublicRoom, onDetails: () -> Unit) {
    val title = room.name ?: room.alias ?: room.roomId

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable {
                if (room.isJoined) state.openRoomById(room.roomId) else onDetails()
            }
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        MxcAvatar(state, room.roomId, title, room.avatarUrl, size = 40.dp)
        Spacer(Modifier.size(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                // The address, unless it is already what the row is called.
                listOfNotNull(
                    room.alias?.takeIf { it != title },
                    memberCount(room.joinedMembers),
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            room.topic?.takeIf { it.isNotBlank() }?.let { topic ->
                Text(
                    topic.replace('\n', ' '),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Spacer(Modifier.size(8.dp))
        if (room.isJoined) {
            OutlinedButton(onClick = { state.openRoomById(room.roomId) }) { Text("Open") }
        } else {
            OutlinedButton(onClick = { state.joinExploreRoom(room) }) {
                Text("Join")
            }
        }
    }
}
