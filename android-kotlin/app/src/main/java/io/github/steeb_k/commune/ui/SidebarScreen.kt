// The sidebar: avatar at the start of the header, search and menu at the
// end, then collapsible sections of room rows with unread badges — the
// GTK sidebar's layout in Material clothes.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.background
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.FfiRoomHighlight
import io.github.steeb_k.commune.core.FfiRoomNotificationMode
import io.github.steeb_k.commune.core.FfiTargetRoomCategory

/// The sidebar's section order and titles, as the GTK app shows them.
private val SECTIONS = listOf(
    FfiRoomCategory.KNOCKED to "Invite Requests",
    FfiRoomCategory.INVITED to "Invited",
    FfiRoomCategory.SERVER_NOTICE to "Server Notices",
    FfiRoomCategory.SPACE to "Spaces",
    FfiRoomCategory.FAVORITE to "Favorites",
    FfiRoomCategory.NORMAL to "Rooms",
    FfiRoomCategory.LOW_PRIORITY to "Low Priority",
    FfiRoomCategory.LEFT to "Historical",
)

@Composable
fun SidebarScreen(state: CommuneState) {
    val collapsed = remember { mutableStateMapOf<FfiRoomCategory, Boolean>() }
    var searchOpen by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }

    AccountSwitcherSheet(state)

    // Back closes the search before it leaves the application: with a
    // query typed and the keyboard put away, one press used to be the way
    // out of Commune.
    androidx.activity.compose.BackHandler(enabled = searchOpen) {
        searchOpen = false
        query = ""
    }

    Column(modifier = Modifier.fillMaxSize()) {
        SidebarHeader(
            state,
            searchOpen = searchOpen,
            onToggleSearch = {
                searchOpen = !searchOpen
                if (!searchOpen) query = ""
            },
        )

        OfflineBanner(state)

        if (searchOpen) {
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Search rooms") },
                singleLine = true,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 4.dp),
            )
        }

        if (state.rooms.isEmpty()) {
            if (!state.roomsLoaded) {
                // The first sync is still on its way; never a blank list.
                LoadingFace(modifier = Modifier.fillMaxSize())
            } else {
                // An account can simply have no rooms yet.
                Box(
                    modifier = Modifier.fillMaxSize(),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        "No rooms yet",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            return@Column
        }

        // The names more than one room goes by: two direct chats with
        // people called the same, which a row then tells apart by ID.
        val sharedNames = remember(state.rooms) {
            state.rooms.groupingBy { roomName(it) }.eachCount().filterValues { it > 1 }.keys
        }

        // The list's place is the state's, not this screen's: the screen
        // leaves composition whenever a room is opened, and a place kept
        // here was the top of the list again on every way back.
        val wanted = query.trim()
        if (wanted.isNotEmpty() &&
            state.rooms.none {
                SECTIONS.any { (category, _) -> category == it.category } &&
                    roomName(it).contains(wanted, ignoreCase = true)
            }
        ) {
            // A query nothing matches: say so, rather than an empty page
            // that reads as a list still loading.
            Box(
                modifier = Modifier.fillMaxWidth().padding(top = 48.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    "No results",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            return@Column
        }

        LazyColumn(state = state.sidebarList, modifier = Modifier.fillMaxSize()) {
            for ((category, title) in SECTIONS) {
                val section = state.rooms
                    .filter { it.category == category }
                    .filter {
                        query.isBlank() || roomName(it).contains(query.trim(), ignoreCase = true)
                    }
                    // Newest first, and by name where the activity says
                    // nothing — an invitation often carries no timestamp,
                    // and without a second key its place in the list moved
                    // from one sync to the next.
                    .sortedWith(
                        compareByDescending<FfiRoom> { it.latestActivity }
                            .thenBy { roomName(it).lowercase() }
                            .thenBy { it.roomId }
                    )
                if (section.isEmpty()) continue

                val isCollapsed = collapsed[category] == true
                item(key = "section-$category") {
                    SectionHeader(
                        title = title,
                        collapsed = isCollapsed,
                        unreadInside = isCollapsed && section.any { !it.isRead },
                        onToggle = { collapsed[category] = !isCollapsed },
                    )
                }

                if (!isCollapsed) {
                    items(section.size, key = { section[it].roomId }) { index ->
                        val room = section[index]
                        RoomRow(state, room, ambiguous = roomName(room) in sharedNames) {
                            state.openRoom(room)
                        }
                    }
                }
            }
        }
    }
}

/// The account switcher: every session on this device, tap to switch,
/// Add Account into the login flow — the application's account_switcher.
@androidx.compose.runtime.Composable
@kotlin.OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
private fun AccountSwitcherSheet(state: CommuneState) {
    if (!state.accountSwitcherOpen) return

    androidx.compose.material3.ModalBottomSheet(
        onDismissRequest = { state.closeAccountSwitcher() },
    ) {
        for (account in state.accounts) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(enabled = account.ready) {
                        state.switchAccount(account.sessionId)
                    }
                    .padding(horizontal = 24.dp, vertical = 10.dp),
            ) {
                // The person, as every other list shows one: their name
                // and picture, with the ID under the name. The rows used
                // to be bare IDs over initials made from them.
                val displayName = io.github.steeb_k.commune.AccountNames.of(account)
                val localpart = account.userId.removePrefix("@").substringBefore(':')
                MxcAvatar(
                    state,
                    identifier = account.userId.ifEmpty { account.sessionId },
                    name = displayName ?: localpart.ifEmpty { "?" },
                    avatarUrl = account.avatarUrl,
                    size = 36.dp,
                    account = account.userId.takeIf { account.ready },
                )
                Spacer(Modifier.size(12.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        displayName ?: account.userId.ifEmpty { "Restoring…" },
                        style = MaterialTheme.typography.bodyLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        if (displayName != null) account.userId else account.homeserver,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    // A session that could not be restored says why, as
                    // the GTK switcher's row does, and can be forgotten.
                    account.error?.let { error ->
                        Text(
                            error,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
                if (account.error != null) {
                    androidx.compose.material3.TextButton(
                        onClick = { state.removeSession(account.sessionId) },
                    ) { Text("Remove", color = MaterialTheme.colorScheme.error) }
                } else {
                    androidx.compose.material3.RadioButton(
                        selected = account.active,
                        onClick = { state.switchAccount(account.sessionId) },
                        enabled = account.ready,
                    )
                }
            }
        }
        androidx.compose.material3.HorizontalDivider(
            modifier = Modifier.padding(vertical = 4.dp)
        )
        Text(
            "Add Account",
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier
                .fillMaxWidth()
                .clickable { state.startAddAccount() }
                .padding(horizontal = 24.dp, vertical = 12.dp),
        )
        Text(
            "Account Settings",
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier
                .fillMaxWidth()
                .clickable {
                    state.closeAccountSwitcher()
                    state.openSettings()
                }
                .padding(horizontal = 24.dp, vertical = 12.dp),
        )
        // The application's own settings, which are the same whichever
        // account is selected. Also in the primary menu.
        Text(
            "Settings",
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier
                .fillMaxWidth()
                .clickable {
                    state.closeAccountSwitcher()
                    state.openAppSettings()
                }
                .padding(horizontal = 24.dp, vertical = 12.dp),
        )
        Spacer(Modifier.size(24.dp))
    }
}

/// A slim bar under the header while the session cannot talk to its
/// homeserver, saying which of the two reasons it is.
///
/// The device answers the first, from `ConnectivityManager`: no network
/// at all. A network without validated internet access is not called
/// offline here, because a homeserver on the local network is reachable
/// over one. The core answers the second, through `state.connection`: a
/// network is there and the homeserver still does not answer, or syncs
/// keep failing. While the session is only starting up the bar stays
/// away, as it does when all is well (doc/android-settings.md, "Offline").
@Composable
internal fun OfflineBanner(state: CommuneState) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val manager = remember {
        context.getSystemService(android.net.ConnectivityManager::class.java)
    }
    var online by remember { mutableStateOf(manager?.activeNetwork != null) }

    androidx.compose.runtime.DisposableEffect(manager) {
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) {
                main.post { online = true }
            }

            override fun onLost(network: android.net.Network) {
                // The default network went. When another takes its place
                // the platform says so with `onAvailable` and no `onLost`,
                // so this is always "none". Asking `activeNetwork` here
                // instead raced the platform: it could still name the
                // network being lost, and the bar never came.
                main.post { online = false }
            }
        }
        try {
            manager?.registerDefaultNetworkCallback(callback)
        } catch (_: RuntimeException) {
            // Too many callbacks registered, on a device that is having a
            // worse day than a missing banner.
        }
        onDispose {
            try {
                manager?.unregisterNetworkCallback(callback)
            } catch (_: RuntimeException) {
            }
        }
    }

    val message = when {
        !online -> "Offline — waiting for a network connection"
        state.connection == io.github.steeb_k.commune.core.FfiConnectionState.OFFLINE ->
            "Cannot reach the homeserver — retrying"
        else -> return
    }
    Text(
        message,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.onErrorContainer,
        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.errorContainer)
            .padding(horizontal = 16.dp, vertical = 6.dp),
    )
}

/// Header bar: account avatar at the start, search and primary menu at the
/// end (both placeholders until their features arrive).
@Composable
private fun SidebarHeader(
    state: CommuneState,
    searchOpen: Boolean,
    onToggleSearch: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Null for the moment between the window appearing and the
        // session answering who it is. That moment used to be drawn as a
        // "?" avatar beside a "?" name.
        val ownUserId = state.ownUserId
        val userId = ownUserId ?: ""
        val localpart = userId.removePrefix("@").substringBefore(':')
        // The account's real avatar and name, tappable into settings.
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .clip(androidx.compose.foundation.shape.RoundedCornerShape(20.dp))
                .clickable { state.openAccountSwitcher() }
                .padding(horizontal = 6.dp, vertical = 4.dp),
        ) {
            val avatarPath = state.profileAvatarPath
            if (avatarPath != null) {
                MediaImage(
                    avatarPath,
                    contentDescription = null,
                    modifier = Modifier
                        .size(32.dp)
                        .clip(androidx.compose.foundation.shape.CircleShape),
                    targetSizePx = 96,
                    fill = true,
                )
            } else if (ownUserId == null) {
                Box(
                    modifier = Modifier
                        .size(32.dp)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.surfaceVariant),
                )
            } else {
                InitialsAvatar(identifier = userId, name = localpart, size = 32.dp)
            }
            Spacer(Modifier.size(8.dp))
            val name = state.profileName ?: localpart
            if (ownUserId == null && state.profileName == null) {
                // A bar where the name will be, so the header does not
                // jump when it arrives.
                Box(
                    modifier = Modifier
                        .size(width = 96.dp, height = 14.dp)
                        .clip(androidx.compose.foundation.shape.RoundedCornerShape(7.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant),
                )
            } else {
                Text(
                    name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
            }
        }
        Spacer(Modifier.weight(1f))
        IconButton(onClick = onToggleSearch) {
            Icon(
                androidx.compose.ui.res.painterResource(
                    io.github.steeb_k.commune.R.drawable.ic_system_search_symbolic
                ),
                contentDescription = "Search",
                tint = if (searchOpen) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.onSurface
                },
            )
        }
        PrimaryMenu(state)
    }
}

/// Which dialog of the primary menu is open.
private enum class MenuDialog { None, DirectChat, JoinRoom, NewRoom }

/// The primary menu: New Direct Chat and Join Room, as the GTK menu
/// leads; the rest of its entries arrive with their features.
@Composable
private fun PrimaryMenu(state: CommuneState) {
    var menuOpen by remember { mutableStateOf(false) }
    var dialog by remember { mutableStateOf(MenuDialog.None) }

    // The menu drops from the button it belongs to: a DropdownMenu anchors
    // to its parent, and without this Box that parent is the whole header
    // row, whose corner is the far left of the screen.
    Box {
        IconButton(onClick = { menuOpen = true }) {
            Icon(
                androidx.compose.ui.res.painterResource(
                    io.github.steeb_k.commune.R.drawable.ic_menu_primary_symbolic
                ),
                contentDescription = "Menu",
            )
        }
        DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
            DropdownMenuItem(
                text = { Text("New Direct Chat") },
                onClick = {
                    menuOpen = false
                    dialog = MenuDialog.DirectChat
                },
            )
            DropdownMenuItem(
                text = { Text("New Room") },
                onClick = {
                    menuOpen = false
                    dialog = MenuDialog.NewRoom
                },
            )
            DropdownMenuItem(
                text = { Text("Explore Rooms") },
                onClick = {
                    menuOpen = false
                    state.openExplore()
                },
            )
            DropdownMenuItem(
                text = { Text("Join Room") },
                onClick = {
                    menuOpen = false
                    dialog = MenuDialog.JoinRoom
                },
            )
            androidx.compose.material3.HorizontalDivider()
            DropdownMenuItem(
                text = { Text("Settings") },
                onClick = {
                    menuOpen = false
                    state.openAppSettings()
                },
            )
        }
    }

    when (dialog) {
        MenuDialog.DirectChat -> ConversationDialog(
            state = state,
            title = "New Direct Chat",
            placeholder = "@user:example.org",
            confirm = "Chat",
            suggestUsers = true,
            onConfirm = { input, done -> state.startDirectChat(input, done) },
            onDismiss = { dialog = MenuDialog.None },
        )
        MenuDialog.NewRoom -> CreateRoomDialog(state, onDismiss = { dialog = MenuDialog.None })
        MenuDialog.JoinRoom -> ConversationDialog(
            state = state,
            title = "Join Room",
            placeholder = "#room:example.org",
            confirm = "Join",
            onConfirm = { input, done -> state.joinRoom(input, done) },
            onDismiss = { dialog = MenuDialog.None },
        )
        MenuDialog.None -> {}
    }
}

@Composable
private fun ConversationDialog(
    state: CommuneState,
    title: String,
    placeholder: String,
    confirm: String,
    onConfirm: (String, () -> Unit) -> Unit,
    onDismiss: () -> Unit,
    // Whether what is typed searches the user directory, as the GTK
    // app's direct chat dialog does.
    suggestUsers: Boolean = false,
) {
    var input by remember { mutableStateOf("") }
    val close = {
        state.clearConversationError()
        onDismiss()
    }

    AlertDialog(
        onDismissRequest = close,
        title = { Text(title) },
        text = {
            Column {
                OutlinedTextField(
                    value = input,
                    onValueChange = { input = it },
                    placeholder = { Text(placeholder) },
                    singleLine = true,
                )
                if (suggestUsers) {
                    UserSuggestions(state, input, exclude = emptySet()) { input = it }
                }
                state.conversationError?.let { error ->
                    Text(
                        error,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        },
        confirmButton = {
            Button(
                enabled = input.isNotBlank() && !state.conversationBusy,
                onClick = { onConfirm(input) { close() } },
            ) {
                Text(if (state.conversationBusy) "…" else confirm)
            }
        },
        dismissButton = {
            TextButton(onClick = close) { Text("Cancel") }
        },
    )
}

@Composable
private fun SectionHeader(
    title: String,
    collapsed: Boolean,
    unreadInside: Boolean,
    onToggle: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onToggle)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            title,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (unreadInside) {
            Spacer(Modifier.size(8.dp))
            Box(
                Modifier
                    .size(8.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.primary)
            )
        }
        Spacer(Modifier.weight(1f))
        Icon(
            if (collapsed) Icons.Filled.KeyboardArrowDown else Icons.Filled.KeyboardArrowUp,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/// Which dialog a room row's menu has opened.
private enum class RowDialog { None, Leave, Report, Notifications }

/// One room: its avatar, its name with the time of its latest message,
/// and under them that message with the unread badge. A direct chat
/// carries a person icon after its name, as the GTK sidebar marks it.
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RoomRow(state: CommuneState, room: FfiRoom, ambiguous: Boolean, onClick: () -> Unit) {
    val name = roomName(room)
    var menuOpen by remember { mutableStateOf(false) }
    var dialog by remember { mutableStateOf(RowDialog.None) }
    val unread = room.highlight != FfiRoomHighlight.NONE

    Box {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .combinedClickable(onClick = onClick, onLongClick = { menuOpen = true })
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RoomListAvatar(state, room, size = 44.dp)
            Spacer(Modifier.size(12.dp))
            Column(modifier = Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // The name and its icon share what the time leaves;
                    // the name gives way first, and takes no more than it
                    // needs when it is short.
                    Row(
                        modifier = Modifier.weight(1f),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            name,
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = if (unread) FontWeight.Bold else FontWeight.Normal,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        // Two rooms that go by one name — two direct chats
                        // with people called the same — are told apart
                        // here, beside the name they share. The ID used to
                        // lead the line below, where it read as the sender
                        // of the message that followed it.
                        val other = room.directMemberId
                        if (ambiguous && other != null) {
                            Spacer(Modifier.size(6.dp))
                            Text(
                                other,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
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
                    val time = shortTime(
                        if (room.latestEventTimestamp > 0uL) {
                            room.latestEventTimestamp
                        } else {
                            room.latestActivity
                        }
                    )
                    if (time.isNotEmpty()) {
                        Spacer(Modifier.size(8.dp))
                        Text(
                            time,
                            style = MaterialTheme.typography.labelSmall,
                            color = if (unread) {
                                MaterialTheme.colorScheme.primary
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            maxLines = 1,
                        )
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        roomPreview(room),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (room.notificationCount > 0uL) {
                        Spacer(Modifier.size(8.dp))
                        Badge(
                            containerColor = if (room.highlight == FfiRoomHighlight.HIGHLIGHT) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.primary
                            },
                        ) { Text(unreadBadge(room.notificationCount)) }
                    } else if (!room.isRead) {
                        Spacer(Modifier.size(8.dp))
                        Box(
                            Modifier
                                .size(8.dp)
                                .clip(CircleShape)
                                .background(MaterialTheme.colorScheme.primary)
                        )
                    }
                }
            }
        }
        // A DropdownMenu hangs from its parent's corner. This one's parent
        // sits at the end of the row, so the menu opens there and leaves
        // the name it is about in view; its parent used to be an empty box
        // above the row, at the far left.
        Box(
            modifier = Modifier
                .align(Alignment.TopEnd)
                .padding(end = 16.dp, top = 8.dp),
        ) {
            RoomRowMenu(
                state,
                room,
                open = menuOpen,
                onDismiss = { menuOpen = false },
                onDialog = { dialog = it },
            )
        }
    }

    when (dialog) {
        RowDialog.None -> {}
        RowDialog.Leave -> LeaveRoomDialog(state, room, onDismiss = { dialog = RowDialog.None })
        RowDialog.Report -> ReportRoomDialog(state, room, onDismiss = { dialog = RowDialog.None })
        RowDialog.Notifications -> {
            // Read when the dialog opens; nothing is selected until then.
            val mode by androidx.compose.runtime.produceState<FfiRoomNotificationMode?>(
                null,
                room.roomId,
            ) {
                value = try {
                    state.app.roomNotificationMode(room.roomId)
                } catch (_: Exception) {
                    FfiRoomNotificationMode.DEFAULT
                }
            }
            RoomNotificationDialog(
                current = mode,
                onPick = { state.setNotificationModeOf(room.roomId, it) },
                onDismiss = { dialog = RowDialog.None },
            )
        }
    }
}

/// The line under a room's name: its latest message, and who sent it, said
/// one way — "You:" for our own, the sender's name and a colon in a room
/// of several, and nothing in a direct chat, where a message that is not
/// ours is theirs. An invitation says that it is one.
private fun roomPreview(room: FfiRoom): String {
    if (room.category == FfiRoomCategory.INVITED) return "Invitation"

    val body = room.latestEventBody?.replace('\n', ' ')?.trim()?.takeIf { it.isNotEmpty() }
        ?: return ""
    return when {
        room.latestEventIsOwn -> "You: $body"
        room.isDirect -> body
        else -> room.latestEventSender
            ?.removePrefix("@")?.substringBefore(':')
            ?.let { "$it: $body" } ?: body
    }
}

/// The room row's long-press menu: read state, notifications, the category
/// moves, the link, the details, and the two ways out — the GTK sidebar's
/// context menu.
@Composable
private fun RoomRowMenu(
    state: CommuneState,
    room: FfiRoom,
    open: Boolean,
    onDismiss: () -> Unit,
    onDialog: (RowDialog) -> Unit,
) {
    // What we are in and can read: everything but invitations, requests
    // and rooms already left.
    val joined = room.category != FfiRoomCategory.INVITED &&
        room.category != FfiRoomCategory.KNOCKED &&
        room.category != FfiRoomCategory.LEFT
    val isSpace = room.category == FfiRoomCategory.SPACE

    DropdownMenu(expanded = open, onDismissRequest = onDismiss) {
        if (joined && !isSpace) {
            if (room.isRead) {
                DropdownMenuItem(
                    text = { Text("Mark as Unread") },
                    onClick = {
                        onDismiss()
                        state.markUnread(room.roomId)
                    },
                )
            } else {
                DropdownMenuItem(
                    text = { Text("Mark as Read") },
                    onClick = {
                        onDismiss()
                        state.markRoomAndThreadsRead(room.roomId)
                    },
                )
            }
            DropdownMenuItem(
                text = { Text("Notifications…") },
                onClick = {
                    onDismiss()
                    onDialog(RowDialog.Notifications)
                },
            )
            androidx.compose.material3.HorizontalDivider()
        }
        if (room.category == FfiRoomCategory.NORMAL || room.category == FfiRoomCategory.LOW_PRIORITY) {
            DropdownMenuItem(
                text = { Text("Move to Favorites") },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.FAVORITE)
                },
            )
        }
        if (room.category == FfiRoomCategory.FAVORITE || room.category == FfiRoomCategory.LOW_PRIORITY) {
            DropdownMenuItem(
                text = { Text("Move to Rooms") },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.NORMAL)
                },
            )
        }
        if (room.category == FfiRoomCategory.NORMAL || room.category == FfiRoomCategory.FAVORITE) {
            DropdownMenuItem(
                text = { Text("Move to Low Priority") },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.LOW_PRIORITY)
                },
            )
        }
        if (room.category == FfiRoomCategory.INVITED) {
            DropdownMenuItem(
                text = { Text("Accept Invitation") },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.NORMAL)
                },
            )
        }
        DropdownMenuItem(
            text = { Text("Copy Link") },
            onClick = {
                onDismiss()
                state.copyRoomLink(room.roomId)
            },
        )
        if (joined && !isSpace) {
            DropdownMenuItem(
                text = { Text("Room Details") },
                onClick = {
                    onDismiss()
                    state.openRoomDetailsOf(room)
                },
            )
        }
        androidx.compose.material3.HorizontalDivider()
        // Any membership can be reported, an invitation above all
        // (doc/reporting.md).
        DropdownMenuItem(
            text = { Text("Report Room…") },
            onClick = {
                onDismiss()
                onDialog(RowDialog.Report)
            },
        )
        when {
            room.category == FfiRoomCategory.INVITED -> DropdownMenuItem(
                text = { Text("Decline Invitation", color = MaterialTheme.colorScheme.error) },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.LEFT)
                },
            )
            room.category == FfiRoomCategory.KNOCKED -> DropdownMenuItem(
                text = { Text("Retract Request", color = MaterialTheme.colorScheme.error) },
                onClick = {
                    onDismiss()
                    state.changeRoomCategory(room.roomId, FfiTargetRoomCategory.LEFT)
                },
            )
            joined -> DropdownMenuItem(
                text = {
                    Text(
                        if (isSpace) "Leave Space…" else "Leave Room…",
                        color = MaterialTheme.colorScheme.error,
                    )
                },
                onClick = {
                    onDismiss()
                    onDialog(RowDialog.Leave)
                },
            )
        }
    }
}


/// Name, optional topic, visibility, and encryption for private rooms —
/// the GTK create dialog's essentials. Encryption starts on for a private
/// room, because it cannot be added to what was already said and nobody
/// who wanted it should have to find a switch; a public room has none.
@Composable
private fun CreateRoomDialog(state: CommuneState, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var topic by remember { mutableStateOf("") }
    var isPublic by remember { mutableStateOf(false) }
    var encrypted by remember { mutableStateOf(true) }
    var isSpace by remember { mutableStateOf(false) }
    var alias by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New Room") },
        text = {
            Column {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Name") },
                    singleLine = true,
                )
                OutlinedTextField(
                    value = topic,
                    onValueChange = { topic = it },
                    label = { Text("Topic (optional)") },
                    singleLine = true,
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    androidx.compose.material3.Switch(
                        checked = isPublic,
                        onCheckedChange = { isPublic = it },
                    )
                    Text("  Public room")
                }
                if (isPublic) {
                    OutlinedTextField(
                        value = alias,
                        onValueChange = { alias = it },
                        label = { Text("Address") },
                        placeholder = { Text("my-room") },
                        singleLine = true,
                    )
                } else if (!isSpace) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        androidx.compose.material3.Switch(
                            checked = encrypted,
                            onCheckedChange = { encrypted = it },
                        )
                        Text("  End-to-end encrypted")
                    }
                }
                // A space is a room with a different purpose; the GTK
                // create dialog offers the choice the same way.
                Row(verticalAlignment = Alignment.CenterVertically) {
                    androidx.compose.material3.Switch(
                        checked = isSpace,
                        onCheckedChange = { isSpace = it },
                    )
                    Text("  Create a space")
                }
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
            androidx.compose.material3.TextButton(
                enabled = name.isNotBlank() && !busy,
                onClick = {
                    busy = true
                    error = null
                    // The switch is only on screen for a private room that
                    // is not a space, and only then does it count.
                    val encrypt = encrypted && !isPublic && !isSpace
                    state.createRoom(name, topic, isPublic, encrypt, alias, isSpace) { failure ->
                        busy = false
                        if (failure == null) onDismiss() else error = failure
                    }
                },
            ) { Text(if (busy) "Creating…" else "Create") }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}
