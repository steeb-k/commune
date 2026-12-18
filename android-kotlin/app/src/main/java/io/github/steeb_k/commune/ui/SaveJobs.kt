// The rows that show a save of a whole room: where it stands, and the
// buttons to pause, resume and drop it. Drawn on the history page the
// save was asked from and, for every job, in Account Settings.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.MediaSaveJobs
import io.github.steeb_k.commune.core.FfiHistoryKind

/// One job. `showRoom` names the room in the title, for the list in the
/// settings; on the room's own history page the kind is enough.
@Composable
fun SaveJobRow(jobs: MediaSaveJobs, job: MediaSaveJobs.Job, showRoom: Boolean) {
    val kind = when (job.kind) {
        FfiHistoryKind.MEDIA -> "pictures and videos"
        FfiHistoryKind.FILE -> "files"
        FfiHistoryKind.AUDIO -> "audio"
    }
    val done = job.phase == MediaSaveJobs.Phase.DONE

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                when {
                    showRoom -> "${job.roomName} · $kind"
                    done -> "Saved all $kind"
                    else -> "Saving all $kind"
                },
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
                maxLines = 1,
            )
            Text(
                jobs.status(job),
                style = MaterialTheme.typography.bodySmall,
                color = if (job.error != null) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
            if (!done) {
                Spacer(Modifier.size(4.dp))
                when {
                    job.phase == MediaSaveJobs.Phase.SAVING && job.total > 0 ->
                        LinearProgressIndicator(
                            progress = { job.done.toFloat() / job.total },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    // Listing has no fraction; a paused bar stands still.
                    job.paused -> LinearProgressIndicator(
                        progress = { 0f },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    else -> LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }
        }
        if (!done) {
            if (job.paused) {
                IconButton(onClick = { jobs.resume(job.id) }) {
                    Icon(Icons.Filled.PlayArrow, contentDescription = "Resume saving")
                }
            } else {
                IconButton(onClick = { jobs.pause(job.id) }) {
                    Icon(Icons.Filled.Pause, contentDescription = "Pause saving")
                }
            }
        }
        IconButton(onClick = { jobs.cancel(job.id) }) {
            Icon(
                Icons.Filled.Close,
                contentDescription = if (done) "Dismiss" else "Cancel saving",
            )
        }
    }
}
