// Saving everything a room holds, as a job that outlives the screen that
// asked for it.
//
// A room can hold tens of thousands of pictures, and saving them is hours
// of work on a connection that will drop, on a phone that will be put
// down, in a process that may be killed. So a save of a whole room is not
// a loop behind a button: it is a job with its state on disk.
//
// A job has two phases. First it lists: it walks the room's history to
// the start and writes every event of its kind into a manifest file, one
// line each, keeping the pagination token as it goes. Then it saves: it
// works through the manifest a batch at a time, a few files at once.
// Everything it needs to carry on — the token, the manifest, how far it
// got, the counts — is written down after every page and every batch, so
// a kill costs at most the batch in flight, and the next start of the
// process picks the job up where it was.
//
// Listing first is what makes the progress real. Without it the total is
// unknown until the last page, and "412 so far" says nothing about how
// long is left.
//
// A file that is gone from the homeserver is counted and passed over. A
// homeserver that cannot be reached is waited for, for as long as it
// takes — the core says which of the two happened
// (`fetch_history_media_for_save`). Jobs queue: one runs at a time, in
// the order they were asked for.
//
// See doc/media-saving.md.
package io.github.steeb_k.commune

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import androidx.compose.runtime.mutableStateListOf
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiHistoryKind
import io.github.steeb_k.commune.core.FfiMediaFetch
import java.io.File
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject

private const val TAG = "MediaSaveJobs"

/// How many events a listing page asks the homeserver for.
private const val INDEX_PAGE = 100u

/// How many files are fetched at once, and how many make a batch — the
/// unit after which progress is written down.
private const val PARALLEL = 3
private const val BATCH = 6

/// The waits between tries while the homeserver cannot be reached.
private const val BACKOFF_FIRST_MS = 2_000L
private const val BACKOFF_MAX_MS = 60_000L

/// How often the notification may be redrawn; the system drops updates
/// that come faster.
private const val NOTIFY_EVERY_MS = 1_000L

class MediaSaveJobs(
    private val context: Context,
    private val app: () -> CoreApp,
    private val saver: MediaSaver,
) {
    enum class Phase { INDEXING, SAVING, DONE }

    /// One job, as it is on disk and on screen. Immutable: every change
    /// is a new copy, so the interface never sees one half-updated.
    data class Job(
        val id: String,
        val roomId: String,
        val roomName: String,
        val kind: FfiHistoryKind,
        /// Whether what the user sent themselves is saved too.
        val includeOwn: Boolean = false,
        val phase: Phase = Phase.INDEXING,
        /// Where the listing got to.
        val token: String? = null,
        /// How many events the manifest holds.
        val total: Int = 0,
        /// The manifest line the next batch starts at.
        val next: Int = 0,
        /// The lines of the batch in flight that are already settled.
        val batchDone: Set<Int> = emptySet(),
        val saved: Int = 0,
        val skipped: Int = 0,
        val failed: Int = 0,
        val paused: Boolean = false,
        /// Why the job paused itself, when it did.
        val error: String? = null,
        /// What the job is waiting for right now; not kept on disk.
        val waiting: String? = null,
    ) {
        /// How many of the manifest's files are settled one way or another.
        val done: Int get() = next + batchDone.size
    }

    /// The jobs, for the interface. Only touched on the main thread.
    val jobs = mutableStateListOf<Job>()

    private val main = Handler(Looper.getMainLooper())
    private val root = File(context.filesDir, "save-jobs")
    private val manager = context.getSystemService(NotificationManager::class.java)

    /// Guards `all` and `working`, and is what a waiting worker sleeps on,
    /// so that a pause or a cancel wakes it at once.
    private val lock = Object()
    private val all = LinkedHashMap<String, Job>()
    private var working = false

    /// The manifest of the job being saved, read once.
    private var manifestOf: String? = null
    private var manifest: List<Entry> = emptyList()

    /// How many tries in a row found the homeserver unreachable.
    private var unreachable = 0
    private var lastNotified = 0L

    private val pool = Executors.newFixedThreadPool(PARALLEL)

    /// One line of a manifest. `timestamp` is when the event was sent,
    /// which the saved file is dated with; zero in a manifest written
    /// before the date was kept.
    private class Entry(
        val eventId: String,
        val mime: String?,
        val name: String,
        val timestamp: Long,
    )

    init {
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Saving media", NotificationManager.IMPORTANCE_LOW)
        )
        load()
    }

    // What the interface asks for.

    /// Save everything of the given kind the room holds. Asking again for
    /// a room that is already queued wakes that job rather than adding a
    /// second one; a finished one is replaced.
    fun enqueue(roomId: String, roomName: String, kind: FfiHistoryKind, includeOwn: Boolean) {
        synchronized(lock) {
            val existing = all.values.firstOrNull { it.roomId == roomId && it.kind == kind }
            if (existing != null && existing.phase != Phase.DONE) {
                put(existing.copy(paused = false, error = null))
            } else {
                existing?.let { remove(it.id) }
                put(
                    Job(
                        id = System.currentTimeMillis().toString(36),
                        roomId = roomId,
                        roomName = roomName,
                        kind = kind,
                        includeOwn = includeOwn,
                    )
                )
            }
        }
        wake()
    }

    fun pause(id: String) = change(id) { it.copy(paused = true, waiting = null) }

    fun resume(id: String) = change(id) { it.copy(paused = false, error = null) }

    /// Drop the job. What it already saved stays where it is.
    fun cancel(id: String) {
        synchronized(lock) { remove(id) }
        wake()
    }

    fun pauseAll() {
        synchronized(lock) {
            for (job in all.values.toList()) {
                if (job.phase != Phase.DONE) put(job.copy(paused = true, waiting = null))
            }
        }
        wake()
    }

    fun resumeAll() {
        synchronized(lock) {
            for (job in all.values.toList()) {
                if (job.paused) put(job.copy(paused = false, error = null))
            }
        }
        wake()
    }

    /// Drop everything, as when the account logs out: the jobs name rooms
    /// of a session that is no longer there.
    fun cancelAll() {
        synchronized(lock) { all.keys.toList().forEach { remove(it) } }
        wake()
    }

    /// Start the worker if there is work and none is running. Also what
    /// the application calls when a window appears: a process that was
    /// started in the background may not have been allowed to raise the
    /// service, and now is.
    fun wake() {
        val start = synchronized(lock) {
            lock.notifyAll()
            publish()
            if (working || runnable() == null) {
                false
            } else {
                working = true
                true
            }
        }
        if (start) {
            manager.cancel(PAUSED_ID)
            MediaSaveService.start(context)
            thread(name = "media-save-jobs") { work() }
        } else if (synchronized(lock) { working }) {
            MediaSaveService.start(context)
        }
    }

    // The worker.

    private fun runnable(): Job? =
        all.values.firstOrNull { it.phase != Phase.DONE && !it.paused }

    private fun work() {
        val power = context.getSystemService(PowerManager::class.java)
        val wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "commune:media-save")
        wakeLock.setReferenceCounted(false)
        try {
            while (true) {
                val job = synchronized(lock) {
                    val next = runnable()
                    if (next == null) working = false
                    next
                } ?: break
                // Renewed for every step rather than held without end, so
                // a worker that died cannot keep the phone awake.
                wakeLock.acquire(10 * 60 * 1000L)
                try {
                    step(job)
                } catch (e: Exception) {
                    Log.w(TAG, "A step of job ${job.id} failed", e)
                    waitOut(job.id, e.message ?: "Something went wrong")
                }
                notifyProgress(force = false)
            }
        } finally {
            synchronized(lock) { working = false }
            if (wakeLock.isHeld) wakeLock.release()
            MediaSaveService.stop(context)
            notifyIdle()
        }
    }

    /// Do one page of listing or one batch of saving.
    private fun step(job: Job) {
        val blocked = when {
            !isOnline() -> "Waiting for a connection"
            saver.wifiOnly && isMetered() -> "Waiting for Wi-Fi"
            else -> null
        }
        if (blocked != null) {
            change(job.id) { it.copy(waiting = blocked) }
            pauseFor(3_000L)
            return
        }

        when (job.phase) {
            Phase.INDEXING -> index(job)
            Phase.SAVING -> saveBatch(job)
            Phase.DONE -> {}
        }
    }

    private fun index(job: Job) {
        val page = try {
            runBlocking { app().roomMediaIndex(job.roomId, job.token, INDEX_PAGE) }
        } catch (e: Exception) {
            // Nothing says whether this is the network or the room; the
            // listing cannot go on without the page either way.
            waitOut(job.id, coreMessage(e))
            return
        }
        unreachable = 0

        // What other people sent, as the saving of new media has it,
        // unless the job was asked for one's own as well.
        val own = if (job.includeOwn) {
            null
        } else {
            try {
                app().sessionUserId()
            } catch (_: Exception) {
                null
            }
        }
        val lines = page.events
            .filter { it.kind == job.kind && it.sender != own }
            .joinToString("") { event ->
                // The time is last because it came last: a line of three
                // fields is a line from before, and reads as such.
                listOf(
                    event.eventId,
                    event.mimeType.orEmpty(),
                    clean(event.body),
                    event.timestamp.toString(),
                ).joinToString("\t") + "\n"
            }
        val found = page.events.count { it.kind == job.kind }
        // The manifest before the token: a kill between the two lists a
        // page twice, and the record of saved events makes that harmless;
        // the other order would lose the page.
        if (lines.isNotEmpty()) manifestFile(job.id).appendText(lines)

        change(job.id) {
            val total = it.total + found
            when {
                page.nextToken != null -> it.copy(token = page.nextToken, total = total, waiting = null)
                total == 0 -> it.copy(phase = Phase.DONE, total = 0, waiting = null)
                else -> it.copy(phase = Phase.SAVING, token = null, total = total, waiting = null)
            }
        }
        announceIfDone(job.id)
    }

    private enum class Outcome { SAVED, SKIPPED, FAILED, RETRY, STALL }

    private fun saveBatch(job: Job) {
        if (manifestOf != job.id) {
            manifest = readManifest(job.id)
            manifestOf = job.id
        }
        // The manifest is the truth about how many there are: a page
        // listed twice across a kill made it longer than the count.
        val total = manifest.size
        val end = minOf(job.next + BATCH, total)
        val pending = (job.next until end).filter { it !in job.batchDone }

        var reason: String? = null
        val results = pool.invokeAll(
            pending.map { index ->
                Callable {
                    val entry = manifest[index]
                    index to saveOne(job.roomId, entry) { reason = it }
                }
            }
        ).map { it.get() }

        val settled = results.filter { it.second != Outcome.RETRY && it.second != Outcome.STALL }
        val stalled = results.any { it.second == Outcome.STALL }
        val retry = results.any { it.second == Outcome.RETRY }

        val failedIds = settled.filter { it.second == Outcome.FAILED }.map { manifest[it.first].eventId }
        if (failedIds.isNotEmpty()) {
            failedFile(job.id).appendText(failedIds.joinToString("") { it + "\n" })
        }

        change(job.id) {
            var updated = it.copy(
                total = total,
                saved = it.saved + settled.count { r -> r.second == Outcome.SAVED },
                skipped = it.skipped + settled.count { r -> r.second == Outcome.SKIPPED },
                failed = it.failed + settled.count { r -> r.second == Outcome.FAILED },
                batchDone = it.batchDone + settled.map { r -> r.first },
                waiting = null,
            )
            if (updated.batchDone.size == end - updated.next) {
                updated = updated.copy(next = end, batchDone = emptySet())
                if (end >= total) updated = updated.copy(phase = Phase.DONE)
            }
            if (stalled) {
                updated = updated.copy(
                    paused = true,
                    error = "Could not write to ${saver.folderLabel}",
                )
            }
            updated
        }

        when {
            stalled -> {}
            retry -> waitOut(job.id, reason ?: "The homeserver could not be reached")
            else -> unreachable = 0
        }
        announceIfDone(job.id)
    }

    private fun saveOne(roomId: String, entry: Entry, onUnreachable: (String) -> Unit): Outcome {
        if (saver.wasSaved(entry.eventId)) return Outcome.SKIPPED

        val fetched = try {
            runBlocking { app().fetchHistoryMediaForSave(roomId, entry.eventId) }
        } catch (e: Exception) {
            onUnreachable(coreMessage(e))
            return Outcome.RETRY
        }
        return when (fetched) {
            is FfiMediaFetch.Gone -> Outcome.FAILED
            is FfiMediaFetch.Unreachable -> {
                onUnreachable(fetched.reason)
                Outcome.RETRY
            }
            is FfiMediaFetch.Fetched -> {
                val saved = saver.save(
                    fetched.path,
                    entry.name,
                    entry.mime,
                    entry.eventId,
                    entry.timestamp,
                )
                if (fetched.temporary) File(fetched.path).delete()
                if (saved) Outcome.SAVED else Outcome.STALL
            }
        }
    }

    /// Note that the homeserver could not be reached and wait before the
    /// next try: a little at first, then longer, never giving up. A pause
    /// or a cancel ends the wait at once.
    private fun waitOut(id: String, reason: String) {
        val delay = minOf(BACKOFF_MAX_MS, BACKOFF_FIRST_MS shl minOf(unreachable, 5))
        unreachable += 1
        // The reason is the SDK's own sentence, URL and all: for the log,
        // not for a row on a phone.
        Log.i(TAG, "Job $id waits ${delay / 1000} s: $reason")
        change(id) {
            it.copy(waiting = "The homeserver cannot be reached · trying again in ${delay / 1000} s")
        }
        notifyProgress(force = true)
        pauseFor(delay)
    }

    private fun pauseFor(millis: Long) {
        synchronized(lock) { lock.wait(millis) }
    }

    // State.

    /// Apply a change to the job, if it is still there.
    private fun change(id: String, update: (Job) -> Job) {
        synchronized(lock) {
            val job = all[id] ?: return
            put(update(job))
            lock.notifyAll()
        }
        if (Looper.myLooper() == Looper.getMainLooper()) wake()
    }

    /// Store the job, on disk and in memory. Called with the lock held.
    private fun put(job: Job) {
        val previous = all[job.id]
        all[job.id] = job
        // `waiting` changes every few seconds and is not kept; do not
        // rewrite the file for it.
        if (previous?.copy(waiting = null) != job.copy(waiting = null)) {
            try {
                val dir = File(root, job.id)
                dir.mkdirs()
                val temp = File(dir, "job.json.tmp")
                temp.writeText(toJson(job).toString())
                temp.renameTo(File(dir, "job.json"))
            } catch (e: Exception) {
                Log.w(TAG, "Could not write job ${job.id}", e)
            }
        }
        publish()
    }

    /// Called with the lock held.
    private fun remove(id: String) {
        all.remove(id)
        if (manifestOf == id) manifestOf = null
        File(root, id).deleteRecursively()
        publish()
    }

    private fun publish() {
        val snapshot = synchronized(lock) { all.values.toList() }
        main.post {
            jobs.clear()
            jobs.addAll(snapshot)
        }
    }

    private fun load() {
        val dirs = root.listFiles()?.sortedBy { it.name } ?: return
        synchronized(lock) {
            for (dir in dirs) {
                try {
                    val job = fromJson(JSONObject(File(dir, "job.json").readText()))
                    all[job.id] = job
                } catch (e: Exception) {
                    Log.w(TAG, "Dropping unreadable job ${dir.name}", e)
                    dir.deleteRecursively()
                }
            }
            publish()
        }
    }

    private fun toJson(job: Job) = JSONObject().apply {
        put("id", job.id)
        put("roomId", job.roomId)
        put("roomName", job.roomName)
        put("kind", job.kind.name)
        put("includeOwn", job.includeOwn)
        put("phase", job.phase.name)
        put("token", job.token ?: JSONObject.NULL)
        put("total", job.total)
        put("next", job.next)
        put("batchDone", JSONArray(job.batchDone.toList()))
        put("saved", job.saved)
        put("skipped", job.skipped)
        put("failed", job.failed)
        put("paused", job.paused)
        put("error", job.error ?: JSONObject.NULL)
    }

    private fun fromJson(json: JSONObject): Job {
        val done = json.getJSONArray("batchDone")
        return Job(
            id = json.getString("id"),
            roomId = json.getString("roomId"),
            roomName = json.getString("roomName"),
            kind = FfiHistoryKind.valueOf(json.getString("kind")),
            includeOwn = json.optBoolean("includeOwn", false),
            phase = Phase.valueOf(json.getString("phase")),
            token = if (json.isNull("token")) null else json.getString("token"),
            total = json.getInt("total"),
            next = json.getInt("next"),
            batchDone = (0 until done.length()).mapTo(HashSet()) { done.getInt(it) },
            saved = json.getInt("saved"),
            skipped = json.getInt("skipped"),
            failed = json.getInt("failed"),
            paused = json.getBoolean("paused"),
            error = if (json.isNull("error")) null else json.getString("error"),
        )
    }

    private fun manifestFile(id: String) = File(File(root, id), "manifest.tsv")

    /// The events the job could not fetch, one ID per line: what to look
    /// at when the count at the end is not zero.
    private fun failedFile(id: String) = File(File(root, id), "failed.txt")

    private fun readManifest(id: String): List<Entry> {
        val seen = HashSet<String>()
        val entries = ArrayList<Entry>()
        val file = manifestFile(id)
        if (!file.exists()) return entries
        file.forEachLine { line ->
            // A name has no tab in it (`clean`), so a fourth field is the
            // time and never the rest of a name.
            val parts = line.split('\t')
            if (parts.size >= 3 && seen.add(parts[0])) {
                val timestamp = parts.getOrNull(3)?.toLongOrNull() ?: 0L
                entries.add(Entry(parts[0], parts[1].ifEmpty { null }, parts[2], timestamp))
            }
        }
        return entries
    }

    /// A file name is one line of the manifest and one field of it.
    private fun clean(name: String) = name.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ')

    private fun coreMessage(error: Exception): String =
        (error as? io.github.steeb_k.commune.core.CoreException.Failed)?.msg
            ?: error.message
            ?: "The homeserver could not be reached"

    private fun isOnline(): Boolean = try {
        context.getSystemService(ConnectivityManager::class.java).activeNetwork != null
    } catch (_: Exception) {
        true
    }

    private fun isMetered(): Boolean = try {
        context.getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
    } catch (_: Exception) {
        false
    }

    // Notifications: the ongoing one the service shows while a job runs,
    // one per finished job, and one that offers Resume when everything
    // left is paused.

    /// The line that says where a job stands, for the notification and
    /// the interface alike.
    fun status(job: Job): String = when {
        job.phase == Phase.DONE -> listOfNotNull(
            if (job.saved == 1) "Saved 1 file" else "Saved ${job.saved} files",
            if (job.skipped > 0) "${job.skipped} already saved" else null,
            if (job.failed > 0) "${job.failed} could not be fetched" else null,
        ).joinToString(" · ")
        job.paused -> listOfNotNull("Paused", job.error, progressLine(job)).joinToString(" · ")
        job.waiting != null -> listOfNotNull(job.waiting, progressLine(job)).joinToString(" · ")
        else -> progressLine(job) ?: "Starting"
    }

    private fun progressLine(job: Job): String? = when (job.phase) {
        Phase.INDEXING -> "Listing the room · ${job.total} found"
        Phase.SAVING -> listOfNotNull(
            "${job.done} of ${job.total}",
            if (job.failed > 0) "${job.failed} could not be fetched" else null,
        ).joinToString(" · ")
        Phase.DONE -> null
    }

    /// The ongoing notification, as the service needs it the moment it
    /// starts.
    fun ongoingNotification(): Notification {
        val (current, queued) = synchronized(lock) {
            runnable() to all.values.count { it.phase != Phase.DONE && !it.paused }
        }
        val builder = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notify_symbolic)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openApp())
        if (current == null) {
            return builder.setContentTitle("Saving media").build()
        }
        builder
            .setContentTitle("Saving media from ${current.roomName}")
            .setContentText(status(current))
            .addAction(action("Pause", MediaSaveService.ACTION_PAUSE))
            .addAction(action("Cancel", MediaSaveService.ACTION_CANCEL))
        if (queued > 1) {
            builder.setSubText(if (queued == 2) "1 more room queued" else "${queued - 1} more rooms queued")
        }
        if (current.phase == Phase.SAVING && current.total > 0) {
            builder.setProgress(current.total, current.done, false)
        } else {
            builder.setProgress(0, 0, true)
        }
        return builder.build()
    }

    /// Cancel the job the notification is showing.
    fun cancelCurrent() {
        val current = synchronized(lock) { runnable() } ?: return
        cancel(current.id)
    }

    private fun notifyProgress(force: Boolean) {
        val now = System.currentTimeMillis()
        if (!force && now - lastNotified < NOTIFY_EVERY_MS) return
        lastNotified = now
        if (!synchronized(lock) { working }) return
        try {
            manager.notify(ONGOING_ID, ongoingNotification())
        } catch (_: Exception) {
        }
    }

    private fun announceIfDone(id: String) {
        val job = synchronized(lock) { all[id] } ?: return
        if (job.phase != Phase.DONE) return
        val notification = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notify_symbolic)
            .setContentTitle("Saved media from ${job.roomName}")
            .setContentText("${status(job)} · in ${saver.folderLabel}")
            .setContentIntent(openApp())
            .setAutoCancel(true)
            .build()
        try {
            manager.notify(DONE_ID_BASE + (id.hashCode() and 0xffff), notification)
        } catch (_: Exception) {
        }
    }

    /// With the worker gone: say so if what is left is paused, so that it
    /// can be resumed without finding the screen that has the button.
    private fun notifyIdle() {
        val paused = synchronized(lock) { all.values.filter { it.paused && it.phase != Phase.DONE } }
        if (paused.isEmpty()) {
            manager.cancel(PAUSED_ID)
            return
        }
        val first = paused.first()
        val notification = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notify_symbolic)
            .setContentTitle("Saving media from ${first.roomName} is paused")
            .setContentText(status(first))
            .setContentIntent(openApp())
            .addAction(action("Resume", MediaSaveService.ACTION_RESUME))
            .build()
        try {
            manager.notify(PAUSED_ID, notification)
        } catch (_: Exception) {
        }
    }

    private fun openApp() = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java),
        PendingIntent.FLAG_IMMUTABLE,
    )

    private fun action(title: String, action: String): Notification.Action {
        val intent = PendingIntent.getService(
            context,
            action.hashCode(),
            Intent(context, MediaSaveService::class.java).setAction(action),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Action.Builder(null, title, intent).build()
    }

    companion object {
        const val CHANNEL_ID = "media-save"
        const val ONGOING_ID = 3
        private const val PAUSED_ID = 4
        private const val DONE_ID_BASE = 0x5a0000
    }
}
