// Handing a fetched media file to another application: to open it, or to
// share it.
//
// The media cache names its files after the request that fetched them —
// no file name, no extension — and another process cannot read a path
// inside this application anyway. So the file is given its own name back
// under `cache/shared/`, as a hard link where the file system allows one
// and a copy where it does not, and offered as a content URI through the
// FileProvider the manifest already has, with a read grant for whoever
// receives the intent. See doc/android-room-screen.md.
package io.github.steeb_k.commune

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File

object MediaFiles {
    private const val TAG = "MediaFiles"

    /// How long a file offered to another application is kept. The
    /// receiver may read it long after the intent was sent, so nothing is
    /// removed on the way out; what is older than this is removed the next
    /// time something is offered.
    private const val KEEP_MS = 24 * 60 * 60 * 1000L

    /// The MIME type the given file name's extension stands for, if the
    /// system knows it.
    fun mimeOf(name: String): String? {
        val extension = name.substringAfterLast('.', "").lowercase()
        if (extension.isEmpty()) return null
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
    }

    /// A content URI another application can read the file at `path`
    /// through, under the given name. Null when the file is not there or
    /// could not be put where the provider serves from. Not for the main
    /// thread: it may copy the file.
    fun offer(context: Context, path: String, name: String): Uri? = try {
        val source = File(path)
        if (!source.isFile) {
            null
        } else {
            val root = File(context.cacheDir, "shared")
            val now = System.currentTimeMillis()
            root.listFiles()?.forEach { old ->
                if (now - old.lastModified() > KEEP_MS) old.deleteRecursively()
            }

            // A directory per file, so that two files of one name do not
            // meet and the name the receiver sees is the file's own.
            val directory = File(root, source.name.takeLast(48))
            directory.deleteRecursively()
            directory.mkdirs()
            directory.setLastModified(now)
            val target = File(directory, safeName(name))
            try {
                java.nio.file.Files.createLink(target.toPath(), source.toPath())
            } catch (_: Exception) {
                source.copyTo(target, overwrite = true)
            }
            FileProvider.getUriForFile(context, "${context.packageName}.updates", target)
        }
    } catch (e: Exception) {
        Log.w(TAG, "Could not offer the file", e)
        null
    }

    /// Open the file in whatever the system has for it. Returns what to
    /// tell the person when that did not happen, null when it did.
    fun view(context: Context, path: String, name: String, mime: String?): String? {
        val uri = offer(context, path, name) ?: return "Could not open the file"
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, mime ?: mimeOf(name) ?: "application/octet-stream")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return try {
            context.startActivity(intent)
            null
        } catch (_: ActivityNotFoundException) {
            "No app on this device opens this kind of file"
        } catch (e: Exception) {
            Log.w(TAG, "Could not open the file", e)
            "Could not open the file"
        }
    }

    /// Put the file in front of the system share sheet. Returns what to
    /// tell the person when that did not happen, null when it did.
    fun share(context: Context, path: String, name: String, mime: String?): String? {
        val uri = offer(context, path, name) ?: return "Could not share the file"
        val send = Intent(Intent.ACTION_SEND)
            .setType(mime ?: mimeOf(name) ?: "application/octet-stream")
            .putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        // The sheet draws its preview from the clip data, and the grant
        // travels with it.
        send.clipData = ClipData.newRawUri(name, uri)
        val chooser = Intent.createChooser(send, null)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return try {
            context.startActivity(chooser)
            null
        } catch (e: Exception) {
            Log.w(TAG, "Could not share the file", e)
            "Could not share the file"
        }
    }

    /// The name as a single path segment, whatever the sender called it.
    private fun safeName(name: String): String {
        val cleaned = name
            .map { if (it == '/' || it == '\\' || it.code < 0x20) '_' else it }
            .joinToString("")
            .trim()
            .trimStart('.')
            .takeLast(120)
        return cleaned.ifBlank { "commune-media" }
    }

    /// A size in bytes as a person reads it.
    fun formatSize(bytes: Long): String = when {
        bytes >= 1024L * 1024 * 1024 -> "%.1f GB".format(bytes / (1024.0 * 1024.0 * 1024.0))
        bytes >= 1024 * 1024 -> "%.1f MB".format(bytes / (1024.0 * 1024.0))
        bytes >= 1024 -> "%.0f KB".format(bytes / 1024.0)
        else -> "$bytes B"
    }

    /// How far a download has got, as "12.3 of 23.9 MB": both numbers in
    /// the unit the total reads best in, so the first is not a row of
    /// changing units on its way up.
    fun formatProgress(received: Long, total: Long): String {
        val (unit, name, digits) = when {
            total >= 1024L * 1024 * 1024 -> Triple(1024.0 * 1024.0 * 1024.0, "GB", 1)
            total >= 1024 * 1024 -> Triple(1024.0 * 1024.0, "MB", 1)
            total >= 1024 -> Triple(1024.0, "KB", 0)
            else -> Triple(1.0, "B", 0)
        }
        val format = "%.${digits}f"
        return "${format.format(received / unit)} of ${format.format(total / unit)} $name"
    }

    /// The share of a download that has arrived, from 0 to 1, or `null`
    /// when there is no total to measure it against.
    fun progressFraction(received: Long, total: Long?): Float? =
        if (total == null || total <= 0) {
            null
        } else {
            (received.toDouble() / total).coerceIn(0.0, 1.0).toFloat()
        }

    /// A duration in milliseconds as a clock reads it: 0:07, 3:25, 1:02:03.
    fun formatDuration(millis: Long): String {
        val seconds = (millis + 500) / 1000
        val hours = seconds / 3600
        val minutes = (seconds % 3600) / 60
        val rest = seconds % 60
        return if (hours > 0) {
            "%d:%02d:%02d".format(hours, minutes, rest)
        } else {
            "%d:%02d".format(minutes, rest)
        }
    }
}
