// Where saved media goes, and the saving of new media on its own.
//
// Two things live here. The first is the destination: Downloads through
// MediaStore unless the person picked a folder, in which case files are
// written into it — through MediaStore too where it serves that folder,
// and through the Storage Access Framework otherwise — with the grant
// persisted so it survives a restart. Every save in the app — one file
// from a message, a selection or a whole room from the history pages —
// goes through `save()`.
//
// The second is saving pictures and videos as they arrive, per room or
// for every room. It does not listen for events: the process is not
// always there to hear them, and a push wakes it for moments at a time.
// Instead each room keeps the latest activity it has dealt with, and a
// room-list update that shows newer activity asks the core for the media
// sent since — so whatever arrived while the app was away is picked up
// the next time it runs, and nothing depends on having been awake.
//
// A saved file is dated with its message: `save()` takes the time the
// event was sent and puts it on the file, so that a gallery sorts a
// two-year-old picture two years back and not at the day it was fetched.
// How far that reaches on each kind of destination is at `dateFile`.
//
// An Android-first addition with no counterpart in the GTK app; see
// doc/media-saving.md.
package io.github.steeb_k.commune

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiHistoryKind
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.setSavedFileTime
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking

private const val TAG = "MediaSaver"

/// Android's own storage provider: the one behind every folder on the
/// device's storage and its cards that the folder picker offers.
private const val EXTERNAL_STORAGE_AUTHORITY = "com.android.externalstorage.documents"

/// How far behind the activity already dealt with a sweep still looks.
/// An event carries the time its sender's server gave it, so one that was
/// slow to federate lands with a timestamp older than what was seen; the
/// record of saved events keeps the overlap from saving anything twice.
private const val SLACK_MS = 10 * 60 * 1000L

/// How long a room waits after a sweep that could not finish.
private const val RETRY_MS = 5 * 60 * 1000L

/// How old a file that will not download has to be before it stops
/// holding the room's sweep back.
private const val GIVE_UP_MS = 24 * 60 * 60 * 1000L

/// `app` is the core, asked for when it is needed: this is built before
/// the core is.
class MediaSaver(private val context: Context, private val app: () -> CoreApp) {
    /// What one room says about saving its new media.
    enum class RoomMode { DEFAULT, ALWAYS, NEVER }

    private val prefs = context.getSharedPreferences("media_save", Context.MODE_PRIVATE)

    /// The tree URI of the chosen folder, or null for Downloads.
    var folder by mutableStateOf(prefs.getString("folder", null))
        private set

    /// Whether the last write to the chosen folder failed and the file
    /// went to Downloads instead — a folder that was deleted, or a grant
    /// the system took back.
    var folderFailed by mutableStateOf(false)
        private set

    /// Whether new media is saved in every room that does not say
    /// otherwise.
    var autoAll by mutableStateOf(prefs.getBoolean("auto_all", false))
        private set

    /// Whether saving on its own waits for an unmetered connection.
    var wifiOnly by mutableStateOf(prefs.getBoolean("wifi_only", true))
        private set

    /// The rooms that say something other than the default.
    val roomModes = mutableStateMapOf<String, RoomMode>()

    init {
        for ((key, value) in prefs.all) {
            if (!key.startsWith("room:")) continue
            val mode = when (value) {
                "always" -> RoomMode.ALWAYS
                "never" -> RoomMode.NEVER
                else -> continue
            }
            roomModes[key.removePrefix("room:")] = mode
        }
    }

    /// The name the destination goes by in the interface.
    val folderLabel: String
        get() {
            val tree = folder ?: return "Downloads"
            return try {
                // "primary:Pictures/Chat" names the folder well enough;
                // the part before the colon is the volume.
                DocumentsContract.getTreeDocumentId(Uri.parse(tree))
                    .substringAfter(':')
                    .ifBlank { "the chosen folder" }
            } catch (_: Exception) {
                "the chosen folder"
            }
        }

    /// Save into the given folder from now on, or into Downloads with
    /// null. Takes the grant the folder picker returned and lets go of
    /// the previous one.
    fun setFolder(uri: Uri?) {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or
            Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        val resolver = context.contentResolver
        if (uri != null) {
            try {
                resolver.takePersistableUriPermission(uri, flags)
            } catch (e: Exception) {
                Log.w(TAG, "The folder grant could not be kept", e)
                return
            }
        }
        folder?.let { previous ->
            if (previous != uri?.toString()) {
                try {
                    resolver.releasePersistableUriPermission(Uri.parse(previous), flags)
                } catch (_: Exception) {
                }
            }
        }
        val changed = folder != uri?.toString()
        folder = uri?.toString()
        folderFailed = false
        prefs.edit().putString("folder", folder).apply()
        // What was saved is a fact about the old folder, not this one —
        // and stays one: each folder has its own record, taken up again
        // when the folder is.
        if (changed) loadSaved()
    }

    fun changeAutoAll(enabled: Boolean) {
        autoAll = enabled
        prefs.edit()
            .putBoolean("auto_all", enabled)
            .putLong("auto_since", System.currentTimeMillis())
            .apply()
    }

    fun changeWifiOnly(enabled: Boolean) {
        wifiOnly = enabled
        prefs.edit().putBoolean("wifi_only", enabled).apply()
    }

    fun roomMode(roomId: String): RoomMode = roomModes[roomId] ?: RoomMode.DEFAULT

    fun setRoomMode(roomId: String, mode: RoomMode) {
        val edit = prefs.edit()
        when (mode) {
            RoomMode.DEFAULT -> {
                roomModes.remove(roomId)
                edit.remove("room:$roomId")
            }
            RoomMode.ALWAYS -> {
                roomModes[roomId] = mode
                edit.putString("room:$roomId", "always")
                // Only what arrives from here on; the history pages save
                // what is already there.
                edit.putLong("since:$roomId", System.currentTimeMillis())
            }
            RoomMode.NEVER -> {
                roomModes[roomId] = mode
                edit.putString("room:$roomId", "never")
            }
        }
        edit.apply()
    }

    /// Whether new media in the given room is saved on its own.
    fun isAuto(roomId: String): Boolean = when (roomMode(roomId)) {
        RoomMode.ALWAYS -> true
        RoomMode.NEVER -> false
        RoomMode.DEFAULT -> autoAll
    }

    // The destination.

    /// Copy one fetched file into the destination. When an event ID is
    /// given, the event is recorded as saved.
    ///
    /// `timestamp` is when the message was sent, in milliseconds since
    /// the Unix epoch, and is the date the file is given. Zero, or a time
    /// in the future, leaves the file dated now.
    fun save(
        path: String,
        name: String,
        mime: String?,
        eventId: String? = null,
        timestamp: Long = 0L,
    ): Boolean {
        // A path is a claim, not a file: the system trims the cache
        // directory when it wants the room. Nothing is created in the
        // destination for a source that is not there.
        if (!File(path).isFile) {
            Log.w(TAG, "Nothing to save at $path")
            return false
        }
        val tree = folder
        var saved = false
        if (tree != null) {
            saved = saveToTree(Uri.parse(tree), path, name, mime, timestamp)
            if (folderFailed != !saved) folderFailed = !saved
        }
        if (!saved) saved = saveToDownloads(path, name, mime, timestamp)
        if (saved && eventId != null) recordSaved(eventId)
        return saved
    }

    /// Write into the chosen folder.
    ///
    /// Two routes, and the first is there for the date. A document made
    /// through the Storage Access Framework belongs to the system's
    /// storage provider and not to this application, and the system lets
    /// only a file's owner change its times: every way of dating such a
    /// document was tried and refused (see `doc/media-saving.md`). So a
    /// folder that MediaStore also serves — one on the device's own
    /// storage under Pictures, DCIM, Movies, Music, Documents, Download
    /// and their kin, which is nearly every folder anybody picks — is
    /// written through MediaStore, into the same directory. The file is
    /// then ours, and is dated as one in Downloads is.
    ///
    /// Anything else — a card, a cloud provider, a folder at the top of
    /// the storage, a PDF into Pictures — goes through the framework as
    /// before, and is dated only if its provider allows it.
    private fun saveToTree(
        tree: Uri,
        path: String,
        name: String,
        mime: String?,
        timestamp: Long,
    ): Boolean {
        val relative = collectionPathOf(tree)
        if (relative != null && saveToCollectionFolder(relative, path, name, mime, timestamp)) {
            return true
        }
        return saveToDocumentTree(tree, path, name, mime, timestamp)
    }

    /// The chosen folder as a path MediaStore understands — "Pictures/Chat/"
    /// — or null when it is not on the device's own shared storage, or the
    /// grant for it is gone: a folder the person took back is not written
    /// to by another door.
    private fun collectionPathOf(tree: Uri): String? {
        if (tree.authority != EXTERNAL_STORAGE_AUTHORITY) return null
        val id = try {
            DocumentsContract.getTreeDocumentId(tree)
        } catch (_: Exception) {
            return null
        }
        if (!id.startsWith("primary:")) return null
        val relative = id.removePrefix("primary:").trim('/')
        // The top of the storage is nobody's collection.
        if (relative.isEmpty()) return null
        val granted = context.contentResolver.persistedUriPermissions.any {
            it.uri == tree && it.isWritePermission
        }
        return if (granted) "$relative/" else null
    }

    /// Insert into the chosen folder through MediaStore: the collection
    /// of the file's kind first, then the one for files of any kind.
    /// MediaStore decides which directories each takes and refuses the
    /// rest before anything is created — a picture goes into Pictures or
    /// DCIM and not into Documents — so a refusal costs nothing and the
    /// caller goes on to the framework.
    private fun saveToCollectionFolder(
        relative: String,
        path: String,
        name: String,
        mime: String?,
        timestamp: Long,
    ): Boolean {
        val type = mime ?: MediaFiles.mimeOf(name)
        val volume = MediaStore.VOLUME_EXTERNAL_PRIMARY
        val typed = when {
            type == null -> null
            type.startsWith("image/") -> MediaStore.Images.Media.getContentUri(volume)
            type.startsWith("video/") -> MediaStore.Video.Media.getContentUri(volume)
            type.startsWith("audio/") -> MediaStore.Audio.Media.getContentUri(volume)
            else -> null
        }
        for (collection in listOfNotNull(typed, MediaStore.Files.getContentUri(volume))) {
            if (saveToCollection(collection, relative, path, name, mime, timestamp, quiet = true)) {
                return true
            }
        }
        return false
    }

    private fun saveToDocumentTree(
        tree: Uri,
        path: String,
        name: String,
        mime: String?,
        timestamp: Long,
    ): Boolean {
        val resolver = context.contentResolver
        var document: Uri? = null
        return try {
            val directory = DocumentsContract.buildDocumentUriUsingTree(
                tree,
                DocumentsContract.getTreeDocumentId(tree),
            )
            // The provider picks another name when this one is taken.
            document = DocumentsContract.createDocument(
                resolver,
                directory,
                mime ?: "application/octet-stream",
                name.ifBlank { "commune-media" },
            )
            if (document == null) {
                false
            } else {
                resolver.openOutputStream(document)!!.use { out ->
                    File(path).inputStream().use { it.copyTo(out) }
                }
                if (usableFileTime(timestamp) && !dateDocument(document, timestamp)) {
                    Log.i(TAG, "Saved $name to the chosen folder; its provider keeps today's date")
                }
                true
            }
        } catch (e: Exception) {
            Log.w(TAG, "Could not write to the chosen folder", e)
            // Not an empty or half-written file left where the whole one
            // was meant to be.
            document?.let {
                try {
                    DocumentsContract.deleteDocument(resolver, it)
                } catch (_: Exception) {
                }
            }
            false
        }
    }

    /// Date a document that was just written, after the write is closed
    /// so that nothing still to be flushed moves the date again. Returns
    /// whether it took.
    ///
    /// The Storage Access Framework has no way to say when a document was
    /// last changed, so all there is to try is a descriptor. Android's own
    /// storage provider refuses it for the device's storage, on the
    /// descriptor the bytes were written through as on one opened
    /// afterwards, and by the file's path as well: the document is the
    /// provider's file and not this application's. That is known, so it is
    /// not tried — each try is an error line from the system in the log.
    /// Any other provider, and a card, is asked.
    private fun dateDocument(document: Uri, timestamp: Long): Boolean {
        val ownStorage = document.authority == EXTERNAL_STORAGE_AUTHORITY &&
            try {
                DocumentsContract.getDocumentId(document).startsWith("primary:")
            } catch (_: Exception) {
                false
            }
        return !ownStorage && dateFile(document, timestamp)
    }

    /// Copy one file into MediaStore's Downloads collection — the
    /// scoped-storage way, no permission needed on our minSdk. Public
    /// because the room-key export always goes there, whatever folder
    /// media is saved to.
    ///
    /// A row is inserted pending, written, and only then published. A
    /// failure anywhere after the insert deletes the row again: left
    /// alone it stays in Downloads as an empty `.pending-…` file, which is
    /// what a selection saved from a trimmed cache left behind, one per
    /// picture, with nothing said.
    ///
    /// The file is dated while the row is still pending: publishing is
    /// what makes MediaStore read the file, and what it reads then is
    /// what a gallery sorts by.
    fun saveToDownloads(
        path: String,
        name: String,
        mime: String?,
        timestamp: Long = 0L,
    ): Boolean = saveToCollection(
        MediaStore.Downloads.EXTERNAL_CONTENT_URI,
        null,
        path,
        name,
        mime,
        timestamp,
    )

    /// The same into any MediaStore collection, under `relative` when one
    /// is given ("Pictures/Chat/") and in the collection's own directory
    /// otherwise. `quiet` is for an insert that is an attempt, with
    /// another way to follow: its refusal is not worth a warning.
    private fun saveToCollection(
        collection: Uri,
        relative: String?,
        path: String,
        name: String,
        mime: String?,
        timestamp: Long,
        quiet: Boolean = false,
    ): Boolean {
        val source = File(path)
        if (!source.isFile) {
            Log.w(TAG, "Nothing to save at $path")
            return false
        }
        val resolver = context.contentResolver
        var uri: Uri? = null
        return try {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name.ifBlank { "commune-media" })
                mime?.let { put(MediaStore.MediaColumns.MIME_TYPE, it) }
                relative?.let { put(MediaStore.MediaColumns.RELATIVE_PATH, it) }
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            uri = resolver.insert(collection, values)
            if (uri == null) {
                if (!quiet) Log.w(TAG, "MediaStore would not take $name")
                false
            } else {
                resolver.openOutputStream(uri)!!.use { out ->
                    source.inputStream().use { it.copyTo(out) }
                }
                // By the path first: it is the one that works, and the
                // descriptor of a row of ours is refused on every Android
                // this has run on.
                if (usableFileTime(timestamp) &&
                    !datePendingFile(uri, timestamp) &&
                    !dateFile(uri, timestamp)
                ) {
                    Log.w(TAG, "Could not date $name; it keeps today's date")
                }
                dateRow(uri, mime ?: MediaFiles.mimeOf(name), timestamp)
                values.clear()
                values.put(MediaStore.MediaColumns.IS_PENDING, 0)
                resolver.update(uri, values, null, null)
                true
            }
        } catch (e: Exception) {
            if (quiet) {
                Log.d(TAG, "MediaStore would not take $name under $relative: ${e.message}")
            } else {
                Log.w(TAG, "Could not save $name to ${relative ?: "Downloads"}", e)
            }
            uri?.let {
                try {
                    resolver.delete(it, null, null)
                } catch (_: Exception) {
                }
            }
            false
        }
    }

    // The date of a saved file.

    /// Give the file behind the given content URI the time its message
    /// was sent as its modification time. Returns whether it took.
    ///
    /// Android offers nothing for this — not `DocumentsContract`, not
    /// `MediaStore`, and `android.system.Os` leaves `futimens` out — so
    /// the file is opened and the core sets the time on the descriptor.
    /// Whether that is allowed is up to whoever serves the URI: a provider
    /// that hands out a descriptor on a file the application may not
    /// change the times of refuses, and the file stays dated now. Nothing
    /// fails for it.
    private fun dateFile(uri: Uri, timestamp: Long): Boolean {
        if (!usableFileTime(timestamp)) return false
        return try {
            // "rw" and not "w": some providers truncate for "w".
            context.contentResolver.openFileDescriptor(uri, "rw")?.use { descriptor ->
                setSavedFileTime(descriptor.fd, timestamp.toULong())
            } ?: false
        } catch (e: Exception) {
            Log.d(TAG, "Could not date $uri through its descriptor", e)
            false
        }
    }

    /// The same for a MediaStore row of ours, by the path of its file: on
    /// Android 11 and later an application may reach the files it put
    /// into a shared collection by their paths. On Android 10 it may not,
    /// and this does nothing.
    private fun datePendingFile(uri: Uri, timestamp: Long): Boolean {
        if (!usableFileTime(timestamp)) return false
        return try {
            val path = context.contentResolver
                .query(uri, arrayOf(MediaStore.MediaColumns.DATA), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
            path != null && File(path).setLastModified(timestamp)
        } catch (e: Exception) {
            Log.d(TAG, "Could not date $uri through its path", e)
            false
        }
    }

    /// Say the date in the MediaStore row as well: when a picture or a
    /// video was taken, and when the file was changed. Each on its own
    /// and neither required — MediaStore owns both columns and reads them
    /// from the file again when the row is published, so this only
    /// matters where the file itself could not be dated.
    private fun dateRow(uri: Uri, mime: String?, timestamp: Long) {
        if (!usableFileTime(timestamp)) return
        val resolver = context.contentResolver
        if (mime != null && (mime.startsWith("image/") || mime.startsWith("video/"))) {
            try {
                val taken = ContentValues().apply {
                    put(MediaStore.MediaColumns.DATE_TAKEN, timestamp)
                }
                resolver.update(uri, taken, null, null)
            } catch (e: Exception) {
                Log.d(TAG, "MediaStore would not take a date taken", e)
            }
        }
        try {
            // Seconds, unlike the one above.
            val modified = ContentValues().apply {
                put(MediaStore.MediaColumns.DATE_MODIFIED, timestamp / 1000)
            }
            resolver.update(uri, modified, null, null)
        } catch (e: Exception) {
            Log.d(TAG, "MediaStore would not take a date modified", e)
        }
    }

    // The record of what was saved, by event: what keeps a sweep's
    // overlap and a second "save all" from writing a file twice. One ID
    // per line, appended as files land.
    //
    // One record for each folder, since it is a fact about a folder.
    // Changing the folder used to empty the only record there was, so
    // that changing it and changing it back — Reset, after a look at the
    // picker — made the next "save all" write everything again beside
    // itself as "name (1)", under a dialog saying that what was already
    // saved is skipped. Downloads keeps the file name the single record
    // had, so what an earlier build recorded is still known.

    private fun savedFileFor(folder: String?): File {
        if (folder == null) return File(context.filesDir, "saved-media.txt")
        val digest = java.security.MessageDigest.getInstance("SHA-256")
            .digest(folder.toByteArray())
            .take(8)
            .joinToString("") { "%02x".format(it) }
        return File(context.filesDir, "saved-media-$digest.txt")
    }

    private fun readSaved(file: File): MutableSet<String> {
        val ids = ConcurrentHashMap.newKeySet<String>()
        try {
            if (file.exists()) file.forEachLine { if (it.isNotBlank()) ids.add(it) }
        } catch (_: Exception) {
        }
        return ids
    }

    @Volatile
    private var savedFile = savedFileFor(folder)

    @Volatile
    private var savedIds: MutableSet<String>? = null

    /// The record of the folder in use, read when it is first asked for.
    @Synchronized
    private fun saved(): MutableSet<String> =
        savedIds ?: readSaved(savedFile).also { savedIds = it }

    fun wasSaved(eventId: String): Boolean = eventId in saved()

    @Synchronized
    private fun recordSaved(eventId: String) {
        if (!saved().add(eventId)) return
        try {
            savedFile.appendText(eventId + "\n")
        } catch (_: Exception) {
        }
    }

    /// Take up the record of the folder that is now in use.
    @Synchronized
    private fun loadSaved() {
        savedFile = savedFileFor(folder)
        savedIds = null
    }

    // Saving new media on its own.

    /// The rooms waiting for a sweep, with the activity that asked.
    private val pending = LinkedHashMap<String, Long>()
    private var working = false

    /// When a room that could not finish may be tried again.
    private val retryAt = ConcurrentHashMap<String, Long>()

    /// Look for rooms with activity that has not been dealt with. Called
    /// with every room-list update.
    fun onRooms(rooms: List<FfiRoom>) {
        if (!autoAll && roomModes.none { it.value == RoomMode.ALWAYS }) return

        val now = System.currentTimeMillis()
        synchronized(pending) {
            for (room in rooms) {
                if (room.category !in JOINED || !isAuto(room.roomId)) continue
                val activity = room.latestActivity.toLong()
                if (activity <= seen(room.roomId)) continue
                if ((retryAt[room.roomId] ?: 0L) > now) continue
                pending[room.roomId] = activity
            }
            if (pending.isEmpty() || working) return
            working = true
        }
        thread(name = "media-saver") { drain() }
    }

    private fun drain() {
        while (true) {
            val (roomId, activity) = synchronized(pending) {
                val next = pending.entries.firstOrNull()
                if (next == null) {
                    working = false
                    return
                }
                pending.remove(next.key)
                next.key to next.value
            }
            // A metered connection leaves everything where it is; the
            // next update on an unmetered one finds the same activity
            // still not dealt with.
            if (wifiOnly && isMetered()) {
                synchronized(pending) {
                    pending.clear()
                    working = false
                }
                return
            }
            try {
                sweep(roomId, activity)
            } catch (e: Exception) {
                Log.w(TAG, "Sweep of $roomId failed", e)
                retryAt[roomId] = System.currentTimeMillis() + RETRY_MS
            }
        }
    }

    /// Save the room's media sent since the activity last dealt with.
    private fun sweep(roomId: String, activity: Long) {
        val core = app()
        val own = core.sessionUserId()
        val since = maxOf(enabledSince(roomId), seen(roomId) - SLACK_MS)

        // Newest first; saved oldest first so the folder fills in order.
        val events = runBlocking { core.roomMediaSince(roomId, since.toULong()) }
            .filter { it.kind == FfiHistoryKind.MEDIA && it.sender != own && !wasSaved(it.eventId) }
            .reversed()

        var heldBack: Long? = null
        for (event in events) {
            // Turned off while this was running.
            if (!isAuto(roomId)) return
            val path = runBlocking { core.getHistoryMedia(roomId, event.eventId) }
            val timestamp = event.timestamp.toLong()
            val saved = path != null &&
                save(path, event.body, event.mimeType, event.eventId, timestamp)
            if (saved) continue

            if (System.currentTimeMillis() - timestamp < GIVE_UP_MS) {
                heldBack = minOf(heldBack ?: timestamp, timestamp)
            }
        }

        if (heldBack == null) {
            setSeen(roomId, activity)
        } else {
            // Stay behind the file that would not come, and leave the
            // room alone for a while rather than ask on every update.
            setSeen(roomId, minOf(activity, heldBack) - 1)
            retryAt[roomId] = System.currentTimeMillis() + RETRY_MS
        }
    }

    /// When saving on its own was turned on for the given room; nothing
    /// sent before is touched.
    private fun enabledSince(roomId: String): Long =
        if (roomMode(roomId) == RoomMode.ALWAYS) {
            prefs.getLong("since:$roomId", 0L)
        } else {
            prefs.getLong("auto_since", 0L)
        }

    /// The latest activity of the room that has been dealt with.
    private fun seen(roomId: String): Long =
        maxOf(prefs.getLong("seen:$roomId", 0L), enabledSince(roomId))

    private fun setSeen(roomId: String, activity: Long) {
        prefs.edit().putLong("seen:$roomId", activity).apply()
    }

    private fun isMetered(): Boolean = try {
        context.getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
    } catch (_: Exception) {
        false
    }

    companion object {
        /// Whether a message's time is one to date a file with: known,
        /// and not ahead of this device's clock. A homeserver with a
        /// wrong clock would otherwise put a file at the top of every
        /// gallery for as long as its clock is ahead. The core applies
        /// the same rule (`media_save::file_time_for`).
        fun usableFileTime(timestamp: Long, now: Long = System.currentTimeMillis()): Boolean =
            timestamp in 1..now

        /// The categories of a room the account is in and reads.
        private val JOINED = setOf(
            FfiRoomCategory.FAVORITE,
            FfiRoomCategory.NORMAL,
            FfiRoomCategory.LOW_PRIORITY,
        )
    }
}
