// The members of a room: a filter field, then the joined members under
// their roles — administrators, moderators, everyone else — and the
// invited, the knocking and the banned after them, as the GTK members page
// splits them. A row opens the member's profile.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiMember
import io.github.steeb_k.commune.core.FfiMemberActions
import io.github.steeb_k.commune.core.FfiMemberRole
import io.github.steeb_k.commune.core.FfiMembership
import io.github.steeb_k.commune.core.FfiPresence
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiUserPresence
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/// The membership groups shown after the joined members, in order, with
/// their section titles.
private val GROUPS = listOf(
    FfiMembership.INVITE to "Invited",
    FfiMembership.KNOCK to "Requested to Join",
    FfiMembership.BAN to "Banned",
)

/// The sections the joined members fall into, by role.
private enum class RoleGroup(val title: String) {
    Admins("Administrators"),
    Moderators("Moderators"),
    Members("Members"),
}

private fun roleGroup(role: FfiMemberRole): RoleGroup = when (role) {
    FfiMemberRole.CREATOR, FfiMemberRole.ADMINISTRATOR -> RoleGroup.Admins
    FfiMemberRole.MODERATOR -> RoleGroup.Moderators
    FfiMemberRole.DEFAULT, FfiMemberRole.MUTED, FfiMemberRole.CUSTOM -> RoleGroup.Members
}

/// Highest power level first, then by name, then by ID so that two people
/// of one name keep their places.
private val MEMBER_ORDER = compareByDescending<FfiMember> { it.powerLevel }
    .thenBy { it.displayName.lowercase() }
    .thenBy { it.userId }

@Composable
fun MembersScreen(state: CommuneState, room: FfiRoom) {
    // The profile on show, by ID: the member is looked up again on every
    // update of the list, so a role changed from the sheet is the role the
    // sheet then shows.
    var profileOf by remember { mutableStateOf<String?>(null) }
    var filter by remember { mutableStateOf("") }
    profileOf?.let { userId ->
        val member = state.members.find { it.userId == userId }
        if (member == null) {
            profileOf = null
        } else {
            MemberProfileSheet(state, room, member, onDismiss = { profileOf = null })
        }
    }
    // The profile offers Ignore or Stop Ignoring by this list.
    LaunchedEffect(Unit) { state.refreshIgnoredUsers() }

    // What sync has said about each member, read off the main thread and
    // again when the list changes. `null` until the first read.
    val presences by produceState<Map<String, FfiUserPresence>?>(null, state.members) {
        val members = state.members
        value = withContext(Dispatchers.Default) {
            members.associate { it.userId to state.app.userPresence(it.userId) }
        }
    }
    // A homeserver with presence turned off says nothing about anybody,
    // and a column of gray dots would say nothing either: dots are drawn
    // only when at least one member's presence is known, and then for
    // everyone — a hollow one where it is not.
    val showPresence = presences?.values?.any { it.presence != FfiPresence.UNKNOWN } == true

    Column(modifier = Modifier.fillMaxSize().imePadding()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { state.closeMembers() }) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
            }
            Column(modifier = Modifier.weight(1f)) {
                Text("Members", style = MaterialTheme.typography.titleMedium)
                Text(
                    roomName(room),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            var inviteOpen by remember { mutableStateOf(false) }
            IconButton(onClick = { inviteOpen = true }) {
                Icon(
                    Icons.Filled.PersonAdd,
                    contentDescription = "Invite a user",
                )
            }
            if (inviteOpen) {
                InviteDialog(state, onDismiss = { inviteOpen = false })
            }
        }

        OutlinedTextField(
            value = filter,
            onValueChange = { filter = it },
            placeholder = { Text("Filter members") },
            singleLine = true,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 4.dp),
        )

        val term = filter.trim()
        val shown = remember(state.members, term) {
            if (term.isEmpty()) {
                state.members
            } else {
                state.members.filter {
                    it.displayName.contains(term, ignoreCase = true) ||
                        it.userId.contains(term, ignoreCase = true)
                }
            }
        }
        val joined = remember(shown) {
            shown.filter { it.membership == FfiMembership.JOIN }
                .sortedWith(MEMBER_ORDER)
                .groupBy { roleGroup(it.role) }
        }

        if (state.members.isEmpty()) {
            LoadingFace(modifier = Modifier.fillMaxSize())
            return@Column
        }
        if (shown.isEmpty()) {
            Text(
                "Nobody here matches \u201c$term\u201d",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )
            return@Column
        }

        LazyColumn(modifier = Modifier.fillMaxSize()) {
            for (group in RoleGroup.entries) {
                val members = joined[group] ?: continue
                item(key = "role-$group") { MemberGroupHeader(group.title, members.size) }
                items(members.size, key = { members[it].userId }) { index ->
                    val member = members[index]
                    MemberRow(
                        state,
                        member,
                        presence = presences?.get(member.userId),
                        showPresence = showPresence,
                        onClick = { profileOf = member.userId },
                    )
                }
            }

            for ((membership, title) in GROUPS) {
                val members = shown.filter { it.membership == membership }.sortedWith(MEMBER_ORDER)
                if (members.isEmpty()) continue

                item(key = "group-$membership") { MemberGroupHeader(title, members.size) }
                items(members.size, key = { members[it].userId }) { index ->
                    val member = members[index]
                    // Somebody who is not in the room has no presence
                    // worth a dot here.
                    MemberRow(
                        state,
                        member,
                        presence = null,
                        showPresence = false,
                        onClick = { profileOf = member.userId },
                    )
                }
            }
        }
    }
}

/// The title of a section of the list, with how many are in it.
@Composable
private fun MemberGroupHeader(title: String, count: Int) {
    Text(
        "$title · $count",
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp),
    )
}

@Composable
private fun MemberRow(
    state: CommuneState,
    member: FfiMember,
    presence: FfiUserPresence?,
    showPresence: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The presence badge sits on the avatar's corner, as the GTK
        // avatar carries it, so that names line up whether or not there
        // is one.
        Box {
            MemberAvatar(state, member, size = 40.dp)
            if (showPresence) {
                PresenceDot(
                    presence?.presence ?: FfiPresence.UNKNOWN,
                    modifier = Modifier.align(Alignment.BottomEnd),
                )
            }
        }
        Spacer(Modifier.size(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    member.displayName,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                roleLabel(member.role)?.let { label ->
                    Spacer(Modifier.size(8.dp))
                    Text(
                        label,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.primary,
                        maxLines = 1,
                    )
                }
            }
            // The ID resolves an ambiguous name, and identifies everyone
            // else on demand.
            Text(
                member.userId,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            presence?.statusMessage?.takeIf { it.isNotBlank() }?.let { status ->
                Text(
                    status,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/// The presence badge: filled for a presence sync told us about, a hollow
/// ring for one it did not.
@Composable
private fun PresenceDot(presence: FfiPresence, modifier: Modifier = Modifier) {
    val color = presenceColor(presence)
    val ring = MaterialTheme.colorScheme.surface
    Box(
        modifier = modifier
            .size(12.dp)
            .clip(CircleShape)
            .background(ring)
            .padding(2.dp)
            .clip(CircleShape)
            .then(
                if (color != null) {
                    Modifier.background(color)
                } else {
                    Modifier.border(1.5.dp, MaterialTheme.colorScheme.outline, CircleShape)
                }
            ),
    )
}

/// What a presence is called on a profile.
private fun presenceLabel(presence: FfiUserPresence?): String? = when (presence?.presence) {
    FfiPresence.ONLINE -> "Online"
    FfiPresence.UNAVAILABLE -> "Away"
    FfiPresence.OFFLINE -> "Offline"
    else -> null
}

/// The badge color for a presence, as the GTK avatar paints it; nothing
/// for a presence nobody told us about.
@Composable
private fun presenceColor(
    presence: io.github.steeb_k.commune.core.FfiPresence?,
): androidx.compose.ui.graphics.Color? = when (presence) {
    io.github.steeb_k.commune.core.FfiPresence.ONLINE -> androidx.compose.ui.graphics.Color(0xFF2EC27E)
    io.github.steeb_k.commune.core.FfiPresence.UNAVAILABLE -> androidx.compose.ui.graphics.Color(0xFFF5C211)
    io.github.steeb_k.commune.core.FfiPresence.OFFLINE -> MaterialTheme.colorScheme.outlineVariant
    else -> null
}

/// The word for a role, when it carries one — default members go untagged.
private fun roleLabel(role: FfiMemberRole): String? = when (role) {
    FfiMemberRole.CREATOR -> "Creator"
    FfiMemberRole.ADMINISTRATOR -> "Admin"
    FfiMemberRole.MODERATOR -> "Moderator"
    FfiMemberRole.MUTED -> "Muted"
    FfiMemberRole.DEFAULT, FfiMemberRole.CUSTOM -> null
}

/// A member avatar: the picture when there is one, initials otherwise.
@Composable
internal fun MemberAvatar(state: CommuneState, member: FfiMember, size: androidx.compose.ui.unit.Dp) {
    val avatarUrl = member.avatarUrl

    if (avatarUrl == null) {
        InitialsAvatar(identifier = member.userId, name = member.displayName, size = size)
        return
    }

    var bitmap by remember(avatarUrl) { mutableStateOf<android.graphics.Bitmap?>(null) }
    LaunchedEffect(avatarUrl) {
        val path = state.app.getAvatar(avatarUrl, 96u)
        if (path != null) {
            bitmap = android.graphics.BitmapFactory.decodeFile(path)
        }
    }

    val loaded = bitmap
    if (loaded == null) {
        InitialsAvatar(identifier = member.userId, name = member.displayName, size = size)
    } else {
        Image(
            loaded.asImageBitmap(),
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(size).clip(CircleShape),
        )
    }
}


/// Ask for a user ID and send the invite. Also Room Details' Invite.
@Composable
internal fun InviteDialog(state: CommuneState, onDismiss: () -> Unit) {
    var userId by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Invite a User") },
        text = {
            Column {
                androidx.compose.material3.OutlinedTextField(
                    value = userId,
                    onValueChange = { userId = it },
                    placeholder = { Text("@user:example.org") },
                    singleLine = true,
                )
                // The directory, minus everyone already in the room, as
                // the GTK invite page filters it.
                val present = remember(state.members) { state.members.map { it.userId }.toSet() }
                UserSuggestions(state, userId, exclude = present) { userId = it }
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
                enabled = userId.isNotBlank() && !busy,
                onClick = {
                    busy = true
                    error = null
                    state.inviteUser(userId.trim()) { failure ->
                        busy = false
                        if (failure == null) onDismiss() else error = failure
                    }
                },
            ) { Text("Invite") }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}


/// Which question the member profile is asking.
private enum class ProfileDialog { None, Admin, Kick, Ban, Ignore, Report }

/// A member's profile: who they are, a way to talk to them, the rooms we
/// share, and under a rule what can be done about them — only what applies
/// to this member, and only what our own power level allows.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MemberProfileSheet(
    state: CommuneState,
    room: FfiRoom,
    member: FfiMember,
    onDismiss: () -> Unit,
) {
    val isSelf = member.userId == state.ownUserId
    var error by remember { mutableStateOf<String?>(null) }
    var dialog by remember { mutableStateOf(ProfileDialog.None) }
    // A change that worked shows in the sheet, because the member is read
    // from the list again; one that did not says why.
    val done: (String?) -> Unit = { failure -> error = failure }

    // Asked again when the member's level or membership changes, since
    // what we may do to them changes with it.
    val actions by produceState<FfiMemberActions?>(
        null,
        member.userId,
        member.powerLevel,
        member.membership,
    ) {
        value = try {
            state.app.memberActions(room.roomId, member.userId)
        } catch (_: Exception) {
            null
        }
    }
    val presence by produceState<FfiUserPresence?>(null, member.userId) {
        value = withContext(Dispatchers.Default) { state.app.userPresence(member.userId) }
    }
    // The rooms we share. Empty when there are none and when the
    // homeserver does not answer the question (doc/mutual-rooms.md); the
    // endpoint refuses our own ID.
    val sharedRooms by produceState<List<FfiRoom>>(emptyList(), member.userId) {
        if (isSelf) return@produceState
        val ids = try {
            state.app.mutualRooms(member.userId)
        } catch (_: Exception) {
            null
        } ?: return@produceState
        value = state.rooms.filter { it.roomId in ids }
            .sortedBy { roomName(it).lowercase() }
    }

    // Whatever the New Direct Chat dialog last complained about is not
    // this profile's complaint.
    LaunchedEffect(member.userId) { state.clearConversationError() }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(bottom = 24.dp),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                MemberAvatar(state, member, size = 80.dp)
                Spacer(Modifier.height(12.dp))
                Text(
                    member.displayName,
                    style = MaterialTheme.typography.titleLarge,
                    textAlign = TextAlign.Center,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    member.userId,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.clickable {
                        state.copyText("User ID", member.userId, "User ID copied to clipboard")
                    },
                )
                val facts = listOfNotNull(
                    roleLabel(member.role),
                    when (member.membership) {
                        FfiMembership.INVITE -> "Invited"
                        FfiMembership.KNOCK -> "Requested to join"
                        FfiMembership.BAN -> "Banned"
                        else -> null
                    },
                    presenceLabel(presence),
                    presence?.statusMessage?.takeIf { it.isNotBlank() },
                )
                if (facts.isNotEmpty()) {
                    Text(
                        facts.joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (!isSelf) {
                    Spacer(Modifier.height(12.dp))
                    Button(
                        enabled = !state.conversationBusy,
                        onClick = {
                            // The members page and the details behind it
                            // cover the room in the routing chain, so they
                            // close before the chat opens.
                            state.startDirectChat(member.userId) {
                                onDismiss()
                                state.closeMembers()
                                state.closeRoomDetails()
                            }
                        },
                    ) { Text(if (state.conversationBusy) "Opening…" else "Message") }
                }
                (error ?: state.conversationError)?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                }
            }

            if (sharedRooms.isNotEmpty()) {
                SettingsGroup("Shared Rooms")
                for (shared in sharedRooms) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                onDismiss()
                                state.closeMembers()
                                state.closeRoomDetails()
                                state.openRoom(shared)
                            }
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RoomListAvatar(state, shared, size = 32.dp)
                        Spacer(Modifier.size(12.dp))
                        Text(
                            roomName(shared),
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }

            if (isSelf) return@Column

            HorizontalDivider(modifier = Modifier.padding(top = 12.dp))
            ProfileAction("Verify User") {
                state.requestUserVerification(member.userId)
                onDismiss()
            }
            val ignored = state.ignoredUsers.contains(member.userId)
            if (ignored) {
                ProfileAction("Stop Ignoring") { state.unignoreUser(member.userId) }
            } else {
                ProfileAction("Ignore…", danger = true) { dialog = ProfileDialog.Ignore }
            }
            ProfileAction("Report to Administrator…", danger = true) {
                dialog = ProfileDialog.Report
            }

            // Moderation: nothing is drawn, not even the heading, when our
            // power level allows none of it.
            val allowed = actions ?: return@Column
            val joined = member.membership == FfiMembership.JOIN
            val invited = member.membership == FfiMembership.INVITE ||
                member.membership == FfiMembership.KNOCK
            val banned = member.membership == FfiMembership.BAN
            // A role is offered when it is not the one they have and is
            // not above our own level, which is as high as we can hand out.
            val roles = if (joined && allowed.canChangePowerLevel) {
                listOf(100L, 50L, 0L).filter {
                    it != member.powerLevel && it <= allowed.ownPowerLevel
                }
            } else {
                emptyList()
            }
            val canKick = allowed.canKick && (joined || invited)
            val canBan = allowed.canBan && !banned
            val canUnban = allowed.canUnban && banned
            if (roles.isEmpty() && !canKick && !canBan && !canUnban) return@Column

            SettingsGroup("Moderation")
            for (level in roles) {
                when (level) {
                    // Somebody raised to our own level cannot be brought
                    // back down by us, so this one is asked about.
                    100L -> ProfileAction("Make Administrator…") { dialog = ProfileDialog.Admin }
                    50L -> ProfileAction("Make Moderator") {
                        state.setMemberPower(member.userId, 50, done)
                    }
                    else -> ProfileAction("Reset to Default Role") {
                        state.setMemberPower(member.userId, 0, done)
                    }
                }
            }
            if (canKick) {
                ProfileAction(
                    when (member.membership) {
                        FfiMembership.INVITE -> "Revoke Invitation…"
                        FfiMembership.KNOCK -> "Deny Request…"
                        else -> "Remove from Room…"
                    },
                    danger = true,
                ) { dialog = ProfileDialog.Kick }
            }
            if (canBan) {
                ProfileAction("Ban from Room…", danger = true) { dialog = ProfileDialog.Ban }
            }
            if (canUnban) {
                ProfileAction("Unban") { state.unbanUser(member.userId, done) }
            }
        }
    }

    val close = { dialog = ProfileDialog.None }
    when (dialog) {
        ProfileDialog.None -> {}
        ProfileDialog.Admin -> ConfirmDialog(
            title = "Make ${member.displayName} an Administrator?",
            body = "They will have the same power level as you, and you will not be able " +
                "to take it back.",
            confirm = "Make Administrator",
            onConfirm = { state.setMemberPower(member.userId, 100, done) },
            onDismiss = close,
        )
        ProfileDialog.Kick -> ConfirmDialog(
            title = when (member.membership) {
                FfiMembership.INVITE -> "Revoke the Invitation?"
                FfiMembership.KNOCK -> "Deny the Request?"
                else -> "Remove ${member.displayName}?"
            },
            body = when (member.membership) {
                FfiMembership.INVITE ->
                    "${member.displayName} will no longer be able to join with this invitation."
                FfiMembership.KNOCK -> "${member.displayName} can ask to join again."
                else -> "${member.displayName} will be removed from ${roomName(room)}. " +
                    "They can come back if the room lets them join."
            },
            confirm = when (member.membership) {
                FfiMembership.INVITE -> "Revoke"
                FfiMembership.KNOCK -> "Deny"
                else -> "Remove"
            },
            danger = true,
            // Somebody removed is no longer anybody this sheet has
            // anything to say about in this room: it stayed open, still
            // listing the room as one shared with them.
            onConfirm = {
                state.kickUser(member.userId) { failure ->
                    if (failure == null) onDismiss() else error = failure
                }
            },
            onDismiss = close,
        )
        ProfileDialog.Ban -> ConfirmDialog(
            title = "Ban ${member.displayName}?",
            body = "${member.displayName} will be removed from ${roomName(room)} and will " +
                "not be able to join again until the ban is lifted.",
            confirm = "Ban",
            danger = true,
            onConfirm = { state.banUser(member.userId, done) },
            onDismiss = close,
        )
        ProfileDialog.Ignore -> ConfirmDialog(
            title = "Ignore ${member.displayName}?",
            body = "You will no longer see their messages or invitations, in any room. " +
                "You can stop ignoring them here or in Account Settings.",
            confirm = "Ignore",
            danger = true,
            onConfirm = { state.ignoreUser(member.userId) },
            onDismiss = close,
        )
        ProfileDialog.Report -> ReportUserDialog(
            state,
            userId = member.userId,
            name = member.displayName,
            onDismiss = close,
        )
    }
}

/// One thing a profile offers to do: a whole row to press, its label at
/// the same margin as every other row of the sheet.
@Composable
private fun ProfileAction(label: String, danger: Boolean = false, onClick: () -> Unit) {
    Text(
        label,
        style = MaterialTheme.typography.bodyLarge,
        color = if (danger) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 14.dp),
    )
}
