// The session belongs to the process, not to a window.
//
// It used to be built in MainActivity.onCreate, which made the whole
// session an accessory of whatever was on screen. Two things followed from
// that. A rotation destroyed the activity, built a fresh empty state, and
// dropped a call in progress — the call itself carried on inside
// CallService with nothing left able to reach it. And an incoming call
// could only ever ring while an activity happened to exist, because the
// listener that shows the incoming-call notification is installed by
// CommuneState; a push that woke the process found nobody listening for
// m.call.invite and posted a plain message notification instead.
//
// Building it here means the core starts restoring, and the call handlers
// install, as soon as the process exists — however it came to exist.
package io.github.steeb_k.commune

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.util.Log
import io.github.steeb_k.commune.core.setUpdateFeed
import java.io.File

private const val TAG = "CommuneApplication"

class CommuneApplication : Application() {
    lateinit var state: CommuneState
        private set

    override fun onCreate() {
        super.onCreate()
        applyUpdateFeedOverride()
        // Before any window: the theme is read by the first frame.
        AppPrefs.load(this)
        io.github.steeb_k.commune.ui.Clock.refresh(this)
        watchClockSetting()
        // Before the state reads the push mode: a distributor that has
        // gone changes it, and one that is there is asked to confirm the
        // registration, as its connector wants on every start.
        PushManager.onProcessStart(this)
        watchForeground()
        sweepOutgoing()
        // Cheap: CommuneState's constructor seeds the core and hands the
        // session restore to a background thread of its own.
        state = CommuneState(this)
    }

    /// Delete the copies of sent files that are more than a day old.
    ///
    /// Everything that is sent is first copied to `cache/outgoing`, for the
    /// core to read from, and nothing took the copy away once it was sent:
    /// the system trims the cache only when it wants the room, and until
    /// then a 25 MB video sat there for every one sent. A day is long
    /// enough for a send that is waiting on a network — a message that
    /// failed is retried from the same file — and for a draft's
    /// attachments.
    private fun sweepOutgoing() {
        kotlin.concurrent.thread(name = "outgoing-sweep") {
            try {
                val before = System.currentTimeMillis() - OUTGOING_KEPT_MS
                java.io.File(cacheDir, "outgoing").walkBottomUp().forEach { file ->
                    if (file.isFile && file.lastModified() < before) file.delete()
                }
            } catch (_: Exception) {
                // The cache is the system's to trim anyway.
            }
        }
    }

    /// Follow the system's 12/24-hour setting and its time zone as they are
    /// changed, with a window up or not.
    private fun watchClockSetting() {
        registerReceiver(
            object : android.content.BroadcastReceiver() {
                override fun onReceive(context: android.content.Context, intent: android.content.Intent) {
                    io.github.steeb_k.commune.ui.Clock.refresh(this@CommuneApplication)
                    if (::state.isInitialized) state.followTimeZone()
                }
            },
            android.content.IntentFilter(android.content.Intent.ACTION_TIMEZONE_CHANGED),
        )
        val observer = object : android.database.ContentObserver(
            android.os.Handler(android.os.Looper.getMainLooper()),
        ) {
            override fun onChange(selfChange: Boolean) {
                io.github.steeb_k.commune.ui.Clock.refresh(this@CommuneApplication)
            }
        }
        try {
            contentResolver.registerContentObserver(
                android.provider.Settings.System.getUriFor(android.provider.Settings.System.TIME_12_24),
                false,
                observer,
            )
        } catch (_: Exception) {
            // The next window to start reads the setting anyway.
        }
    }

    /// Whether a window of the application is on screen, for the message
    /// notifications: both of their sources post quietly while one is, and
    /// the push service has no other way to know.
    private fun watchForeground() {
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: Activity) {
                AppForeground.started += 1
                // The clock setting can have changed while no window was
                // up; every time of day drawn from here on follows it.
                io.github.steeb_k.commune.ui.Clock.refresh(activity)
            }

            override fun onActivityStopped(activity: Activity) {
                AppForeground.started = (AppForeground.started - 1).coerceAtLeast(0)
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityResumed(activity: Activity) {}
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })
    }

    /// A release build has no way to receive an env var, so testing the
    /// updater against a local feed (see doc/updates.md) instead drops a
    /// file: one line naming the feed base URL, at
    /// `getExternalFilesDir(null)/update-feed`, which `adb push` can reach on
    /// an emulator or a device. Must run before anything touches the core.
    /// Nobody has this file in production.
    ///
    /// Goes through `setUpdateFeed()`, an in-process override the core
    /// consults before the environment, rather than `Os.setenv`: an
    /// `arm64`-only release APK on an x86_64 emulator runs under ARM
    /// translation, and that writes the *guest* libc's environment, which
    /// `reqwest` on the host side of the translation never sees.
    private fun applyUpdateFeedOverride() {
        val dir = getExternalFilesDir(null) ?: return
        val file = File(dir, "update-feed")
        if (!file.exists()) return

        val feed = file.readLines().firstOrNull()?.trim()
        if (feed.isNullOrEmpty()) return

        setUpdateFeed(feed)
        Log.i(TAG, "Update feed overridden by $file: $feed")
    }
}

/// How long a copy of a sent file is kept in `cache/outgoing`.
private const val OUTGOING_KEPT_MS = 24L * 60 * 60 * 1000
