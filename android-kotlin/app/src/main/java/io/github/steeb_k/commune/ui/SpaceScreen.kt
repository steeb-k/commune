// A space: what it is — picture, name, topic, size — and then the rooms it
// gathers, from the server's hierarchy. A joined room opens, a joined
// subspace opens as a space of its own, and anything else shows a sheet
// about itself with a Join; the GTK space view's job. Administering a
// space is not done here.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiSpaceChild

/// Which dialog of the space page is open.
private enum class SpaceDialog { None, Leave, Report }

@Composable
fun SpaceScreen(state: CommuneState, opened: FfiRoom) {
    // The room list's current word on the space: the page was opened with
    // a copy, and its name, topic and size change under it.
    val space = state.rooms.find { it.roomId == opened.roomId } ?: opened
    var menuOpen by remember { mutableStateOf(false) }
    var dialog by remember { mutableStateOf(SpaceDialog.None) }
    var detailsOf by remember(space.roomId) { mutableStateOf<String?>(null) }

    // A child is joined when the room list has it as something we are in;
    // the hierarchy's own answer is as old as the last time it was read.
    val joinedIds = remember(state.rooms) {
        state.rooms
            .filter {
                it.category != io.github.steeb_k.commune.core.FfiRoomCategory.LEFT &&
                    it.category != io.github.steeb_k.commune.core.FfiRoomCategory.INVITED &&
                    it.category != io.github.steeb_k.commune.core.FfiRoomCategory.KNOCKED
            }
            .associateBy { it.roomId }
    }

    state.spaceChildren.find { it.roomId == detailsOf }?.let { child ->
        if (!joinedIds.containsKey(child.roomId)) {
            RemoteRoomSheet(
                state,
                RemoteRoomInfo(
                    roomId = child.roomId,
                    name = child.name ?: child.roomId,
                    alias = null,
                    topic = child.topic,
                    members = child.numJoinedMembers,
                    avatarUrl = child.avatarUrl,
                    isSpace = child.isSpace,
                    canPeek = child.canPeek && !child.isSpace,
                ),
                onJoin = {
                    state.joinRoom(child.roomId) {}
                    detailsOf = null
                },
                onDismiss = { detailsOf = null },
            )
        }
    }

    when (dialog) {
        SpaceDialog.None -> {}
        SpaceDialog.Leave -> LeaveRoomDialog(state, space, onDismiss = { dialog = SpaceDialog.None })
        SpaceDialog.Report ->
            ReportRoomDialog(state, space, onDismiss = { dialog = SpaceDialog.None })
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { state.spaceBack() }) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
            }
            Text(
                "Space",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.weight(1f),
            )
            Box {
                IconButton(onClick = { menuOpen = true }) {
                    Icon(Icons.Filled.MoreVert, contentDescription = "More")
                }
                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text("Copy Link") },
                        onClick = {
                            menuOpen = false
                            state.copyRoomLink(space.roomId)
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Report Space…") },
                        onClick = {
                            menuOpen = false
                            dialog = SpaceDialog.Report
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Leave Space…", color = MaterialTheme.colorScheme.error) },
                        onClick = {
                            menuOpen = false
                            dialog = SpaceDialog.Leave
                        },
                    )
                }
            }
        }

        LazyColumn(modifier = Modifier.fillMaxSize()) {
            item(key = "header") { SpaceHeader(state, space) }

            when {
                state.spaceLoading -> item(key = "loading") {
                    LoadingRing(modifier = Modifier.fillMaxWidth().padding(32.dp))
                }

                state.spaceChildren.isEmpty() -> item(key = "empty") {
                    Text(
                        "This space has no rooms",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(16.dp),
                    )
                }

                // A room can sit in a space twice, once under each of two
                // subspaces, so the key is the position and not the ID.
                else -> items(state.spaceChildren.size) { index ->
                    val child = state.spaceChildren[index]
                    val joined = joinedIds[child.roomId]
                    SpaceChildRow(
                        state,
                        child,
                        joined = joined,
                        onClick = {
                            // `openRoom` sends a space to the space page,
                            // which remembers this one to come back to.
                            if (joined != null) state.openRoom(joined) else detailsOf = child.roomId
                        },
                    )
                }
            }
        }
    }
}

/// The space itself, above its rooms.
@Composable
private fun SpaceHeader(state: CommuneState, space: FfiRoom) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        RoomAvatar(state, space, size = 80.dp)
        Spacer(Modifier.height(12.dp))
        Text(
            roomName(space),
            style = MaterialTheme.typography.titleLarge,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            memberCount(space.joinedMembersCount),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        space.topic?.takeIf { it.isNotBlank() }?.let { topic ->
            Spacer(Modifier.height(8.dp))
            Text(
                topic,
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
                maxLines = 6,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    HorizontalDivider()
}

/// One room of the space, indented by how many subspaces it sits under. A
/// subspace says that it is one, and has an arrow when it can be entered.
@Composable
private fun SpaceChildRow(
    state: CommuneState,
    child: FfiSpaceChild,
    joined: FfiRoom?,
    onClick: () -> Unit,
) {
    val name = child.name ?: child.roomId
    val depth = child.depth.toInt().coerceAtMost(4)

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(start = (16 + 20 * depth).dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        MxcAvatar(state, child.roomId, name, child.avatarUrl, size = 40.dp)
        Spacer(Modifier.size(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                name,
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                listOfNotNull(
                    "Space".takeIf { child.isSpace },
                    memberCount(child.numJoinedMembers),
                    child.topic?.replace('\n', ' ')?.takeIf { it.isNotBlank() },
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        when {
            joined == null -> TextButton(
                onClick = { state.joinRoom(child.roomId) {} },
            ) { Text("Join") }

            child.isSpace -> Icon(
                Icons.AutoMirrored.Filled.KeyboardArrowRight,
                contentDescription = "Open space",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
