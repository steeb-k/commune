// The foreground service that keeps the process alive while a room's
// media is being saved, and carries the notification that says how far it
// has got. Like SyncService it does none of the work: the jobs live in
// MediaSaveJobs, which the application owns. This is what lets a save go
// on with the app in the background, and where the notification's Pause,
// Resume and Cancel buttons land.
package io.github.steeb_k.commune

import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.IBinder
import android.util.Log

class MediaSaveService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val jobs = (application as CommuneApplication).state.saveJobs

        // Pause and Cancel arrive while this is in the foreground; Resume
        // arrives from a plain notification with the service gone, and
        // `resumeAll` brings it back through `start()`.
        when (intent?.action) {
            ACTION_PAUSE -> jobs.pauseAll()
            ACTION_CANCEL -> jobs.cancelCurrent()
            ACTION_RESUME -> jobs.resumeAll()
            ACTION_STOP -> {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
            else -> startForeground(MediaSaveJobs.ONGOING_ID, jobs.ongoingNotification())
        }
        // Not sticky: a restart by the system would find the application
        // already waking the jobs itself.
        return START_NOT_STICKY
    }

    companion object {
        private const val TAG = "MediaSaveService"
        const val ACTION_PAUSE = "io.github.steeb_k.commune.SAVE_PAUSE"
        const val ACTION_RESUME = "io.github.steeb_k.commune.SAVE_RESUME"
        const val ACTION_CANCEL = "io.github.steeb_k.commune.SAVE_CANCEL"
        private const val ACTION_STOP = "io.github.steeb_k.commune.SAVE_STOP"

        /// Raise the service. A process that was started in the
        /// background — by a push, say — is not allowed to; the jobs run
        /// without it for as long as the process lasts, and the next
        /// window to appear asks again.
        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, MediaSaveService::class.java))
            } catch (e: Exception) {
                Log.i(TAG, "Not allowed to start in the foreground yet: ${e.message}")
            }
        }

        /// Take the service down — by asking it to, rather than with
        /// `stopService`. A job over a handful of files ends before the
        /// service has run its first `onStartCommand`, and stopping a
        /// service that was started for the foreground and has not yet
        /// said so is a crash; a command queues behind the start instead.
        fun stop(context: Context) {
            val intent = Intent(context, MediaSaveService::class.java)
            try {
                context.startService(intent.setAction(ACTION_STOP))
            } catch (_: Exception) {
                // Not running and not startable from the background:
                // there is nothing to take down.
                context.stopService(Intent(context, MediaSaveService::class.java))
            }
        }
    }
}
