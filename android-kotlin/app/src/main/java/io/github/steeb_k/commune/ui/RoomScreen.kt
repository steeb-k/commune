// The room: back + centered title in the header, the timeline as bubbles
// (on by default, per doc/kotlin-plan.md and doc/chat-bubbles.md: own
// messages accent-tinted on the right with the timestamp outermost, others
// neutral on the left), day dividers, and the composer at the bottom.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.background
import kotlinx.coroutines.flow.first
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.layout.offset
import androidx.compose.material.icons.automirrored.filled.Reply
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.drawscope.translate
import kotlin.math.roundToInt
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Call
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Face
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Place
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MoreHoriz
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.PendingActions
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Flag
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.PhotoCamera
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.SaveAlt
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material.icons.outlined.AttachFile
import androidx.compose.material.icons.outlined.MyLocation
import androidx.compose.material.icons.outlined.Poll
import androidx.compose.material.icons.automirrored.outlined.Forward
import androidx.compose.material.icons.automirrored.outlined.Shortcut
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.material.icons.outlined.GppBad
import androidx.compose.material.icons.outlined.GppMaybe
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiEventKind
import io.github.steeb_k.commune.core.FfiMediaKind
import io.github.steeb_k.commune.core.FfiMembershipChange
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiUtdCause
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.FfiStateChange
import io.github.steeb_k.commune.core.FfiTimelineItem
import java.util.Date

/// Whether the given time, in milliseconds since the epoch, falls in the
/// year it is now. A date in another year is written with its year.
internal fun isThisYear(millis: Long): Boolean {
    val then = java.util.Calendar.getInstance().apply { timeInMillis = millis }
    return then.get(java.util.Calendar.YEAR) ==
        java.util.Calendar.getInstance().get(java.util.Calendar.YEAR)
}

/// The words of a date divider: the weekday and the day, and the year when
/// it is not this one — the GTK divider's rule.
internal fun dayLabel(millis: Long): String =
    Clock.format(if (isThisYear(millis)) "EEEE, MMMM d" else "EEEE, MMMM d, yyyy", millis)

@Composable
fun RoomScreen(state: CommuneState, room: FfiRoom) {
    // This screen is composed only while it is the one on the display,
    // so its presence is what "mapped" means for read receipts.
    DisposableEffect(room.roomId) {
        state.roomScreenShown(true)
        onDispose { state.roomScreenShown(false) }
    }
    Column(modifier = Modifier.fillMaxSize().imePadding()) {
        if (state.selectMode) {
            SelectionBar(state)
        } else {
            RoomHeader(
                state,
                room,
                onBack = { state.roomBack() },
            )
            OfflineBanner(state)
        }
        if (state.focusedEventId != null) {
            // A message was gone to that the room's own timeline had not
            // loaded: the history around it, in a timeline of its own. It
            // loads further both ways as it is scrolled, and receives
            // nothing new — "Jump to latest" is the way back to the room.
            androidx.compose.runtime.key(state.focusScroll) {
                Timeline(
                    state,
                    room,
                    items = state.focusItems,
                    modifier = Modifier.weight(1f),
                    onOpenThread = { state.openThread(it) },
                    onSwipeReply = { state.startReply(it) },
                    focused = true,
                    loadingOlder = state.paginatingFocusOlder,
                    canLoadOlder = !state.focusOlderExhausted,
                    onLoadOlder = { state.paginateFocus(newer = false) },
                    loadingNewer = state.paginatingFocusNewer,
                    canLoadNewer = !state.focusNewerExhausted,
                    onLoadNewer = { state.paginateFocus(newer = true) },
                    onJumpToLatest = { state.jumpToLatest() },
                )
            }
        } else if (state.timelineLoading && state.timeline.isEmpty()) {
            LoadingFace(modifier = Modifier.weight(1f))
        } else {
            Timeline(
                state,
                room,
                items = state.timeline,
                modifier = Modifier.weight(1f),
                onOpenThread = { state.openThread(it) },
                // Only the room's own timeline swipes to reply: the reply it
                // arms is the one the room composer sends. A thread's
                // composer and the pinned list have no use for it.
                onSwipeReply = { state.startReply(it) },
                live = true,
                loadingOlder = state.paginatingOlder,
                canLoadOlder = !state.olderExhausted,
                onLoadOlder = { state.paginateOlder() },
            )
        }
        TypingLine(state.typingUsers)
        if (state.jumpSeeking) {
            // Going to a message that is not among what is loaded: the
            // history around it is being fetched.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .padding(start = 16.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                androidx.compose.material3.CircularProgressIndicator(
                    strokeWidth = 2.dp,
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.size(12.dp))
                Text(
                    "Looking for the message…",
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.weight(1f),
                )
                androidx.compose.material3.TextButton(onClick = { state.cancelJump() }) {
                    Text("Cancel")
                }
            }
        }
        if (room.category == FfiRoomCategory.INVITED) {
            InviteBanner(state)
        } else {
            SaveProgressBar(state)
            SendsBlockedBar(state)
            if (state.canSendMessages) ComposerActionBar(state)
            if (!state.canSendMessages) {
                NoSendPermission()
            } else if (state.recordingVoice) {
                RecordingBar(state)
            } else {
                Composer(
                    onSend = { state.sendFromComposer(it) },
                    onTyping = { state.setTyping(it) },
                    onAttach = state.pickAttachment,
                    onTakePhoto = state.takePhoto,
                    onPickMedia = state.pickVisualMedia,
                    onRecordVideo = state.recordVideo,
                    onGif = { state.openGifPicker() },
                    onVoice = { state.startVoiceRecording() },
                    onLocation = { state.shareLocation() },
                    onPoll = { state.openPollComposer() },
                    canSchedule = { state.canSchedule(it) },
                    onSchedule = if (state.schedulingSupported) {
                        { body, at -> state.scheduleMessage(body, at) }
                    } else {
                        null
                    },
                    onScheduledList = if (state.schedulingSupported) {
                        { state.showScheduledMessages() }
                    } else {
                        null
                    },
                    scheduledSent = state.scheduledDraftSent,
                    onScheduledSentTaken = { state.takeScheduledDraftSent() },
                    members = state.composerMembers,
                    emoticons = state.composerEmoticons,
                    loadDraft = { state.app.loadDraft(room.roomId) },
                    saveDraft = { text -> state.app.saveDraft(room.roomId, text) },
                    editBody = state.editText,
                    prefill = state.pendingComposerText,
                    onPrefillTaken = { state.takeComposerText() },
                    focusRequest = (state.replyingTo ?: state.editing)?.uniqueId,
                )
            }
        }
    }

    EventActionSheet(state)
    ReactionChooserSheet(state)
    EventSourceDialog(state)
    ScheduledMessagesSheet(state)
    AttachmentPreviewDialog(state)
    LocationPreviewDialog(state)
    PollCreatePage(state)
    if (state.gifPickerOpen) {
        GifPickerSheet(state)
    }
}

/// The files picked, shown one at a time before anything is sent — the
/// GTK attachment dialog: a preview of this file, a caption for it, and
/// Cancel, Send and, when more wait behind it, Send All.
///
/// It is a dialog again rather than the full-window page of 22 December
/// 2026, which showed everything picked at once and had one caption for
/// the lot: a caption for each file is what the desktop has and what was
/// asked back for (25 December 2026).
@Composable
internal fun AttachmentPreviewDialog(state: CommuneState) {
    val file = state.pendingAttachments.firstOrNull() ?: return
    // With a message to put the file into, this is the dialog that
    // replaces: one file, the caption the message has, and what becomes
    // of the old file.
    val replacing = state.replaceTarget
    val remaining = if (replacing != null) 0 else state.pendingAttachments.size - 1
    val context = androidx.compose.ui.platform.LocalContext.current

    androidx.compose.ui.window.Dialog(
        onDismissRequest = { state.cancelPendingAttachments() },
        // The window fits the bars and the keyboard by itself, so nothing
        // in here pads for them. The full-window page did both at once —
        // the window, the safe drawing insets and `imePadding` each took
        // the keyboard off the height — and was blank for as long as a
        // caption was being typed.
        //
        // A touch outside does not dismiss: Cancel drops every file that
        // is left, and a caption half typed with them. Back still does.
        properties = androidx.compose.ui.window.DialogProperties(
            dismissOnClickOutside = false,
        ),
    ) {
        // Keyed by the file, so the next one starts with an empty caption:
        // a caption belongs to the file it was typed under.
        androidx.compose.runtime.key(file.path) {
            var caption by remember { mutableStateOf(replacing?.caption.orEmpty()) }

            androidx.compose.material3.Surface(
                shape = androidx.compose.material3.AlertDialogDefaults.shape,
                color = androidx.compose.material3.AlertDialogDefaults.containerColor,
                tonalElevation = androidx.compose.material3.AlertDialogDefaults.TonalElevation,
            ) {
                Column(modifier = Modifier.padding(top = 20.dp, bottom = 8.dp)) {
                    Text(
                        if (replacing != null) "Replace File?" else "Send File?",
                        style = MaterialTheme.typography.headlineSmall,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    Spacer(Modifier.height(12.dp))

                    // The preview is the part that gives way when the
                    // keyboard leaves little room: the caption field and
                    // the buttons stay where they can be reached.
                    Column(
                        modifier = Modifier
                            .weight(1f, fill = false)
                            .padding(horizontal = 24.dp)
                            .verticalScroll(androidx.compose.foundation.rememberScrollState()),
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(12.dp))
                                .background(MaterialTheme.colorScheme.surfaceVariant),
                        ) {
                            if (file.mime.startsWith("image/")) {
                                MediaImage(
                                    file.path,
                                    contentDescription = file.name,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .heightIn(max = 280.dp),
                                    targetSizePx = 720,
                                )
                            } else if (file.mime.startsWith("video/")) {
                                VideoFrame(file.path)
                            }
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                            ) {
                                Icon(
                                    when {
                                        file.mime.startsWith("image/") ->
                                            Icons.Outlined.PhotoLibrary
                                        file.mime.startsWith("video/") ->
                                            Icons.Outlined.Videocam
                                        else -> Icons.AutoMirrored.Filled.InsertDriveFile
                                    },
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.size(20.dp),
                                )
                                Spacer(Modifier.size(8.dp))
                                Column {
                                    Text(
                                        file.name,
                                        style = MaterialTheme.typography.bodyMedium,
                                        maxLines = 1,
                                        overflow =
                                            androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        android.text.format.Formatter
                                            .formatFileSize(context, file.size),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                        }
                    }

                    OutlinedTextField(
                        value = caption,
                        onValueChange = { caption = it },
                        placeholder = { Text("Caption (optional)") },
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(start = 24.dp, end = 24.dp, top = 12.dp),
                        maxLines = 4,
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                            capitalization =
                                androidx.compose.ui.text.input.KeyboardCapitalization.Sentences,
                        ),
                    )

                    if (replacing != null) {
                        Text(
                            "The old file stays on the homeserver and in the message’s " +
                                "edit history.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 8.dp),
                        )
                    }

                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        androidx.compose.material3.TextButton(
                            onClick = { state.cancelPendingAttachments() },
                        ) { Text("Cancel", maxLines = 1) }
                        // Only with another file behind this one: skipping
                        // the last one is what Cancel does.
                        if (remaining > 0) {
                            androidx.compose.material3.TextButton(
                                onClick = { state.skipPendingAttachment() },
                            ) { Text("Skip", maxLines = 1) }
                        }
                        Spacer(Modifier.weight(1f))
                        // With more behind this one, the GTK dialog offers
                        // to send them all rather than ask about each. The
                        // number counts this file too.
                        if (remaining > 0) {
                            androidx.compose.material3.TextButton(
                                onClick = { state.sendPendingAttachment(caption, all = true) },
                            ) { Text("Send All (${remaining + 1})", maxLines = 1) }
                        }
                        androidx.compose.material3.TextButton(
                            onClick = { state.sendPendingAttachment(caption) },
                        ) { Text(if (replacing != null) "Replace" else "Send") }
                    }
                }
            }
        }
    }
}

/// The first frame of a video that is about to be sent.
@Composable
private fun VideoFrame(path: String) {
    val frame by androidx.compose.runtime.produceState<android.graphics.Bitmap?>(null, path) {
        value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
            val retriever = android.media.MediaMetadataRetriever()
            try {
                retriever.setDataSource(path)
                retriever.getScaledFrameAtTime(
                    0,
                    android.media.MediaMetadataRetriever.OPTION_CLOSEST_SYNC,
                    720,
                    720,
                )
            } catch (_: Exception) {
                null
            } finally {
                try {
                    retriever.release()
                } catch (_: Exception) {
                }
            }
        }
    }
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 120.dp, max = 320.dp)
            .background(androidx.compose.ui.graphics.Color(0xFF202020)),
        contentAlignment = Alignment.Center,
    ) {
        frame?.let {
            Image(
                it.asImageBitmap(),
                contentDescription = null,
                contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxWidth().heightIn(max = 320.dp),
            )
        }
        Icon(
            Icons.Filled.PlayArrow,
            contentDescription = null,
            tint = androidx.compose.ui.graphics.Color.White,
            modifier = Modifier
                .size(44.dp)
                .clip(CircleShape)
                .background(androidx.compose.ui.graphics.Color.Black.copy(alpha = 0.45f))
                .padding(8.dp),
        )
    }
}

/// Your location before it goes anywhere: the fix as it converges, sent
/// only on confirmation — the GTK location dialog.
@Composable
internal fun LocationPreviewDialog(state: CommuneState) {
    val pending = state.pendingLocation ?: return

    androidx.compose.material3.AlertDialog(
        onDismissRequest = { state.cancelPendingLocation() },
        title = { Text("Your Location") },
        text = {
            if (pending.isBlank()) {
                Text("Finding your location…")
            } else {
                // The place as it will be seen in the room, and its
                // coordinates as a person reads them: the dialog used to
                // show the raw `geo:` URI and nothing else, which says
                // where to nobody.
                Column {
                    LocationMap(pending)
                    Spacer(Modifier.height(8.dp))
                    Text(
                        describeGeoUri(pending) ?: pending,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        },
        confirmButton = {
            androidx.compose.material3.TextButton(
                enabled = pending.isNotBlank(),
                onClick = { state.confirmPendingLocation() },
            ) { Text("Send") }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(
                onClick = { state.cancelPendingLocation() },
            ) { Text("Cancel") }
        },
    )
}

/// Accept or decline, where the composer would be — an invite is a
/// question before it is a conversation.
@Composable
private fun InviteBanner(state: CommuneState) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "You have been invited to this room",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(8.dp))
        Row {
            OutlinedButton(onClick = { state.declineInvite() }) {
                Text("Decline")
            }
            Spacer(Modifier.size(16.dp))
            Button(onClick = { state.acceptInvite() }) {
                Text("Accept")
            }
        }
    }
}

/// The bar above the composer naming the armed reply or edit.
@Composable
internal fun ComposerActionBar(state: CommuneState) {
    val reply = state.replyingTo
    val edit = state.editing
    if (reply == null && edit == null) return

    val label = if (reply != null) {
        "Replying to ${reply.senderDisplayName ?: localpart(reply.sender)}"
    } else {
        "Editing message"
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
            )
            Text(
                (reply ?: edit)?.body.orEmpty(),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
        IconButton(onClick = { state.cancelComposerAction() }) {
            Icon(Icons.Filled.Close, contentDescription = "Cancel")
        }
    }
}

/// Which list the action sheet was opened from. The room offers
/// everything; a thread has no reply, no thread of its own and no
/// selection; the pinned list is for reading, and offers what can be done
/// to a message without a composer, and the way to it in the room.
internal enum class SheetPlace { Room, Thread, Pinned }

/// The versions of an edited message, oldest first: `doc/edit-history.md`.
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun EditHistorySheet(state: CommuneState) {
    val history = state.editHistory ?: return
    val versions = history.versions

    ModalBottomSheet(onDismissRequest = { state.dismissEditHistory() }) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(androidx.compose.foundation.rememberScrollState())
                .padding(horizontal = 24.dp)
                .padding(bottom = 24.dp),
        ) {
            Text("Message Edits", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.size(12.dp))
            when {
                versions == null -> Text(
                    "Loading…",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                history.failed -> Text(
                    "Could not load the edits",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                versions.isEmpty() -> Text(
                    "No edits found",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> versions.forEachIndexed { index, version ->
                    val which = when (index) {
                        0 -> "Original"
                        versions.lastIndex -> "Current"
                        else -> "Edit"
                    }
                    val time = version.timestampMs?.toLong()?.let {
                        Clock.format("MMM d, yyyy, ${Clock.pattern}", it)
                    }
                    Text(
                        if (time != null) "$which · $time" else which,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    val isText =
                        version.kind == io.github.steeb_k.commune.core.FfiEditRevisionKind.TEXT
                    val words = when (version.kind) {
                        io.github.steeb_k.commune.core.FfiEditRevisionKind.TEXT -> version.body
                        io.github.steeb_k.commune.core.FfiEditRevisionKind.UNABLE_TO_DECRYPT ->
                            "This version could not be decrypted"
                        io.github.steeb_k.commune.core.FfiEditRevisionKind.REMOVED ->
                            "This version was removed"
                        io.github.steeb_k.commune.core.FfiEditRevisionKind.OTHER ->
                            "This version has no text to show"
                    }
                    if (isText) {
                        androidx.compose.foundation.text.selection.SelectionContainer {
                            Text(words, style = MaterialTheme.typography.bodyLarge)
                        }
                    } else {
                        Text(
                            words,
                            style = MaterialTheme.typography.bodyLarge,
                            fontStyle = FontStyle.Italic,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (index != versions.lastIndex) {
                        HorizontalDivider(modifier = Modifier.padding(vertical = 12.dp))
                    }
                }
            }
        }
    }
}

/// Ask for the day and then the time a message is to be sent, with the
/// system's own two dialogs, and hand back the moment that was picked.
/// The days offered are today to thirty days on, which is as far as the
/// core lets a message be scheduled.
private fun pickSendTime(context: android.content.Context, onPicked: (Long) -> Unit) {
    val start = java.util.Calendar.getInstance().apply { add(java.util.Calendar.HOUR_OF_DAY, 1) }
    val days = android.app.DatePickerDialog(
        context,
        { _, year, month, day ->
            android.app.TimePickerDialog(
                context,
                { _, hour, minute ->
                    val picked = java.util.Calendar.getInstance().apply {
                        set(year, month, day, hour, minute, 0)
                        set(java.util.Calendar.MILLISECOND, 0)
                    }
                    onPicked(picked.timeInMillis)
                },
                start.get(java.util.Calendar.HOUR_OF_DAY),
                start.get(java.util.Calendar.MINUTE),
                android.text.format.DateFormat.is24HourFormat(context),
            ).show()
        },
        start.get(java.util.Calendar.YEAR),
        start.get(java.util.Calendar.MONTH),
        start.get(java.util.Calendar.DAY_OF_MONTH),
    )
    val now = System.currentTimeMillis()
    days.datePicker.minDate = now
    days.datePicker.maxDate = now + 30L * 24 * 60 * 60 * 1000
    days.show()
}

/// The messages the homeserver is holding for the account, in every room,
/// each with a way to send it now or to drop it.
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun ScheduledMessagesSheet(state: CommuneState) {
    val list = state.scheduledList ?: return
    val messages = list.messages

    ModalBottomSheet(onDismissRequest = { state.dismissScheduledMessages() }) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(androidx.compose.foundation.rememberScrollState())
                .padding(horizontal = 24.dp)
                .padding(bottom = 24.dp),
        ) {
            Text("Scheduled Messages", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.size(12.dp))
            when {
                messages == null -> Text(
                    "Loading…",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                list.failed -> Text(
                    "Could not load the scheduled messages",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                messages.isEmpty() -> Text(
                    "Nothing is scheduled. Choose Send Later in the composer’s menu to " +
                        "have a message sent at a time you pick.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> messages.forEachIndexed { index, message ->
                    val time = Clock.format(
                        "EEE, MMM d, yyyy, ${Clock.pattern}",
                        message.sendAtMs.toLong(),
                    )
                    Text(
                        "${message.roomName} · $time",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    val body = message.body
                    if (body != null) {
                        Text(
                            body,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 4,
                            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                        )
                    } else {
                        Text(
                            "An encrypted message scheduled from another device",
                            style = MaterialTheme.typography.bodyLarge,
                            fontStyle = FontStyle.Italic,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        androidx.compose.material3.TextButton(
                            onClick = { state.changeScheduledMessage(message.delayId, false) },
                            enabled = !list.busy,
                        ) {
                            Text("Cancel Message", color = MaterialTheme.colorScheme.error)
                        }
                        androidx.compose.material3.TextButton(
                            onClick = { state.changeScheduledMessage(message.delayId, true) },
                            enabled = !list.busy,
                        ) {
                            Text("Send Now")
                        }
                    }
                    if (index != messages.lastIndex) {
                        HorizontalDivider(modifier = Modifier.padding(vertical = 8.dp))
                    }
                }
            }
        }
    }
}

/// The long-press action sheet: quick reactions, then the event actions,
/// the ones reached for most first and the destructive one last.
///
/// What is offered is what will work. Removing somebody else's message
/// and pinning ask the room's power levels (`CommuneState.messagePermissions`),
/// reporting is for other people's messages, and Copy Text needs text: a
/// picture's body is its file name, which nobody means to copy.
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
internal fun EventActionSheet(state: CommuneState, place: SheetPlace = SheetPlace.Room) {
    // Here because every screen with messages composes this one.
    EditHistorySheet(state)
    val pressed = state.actionSheetEvent ?: return
    // The sheet follows the message: a reaction or a pin made from another
    // device while it is open shows.
    val event = state.currentEvent(pressed)
    val clipboard = LocalClipboardManager.current
    val media = event.kind as? FfiEventKind.Media
    val poll = (event.kind as? FfiEventKind.Poll)?.poll
    // A poll is content like any other: it takes reactions, replies, a
    // thread, a pin and a forward — which sends the poll again, unanswered.
    val isContent = event.kind is FfiEventKind.Text || media != null ||
        event.kind is FfiEventKind.Location || poll != null
    val sent = event.eventId != null
    val failed = event.sendState == io.github.steeb_k.commune.core.FfiSendState.RECOVERABLE_ERROR ||
        event.sendState == io.github.steeb_k.commune.core.FfiSendState.PERMANENT_ERROR
    val copyText = when {
        event.kind is FfiEventKind.Text -> event.body.takeIf { it.isNotBlank() }
        media != null -> media.caption
        // A poll's text is its question.
        poll != null -> poll.question.takeIf { it.isNotBlank() }
        else -> null
    }
    val permissions = state.messagePermissions

    var forwardOpen by remember { mutableStateOf(false) }
    var reportOpen by remember { mutableStateOf(false) }
    var removeOpen by remember { mutableStateOf(false) }
    var endPollOpen by remember { mutableStateOf(false) }

    // Opened whole: half a sheet hid the lower actions with nothing to say
    // there were any. When even the whole screen is too short for it, the
    // list scrolls and an arrow says so.
    val sheetState = androidx.compose.material3.rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
    )
    val scroll = androidx.compose.foundation.rememberScrollState()

    ModalBottomSheet(
        onDismissRequest = { state.dismissActionSheet() },
        sheetState = sheetState,
    ) {
        Box {
            Column(modifier = Modifier.verticalScroll(scroll)) {
                // A reaction goes through a timeline that holds the event:
                // the room's, the open thread's or the pinned list's,
                // whichever the facade finds it in.
                if (sent && isContent) {
                    QuickReactionGrid(
                        keys = state.quickReactions,
                        own = event.reactions.filter { it.isOwn }.map { it.key }.toSet(),
                        onReact = { key ->
                            event.eventId?.let { state.toggleReaction(it, key) }
                            state.dismissActionSheet()
                        },
                        onMore = { state.showReactionChooser(event) },
                    )
                    HorizontalDivider()
                }

                if (sent && isContent && place == SheetPlace.Room) {
                    SheetAction("Reply", Icons.AutoMirrored.Filled.Reply) {
                        state.startReply(event)
                        state.dismissActionSheet()
                    }
                }
                // The way into a thread, and the way to start one: the
                // thread view opens on the message, and the first reply
                // sent from it is what makes the thread. Only from the
                // room's own timeline, where every message is outside any
                // thread — the replies of one are hidden there — so the
                // message is always a root or free to become one.
                val threadRoot = event.eventId
                if (threadRoot != null && place == SheetPlace.Room && isContent) {
                    SheetAction(
                        if (event.threadReplies > 0UL) "View Thread" else "Reply in Thread",
                        painter = androidx.compose.ui.res.painterResource(
                            io.github.steeb_k.commune.R.drawable.ic_thread_symbolic
                        ),
                    ) {
                        state.dismissActionSheet()
                        state.openThread(threadRoot)
                    }
                }
                if (sent && event.isOwn && event.kind is FfiEventKind.Text &&
                    place != SheetPlace.Pinned
                ) {
                    SheetAction("Edit", Icons.Outlined.Edit) {
                        state.startEdit(event)
                        state.dismissActionSheet()
                    }
                }
                // Another file in the place of this one: an edit, so for
                // the sender alone, and not for a sticker or a voice
                // message, which nobody picks a file for.
                val media = event.kind as? FfiEventKind.Media
                if (sent && event.isOwn && media != null && !media.isSticker &&
                    !media.isVoice && place == SheetPlace.Room
                ) {
                    SheetAction("Replace File", Icons.Outlined.AttachFile) {
                        state.startReplaceFile(event)
                        state.dismissActionSheet()
                    }
                }
                if (sent && event.isEdited) {
                    SheetAction("Edit History", Icons.Outlined.Edit) {
                        state.showEditHistory(event)
                        state.dismissActionSheet()
                    }
                }
                // Ending a poll is for whoever started it and for whoever
                // may remove other people's messages; nobody else's end
                // would be counted, so nobody else is offered it.
                if (state.canEndPoll(event)) {
                    SheetAction("End Poll", Icons.Outlined.CheckCircle) {
                        endPollOpen = true
                    }
                }
                if (copyText != null) {
                    SheetAction("Copy Text", Icons.Outlined.ContentCopy) {
                        clipboard.setText(AnnotatedString(copyText))
                        state.dismissActionSheet()
                    }
                }
                if (sent && isContent) {
                    SheetAction("Forward…", Icons.AutoMirrored.Outlined.Forward) {
                        forwardOpen = true
                    }
                }
                if (sent && place == SheetPlace.Room) {
                    SheetAction("Select", Icons.Outlined.CheckCircle) {
                        state.startSelection(event.uniqueId)
                        state.dismissActionSheet()
                    }
                }
                // In a thread and in the pinned list too: the core takes an
                // item's ID back to the timeline that drew it.
                if (media != null && !media.isSticker && sent) {
                    SheetAction("Save to ${state.mediaSaver.folderLabel}", Icons.Outlined.SaveAlt) {
                        state.saveEventMedia(event)
                        state.dismissActionSheet()
                    }
                }
                // Pinning is a state event, and most rooms keep those for
                // moderators. Until the core has answered it is not
                // offered, rather than offered and refused.
                if (sent && isContent && permissions?.canPin == true) {
                    SheetAction(if (event.isPinned) "Unpin" else "Pin", Icons.Outlined.PushPin) {
                        state.togglePin(event) { failure ->
                            if (failure != null) state.toast(failure)
                        }
                        state.dismissActionSheet()
                    }
                }
                if (sent) {
                    SheetAction("Copy Message Link", Icons.Outlined.Link) {
                        event.eventId?.let { state.copyEventLink(it) }
                        state.dismissActionSheet()
                    }
                }
                if (sent && place == SheetPlace.Pinned) {
                    SheetAction("Show in Room", Icons.AutoMirrored.Outlined.Shortcut) {
                        state.dismissActionSheet()
                        event.eventId?.let { state.jumpToEvent(it) }
                    }
                }
                if (sent) {
                    SheetAction("Properties", Icons.Outlined.Info) {
                        event.eventId?.let { state.openEventSource(it) }
                        state.dismissActionSheet()
                    }
                }
                if (sent && !event.isOwn) {
                    SheetAction("Report…", Icons.Outlined.Flag) { reportOpen = true }
                }
                if (!sent) {
                    // A message that never left this device can be tried
                    // again once it has failed, or thrown away.
                    if (failed) {
                        SheetAction("Try Sending Again", Icons.Outlined.Refresh) {
                            state.retrySends()
                            state.dismissActionSheet()
                        }
                    }
                    SheetAction("Discard", Icons.Outlined.DeleteOutline, destructive = true) {
                        state.discardEcho(event.uniqueId)
                        state.dismissActionSheet()
                    }
                }
                if (state.canRemove(event)) {
                    SheetAction("Remove…", Icons.Outlined.DeleteOutline, destructive = true) {
                        removeOpen = true
                    }
                }
                Spacer(Modifier.height(24.dp))
            }
            if (scroll.canScrollForward) {
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .background(
                            androidx.compose.ui.graphics.Brush.verticalGradient(
                                listOf(
                                    androidx.compose.ui.graphics.Color.Transparent,
                                    androidx.compose.material3.BottomSheetDefaults.ContainerColor,
                                ),
                            ),
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Filled.KeyboardArrowDown,
                        contentDescription = "More actions below",
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 16.dp, bottom = 4.dp),
                    )
                }
            }
        }

        if (forwardOpen) {
            RoomPickerDialog(
                state,
                title = "Forward To",
                onPick = { roomId ->
                    event.eventId?.let { state.forwardEvent(it, roomId) }
                    forwardOpen = false
                    state.dismissActionSheet()
                },
                onDismiss = { forwardOpen = false },
            )
        }
        if (reportOpen) {
            ReportDialog(
                onReport = { reason ->
                    event.eventId?.let { eventId ->
                        state.reportEvent(eventId, reason) { failure ->
                            if (failure != null) {
                                // The toast path already spoke.
                            }
                        }
                    }
                    reportOpen = false
                    state.dismissActionSheet()
                },
                onDismiss = { reportOpen = false },
            )
        }
        if (endPollOpen) {
            EndPollDialog(
                onEnd = {
                    event.eventId?.let { state.endPoll(it) }
                    endPollOpen = false
                    state.dismissActionSheet()
                },
                onDismiss = { endPollOpen = false },
            )
        }
        if (removeOpen) {
            RemoveDialog(
                own = event.isOwn,
                sender = event.senderDisplayName ?: localpart(event.sender),
                onRemove = { reason ->
                    event.eventId?.let { state.redact(it, reason) }
                    removeOpen = false
                    state.dismissActionSheet()
                },
                onDismiss = { removeOpen = false },
            )
        }
    }
}

/// Ask before a message is removed, which cannot be taken back — and, for
/// somebody else's message, why: the reason goes in the redaction event,
/// where the room's other moderators and the sender can read it.
@Composable
internal fun RemoveDialog(
    own: Boolean,
    sender: String,
    count: Int = 1,
    onRemove: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    var reason by remember { mutableStateOf("") }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (count > 1) "Remove $count Messages?" else "Remove Message?") },
        text = {
            Column {
                Text(
                    when {
                        count > 1 ->
                            "The messages will be removed for everyone in the room. " +
                                "This cannot be undone."
                        own ->
                            "Your message will be removed for everyone in the room. " +
                                "This cannot be undone."
                        else ->
                            "The message from $sender will be removed for everyone in " +
                                "the room. This cannot be undone."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                )
                if (!own && count == 1) {
                    Spacer(Modifier.height(8.dp))
                    OutlinedTextField(
                        value = reason,
                        onValueChange = { reason = it },
                        label = { Text("Reason (optional)") },
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                            capitalization =
                                androidx.compose.ui.text.input.KeyboardCapitalization.Sentences,
                        ),
                    )
                }
            }
        },
        confirmButton = {
            androidx.compose.material3.TextButton(
                onClick = { onRemove(reason.trim().takeIf { it.isNotEmpty() }) },
            ) {
                Text("Remove", color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

/// Ask for an optional reason and report.
@Composable
private fun ReportDialog(onReport: (String) -> Unit, onDismiss: () -> Unit) {
    var reason by remember { mutableStateOf("") }

    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Report Event?") },
        text = {
            Column {
                Text(
                    "Reporting sends this event's ID to your homeserver's " +
                        "administrator. They cannot see the content of an " +
                        "encrypted or removed event.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = reason,
                    onValueChange = { reason = it },
                    label = { Text("Reason (optional)") },
                )
            }
        },
        confirmButton = {
            androidx.compose.material3.TextButton(onClick = { onReport(reason) }) {
                Text("Report", color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

/// The raw JSON of an event — the properties dialog's source view.
@Composable
internal fun EventSourceDialog(state: CommuneState) {
    val source = state.eventSource ?: return

    androidx.compose.material3.AlertDialog(
        onDismissRequest = { state.closeEventSource() },
        title = { Text("Event Source") },
        text = {
            Text(
                source,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                modifier = Modifier
                    .verticalScroll(androidx.compose.foundation.rememberScrollState())
                    .horizontalScroll(androidx.compose.foundation.rememberScrollState()),
            )
        },
        confirmButton = {
            androidx.compose.material3.TextButton(onClick = { state.closeEventSource() }) {
                Text("Close")
            }
        },
    )
}

/// The GTK quick reaction chooser: the seven quick reactions on a grid
/// of four by two, the last cell the "More Reactions" button that opens
/// the full chooser. The ones the account already sent show pressed, as
/// the GTK toggle buttons do.
@Composable
private fun QuickReactionGrid(
    keys: List<String>,
    own: Set<String>,
    onReact: (String) -> Unit,
    onMore: () -> Unit,
) {
    Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
        for (row in 0 until 2) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceEvenly,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                for (column in 0 until 4) {
                    val index = row * 4 + column
                    if (index == 7) {
                        IconButton(onClick = onMore) {
                            Icon(Icons.Filled.MoreHoriz, contentDescription = "More Reactions")
                        }
                    } else {
                        val key = keys.getOrNull(index)
                        Text(
                            key ?: "",
                            style = MaterialTheme.typography.headlineSmall,
                            modifier = Modifier
                                .clip(CircleShape)
                                .background(
                                    if (key != null && key in own) {
                                        MaterialTheme.colorScheme.secondaryContainer
                                    } else {
                                        androidx.compose.ui.graphics.Color.Transparent
                                    },
                                )
                                .clickable(enabled = key != null) { key?.let(onReact) }
                                .padding(8.dp),
                        )
                    }
                }
            }
        }
    }
}

/// The full emoji chooser, open for the event whose "More Reactions"
/// was tapped; the emoji picked toggles as a reaction.
@Composable
internal fun ReactionChooserSheet(state: CommuneState) {
    val event = state.reactionChooserEvent ?: return
    EmojiChooserSheet(
        onPick = { emoji -> event.eventId?.let { state.toggleReaction(it, emoji) } },
        onDismiss = { state.dismissReactionChooser() },
    )
}

@Composable
private fun SheetAction(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    destructive: Boolean = false,
    painter: androidx.compose.ui.graphics.painter.Painter? = null,
    onClick: () -> Unit,
) {
    val color = if (destructive) {
        MaterialTheme.colorScheme.error
    } else {
        MaterialTheme.colorScheme.onSurface
    }
    val iconTint = if (destructive) {
        MaterialTheme.colorScheme.error
    } else {
        MaterialTheme.colorScheme.onSurfaceVariant
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 24.dp, vertical = 12.dp),
    ) {
        when {
            icon != null -> Icon(
                icon,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(22.dp),
            )
            painter != null -> Icon(
                painter,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(22.dp),
            )
            else -> Spacer(Modifier.size(22.dp))
        }
        Spacer(Modifier.size(20.dp))
        Text(label, style = MaterialTheme.typography.bodyLarge, color = color)
    }
}


/// "bob is typing…" — the slide-up typing row, minimally.
@Composable
private fun TypingLine(userIds: List<String>) {
    if (userIds.isEmpty()) return

    val names = userIds.map { localpart(it) }
    val text = when (names.size) {
        1 -> "${names[0]} is typing…"
        2 -> "${names[0]} and ${names[1]} are typing…"
        else -> "${names.size} people are typing…"
    }

    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 20.dp, vertical = 2.dp),
    )
}

/// The bar over the timeline while messages are selected: the count and
/// what can be done with them all at once.
@Composable
private fun SelectionBar(state: CommuneState) {
    var forwardOpen by remember { mutableStateOf(false) }
    var removeOpen by remember { mutableStateOf(false) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { state.clearSelection() }) {
            Icon(Icons.Filled.Close, contentDescription = "Leave selection")
        }
        Text(
            "${state.selectedIds.size} selected",
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.weight(1f),
        )
        androidx.compose.material3.TextButton(onClick = { state.copySelectedText() }) {
            Text("Copy")
        }
        androidx.compose.material3.TextButton(onClick = { forwardOpen = true }) {
            Text("Forward")
        }
        // Offered when every selected message is one we may remove: our
        // own, or anybody's for a moderator.
        val selected = state.selectedEvents()
        if (selected.isNotEmpty() && selected.all { state.canRemove(it) }) {
            androidx.compose.material3.TextButton(onClick = { removeOpen = true }) {
                Text("Remove", color = MaterialTheme.colorScheme.error)
            }
        }
    }

    if (removeOpen) {
        val selected = state.selectedEvents()
        RemoveDialog(
            own = selected.all { it.isOwn },
            sender = selected.firstOrNull()?.let { it.senderDisplayName ?: localpart(it.sender) }
                .orEmpty(),
            count = selected.size,
            onRemove = {
                removeOpen = false
                state.removeSelected()
            },
            onDismiss = { removeOpen = false },
        )
    }

    if (forwardOpen) {
        RoomPickerDialog(
            state,
            title = "Forward To",
            onPick = { roomId ->
                state.forwardSelected(roomId)
                forwardOpen = false
            },
            onDismiss = { forwardOpen = false },
        )
    }
}

/// Back at the start, the room name centered — the GTK room header without
/// its call/search/pin/thread buttons, which arrive with their features.
@Composable
private fun RoomHeader(state: CommuneState, room: FfiRoom, onBack: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onBack) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
        }
        Text(
            roomName(room),
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
        )
        // Two joined members is the test, not whether anybody marked the
        // room a direct chat — the GTK `can_call` rule verbatim. Two
        // people in a room nobody tagged can still call each other, and a
        // direct chat that grew a third member cannot. (GTK also refuses
        // where it cannot send a message, which catches the server-notices
        // room; the Kotlin core has no permissions layer to ask yet.)
        if (room.joinedMembersCount == 2UL) {
            // One button for both kinds of call: two of them, beside
            // search, pins and the avatar, left the title a dozen
            // characters. The Box is what the menu hangs from.
            var callMenuOpen by remember { mutableStateOf(false) }
            Box {
                IconButton(onClick = { callMenuOpen = true }) {
                    Icon(
                        androidx.compose.material.icons.Icons.Filled.Call,
                        contentDescription = "Call",
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                androidx.compose.material3.DropdownMenu(
                    expanded = callMenuOpen,
                    onDismissRequest = { callMenuOpen = false },
                ) {
                    androidx.compose.material3.DropdownMenuItem(
                        text = { Text("Voice Call") },
                        leadingIcon = {
                            Icon(
                                androidx.compose.material.icons.Icons.Filled.Call,
                                contentDescription = null,
                            )
                        },
                        onClick = {
                            callMenuOpen = false
                            state.placeCallInRoom(room)
                        },
                    )
                    androidx.compose.material3.DropdownMenuItem(
                        text = { Text("Video Call") },
                        leadingIcon = {
                            Icon(
                                androidx.compose.material.icons.Icons.Filled.Videocam,
                                contentDescription = null,
                            )
                        },
                        onClick = {
                            callMenuOpen = false
                            state.placeCallInRoom(room, video = true)
                        },
                    )
                }
            }
        }
        IconButton(onClick = { state.openRoomSearch() }) {
            Icon(
                androidx.compose.ui.res.painterResource(
                    io.github.steeb_k.commune.R.drawable.ic_system_search_symbolic
                ),
                contentDescription = "Search in room",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        IconButton(onClick = { state.openPinned() }) {
            Icon(
                Icons.Outlined.PushPin,
                contentDescription = "Pinned messages",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        IconButton(onClick = { state.openRoomDetails() }) {
            RoomAvatar(state, room, size = 32.dp)
        }
        Spacer(Modifier.size(4.dp))
    }
}

/// The stable identity of a timeline item, for the list to anchor on
/// when history is prepended.
private fun timelineKey(item: FfiTimelineItem): Any = when (item) {
    is FfiTimelineItem.Event -> item.uniqueId
    is FfiTimelineItem.DateDivider -> "date-${item.timestamp}"
    is FfiTimelineItem.ReadMarker -> "read-marker"
    is FfiTimelineItem.TimelineStart -> "timeline-start"
}

/// What the flows that ask a timeline for its next page carry while no page
/// is wanted; any other value is `CommuneState.pagesEnded`.
private const val NOT_WANTED = -1

@Composable
internal fun Timeline(
    state: CommuneState,
    room: FfiRoom,
    items: List<FfiTimelineItem>,
    modifier: Modifier,
    onOpenThread: ((String) -> Unit)? = null,
    onSwipeReply: ((FfiTimelineItem.Event) -> Unit)? = null,
    // What a plain tap on a message does, where it does anything: the
    // pinned list goes to the message in the room.
    onTapMessage: ((FfiTimelineItem.Event) -> Unit)? = null,
    live: Boolean = false,
    // Older history: whether a page of it is being fetched, whether there
    // is any left to fetch, and how to ask for a page. Null for a list
    // that is whole as it stands, the pinned messages.
    loadingOlder: Boolean = false,
    canLoadOlder: Boolean = false,
    onLoadOlder: (() -> Unit)? = null,
    // A timeline focused on a message, which is the only one with newer
    // history to load: the same three for its other end, and the way back
    // to the room's own timeline.
    focused: Boolean = false,
    loadingNewer: Boolean = false,
    canLoadNewer: Boolean = false,
    onLoadNewer: (() -> Unit)? = null,
    onJumpToLatest: (() -> Unit)? = null,
    // A thread opened to show one of its replies scrolls to it as the
    // room's timelines do.
    jumps: Boolean = false,
    // Called when the newest item is on the display, and again when a
    // newer one arrives while it still is: what a thread sends its read
    // receipt on.
    onReadToEnd: (() -> Unit)? = null,
) {
    val roomId = room.roomId
    // The room's own timeline keeps its place in the state, so that it is
    // where it was when the picture viewer or anything else that covered
    // the room goes away. A thread's has nothing to come back to.
    val scroll = if (live) {
        state.timelineScroll
    } else if (focused) {
        state.focusScroll
    } else {
        remember(roomId) { CommuneState.TimelineScroll() }
    }
    val listState = scroll.list
    val currentItems by androidx.compose.runtime.rememberUpdatedState(items)

    // A room opens at the newest message, always.
    var positioned by scroll::positioned

    // Landing at the newest message is not one scroll: pictures measure
    // after they decode and grow the content under the viewport, which
    // would leave the view stranded above the end. So the bottom is a
    // state to hold — until the reader scrolls away themselves.
    var stickToBottom by scroll::stickToBottom

    LaunchedEffect(roomId) {
        listState.interactionSource.interactions.collect {
            if (it is androidx.compose.foundation.interaction.DragInteraction.Start) {
                stickToBottom = false
            }
        }
    }

    // ...and a scroll that comes to rest on the newest message is the
    // reader choosing the bottom again. Without this the flag above is a
    // one-way latch: scroll up once and the room is never "at the bottom"
    // again.
    //
    // It has to be a scroll that ended there. "Nothing below" on its own
    // is also true for a moment whenever the pictures on screen are
    // reloading and have no height yet — coming back from the picture
    // viewer, for one — and taking that for the reader's choice dragged
    // the view to the bottom from wherever it had been, and could set
    // this and the effect below chasing each other.
    LaunchedEffect(roomId) {
        var wasScrolling = false
        androidx.compose.runtime.snapshotFlow { listState.isScrollInProgress }
            .collect { scrolling ->
                // Not in a timeline focused on a message: its bottom is not
                // the newest message, and holding it would chase every
                // page of newer history as it landed.
                if (!focused && wasScrolling && !scrolling && positioned &&
                    !listState.canScrollForward
                ) {
                    stickToBottom = true
                    // Back has nothing to return to from the newest
                    // message the reader scrolled to themselves.
                    if (live) state.forgetJumpReturns()
                }
                wasScrolling = scrolling
            }
    }

    LaunchedEffect(items) {
        if (items.isNotEmpty()) positioned = true
    }

    // Hold the bottom against everything that grows the content after
    // the fact — a picture that just decoded, a page that just landed.
    LaunchedEffect(roomId) {
        androidx.compose.runtime.snapshotFlow {
            stickToBottom to listState.canScrollForward
        }.collect { (sticking, canScrollDown) ->
            if (sticking && canScrollDown) {
                val last = currentItems.size - 1
                if (last >= 0) listState.scrollToItem(last)
            }
        }
    }

    // Going to a message: a search result, a pinned message. The state
    // names the event once the list holds it; the list scrolls it to a
    // third of the way down, lets go of the bottom, and says it has landed,
    // which is what highlights it.
    if (live || focused || jumps) {
        val target = state.jumpTarget
        LaunchedEffect(target, items) {
            if (target == null) return@LaunchedEffect
            val index = items.indexOfFirst {
                it is FfiTimelineItem.Event && it.eventId == target
            }
            if (index < 0) {
                // The timeline was built around the message and does not
                // show it: an event the timeline filters out. Give up on
                // the scroll rather than hold the list waiting, which also
                // holds its loading of more history.
                if (focused && items.isNotEmpty()) {
                    kotlinx.coroutines.delay(1_500)
                    state.jumpMissed(target)
                }
                return@LaunchedEffect
            }
            stickToBottom = false
            positioned = true
            // A list that was only just composed — the focused timeline's
            // always is — has no height until it is laid out, and a third
            // of nothing would put the message at the very top.
            val viewport = androidx.compose.runtime.snapshotFlow {
                listState.layoutInfo.viewportSize.height
            }.first { it > 0 }
            listState.scrollToItem(index, -(viewport / 3))
            state.jumpLanded(target)
        }
    }

    // Back after a jump inside the room's own timeline: to the item that
    // was at the top of the list before it, or to holding the bottom.
    if (live) {
        val place = state.scrollRestore
        LaunchedEffect(place) {
            if (place == null) return@LaunchedEffect
            if (place.atBottom) {
                stickToBottom = true
                val last = currentItems.size - 1
                if (last >= 0) listState.scrollToItem(last)
            } else {
                val index = currentItems.indexOfFirst { timelineKey(it) == place.anchor }
                if (index >= 0) {
                    stickToBottom = false
                    listState.scrollToItem(index, place.offset)
                }
            }
            state.scrollRestored(place)
        }
    }

    if (onLoadOlder != null) {
        // Reading further back pulls more history in as the top nears,
        // until the start of the timeline is loaded.
        //
        // This is a condition to hold, not an event to answer. It used to
        // be the event — the first visible index changing to one near the
        // top — and a page that added no rows changed no index: 140 thread
        // replies, which the room's timeline hides, are seven such pages,
        // and after the first of them nothing asked for the second. So a
        // page is asked for whenever the top is in view, none is being
        // fetched and there is one to fetch, which the end of each fetch
        // puts to the test again.
        //
        // The end of a fetch is `state.pagesEnded` changing and not
        // `loading` coming down. A flow of the condition alone says nothing
        // until its value changes, and a page read from the device's own
        // cache is over before the flow has been run to see `loading` up:
        // true before, true after, nothing said, and when that page added
        // no row either, nothing left to change. A thread whose replies
        // arrived one sync at a time is cached one reply to a page, and it
        // stopped for good at the first of them that was an edit or a
        // reaction — its newest few replies, no root, and never a request
        // for more. So the flow carries the count of pages ended while the
        // condition holds, and a page ending is always a new value.
        val loading by androidx.compose.runtime.rememberUpdatedState(loadingOlder)
        val canLoad by androidx.compose.runtime.rememberUpdatedState(canLoadOlder)
        val load by androidx.compose.runtime.rememberUpdatedState(onLoadOlder)
        LaunchedEffect(roomId) {
            androidx.compose.runtime.snapshotFlow {
                val wanted = (positioned || currentItems.isEmpty()) && !loading && canLoad &&
                    // A focused timeline opens with the list at its top
                    // for an instant, before it is scrolled to its
                    // message; that is not the reader nearing the top.
                    !(focused && state.jumpTarget != null) &&
                    listState.firstVisibleItemIndex <= 2 &&
                    currentItems.firstOrNull() !is FfiTimelineItem.TimelineStart
                if (wanted) state.pagesEnded else NOT_WANTED
            }.collect { pagesEnded -> if (pagesEnded != NOT_WANTED) load?.invoke() }
        }
    }

    if (onLoadNewer != null) {
        // The other end of a timeline focused on a message: newer history
        // is pulled in as the bottom nears, on the same terms.
        val loading by androidx.compose.runtime.rememberUpdatedState(loadingNewer)
        val canLoad by androidx.compose.runtime.rememberUpdatedState(canLoadNewer)
        val load by androidx.compose.runtime.rememberUpdatedState(onLoadNewer)
        LaunchedEffect(roomId) {
            androidx.compose.runtime.snapshotFlow {
                val lastVisible = listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index
                val wanted = positioned && !loading && canLoad && state.jumpTarget == null &&
                    lastVisible != null && lastVisible >= currentItems.size - 3
                if (wanted) state.pagesEnded else NOT_WANTED
            }.collect { pagesEnded -> if (pagesEnded != NOT_WANTED) load?.invoke() }
        }
    }

    if (onReadToEnd != null) {
        val read by androidx.compose.runtime.rememberUpdatedState(onReadToEnd)
        LaunchedEffect(roomId) {
            androidx.compose.runtime.snapshotFlow {
                // The newest item's key, once the list has been placed and
                // its last item is laid out on the display; null until
                // then. A new reply changes the key and says it again.
                val newest = currentItems.lastOrNull()
                val lastVisible = listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index
                if (positioned && newest != null && lastVisible == currentItems.size - 1) {
                    timelineKey(newest)
                } else {
                    null
                }
            }.collect { key -> if (key != null) read() }
        }
    }

    // A message of our own that has just been written goes to the bottom
    // of the list, and the reader goes with it wherever they had scrolled
    // to: the newest item becoming an echo that is still on its way out is
    // what a send looks like from here, in the room and in a thread alike.
    val sendingEcho = (items.lastOrNull() as? FfiTimelineItem.Event)
        ?.takeIf {
            it.isOwn && it.sendState == io.github.steeb_k.commune.core.FfiSendState.SENDING
        }
        ?.uniqueId
    var seenEcho by remember(roomId) { mutableStateOf(sendingEcho) }
    LaunchedEffect(sendingEcho) {
        if (sendingEcho != seenEcho) {
            seenEcho = sendingEcho
            if (sendingEcho != null && !focused) stickToBottom = true
        }
    }

    // The keyboard resizing the viewport must not hide the newest
    // messages: when it opens and the view was near the bottom, stay
    // pinned there, as any messenger does.
    val imeBottom = WindowInsets.ime
        .getBottom(androidx.compose.ui.platform.LocalDensity.current)
    LaunchedEffect(imeBottom > 0) {
        if (imeBottom > 0 && items.isNotEmpty()) {
            val lastVisible =
                listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0
            if (lastVisible >= items.size - 8) {
                listState.scrollToItem(items.size - 1)
            }
        }
    }

    Box(modifier = modifier.fillMaxWidth()) {
    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 8.dp),
    ) {
        items(items.size, key = { timelineKey(items[it]) }) { index ->
            val item = items[index]
            val previous = items.getOrNull(index - 1)

            when (item) {
                is FfiTimelineItem.Event -> {
                    val previousSender = (previous as? FfiTimelineItem.Event)
                        ?.takeIf { it.kind.isMessageLike() }
                        ?.sender
                    if (item.kind.isMessageLike()) {
                        // One shield for a run: a sender whose device is
                        // unverified gets the same verdict on every
                        // message, and a red mark on each bubble of a
                        // conversation said nothing the first did not.
                        val previousShield = (previous as? FfiTimelineItem.Event)
                            ?.takeIf { it.sender == item.sender }
                            ?.shield
                        MessageBubble(
                            state,
                            room,
                            item,
                            showHeader = item.sender != previousSender,
                            onOpenThread = onOpenThread,
                            onSwipeReply = onSwipeReply,
                            gallery = items,
                            showShield = previousShield?.code != item.shield?.code,
                            onTap = onTapMessage,
                        )
                    } else {
                        StateLine(state, item)
                    }
                }
                is FfiTimelineItem.DateDivider ->
                    CenteredDivider(dayLabel(item.timestamp.toLong()))
                // A visible line, and the anchor a notification jump
                // scrolls to — a zero-height marker cannot hold the
                // viewport while images around it measure in.
                is FfiTimelineItem.ReadMarker -> NewMessagesDivider()
                is FfiTimelineItem.TimelineStart ->
                    CenteredDivider("The conversation starts here")
            }
        }
    }

    // Older history on its way, said at the top where it will land. It is
    // drawn over the list and is not a row of it: a row above the oldest
    // message would be the item the list holds its place by, and the page
    // that arrived under it would push the reader's place down the screen.
    val loadingAtTop by remember {
        androidx.compose.runtime.derivedStateOf { listState.firstVisibleItemIndex <= 2 }
    }
    if (loadingOlder && loadingAtTop) {
        androidx.compose.material3.Surface(
            shape = androidx.compose.foundation.shape.CircleShape,
            color = MaterialTheme.colorScheme.surfaceVariant,
            shadowElevation = 2.dp,
            modifier = Modifier.align(Alignment.TopCenter).padding(top = 8.dp),
        ) {
            androidx.compose.material3.CircularProgressIndicator(
                strokeWidth = 2.dp,
                modifier = Modifier.padding(6.dp).size(18.dp),
            )
        }
    }

    if (loadingNewer) {
        androidx.compose.material3.Surface(
            shape = androidx.compose.foundation.shape.CircleShape,
            color = MaterialTheme.colorScheme.surfaceVariant,
            shadowElevation = 2.dp,
            modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp),
        ) {
            androidx.compose.material3.CircularProgressIndicator(
                strokeWidth = 2.dp,
                modifier = Modifier.padding(6.dp).size(18.dp),
            )
        }
    }

    if (focused && onJumpToLatest != null) {
        // Out of the window into the history and back to the room's own
        // timeline, at its newest message. Always offered: however far
        // down this list is scrolled, it is not the room as it is now.
        androidx.compose.material3.ExtendedFloatingActionButton(
            onClick = onJumpToLatest,
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
            icon = {
                Icon(
                    androidx.compose.material.icons.Icons.Filled.KeyboardArrowDown,
                    contentDescription = null,
                )
            },
            text = { Text("Jump to latest") },
            modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
        )
    }

    // The way back to the newest message from anywhere above it.
    val awayFromLatest by remember {
        androidx.compose.runtime.derivedStateOf { listState.canScrollForward }
    }
    if (!focused && positioned && !stickToBottom && awayFromLatest) {
        androidx.compose.material3.SmallFloatingActionButton(
            // Holding the bottom is what scrolls: the effect above goes to
            // the last item, and stays on it as pictures measure in.
            onClick = {
                stickToBottom = true
                if (live) state.forgetJumpReturns()
            },
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
        ) {
            Icon(
                androidx.compose.material.icons.Icons.Filled.KeyboardArrowDown,
                contentDescription = "Jump to latest message",
            )
        }
    }
    }
}

/// Why a message could not be read, in the desktop's words
/// (`could_not_decrypt_message()`). Only the unknown cause promises a retry;
/// for the others the sentence is the outcome.
internal fun couldNotDecryptText(cause: FfiUtdCause): String = when (cause) {
    FfiUtdCause.UNKNOWN ->
        "Could not decrypt this message, decryption will be retried once the keys are available."
    FfiUtdCause.SENT_BEFORE_WE_JOINED ->
        "This message cannot be decrypted, it was sent before you joined the room."
    FfiUtdCause.VERIFICATION_VIOLATION ->
        "This message cannot be decrypted, the sender was verified once and has changed identity since."
    FfiUtdCause.UNSIGNED_DEVICE ->
        "This message cannot be decrypted, the device that sent it has not been verified by its owner."
    FfiUtdCause.UNKNOWN_DEVICE ->
        "This message cannot be decrypted, the device that sent it could not be securely found."
    FfiUtdCause.HISTORICAL_MESSAGE_AND_BACKUP_IS_DISABLED ->
        "This message predates this session, and key backup is off, so it is not available on this device."
    FfiUtdCause.HISTORICAL_MESSAGE_AND_DEVICE_IS_UNVERIFIED ->
        "This message predates this session. Verify this session to read the history it is allowed."
    FfiUtdCause.WITHHELD_FOR_UNVERIFIED_OR_INSECURE_DEVICE ->
        "The sender did not share the key with this device, because it is not verified."
    FfiUtdCause.WITHHELD_BY_SENDER -> "The sender did not share the key with this device."
    FfiUtdCause.MALFORMED ->
        "This message cannot be decrypted, what was sent is not a valid encrypted message."
    FfiUtdCause.UNSUPPORTED_ALGORITHM ->
        "Could not decrypt this message, it uses an unsupported algorithm."
}

internal fun FfiEventKind.isMessageLike(): Boolean = when (this) {
    is FfiEventKind.Call,
    is FfiEventKind.Text,
    is FfiEventKind.Media,
    is FfiEventKind.Location,
    is FfiEventKind.Poll,
    is FfiEventKind.UnableToDecrypt,
    is FfiEventKind.Redacted -> true
    is FfiEventKind.Membership,
    is FfiEventKind.ProfileChange,
    is FfiEventKind.OtherState,
    is FfiEventKind.Unsupported -> false
}

/// The authenticity shield of a message in an encrypted room: red for a
/// warning, gray for a caveat, as the GTK history draws them. A tap says
/// what it means, where the desktop shows a tooltip — in a dialog, since
/// a sentence about trust deserves longer than a toast stays.
@Composable
private fun ShieldIcon(shield: io.github.steeb_k.commune.core.FfiShield) {
    var open by remember { mutableStateOf(false) }
    val message = shieldMessage(shield.code)
    Icon(
        if (shield.isWarning) {
            androidx.compose.material.icons.Icons.Outlined.GppBad
        } else {
            androidx.compose.material.icons.Icons.Outlined.GppMaybe
        },
        contentDescription = message,
        tint = if (shield.isWarning) {
            MaterialTheme.colorScheme.error.copy(alpha = 0.8f)
        } else {
            MaterialTheme.colorScheme.onSurfaceVariant
        },
        modifier = Modifier
            .clip(CircleShape)
            .clickable { open = true }
            .padding(2.dp)
            .size(14.dp),
    )
    if (open) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { open = false },
            icon = {
                Icon(
                    if (shield.isWarning) {
                        androidx.compose.material.icons.Icons.Outlined.GppBad
                    } else {
                        androidx.compose.material.icons.Icons.Outlined.GppMaybe
                    },
                    contentDescription = null,
                )
            },
            title = {
                Text(if (shield.isWarning) "Unverified Message" else "Authenticity Not Guaranteed")
            },
            text = {
                Column {
                    Text(message, style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                    Text(
                        "The message was still decrypted, and nobody else could read it on " +
                            "the way. What this device cannot confirm is who it came from. " +
                            "Verifying the sender from their profile, or asking them to " +
                            "verify their devices, clears the mark. It is shown once for each " +
                            "run of messages from the same person.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = { open = false }) {
                    Text("Close")
                }
            },
        )
    }
}

/// The sentence for a shield code — the GTK app's words.
internal fun shieldMessage(code: io.github.steeb_k.commune.core.FfiShieldCode): String =
    when (code) {
        io.github.steeb_k.commune.core.FfiShieldCode.AUTHENTICITY_NOT_GUARANTEED ->
            "The authenticity of this message cannot be guaranteed on this device."
        io.github.steeb_k.commune.core.FfiShieldCode.UNKNOWN_DEVICE ->
            "The device that sent this message is not known."
        io.github.steeb_k.commune.core.FfiShieldCode.UNSIGNED_DEVICE ->
            "The device that sent this message has not been verified by its owner."
        io.github.steeb_k.commune.core.FfiShieldCode.UNVERIFIED_IDENTITY ->
            "The sender of this message has not been verified."
        io.github.steeb_k.commune.core.FfiShieldCode.VERIFICATION_VIOLATION ->
            "The sender of this message was verified once, and has changed identity since."
        io.github.steeb_k.commune.core.FfiShieldCode.MISMATCHED_SENDER ->
            "The sender of this message does not match the device that encrypted it."
        io.github.steeb_k.commune.core.FfiShieldCode.SENT_IN_CLEAR ->
            "This message was not encrypted, in a room that is."
    }

/// A short name for a Matrix user ID: the localpart.
internal fun localpart(userId: String): String =
    userId.removePrefix("@").substringBefore(':')

/// The sentence for a state event — the words the GTK app's state rows
/// speak, minimally.
internal fun stateSentence(event: FfiTimelineItem.Event): String {
    val sender = event.senderDisplayName ?: localpart(event.sender)

    return when (val kind = event.kind) {
        is FfiEventKind.Membership -> {
            val user = kind.userDisplayName ?: localpart(kind.user)
            when (kind.change) {
                FfiMembershipChange.JOINED -> "$user joined this room."
                FfiMembershipChange.LEFT -> "$user left this room."
                FfiMembershipChange.BANNED -> "$user was banned by $sender."
                FfiMembershipChange.UNBANNED -> "$user was unbanned by $sender."
                FfiMembershipChange.KICKED -> "$user was removed by $sender."
                FfiMembershipChange.INVITED -> "$sender invited $user."
                FfiMembershipChange.KICKED_AND_BANNED -> "$user was removed and banned by $sender."
                FfiMembershipChange.INVITATION_ACCEPTED -> "$user accepted the invite."
                FfiMembershipChange.INVITATION_REJECTED -> "$user declined the invite."
                FfiMembershipChange.INVITATION_REVOKED -> "The invite for $user was retracted."
                FfiMembershipChange.KNOCKED -> "$user requested an invite."
                FfiMembershipChange.KNOCK_ACCEPTED -> "The invite request of $user was accepted."
                FfiMembershipChange.KNOCK_RETRACTED -> "$user retracted their invite request."
                FfiMembershipChange.KNOCK_DENIED -> "The invite request of $user was declined."
                FfiMembershipChange.UNKNOWN -> "The membership of $user changed."
            }
        }
        is FfiEventKind.ProfileChange ->
            "${kind.userDisplayName ?: localpart(kind.user)} changed their profile."
        is FfiEventKind.OtherState -> when (val change = kind.change) {
            is FfiStateChange.Name ->
                change.name?.let { "$sender named the room \"$it\"." }
                    ?: "$sender removed the room name."
            is FfiStateChange.Topic ->
                change.topic?.let { "$sender set the topic to \"$it\"." }
                    ?: "$sender removed the topic."
            is FfiStateChange.Avatar -> "$sender changed the room's picture."
            is FfiStateChange.Create -> "$sender created this room."
            is FfiStateChange.Encryption -> "$sender enabled encryption."
            is FfiStateChange.JoinRules -> "$sender changed who can join."
            is FfiStateChange.HistoryVisibility ->
                "$sender changed who can read the history."
            is FfiStateChange.CanonicalAlias -> "$sender changed the room's address."
            is FfiStateChange.PinnedEvents -> "$sender changed the pinned messages."
            is FfiStateChange.Other -> "$sender changed the room's settings."
        }
        else -> "$sender updated the room."
    }
}

/// Swipe a message towards the end edge to reply to it, as WhatsApp,
/// Telegram and Signal all do: the row follows the finger, a reply arrow
/// fades in at the start edge behind it, the phone ticks once when the
/// swipe has gone far enough to count, and letting go there arms the reply
/// before the row springs back. Letting go short of it does nothing.
///
/// Only horizontal drags are claimed, so the timeline above still scrolls
/// on a vertical one; a drag that starts on a code block's own sideways
/// scroll moves the code rather than the message, which is the right
/// winner. The distance is tracked from the start edge, so in a
/// right-to-left layout the swipe and the arrow both mirror.
///
/// With [onReply] null this is no modifier at all — no drag handler, no
/// drawing — which is what keeps the thread view, the pinned list and
/// selection mode exactly as they were.
@Composable
private fun Modifier.swipeToReply(key: String, onReply: (() -> Unit)?): Modifier {
    if (onReply == null) return this
    val density = androidx.compose.ui.platform.LocalDensity.current
    val haptics = androidx.compose.ui.platform.LocalHapticFeedback.current
    val rtl = androidx.compose.ui.platform.LocalLayoutDirection.current ==
        androidx.compose.ui.unit.LayoutDirection.Rtl
    val currentOnReply by androidx.compose.runtime.rememberUpdatedState(onReply)
    // Past 64dp the swipe counts; the row follows the finger one for one up
    // to there and then at a third of the pace, stopping at 96dp, so the
    // point of no return is felt as the row getting heavier.
    val threshold = with(density) { 64.dp.toPx() }
    val limit = with(density) { 96.dp.toPx() }
    // The finger's travel, and the row's, which lags it past the threshold.
    var travel by remember(key) { androidx.compose.runtime.mutableFloatStateOf(0f) }
    var shown by remember(key) { androidx.compose.runtime.mutableFloatStateOf(0f) }
    var armed by remember(key) { mutableStateOf(false) }
    val arrow = androidx.compose.ui.graphics.vector.rememberVectorPainter(
        Icons.AutoMirrored.Filled.Reply
    )
    val arrowTint = MaterialTheme.colorScheme.primary
    val arrowSize = with(density) { 24.dp.toPx() }
    val arrowInset = with(density) { 20.dp.toPx() }

    val dragState = androidx.compose.foundation.gestures.rememberDraggableState { delta ->
        travel = (travel + delta).coerceAtLeast(0f)
        shown = if (travel <= threshold) {
            travel
        } else {
            (threshold + (travel - threshold) / 3f).coerceAtMost(limit)
        }
        val past = shown >= threshold
        if (past && !armed) {
            haptics.performHapticFeedback(
                androidx.compose.ui.hapticfeedback.HapticFeedbackType.LongPress
            )
        }
        armed = past
    }

    return this
        // Drawn before the offset, so the arrow stays where the row was and
        // is uncovered as the row moves away from it.
        .drawBehind {
            val progress = (shown / threshold).coerceIn(0f, 1f)
            if (progress > 0f) {
                val x = if (rtl) size.width - arrowInset - arrowSize else arrowInset
                translate(left = x, top = (size.height - arrowSize) / 2f) {
                    with(arrow) {
                        draw(
                            androidx.compose.ui.geometry.Size(arrowSize, arrowSize),
                            alpha = progress,
                            colorFilter = androidx.compose.ui.graphics.ColorFilter.tint(arrowTint),
                        )
                    }
                }
            }
        }
        .draggable(
            state = dragState,
            orientation = androidx.compose.foundation.gestures.Orientation.Horizontal,
            reverseDirection = rtl,
            onDragStopped = {
                if (armed) currentOnReply()
                armed = false
                travel = 0f
                androidx.compose.animation.core.animate(shown, 0f) { value, _ ->
                    shown = value
                }
            },
        )
        // The lambda form of offset is not mirrored for right-to-left
        // layouts the way the Dp form is, so the end edge is named here.
        .offset {
            androidx.compose.ui.unit.IntOffset(
                if (rtl) -shown.roundToInt() else shown.roundToInt(),
                0,
            )
        }
}

/// One message bubble, per doc/chat-bubbles.md: 12dp radius, own messages
/// accent at 25% on the right with the timestamp outermost, others neutral
/// on the left.
@Composable
@OptIn(ExperimentalFoundationApi::class)
internal fun MessageBubble(
    state: CommuneState,
    room: FfiRoom,
    event: FfiTimelineItem.Event,
    showHeader: Boolean,
    onOpenThread: ((String) -> Unit)? = null,
    // Swiping the message towards the end edge arms a reply to it, the
    // gesture every other chat application has taught people. Null where a
    // reply would go nowhere, so the bubble does not move at all there.
    onSwipeReply: ((FfiTimelineItem.Event) -> Unit)? = null,
    // The list the bubble sits in: a picture opens with the list's other
    // pictures a swipe away.
    gallery: List<FfiTimelineItem> = emptyList(),
    // Whether the message's shield is drawn: the timeline draws one for a
    // run of messages from the same sender, not one a bubble.
    showShield: Boolean = true,
    // A plain tap on the bubble, outside selection.
    onTap: ((FfiTimelineItem.Event) -> Unit)? = null,
) {
    val own = event.isOwn
    val media = event.kind as? FfiEventKind.Media
    // A sticker stands on its own, as it does on the desktop: no bubble
    // behind it and no padding around it.
    val bare = media?.isSticker == true && event.inReplyTo == null
    val bubbleColor = when {
        bare -> androidx.compose.ui.graphics.Color.Transparent
        own -> MaterialTheme.colorScheme.primary.copy(alpha = 0.25f)
        else -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f)
    }

    val callKind = event.kind as? FfiEventKind.Call
    if (callKind != null) {
        CallRow(event, callKind, own)
        return
    }

    // What is printed as the message's words. A media message prints its
    // caption and only that: the body of one without a caption is the name
    // of its file, which the desktop does not print under a picture and
    // neither does this. A location prints nothing — its body is the raw
    // `geo:` URI the map below already shows.
    val body = when (val kind = event.kind) {
        is FfiEventKind.Text -> event.body
        is FfiEventKind.Media -> media?.caption.orEmpty()
        is FfiEventKind.Location -> ""
        // A poll draws itself below: its question is its body, and is
        // not printed twice.
        is FfiEventKind.Poll -> ""
        is FfiEventKind.UnableToDecrypt -> couldNotDecryptText(kind.cause)
        is FfiEventKind.Redacted ->
            kind.reason?.let { "Message removed: $it" } ?: "Message removed"
        else -> return
    }
    val muted = event.kind !is FfiEventKind.Text && event.kind !is FfiEventKind.Media &&
        event.kind !is FfiEventKind.Location && event.kind !is FfiEventKind.Poll

    val selected = state.selectMode && event.uniqueId in state.selectedIds

    // What a long press on the message does, wherever on it the finger
    // lands. The picture, the video, the map and the link card all answer a
    // tap of their own, and a plain clickable on a child takes the whole
    // gesture — long press included — so the bubble's own handler never
    // heard it and the only way to reach "Save to Downloads" for a picture
    // was to find the sliver of bubble around it. Every one of those
    // children now hands its long press here instead.
    val onBubbleLongPress: () -> Unit = {
        if (state.selectMode) {
            state.toggleSelected(event.uniqueId)
        } else {
            state.showActionSheet(event)
        }
    }
    // A child's tap, for the same reason: while messages are being
    // selected, a tap anywhere on one selects it, as a tap on the bubble's
    // padding already did, rather than opening the picture underneath.
    val childTap: (() -> Unit) -> () -> Unit = { open ->
        {
            if (state.selectMode) state.toggleSelected(event.uniqueId) else open()
        }
    }

    val swipeReply: (() -> Unit)? = if (
        onSwipeReply != null && event.eventId != null && !state.selectMode && !muted
    ) {
        { onSwipeReply(event) }
    } else {
        null
    }
    // The message just gone to — from a search result, from the pinned
    // list — is tinted for a moment and fades back.
    val highlighted = event.eventId != null && event.eventId == state.highlightedEventId
    val rowTint by androidx.compose.animation.animateColorAsState(
        when {
            selected -> MaterialTheme.colorScheme.primary.copy(alpha = 0.12f)
            highlighted -> MaterialTheme.colorScheme.tertiary.copy(alpha = 0.22f)
            else -> androidx.compose.ui.graphics.Color.Transparent
        },
        animationSpec = androidx.compose.animation.core.tween(400),
        label = "rowTint",
    )
    Row(
        modifier = Modifier
            .swipeToReply(event.uniqueId, swipeReply)
            .fillMaxWidth()
            .background(rowTint)
            .padding(horizontal = 12.dp, vertical = 2.dp),
        horizontalArrangement = if (own) Arrangement.End else Arrangement.Start,
    ) {
        // The surface hugs the text; the reactions, the readers and the
        // thread chip follow below it on the same side, as the GTK row
        // places them outside the bubble.
        Column(
            // As wide as reads well on a phone held upright, and three
            // quarters of the window where that is more: on its side the
            // cap left every message wrapped into the left third.
            modifier = Modifier.widthIn(
                max = maxOf(
                    320,
                    androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp * 3 / 4,
                ).dp,
            ),
            horizontalAlignment = if (own) Alignment.End else Alignment.Start,
        ) {
            Column(
                modifier = Modifier
                    .clip(RoundedCornerShape(12.dp))
                    .background(bubbleColor)
                    .combinedClickable(
                        onClick = {
                            if (state.selectMode) {
                                state.toggleSelected(event.uniqueId)
                            } else {
                                onTap?.invoke(event)
                            }
                        },
                        onLongClick = onBubbleLongPress,
                    )
                    .padding(
                        horizontal = if (bare) 0.dp else 12.dp,
                        vertical = if (bare) 2.dp else 8.dp,
                    ),
                horizontalAlignment = if (own) Alignment.End else Alignment.Start,
            ) {
                if (showHeader) {
                    val name = event.senderDisplayName ?: event.sender
                    val time = Clock.time(event.timestamp.toLong())
                    Row {
                        // One's own bubbles are on one's own side of the
                        // screen, in one's own color: the name on them said
                        // nothing, and with the time before it read as a
                        // mirrored "09:14 alice". The time alone stays.
                        if (own) {
                            BubbleTimestamp(time)
                        } else {
                            // The name gives way, not the time: a long name
                            // took the whole row and left the time a column
                            // one character wide.
                            Text(
                                name,
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = FontWeight.Bold,
                                color = MaterialTheme.colorScheme.primary,
                                maxLines = 1,
                                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                            Spacer(Modifier.size(6.dp))
                            BubbleTimestamp(time)
                        }
                    }
                    Spacer(Modifier.height(2.dp))
                }

                event.inReplyTo?.let { replyTo ->
                    // The core sends the quote once it has the message
                    // replied to, and asks for it when it has not. Until
                    // the answer comes, a message that is in this very
                    // list is quoted from the list.
                    val loaded = if (replyTo.body == null || replyTo.sender == null) {
                        remember(gallery, replyTo.eventId) {
                            gallery.firstOrNull {
                                it is FfiTimelineItem.Event && it.eventId == replyTo.eventId
                            } as? FfiTimelineItem.Event
                        }
                    } else {
                        null
                    }
                    // The name the sender goes by, as the header of their
                    // own message gives it; the localpart only when they
                    // have none.
                    val quoteName = replyTo.senderDisplayName
                        ?: loaded?.senderDisplayName
                        ?: (replyTo.sender ?: loaded?.sender)?.let(::localpart)
                        ?: "In reply to"
                    val quoteBody = replyTo.body
                        ?: loaded?.body?.takeIf { it.isNotBlank() }
                        ?: "…"
                    Column(
                        modifier = Modifier
                            .padding(bottom = 4.dp)
                            .clip(RoundedCornerShape(6.dp))
                            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.55f))
                            // A tap on the quote goes to the message
                            // quoted — in the room's own lists, which are the ones a swipe replies
                            // in; a thread and the pinned list have the room
                            // under them and going there would close them.
                            // Not while messages are being selected, when a
                            // tap picks.
                            .then(
                                if (state.selectMode || onSwipeReply == null) {
                                    Modifier
                                } else {
                                    Modifier.clickable { state.jumpToEvent(replyTo.eventId) }
                                }
                            )
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                    ) {
                        Text(
                            quoteName,
                            maxLines = 1,
                            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.primary,
                        )
                        Text(
                            quoteBody,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 2,
                        )
                    }
                }

                val mediaKind = media?.kind
                // A voice message or audio file plays where it sits; video
                // still takes the whole screen, which is where video wants
                // to be.
                if (media != null && mediaKind == FfiMediaKind.AUDIO) {
                    AudioBubblePlayer(state, event, media)
                }
                // A picture and a video take their frame from the size the
                // event declares and draw a small copy in it; the original
                // is fetched when it is opened. ui/MediaBubbles.kt.
                if (mediaKind == FfiMediaKind.VIDEO) {
                    VideoBubble(state, room, event, childTap, onBubbleLongPress)
                }
                if (mediaKind == FfiMediaKind.IMAGE) {
                    ImageBubble(state, room, event, childTap, onBubbleLongPress) {
                        state.openTimelineImage(gallery, event)
                    }
                }

                // A poll: the question, the answers to tap, and the count —
                // ui/PollBubble.kt.
                (event.kind as? FfiEventKind.Poll)?.let { kind ->
                    PollBody(state, event, kind.poll, onBubbleLongPress)
                }

                Row(verticalAlignment = Alignment.Bottom) {
                    // A text message is the document the core built from its
                    // formatted body: markup, links, mentions and emoticons
                    // drawn as the GTK history draws them, and so is the
                    // caption of a picture. A file is its name beside a
                    // save button, as the GTK file row.
                    // Everything else shows its plain body.
                    if (mediaKind == FfiMediaKind.FILE) {
                        FileBubbleRow(
                            state,
                            event,
                            childTap,
                            onBubbleLongPress,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    } else if (event.rich.isNotEmpty()) {
                        RichBody(
                            state,
                            event.rich,
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier.weight(1f, fill = false),
                            onLongPress = onBubbleLongPress,
                        )
                    } else if (body.isNotEmpty()) {
                        Text(
                            body,
                            style = MaterialTheme.typography.bodyLarge,
                            fontStyle = if (muted) FontStyle.Italic else FontStyle.Normal,
                            color = if (muted) {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            } else {
                                MaterialTheme.colorScheme.onSurface
                            },
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    }
                    if (event.isEdited) {
                        Spacer(Modifier.size(4.dp))
                        Text(
                            "(edited)",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.clickable { state.showEditHistory(event) },
                        )
                    }
                    if (showShield) {
                        event.shield?.let { shield ->
                            Spacer(Modifier.size(4.dp))
                            ShieldIcon(shield)
                        }
                    }
                }
                // A file's caption goes under its row, where a picture's
                // goes under the picture.
                if (mediaKind == FfiMediaKind.FILE && event.rich.isNotEmpty()) {
                    RichBody(
                        state,
                        event.rich,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.padding(top = 4.dp),
                        onLongPress = onBubbleLongPress,
                    )
                } else if (mediaKind == FfiMediaKind.FILE && body.isNotEmpty()) {
                    Text(
                        body,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                }
                event.previewUrl?.let { url ->
                    UrlPreviewCard(state, url, onLongClick = onBubbleLongPress)
                }

                (event.kind as? FfiEventKind.Location)?.let { location ->
                    val context = androidx.compose.ui.platform.LocalContext.current
                    val openInMaps = childTap {
                        try {
                            context.startActivity(
                                android.content.Intent(
                                    android.content.Intent.ACTION_VIEW,
                                    android.net.Uri.parse(location.geoUri),
                                )
                            )
                        } catch (_: Exception) {
                            // No maps app; the coordinates in the body are
                            // all there is to offer.
                        }
                    }
                    // The place itself, the way the GTK location viewer shows
                    // it. Tapping either the map or the row below opens it in
                    // whatever maps application is installed.
                    LocationMap(
                        location.geoUri,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .combinedClickable(
                                onClick = openInMaps,
                                onLongClick = onBubbleLongPress,
                            ),
                    )
                    Spacer(Modifier.size(4.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(MaterialTheme.colorScheme.surfaceVariant)
                            .combinedClickable(
                                onClick = openInMaps,
                                onLongClick = onBubbleLongPress,
                            )
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                    ) {
                        Icon(
                            androidx.compose.material.icons.Icons.Filled.Place,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Spacer(Modifier.size(6.dp))
                        Text("Open in Maps", style = MaterialTheme.typography.bodyMedium)
                    }
                }

                SendStateLine(state, event, media != null)
            }

            ReactionChips(state, event)

            if (event.isOwn && event.receipts.isNotEmpty()) {
                // Tapping the little avatars names the readers.
                var receiptsOpen by remember { mutableStateOf(false) }
                if (receiptsOpen) {
                    androidx.compose.material3.AlertDialog(
                        onDismissRequest = { receiptsOpen = false },
                        title = { Text("Read By") },
                        text = {
                            Column {
                                for (userId in event.receipts) {
                                    val name = state.composerMembers
                                        .find { it.userId == userId }
                                        ?.displayName
                                        ?: localpart(userId)
                                    Row(
                                        modifier = Modifier.padding(vertical = 4.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        InitialsAvatar(
                                            identifier = userId,
                                            name = name,
                                            size = 24.dp,
                                        )
                                        Spacer(Modifier.size(8.dp))
                                        Column {
                                            Text(
                                                name,
                                                style = MaterialTheme.typography.bodyLarge,
                                            )
                                            Text(
                                                userId,
                                                style = MaterialTheme.typography.bodySmall,
                                                color =
                                                    MaterialTheme.colorScheme.onSurfaceVariant,
                                            )
                                        }
                                    }
                                }
                            }
                        },
                        confirmButton = {
                            androidx.compose.material3.TextButton(
                                onClick = { receiptsOpen = false },
                            ) { Text("Close") }
                        },
                    )
                }
                Row(
                    modifier = Modifier
                        .padding(top = 2.dp)
                        .clickable { receiptsOpen = true },
                ) {
                    for (userId in event.receipts.take(5)) {
                        InitialsAvatar(
                            identifier = userId,
                            name = localpart(userId),
                            size = 14.dp,
                        )
                        Spacer(Modifier.size(2.dp))
                    }
                }
            }

            val eventId = event.eventId
            if (event.threadReplies > 0uL && eventId != null && onOpenThread != null) {
                val label = if (event.threadReplies == 1uL) "1 reply" else "${event.threadReplies} replies"
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .padding(top = 4.dp)
                        .clickable { onOpenThread(eventId) },
                ) {
                    Icon(
                        androidx.compose.ui.res.painterResource(
                            io.github.steeb_k.commune.R.drawable.ic_thread_symbolic
                        ),
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(14.dp),
                    )
                    Spacer(Modifier.size(4.dp))
                    Text(
                        label,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
            }
        }
    }
}

@Composable
private fun BubbleTimestamp(time: String) {
    Text(
        time,
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        softWrap = false,
    )
}

/// The reactions on an event, as toggleable chips under the bubble body.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReactionChips(state: CommuneState, event: FfiTimelineItem.Event) {
    if (event.reactions.isEmpty()) return
    val eventId = event.eventId ?: return

    FlowRow(modifier = Modifier.padding(top = 4.dp)) {
        for (reaction in event.reactions) {
            val background = if (reaction.isOwn) {
                MaterialTheme.colorScheme.primaryContainer
            } else {
                MaterialTheme.colorScheme.surfaceVariant
            }
            Text(
                "${reaction.key} ${reaction.count}",
                style = MaterialTheme.typography.labelMedium,
                modifier = Modifier
                    .padding(end = 6.dp, bottom = 2.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(background)
                    .clickable { state.toggleReaction(eventId, reaction.key) }
                    .padding(horizontal = 8.dp, vertical = 4.dp),
            )
        }
    }
}

/// A state event, as a dim centered line — the sentence itself arrives with
/// the state-event humanization chunk.
@Composable
internal fun StateLine(state: CommuneState, event: FfiTimelineItem.Event) {
    // A pending invite can be taken back from its own line.
    val invitedUser = (event.kind as? FfiEventKind.Membership)
        ?.takeIf { it.change == FfiMembershipChange.INVITED }
        ?.user
    var revokeOpen by remember { mutableStateOf(false) }

    Text(
        stateSentence(event),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier
            .fillMaxWidth()
            .let { modifier ->
                if (invitedUser != null) {
                    modifier.combinedClickable(
                        onClick = {},
                        onLongClick = { revokeOpen = true },
                    )
                } else {
                    modifier
                }
            }
            .padding(horizontal = 16.dp, vertical = 4.dp),
        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
    )

    if (revokeOpen && invitedUser != null) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { revokeOpen = false },
            title = { Text("Revoke Invite?") },
            text = { Text("Take back the invitation of $invitedUser?") },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    state.kickUser(invitedUser) { }
                    revokeOpen = false
                }) { Text("Revoke", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { revokeOpen = false }) {
                    Text("Cancel")
                }
            },
        )
    }
}

/// In place of the composer in a room our own member may only read, in the
/// words the desktop uses.
@Composable
internal fun NoSendPermission() {
    Text(
        "You don’t have permission to send messages to this room",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        modifier = Modifier.fillMaxWidth().padding(16.dp),
    )
}

/// Why nothing written now is going out: the room sends in order, and a
/// message that was refused holds back the rest. It may be out of sight,
/// further up or in a thread, so this is said beside the composer.
@Composable
internal fun SendsBlockedBar(state: CommuneState) {
    if (!state.sendsBlocked) return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
    ) {
        Text(
            "A message was not sent, and the ones after it are waiting",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.error,
            modifier = Modifier.weight(1f),
        )
        androidx.compose.material3.TextButton(onClick = { state.retrySends() }) {
            Text("Try Again")
        }
    }
}

/// A refused edit, with its text to be copied before it is gone.
@Composable
internal fun RefusedEditDialog(state: CommuneState) {
    val (message, text) = state.refusedEdit ?: return
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    androidx.compose.material3.AlertDialog(
        onDismissRequest = { state.dismissRefusedEdit() },
        title = { Text("Edit Not Saved") },
        text = { Text("$message The message is as it was before.") },
        confirmButton = {
            androidx.compose.material3.TextButton(onClick = {
                clipboard.setText(androidx.compose.ui.text.AnnotatedString(text))
                state.dismissRefusedEdit()
            }) { Text("Copy My Text") }
        },
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = { state.dismissRefusedEdit() }) {
                Text("Close")
            }
        },
    )
}

/// How far a message of one's own has got, under its words: a clock while
/// it waits in the send queue — which is where a message written offline
/// sits, looking otherwise exactly like one that was delivered — and the
/// failure, with the way to try again or give up, when it did not go.
/// A file on its way up shows how much of it has gone and can be stopped.
/// Nothing is drawn once the server has the message.
@Composable
private fun SendStateLine(state: CommuneState, event: FfiTimelineItem.Event, isMedia: Boolean) {
    val sendState = event.sendState ?: return
    val small = MaterialTheme.typography.labelSmall
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    when (sendState) {
        io.github.steeb_k.commune.core.FfiSendState.SENDING -> Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(top = 2.dp),
        ) {
            val progress = event.uploadProgress
            if (isMedia && progress != null) {
                androidx.compose.material3.LinearProgressIndicator(
                    progress = { progress },
                    modifier = Modifier.width(72.dp),
                )
                Spacer(Modifier.size(6.dp))
                Text("Uploading ${(progress * 100).roundToInt()}%", style = small, color = dim)
            } else {
                Icon(
                    Icons.Outlined.Schedule,
                    contentDescription = null,
                    tint = dim,
                    modifier = Modifier.size(12.dp),
                )
                Spacer(Modifier.size(4.dp))
                Text("Sending…", style = small, color = dim)
            }
            if (isMedia) {
                Spacer(Modifier.size(8.dp))
                Text(
                    "Cancel",
                    style = small,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier
                        .clip(RoundedCornerShape(4.dp))
                        .clickable { state.discardEcho(event.uniqueId) }
                        .padding(horizontal = 4.dp, vertical = 2.dp),
                )
            }
        }
        // The connection's doing, and tried again by itself: not a failure
        // to act on, so it does not look like one.
        io.github.steeb_k.commune.core.FfiSendState.RECOVERABLE_ERROR -> Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(top = 2.dp),
        ) {
            Icon(
                Icons.Outlined.Schedule,
                contentDescription = null,
                tint = dim,
                modifier = Modifier.size(12.dp),
            )
            Spacer(Modifier.size(4.dp))
            Text("Waiting to send…", style = small, color = dim)
        }
        io.github.steeb_k.commune.core.FfiSendState.PERMANENT_ERROR -> Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(top = 2.dp),
        ) {
            Icon(
                Icons.Outlined.ErrorOutline,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.error,
                modifier = Modifier.size(12.dp),
            )
            Spacer(Modifier.size(4.dp))
            Text(
                when (event.sendFailure) {
                    io.github.steeb_k.commune.core.FfiSendFailure.NOT_ALLOWED ->
                        "Not sent: no permission"
                    io.github.steeb_k.commune.core.FfiSendFailure.TOO_LARGE ->
                        "Not sent: too large"
                    io.github.steeb_k.commune.core.FfiSendFailure.UNTRUSTED ->
                        "Not sent: unverified sessions"
                    io.github.steeb_k.commune.core.FfiSendFailure.MISSING_FILE ->
                        "Not sent: the file is gone"
                    else -> "Not sent"
                },
                style = small,
                color = MaterialTheme.colorScheme.error,
            )
            Spacer(Modifier.size(8.dp))
            // It can be tried again, as on the desktop: trying
            // something the server will refuse again is harmless, and the
            // reason may have been fixed.
            Text(
                "Retry",
                style = small,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable { state.retrySends() }
                    .padding(horizontal = 4.dp, vertical = 2.dp),
            )
            Spacer(Modifier.size(4.dp))
            Text(
                "Discard",
                style = small,
                color = dim,
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable { state.discardEcho(event.uniqueId) }
                    .padding(horizontal = 4.dp, vertical = 2.dp),
            )
        }
        io.github.steeb_k.commune.core.FfiSendState.SENT -> {}
    }
}

/// An audio message played inside its bubble: play/pause, the waveform
/// the message carries — or a plain progress line when it carries none —
/// and how far in it is, out of how long it runs. A voice message is only
/// that; an audio file also says its name.
@Composable
private fun AudioBubblePlayer(
    state: CommuneState,
    event: FfiTimelineItem.Event,
    media: FfiEventKind.Media,
) {
    val uniqueId = event.uniqueId
    val context = androidx.compose.ui.platform.LocalContext.current
    var player by remember(uniqueId) {
        mutableStateOf<androidx.media3.exoplayer.ExoPlayer?>(null)
    }
    var playing by remember(uniqueId) { mutableStateOf(false) }
    var position by remember(uniqueId) { mutableStateOf(0f) }
    var elapsedMs by remember(uniqueId) { mutableStateOf(0L) }
    // What the player says the length is, once it knows; the event's own
    // word for it until then, and for good when the player never says.
    var playerDurationMs by remember(uniqueId) { mutableStateOf<Long?>(null) }
    var loading by remember(uniqueId) { mutableStateOf(false) }
    var failed by remember(uniqueId) { mutableStateOf(false) }

    // The player is this bubble's; it goes when the bubble does.
    androidx.compose.runtime.DisposableEffect(uniqueId) {
        onDispose {
            player?.release()
            player = null
        }
    }

    // While it plays, follow the position for the progress line.
    LaunchedEffect(playing) {
        while (playing) {
            player?.let { current ->
                val duration = current.duration
                if (duration > 0) playerDurationMs = duration
                elapsedMs = current.currentPosition.coerceAtLeast(0)
                position = if (duration > 0) {
                    (current.currentPosition.toFloat() / duration).coerceIn(0f, 1f)
                } else {
                    0f
                }
                if (!current.isPlaying && current.playbackState ==
                    androidx.media3.common.Player.STATE_ENDED
                ) {
                    playing = false
                    position = 0f
                    elapsedMs = 0
                    current.pause()
                    current.seekTo(0)
                }
            }
            kotlinx.coroutines.delay(100)
        }
    }

    val durationMs = media.durationMs?.toLong()?.takeIf { it > 0 } ?: playerDurationMs
    val toggle = {
        val existing = player
        if (existing != null) {
            if (existing.isPlaying) {
                existing.pause()
                playing = false
            } else {
                existing.play()
                playing = true
            }
        } else {
            // First press fetches the file, then starts it.
            loading = true
            failed = false
            state.fetchMediaPath(uniqueId) { fetched ->
                loading = false
                if (fetched == null) {
                    failed = true
                    return@fetchMediaPath
                }
                val created = androidx.media3.exoplayer.ExoPlayer.Builder(context).build()
                created.setMediaItem(
                    androidx.media3.common.MediaItem.fromUri(
                        android.net.Uri.fromFile(java.io.File(fetched))
                    )
                )
                created.prepare()
                created.play()
                player = created
                playing = true
            }
        }
    }

    Column(
        modifier = Modifier
            .padding(bottom = 4.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .padding(start = 4.dp, end = 12.dp, top = 4.dp, bottom = 4.dp),
    ) {
        if (!media.isVoice) {
            Text(
                media.filename?.takeIf { it.isNotBlank() } ?: "Audio",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp, top = 4.dp).widthIn(max = 220.dp),
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = toggle, enabled = !loading) {
                if (loading) {
                    androidx.compose.material3.CircularProgressIndicator(
                        strokeWidth = 2.dp,
                        modifier = Modifier.size(20.dp),
                    )
                } else {
                    Icon(
                        if (playing) {
                            androidx.compose.material.icons.Icons.Filled.Pause
                        } else {
                            androidx.compose.material.icons.Icons.Filled.PlayArrow
                        },
                        contentDescription = when {
                            playing -> "Pause"
                            media.isVoice -> "Play voice message"
                            else -> "Play"
                        },
                        tint = MaterialTheme.colorScheme.primary,
                    )
                }
            }
            if (media.waveform.size >= 2) {
                Waveform(
                    media.waveform,
                    played = position,
                    modifier = Modifier.width(140.dp).height(32.dp),
                )
            } else {
                androidx.compose.material3.LinearProgressIndicator(
                    progress = { position },
                    modifier = Modifier.width(140.dp),
                )
            }
            Spacer(Modifier.size(10.dp))
            val started = playing || elapsedMs > 0
            Text(
                when {
                    failed -> "Could not load"
                    durationMs == null ->
                        if (started) io.github.steeb_k.commune.MediaFiles.formatDuration(elapsedMs)
                        else if (media.isVoice) "Voice" else ""
                    started ->
                        io.github.steeb_k.commune.MediaFiles.formatDuration(elapsedMs) + " / " +
                            io.github.steeb_k.commune.MediaFiles.formatDuration(durationMs)
                    else -> io.github.steeb_k.commune.MediaFiles.formatDuration(durationMs)
                },
                style = MaterialTheme.typography.labelMedium,
                color = if (failed) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
                maxLines = 1,
                softWrap = false,
            )
        }
    }
}

/// The waveform of an audio message as bars, the part already played in
/// the accent color. At most forty bars are drawn however many samples the
/// message sent, each the loudest of the samples it stands for.
@Composable
private fun Waveform(samples: List<Float>, played: Float, modifier: Modifier) {
    val bars = remember(samples) {
        val count = minOf(40, samples.size)
        List(count) { bar ->
            val from = bar * samples.size / count
            val to = maxOf(from + 1, (bar + 1) * samples.size / count)
            samples.subList(from, minOf(to, samples.size)).max().coerceIn(0f, 1f)
        }
    }
    val playedColor = MaterialTheme.colorScheme.primary
    val restColor = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.45f)
    androidx.compose.foundation.Canvas(modifier = modifier) {
        val slot = size.width / bars.size
        val barWidth = (slot * 0.6f).coerceAtLeast(1f)
        bars.forEachIndexed { index, level ->
            val barHeight = (size.height * level).coerceAtLeast(barWidth)
            val x = index * slot + (slot - barWidth) / 2f
            drawRoundRect(
                color = if ((index + 0.5f) / bars.size <= played) playedColor else restColor,
                topLeft = androidx.compose.ui.geometry.Offset(x, (size.height - barHeight) / 2f),
                size = androidx.compose.ui.geometry.Size(barWidth, barHeight),
                cornerRadius = androidx.compose.ui.geometry.CornerRadius(barWidth / 2f),
            )
        }
    }
}

/// A call that happened here, and what became of it — the wording of
/// the application's call_row.
@Composable
private fun CallRow(
    event: FfiTimelineItem.Event,
    kind: FfiEventKind.Call,
    own: Boolean,
) {
    val name = event.senderDisplayName ?: localpart(event.sender)
    val text = when (kind.outcome) {
        io.github.steeb_k.commune.core.FfiCallOutcome.ANSWERED -> "Call ended."
        io.github.steeb_k.commune.core.FfiCallOutcome.DECLINED -> "Call declined."
        io.github.steeb_k.commune.core.FfiCallOutcome.MISSED,
        io.github.steeb_k.commune.core.FfiCallOutcome.RINGING ->
            if (own) "No answer." else "Missed call from $name."
        // A call from before this session was running: nothing here
        // knows how it ended, and inventing an answer is worse than
        // saying only what the invite says.
        null -> when {
            own && kind.hasVideo -> "Outgoing video call."
            own -> "Outgoing call."
            kind.hasVideo -> "Incoming video call from $name."
            else -> "Incoming call from $name."
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            if (kind.hasVideo) {
                androidx.compose.material.icons.Icons.Filled.Videocam
            } else {
                androidx.compose.material.icons.Icons.Filled.Call
            },
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.size(18.dp),
        )
        Spacer(Modifier.size(8.dp))
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/// The unread boundary: the date divider's shape in the accent color.
@Composable
internal fun NewMessagesDivider() {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        HorizontalDivider(
            modifier = Modifier.weight(1f),
            color = MaterialTheme.colorScheme.primary,
        )
        Text(
            "New messages",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(horizontal = 12.dp),
        )
        HorizontalDivider(
            modifier = Modifier.weight(1f),
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

@Composable
internal fun CenteredDivider(label: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        HorizontalDivider(modifier = Modifier.weight(1f))
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 12.dp),
        )
        HorizontalDivider(modifier = Modifier.weight(1f))
    }
}

/// Where the completed mentions of the given text are: each `@Name` whose
/// name is one of the given ones, longest first so that "Bob Fischer" is
/// not taken for "Bob", and which ends where a word ends.
internal fun mentionRanges(text: String, names: List<String>): List<IntRange> {
    if (names.isEmpty() || !text.contains('@')) return emptyList()
    val ranges = mutableListOf<IntRange>()
    var at = text.indexOf('@')
    while (at >= 0) {
        val name = names.firstOrNull { name ->
            text.startsWith(name, at + 1) &&
                text.getOrNull(at + 1 + name.length)?.isLetterOrDigit() != true
        }
        if (name != null && (at == 0 || !text[at - 1].isLetterOrDigit())) {
            ranges += at..(at + name.length)
            at = text.indexOf('@', at + name.length + 1)
        } else {
            at = text.indexOf('@', at + 1)
        }
    }
    return ranges
}

/// When the change from `old` to `new` is one character deleted from
/// inside a completed mention, the value with the whole mention gone;
/// null for every other change.
internal fun wholeMentionDelete(
    old: androidx.compose.ui.text.input.TextFieldValue,
    new: androidx.compose.ui.text.input.TextFieldValue,
    names: List<String>,
): androidx.compose.ui.text.input.TextFieldValue? {
    if (!old.selection.collapsed || !new.selection.collapsed) return null
    if (new.text.length != old.text.length - 1) return null
    val at = new.selection.start
    if (at > new.text.length) return null
    // The same text with the one character at `at` missing.
    if (!old.text.regionMatches(0, new.text, 0, at) ||
        !old.text.regionMatches(at + 1, new.text, at, new.text.length - at)
    ) {
        return null
    }
    val range = mentionRanges(old.text, names).firstOrNull { at in it } ?: return null
    return androidx.compose.ui.text.input.TextFieldValue(
        old.text.removeRange(range.first, range.last + 1),
        androidx.compose.ui.text.TextRange(range.first),
    )
}

/// The shortcodes typed from habit, which the emoji table's names do not
/// spell the same way.
private val EMOJI_ALIASES = mapOf(
    "smile" to "😄", "grin" to "😁", "laughing" to "😆", "joy" to "😂", "rofl" to "🤣",
    "sweat_smile" to "😅", "wink" to "😉", "blush" to "😊", "heart_eyes" to "😍",
    "kiss" to "😘", "thinking" to "🤔", "sunglasses" to "😎", "cry" to "😢", "sob" to "😭",
    "angry" to "😠", "scream" to "😱", "party" to "🥳", "shrug" to "🤷", "facepalm" to "🤦",
    "thumbsup" to "👍", "+1" to "👍", "thumbsdown" to "👎", "-1" to "👎", "ok_hand" to "👌",
    "clap" to "👏", "wave" to "👋", "pray" to "🙏", "muscle" to "💪", "eyes" to "👀",
    "heart" to "❤️", "broken_heart" to "💔", "fire" to "🔥", "tada" to "🎉", "rocket" to "🚀",
    "star" to "⭐", "sparkles" to "✨", "100" to "💯", "check" to "✅",
    "white_check_mark" to "✅", "x" to "❌", "warning" to "⚠️", "poop" to "💩",
)

/// An emoji's name the way a shortcode writes it.
private fun shortcodeOf(label: String): String =
    label.lowercase().replace(Regex("[^\\p{L}\\p{N}+]+"), "_").trim('_')

/// The emoji a whole shortcode names: a habitual one, or the exact name
/// of an emoji of the table.
internal fun emojiForShortcode(name: String, table: List<Emoji>): String? {
    val wanted = name.lowercase()
    EMOJI_ALIASES[wanted]?.let { return it }
    return table.firstOrNull { shortcodeOf(it.label) == wanted }?.emoji
}

/// Up to six emoji for a shortcode being typed, each with the name it is
/// offered under: the habitual shortcodes first, then names that start
/// with what was typed, then names with a word that does.
internal fun emojiCompletions(query: String, table: List<Emoji>): List<Pair<String, String>> {
    val wanted = query.lowercase()
    val found = LinkedHashMap<String, String>()
    for ((alias, emoji) in EMOJI_ALIASES) {
        if (alias.startsWith(wanted)) found.putIfAbsent(emoji, alias)
    }
    for (emoji in table) {
        if (found.size >= 6) break
        val code = shortcodeOf(emoji.label)
        if (code.startsWith(wanted)) found.putIfAbsent(emoji.emoji, code)
    }
    if (found.size < 6) {
        val term = wanted.replace('_', ' ').trim()
        val terms = EmojiData.tokenize(term)
        if (terms.isNotEmpty()) {
            for (emoji in table) {
                if (found.size >= 6) break
                if (EmojiData.matches(terms, emoji)) {
                    found.putIfAbsent(emoji.emoji, shortcodeOf(emoji.label))
                }
            }
        }
    }
    return found.entries.take(6).map { it.key to it.value }
}

/// The composer: attach and emoji at the start (placeholders until their
/// chunks), the entry, and the round send button — the GTK toolbar row.
@Composable
internal fun Composer(
    onSend: (String) -> Unit,
    onTyping: (Boolean) -> Unit,
    onAttach: (() -> Unit)? = null,
    // A photo from the system camera app, which comes back through the
    // same attachment dialog a picked file does.
    onTakePhoto: (() -> Unit)? = null,
    // Pictures and videos from the system photo picker, and a video from
    // the camera app; both land on the same attachment dialog.
    onPickMedia: (() -> Unit)? = null,
    onRecordVideo: (() -> Unit)? = null,
    onGif: (() -> Unit)? = null,
    onVoice: (() -> Unit)? = null,
    onLocation: (() -> Unit)? = null,
    // Opens the page a poll is written on.
    onPoll: (() -> Unit)? = null,
    // Scheduled messages, where the homeserver keeps them: the first is
    // handed what is written and says whether it can be scheduled, the
    // second is handed it again with the time that was picked, and the
    // third opens the list of what is waiting. `scheduledSent` turns true
    // when the words have gone, for the entry to be emptied.
    canSchedule: ((String) -> Boolean)? = null,
    onSchedule: ((String, Long) -> Unit)? = null,
    onScheduledList: (() -> Unit)? = null,
    scheduledSent: Boolean = false,
    onScheduledSentTaken: () -> Unit = {},
    members: List<io.github.steeb_k.commune.core.FfiMember> = emptyList(),
    emoticons: List<io.github.steeb_k.commune.core.FfiSticker> = emptyList(),
    // The room's saved draft, and where to keep it: the GTK composer
    // keeps one per room in the SDK's store, and so does this.
    loadDraft: (suspend () -> String?)? = null,
    saveDraft: (suspend (String) -> Unit)? = null,
    // The body of the message being edited, while one is: the GTK composer
    // puts it in the entry when the edit starts and empties the entry when
    // the edit ends, sent or abandoned.
    editBody: String? = null,
    // Text shared from another app, appended to whatever is being written
    // so it can be finished before it goes; taken once.
    prefill: String? = null,
    onPrefillTaken: () -> Unit = {},
    // Names the reply or the edit that was just armed, null when neither
    // is: a new one puts the cursor in the entry and raises the keyboard,
    // since arming either is the start of typing.
    focusRequest: Any? = null,
) {
    var draft by remember {
        mutableStateOf(androidx.compose.ui.text.input.TextFieldValue(""))
    }
    val focusRequester = remember { androidx.compose.ui.focus.FocusRequester() }
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    LaunchedEffect(scheduledSent) {
        if (scheduledSent) {
            draft = androidx.compose.ui.text.input.TextFieldValue("")
            onScheduledSentTaken()
        }
    }
    LaunchedEffect(focusRequest) {
        if (focusRequest == null) return@LaunchedEffect
        // Twice: at once, which is enough after a swipe, and again when the
        // action sheet has gone — it is a window of its own, the room's
        // window has no focus while it is leaving, and a keyboard asked for
        // by a window without focus does not come.
        repeat(2) { attempt ->
            if (attempt > 0) kotlinx.coroutines.delay(350)
            try {
                focusRequester.requestFocus()
            } catch (_: IllegalStateException) {
                // Not laid out yet; the second attempt is after it is.
            }
            keyboard?.show()
        }
    }
    var wasEditing by remember { mutableStateOf(false) }
    LaunchedEffect(editBody) {
        if (editBody != null) {
            draft = androidx.compose.ui.text.input.TextFieldValue(
                editBody,
                androidx.compose.ui.text.TextRange(editBody.length),
            )
            wasEditing = true
        } else if (wasEditing) {
            draft = androidx.compose.ui.text.input.TextFieldValue("")
            wasEditing = false
        }
    }
    var draftLoaded by remember { mutableStateOf(loadDraft == null) }
    LaunchedEffect(Unit) {
        val saved = loadDraft?.invoke()
        if (saved != null && draft.text.isEmpty()) {
            draft = androidx.compose.ui.text.input.TextFieldValue(
                saved,
                androidx.compose.ui.text.TextRange(saved.length),
            )
        }
        draftLoaded = true
    }
    // Shared text goes after the saved draft, once that is in, so a
    // half-written message is added to rather than replaced.
    LaunchedEffect(prefill, draftLoaded) {
        val extra = prefill ?: return@LaunchedEffect
        if (!draftLoaded) return@LaunchedEffect
        val current = draft.text
        val joined = if (current.isBlank()) extra else current.trimEnd() + "\n" + extra
        draft = androidx.compose.ui.text.input.TextFieldValue(
            joined,
            androidx.compose.ui.text.TextRange(joined.length),
        )
        onPrefillTaken()
    }
    LaunchedEffect(draft.text) {
        if (!draftLoaded) return@LaunchedEffect
        // A moment after typing stops, not every keystroke.
        kotlinx.coroutines.delay(800)
        try {
            saveDraft?.invoke(draft.text)
        } catch (_: Exception) {
        }
    }

    // The word being typed is the one the cursor is at the end of, which
    // is the end of the text only while nothing after it has been written.
    val cursor = draft.selection.end.coerceIn(0, draft.text.length)
    val currentWord = draft.text.substring(0, cursor)
        .substringAfterLast(' ').substringAfterLast('\n')
    // Put the given text where the word being typed is.
    val completeWord: (String) -> Unit = { replacement ->
        val start = cursor - currentWord.length
        val text = draft.text.substring(0, start) + replacement + draft.text.substring(cursor)
        draft = androidx.compose.ui.text.input.TextFieldValue(
            text,
            androidx.compose.ui.text.TextRange(start + replacement.length),
        )
    }

    // Mention completion: the word being typed, when it starts with @.
    val mentionQuery = currentWord.takeIf { it.startsWith("@") && it.length > 1 }?.drop(1)
    val matches = mentionQuery?.let { query ->
        members.filter { it.displayName.startsWith(query, ignoreCase = true) }.take(4)
    }.orEmpty()

    if (matches.isNotEmpty()) {
        Row(
            modifier = Modifier
                .horizontalScroll(androidx.compose.foundation.rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 2.dp),
        ) {
            for (member in matches) {
                Text(
                    member.displayName,
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier
                        .padding(end = 8.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { completeWord("@" + member.displayName + " ") }
                        .padding(horizontal = 10.dp, vertical = 4.dp),
                )
            }
        }
    }

    // Emoticon completion: `:shortcode` completes from the image packs.
    val emoticonQuery = currentWord
        .takeIf { it.startsWith(":") && it.length > 1 && !it.endsWith(":") }
        ?.drop(1)
    val emoticonMatches = emoticonQuery?.let { query ->
        emoticons.filter { it.shortcode.startsWith(query, ignoreCase = true) }.take(4)
    }.orEmpty()

    // …and from the emoji table the reaction chooser uses, by the same
    // `:name`. The table has names and keywords rather than shortcodes, so
    // a name is matched with its spaces written as underscores, and the
    // handful of shortcodes everybody types from habit are known by heart.
    val context = androidx.compose.ui.platform.LocalContext.current
    var emojiTable by remember { mutableStateOf<List<Emoji>>(emptyList()) }
    LaunchedEffect(currentWord.startsWith(":")) {
        if (currentWord.startsWith(":") && emojiTable.isEmpty()) {
            emojiTable = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                EmojiData.load(context)
            }
        }
    }
    val emojiMatches = remember(emoticonQuery, emojiTable) {
        emoticonQuery
            ?.takeIf { it.length >= 2 }
            ?.let { emojiCompletions(it, emojiTable) }
            .orEmpty()
    }
    // A shortcode typed whole, closing colon and all, becomes its emoji —
    // unless one of the account's own emoticons goes by that name, which
    // then stays as written for the send to turn into its picture.
    LaunchedEffect(currentWord, emojiTable) {
        if (currentWord.length < 3 || !currentWord.startsWith(":") ||
            !currentWord.endsWith(":")
        ) {
            return@LaunchedEffect
        }
        val name = currentWord.substring(1, currentWord.length - 1)
        if (emoticons.any { it.shortcode == name }) return@LaunchedEffect
        emojiForShortcode(name, emojiTable)?.let { completeWord(it) }
    }

    if (emoticonMatches.isNotEmpty() || emojiMatches.isNotEmpty()) {
        Row(
            modifier = Modifier
                .horizontalScroll(androidx.compose.foundation.rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 2.dp),
        ) {
            for (emoticon in emoticonMatches) {
                Text(
                    ":${emoticon.shortcode}:",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier
                        .padding(end = 8.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { completeWord(":" + emoticon.shortcode + ": ") }
                        .padding(horizontal = 10.dp, vertical = 4.dp),
                )
            }
            for ((emoji, name) in emojiMatches) {
                Text(
                    "$emoji  $name",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    modifier = Modifier
                        .padding(end = 8.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { completeWord(emoji) }
                        .padding(horizontal = 10.dp, vertical = 4.dp),
                )
            }
        }
    }

    // A completed mention is still the characters `@Name` in the entry —
    // that is what the send finds it by — but it is drawn as the pill it
    // will be, and a backspace into it takes the whole of it: half a
    // mention is not a mention, and was sent as plain text.
    val mentionNames = remember(members) {
        members.map { it.displayName }.filter { it.isNotBlank() }.distinct()
            .sortedByDescending { it.length }
    }
    val pillStyle = androidx.compose.ui.text.SpanStyle(
        color = MaterialTheme.colorScheme.primary,
        background = MaterialTheme.colorScheme.primary.copy(alpha = 0.16f),
        fontWeight = FontWeight.Medium,
    )
    val mentionPills = remember(mentionNames, pillStyle) {
        androidx.compose.ui.text.input.VisualTransformation { text ->
            val ranges = mentionRanges(text.text, mentionNames)
            androidx.compose.ui.text.input.TransformedText(
                if (ranges.isEmpty()) {
                    text
                } else {
                    androidx.compose.ui.text.buildAnnotatedString {
                        append(text)
                        for (range in ranges) addStyle(pillStyle, range.first, range.last + 1)
                    }
                },
                androidx.compose.ui.text.input.OffsetMapping.Identity,
            )
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        var attachMenuOpen by remember { mutableStateOf(false) }
        // When the menu last closed on a tap outside it. A popup that does
        // not take focus also does not swallow that tap: it goes on to
        // whatever is under it, and when that is this button, the menu
        // closed by the press would be opened again by the release. A press
        // on the button that lands within a moment of an outside dismissal
        // is read as "close the menu", which is what was meant.
        var attachMenuDismissedAt by remember { mutableStateOf(0L) }
        Box {
            IconButton(
                onClick = {
                    val justDismissed =
                        android.os.SystemClock.uptimeMillis() - attachMenuDismissedAt < 300
                    if (!justDismissed) attachMenuOpen = true
                },
                enabled = onAttach != null || onTakePhoto != null || onLocation != null ||
                    onPickMedia != null || onRecordVideo != null || onPoll != null ||
                    onSchedule != null,
            ) {
                Icon(
                    androidx.compose.ui.res.painterResource(
                        io.github.steeb_k.commune.R.drawable.ic_attachment_symbolic
                    ),
                    contentDescription = "Attach",
                )
            }
            // The menu does not take focus. A DropdownMenu is a popup window,
            // and a focusable one takes window focus from the activity when
            // it opens; the text field loses it, the keyboard closes, the
            // `imePadding()` on the room's column collapses, and the
            // composer drops to the bottom of the screen — taking the menu,
            // which hangs off the attach button, down with it, so it ends up
            // somewhere other than where the user just tapped. Left
            // unfocused, the keyboard stays up and the menu opens where the
            // button is. It still closes on a tap outside it and on choosing
            // an item. What it gives up is the back key, which a
            // non-focusable window never receives; with the keyboard up the
            // first back closes the keyboard anyway, and with it down the
            // back goes to the room, which leaves it and the menu together.
            androidx.compose.material3.DropdownMenu(
                expanded = attachMenuOpen,
                onDismissRequest = {
                    attachMenuOpen = false
                    attachMenuDismissedAt = android.os.SystemClock.uptimeMillis()
                },
                properties = androidx.compose.ui.window.PopupProperties(
                    focusable = false,
                    dismissOnClickOutside = true,
                ),
            ) {
                // What is reached for most first: the gallery, the camera,
                // and then everything else a file can be.
                val entries = listOf(
                    Triple("Photos and Videos", Icons.Outlined.PhotoLibrary, onPickMedia),
                    Triple("Take Photo", Icons.Outlined.PhotoCamera, onTakePhoto),
                    Triple("Record Video", Icons.Outlined.Videocam, onRecordVideo),
                    Triple("Attach File", Icons.Outlined.AttachFile, onAttach),
                    Triple("Share Location", Icons.Outlined.MyLocation, onLocation),
                    Triple("Poll", Icons.Outlined.Poll, onPoll),
                    Triple(
                        "Send Later",
                        Icons.Outlined.Schedule,
                        onSchedule?.let { schedule ->
                            {
                                val body = draft.text.trim()
                                if (canSchedule?.invoke(body) != false) {
                                    pickSendTime(context) { at -> schedule(body, at) }
                                }
                            }
                        },
                    ),
                    Triple("Scheduled Messages", Icons.Outlined.PendingActions, onScheduledList),
                )
                for ((label, icon, action) in entries) {
                    if (action == null) continue
                    androidx.compose.material3.DropdownMenuItem(
                        text = { Text(label) },
                        leadingIcon = { Icon(icon, contentDescription = null) },
                        onClick = {
                            attachMenuOpen = false
                            action()
                        },
                    )
                }
            }
        }
        // Emoji come from the keyboard on Android; the picker button is the
        // sticker/GIF one, as in the GTK message toolbar.
        IconButton(onClick = { onGif?.invoke() }, enabled = onGif != null) {
            Icon(
                androidx.compose.ui.res.painterResource(
                    io.github.steeb_k.commune.R.drawable.ic_sticker_symbolic
                ),
                contentDescription = "Stickers and GIFs",
            )
        }
        OutlinedTextField(
            value = draft,
            onValueChange = { changed ->
                val next = wholeMentionDelete(draft, changed, mentionNames) ?: changed
                draft = next
                onTyping(next.text.isNotBlank())
            },
            placeholder = { Text("Message") },
            modifier = Modifier.weight(1f).focusRequester(focusRequester),
            visualTransformation = mentionPills,
            maxLines = 5,
            shape = RoundedCornerShape(24.dp),
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                capitalization = androidx.compose.ui.text.input.KeyboardCapitalization.Sentences,
                autoCorrectEnabled = true,
            ),
        )
        Spacer(Modifier.size(6.dp))
        Box(
            modifier = Modifier
                .size(48.dp)
                .clip(CircleShape)
                .background(MaterialTheme.colorScheme.primary),
            contentAlignment = Alignment.Center,
        ) {
            if (draft.text.isBlank() && onVoice != null) {
                IconButton(onClick = { onVoice() }) {
                    Icon(
                        androidx.compose.material.icons.Icons.Filled.Mic,
                        contentDescription = "Record a voice message",
                        tint = MaterialTheme.colorScheme.onPrimary,
                    )
                }
            } else {
                IconButton(
                    onClick = {
                        val body = draft.text.trim()
                        if (body.isNotEmpty()) {
                            draft = androidx.compose.ui.text.input.TextFieldValue("")
                            onSend(body)
                        }
                    },
                ) {
                    Icon(
                        androidx.compose.ui.res.painterResource(
                            io.github.steeb_k.commune.R.drawable.ic_send_symbolic
                        ),
                        contentDescription = "Send",
                        tint = MaterialTheme.colorScheme.onPrimary,
                    )
                }
            }
        }
    }
}

/// While a voice message records: discard on the left, a live red dot
/// and elapsed time, send on the right.
@Composable
internal fun RecordingBar(state: CommuneState) {
    var elapsed by remember { mutableStateOf(0L) }
    LaunchedEffect(Unit) {
        while (true) {
            elapsed =
                (android.os.SystemClock.elapsedRealtime() - state.recordingStarted) / 1000
            kotlinx.coroutines.delay(250)
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { state.stopVoiceRecording(send = false) }) {
            Icon(Icons.Filled.Close, contentDescription = "Discard recording")
        }
        Box(
            modifier = Modifier
                .size(10.dp)
                .clip(CircleShape)
                .background(MaterialTheme.colorScheme.error),
        )
        Spacer(Modifier.size(8.dp))
        Text(
            "Recording…  %d:%02d".format(elapsed / 60, elapsed % 60),
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
        )
        Box(
            modifier = Modifier
                .size(48.dp)
                .clip(CircleShape)
                .background(MaterialTheme.colorScheme.primary),
            contentAlignment = Alignment.Center,
        ) {
            IconButton(onClick = { state.stopVoiceRecording(send = true) }) {
                Icon(
                    androidx.compose.ui.res.painterResource(
                        io.github.steeb_k.commune.R.drawable.ic_send_symbolic
                    ),
                    contentDescription = "Send voice message",
                    tint = MaterialTheme.colorScheme.onPrimary,
                )
            }
        }
    }
}
