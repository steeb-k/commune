// A thread: the room's bubble timeline focused on one root event, with its
// own composer — the GTK thread view's layout, opened as a full screen the
// way Android navigates rather than a side pane.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiRoom

@Composable
fun ThreadScreen(state: CommuneState, room: FfiRoom) {
    Column(modifier = Modifier.fillMaxSize().imePadding()) {
        ThreadHeader(room, onBack = { state.threadBack() })
        OfflineBanner(state)
        if (state.threadLoading && state.threadItems.isEmpty()) {
            // The thread is fetched when it is opened; until its first
            // page lands there is nothing to draw but that it is coming.
            LoadingFace(modifier = Modifier.weight(1f))
        } else if (state.threadFailed && state.threadItems.isEmpty()) {
            Box(modifier = Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                Text(
                    "Could not load this thread",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            Timeline(
                state,
                room,
                items = state.threadItems,
                modifier = Modifier.weight(1f),
                loadingOlder = state.paginatingThread,
                canLoadOlder = !state.threadExhausted,
                onLoadOlder = { state.paginateThread() },
                jumps = true,
                // Read to its newest reply: the thread's own receipt goes
                // out. The room's does not cover a thread.
                onReadToEnd = { state.threadReadToEnd() },
            )
        }
        // An edit armed from the sheet below is shown over the composer
        // and sent as an edit; anything else written here is a reply in
        // the thread. A reply armed in the room before the thread was
        // opened is the room's, and is not shown here.
        SendsBlockedBar(state)
        if (state.editing != null && state.canSendMessages) ComposerActionBar(state)
        // Everything the room's composer sends, sent from here as a reply
        // in the thread: `CommuneState` asks which thread is open when the
        // send is confirmed. Completion is the room's, since the members
        // and the emoticons are. No draft is kept: the room's draft is
        // one text per room, and a thread has none of its own here yet.
        if (!state.canSendMessages) {
            NoSendPermission()
        } else if (state.recordingVoice) {
            RecordingBar(state)
        } else {
            Composer(
                onSend = {
                    if (state.editing != null) {
                        state.sendFromComposer(it)
                    } else {
                        state.sendInThread(it)
                    }
                },
                onTyping = { state.setTyping(it) },
                onAttach = state.pickAttachment,
                onTakePhoto = state.takePhoto,
                onPickMedia = state.pickVisualMedia,
                onRecordVideo = state.recordVideo,
                onGif = { state.openGifPicker() },
                onVoice = { state.startVoiceRecording() },
                onLocation = { state.shareLocation() },
                onPoll = { state.openPollComposer() },
                members = state.composerMembers,
                emoticons = state.composerEmoticons,
                editBody = state.editText,
                focusRequest = state.editing?.uniqueId,
            )
        }
    }

    // The long-press sheet, which this screen never composed: a long press
    // armed it and nothing showed until the way back to the room, where it
    // opened over the wrong list.
    EventActionSheet(state, SheetPlace.Thread)
    ReactionChooserSheet(state)
    EventSourceDialog(state)
    AttachmentPreviewDialog(state)
    LocationPreviewDialog(state)
    PollCreatePage(state)
    if (state.gifPickerOpen) {
        GifPickerSheet(state)
    }
}

@Composable
private fun ThreadHeader(room: FfiRoom, onBack: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onBack) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
        }
        Column(modifier = Modifier.weight(1f)) {
            Text("Thread", style = MaterialTheme.typography.titleMedium, maxLines = 1)
            Text(
                roomName(room),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
        Spacer(Modifier.size(8.dp))
    }
}
