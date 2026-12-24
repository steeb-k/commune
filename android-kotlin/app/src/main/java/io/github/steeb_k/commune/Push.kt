// Instant notifications over UnifiedPush — ntfy is the distributor we
// steer people toward — with the foreground SyncService as the fallback
// when no distributor is installed or wanted. A Play Store build slots
// an FCM distributor in here later; nothing else has to change.
//
// The homeserver pushes through the distributor's Matrix gateway (ntfy
// serves one at /_matrix/push/v1/notify), and the payload it delivers is
// the gateway notification itself. A message push is shown from the event
// it names, fetched on the device — no sync required while the app sleeps
// — and from the payload when that fetch breaks, takes too long, or
// cannot be expected to run at all because the phone is dozing.
//
// The owner's complaint this answers, December 2026: on a real phone with
// ntfy, sometimes nothing arrived until the app was opened after waking
// the phone. doc/android-notifications.md, "Delivery while the phone
// sleeps", has the four causes found by reading and what each fix is.
package io.github.steeb_k.commune

import android.app.NotificationManager
import android.app.Person
import android.content.Context
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiNotificationBody
import io.github.steeb_k.commune.core.FfiPushedNotification
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

private const val TAG = "CommunePush"

/// The key, in the data of the pusher the core registers, of the user the
/// pusher belongs to: `PUSHER_USER_ID_KEY` in the core's
/// `session/notifications/mod.rs`, which must say the same.
private const val PUSHER_USER_ID_KEY = "commune_user_id"

/// How notifications reach the device, and the glue to change it.
///
/// Three endpoints are kept, in the "push" preferences. `endpoint` is the
/// one the distributor last handed over. `registered` is the one the
/// homeservers were last successfully pointed at, and `registered_for` the
/// accounts that has been done for: the endpoint is the device's, and every
/// account signed in needs a pusher of its own pointing at it — until 22
/// December 2026 only the account on screen at registration got one, so
/// no other account was ever pushed for. `stale` is every endpoint
/// that was once registered and has since been replaced or withdrawn, and
/// whose pusher the homeserver may still be `POST`ing to. The pusher needs
/// work whenever `endpoint` differs from `registered`, a signed-in account
/// is missing from `registered_for`, or `stale` is not empty, and that is the whole of the "needs update" flag: it survives
/// the process, so an endpoint that changed while nothing could reach the
/// homeserver is put right by [reconcile] the next time a session is up.
object PushManager {
    const val MODE_UNSET = "unset"
    const val MODE_UNIFIEDPUSH = "unifiedpush"
    const val MODE_SYNC = "sync"

    /// Set by the onboarding page while its Connect is in flight: told
    /// how pointing the homeserver at the new endpoint went, null for
    /// well. The pointing itself no longer depends on anybody listening.
    @Volatile
    var onRegistered: ((String?) -> Unit)? = null

    @Volatile
    var onFailed: ((String) -> Unit)? = null

    /// Whether the onboarding page asked for a registration that has not
    /// been answered yet; the mode is only set once it has been.
    @Volatile
    private var connecting = false

    private val lock = Any()
    private val reconciling = AtomicBoolean(false)

    /// When [reconcile] last tried, on the clock that does not jump.
    @Volatile
    private var lastAttempt = 0L

    private fun prefs(context: Context) =
        context.getSharedPreferences("push", Context.MODE_PRIVATE)

    fun mode(context: Context): String =
        prefs(context).getString("mode", MODE_UNSET) ?: MODE_UNSET

    fun setMode(context: Context, mode: String) {
        prefs(context).edit().putString("mode", mode).apply()
    }

    fun endpoint(context: Context): String? = prefs(context).getString("endpoint", null)

    private fun registered(context: Context): String? =
        prefs(context).getString("registered", null)

    private fun registeredFor(context: Context): Set<String> =
        prefs(context).getString("registered_for", null)?.split('\n')?.filter { it.isNotEmpty() }
            ?.toSet().orEmpty()

    /// The accounts whose sessions are up, by user ID: the ones a pusher
    /// request can be made for right now. Empty before the core exists.
    private fun readyAccounts(context: Context): List<String> = try {
        (context.applicationContext as CommuneApplication).state.app.sessions()
            .filter { it.ready }.map { it.userId }
    } catch (_: Exception) {
        emptyList()
    }

    /// The accounts that still need a pusher at the given endpoint.
    private fun unregistered(context: Context, endpoint: String): List<String> {
        val done = if (registered(context) == endpoint) registeredFor(context) else emptySet()
        return readyAccounts(context).filter { it !in done }
    }

    /// An account left the device. Its pusher went with its logout, or
    /// with its access token; signing in to it again registers afresh.
    fun accountLeft(context: Context, account: String) = synchronized(lock) {
        val left = registeredFor(context) - account
        prefs(context).edit().putString("registered_for", left.joinToString("\n")).commit()
    }

    /// Remove the pusher at the given endpoint from every account signed
    /// in, for leaving UnifiedPush altogether. Blocks; call off the main
    /// thread.
    fun removePushers(app: CoreApp, endpoint: String) {
        val accounts = try {
            app.sessions().filter { it.ready }.map { it.userId }
        } catch (_: Exception) {
            emptyList()
        }
        for (account in accounts) {
            try {
                runBlocking { withTimeout(PUSHER_REQUEST_MS) { app.removePushGatewayAs(account, endpoint) } }
            } catch (failure: Exception) {
                Log.w(TAG, "Could not remove an account's pusher", failure)
            }
        }
    }

    private fun stale(context: Context): List<String> =
        prefs(context).getString("stale", null)?.split('\n')?.filter { it.isNotEmpty() }.orEmpty()

    fun distributors(context: Context): List<String> = UnifiedPush.getDistributors(context)

    /// The package of the distributor in use, for the battery page.
    fun distributor(context: Context): String? =
        UnifiedPush.getAckDistributor(context) ?: UnifiedPush.getSavedDistributor(context)

    /// Register with the first available distributor; the endpoint lands
    /// in [Push.onNewEndpoint], and [onRegistered] hears how it went.
    fun connect(context: Context) {
        val distributor = distributors(context).firstOrNull() ?: return
        // Whatever was registered before is asked for again, so that the
        // page always gets its answer; registering the same endpoint
        // twice changes nothing on the homeserver.
        synchronized(lock) { prefs(context).edit().remove("registered").remove("registered_for").apply() }
        connecting = true
        UnifiedPush.saveDistributor(context, distributor)
        UnifiedPush.register(context)
    }

    /// Leave the distributor and forget every endpoint. The caller removes
    /// the pusher first, while it still knows the endpoint.
    fun disconnect(context: Context) {
        connecting = false
        UnifiedPush.unregister(context)
        synchronized(lock) {
            prefs(context).edit().remove("endpoint").remove("registered").remove("registered_for")
                .remove("stale").apply()
        }
    }

    /// Once per process, before anything reads the mode: the connector's
    /// documentation asks for a registration to be renewed "from time to
    /// time, like every time the application starts", which is how a
    /// distributor that lost or rotated the endpoint gets to say so. A
    /// distributor that has been uninstalled says nothing at all, so that
    /// is looked for here too, and answered the way [Push.onUnregistered]
    /// answers it.
    fun onProcessStart(context: Context) {
        if (mode(context) != MODE_UNIFIEDPUSH) return
        try {
            val saved = UnifiedPush.getSavedDistributor(context)
            if (saved == null || saved !in distributors(context)) {
                Log.w(TAG, "The UnifiedPush distributor is gone; falling back to the sync")
                // The session is not built yet; the room-list listener
                // picks the stale pusher up once it is.
                distributorLost(context, reconcileNow = false)
            } else {
                UnifiedPush.register(context)
            }
        } catch (failure: Exception) {
            Log.w(TAG, "Could not renew the UnifiedPush registration", failure)
        }
    }

    /// The distributor handed over an endpoint. Written down first, so
    /// that it outlives a process nobody could reach the homeserver from.
    fun endpointChanged(context: Context, endpoint: String) {
        synchronized(lock) {
            val prefs = prefs(context)
            val before = prefs.getString("registered", null)
            val editor = prefs.edit().putString("endpoint", endpoint)
            if (before != null && before != endpoint) {
                editor.remove("registered").remove("registered_for")
                    .putString("stale", (stale(context) + before).distinct().takeLast(MAX_STALE).joinToString("\n"))
            }
            // Committed, not applied: the process this runs in may be
            // frozen or gone a moment later.
            editor.commit()
        }
        reconcile(context, force = true)
    }

    /// The distributor withdrew the registration, or is gone: the pusher
    /// that pointed at it is stale, and the foreground sync takes over.
    fun distributorLost(context: Context, reconcileNow: Boolean = true) {
        connecting = false
        synchronized(lock) {
            val prefs = prefs(context)
            val before = prefs.getString("registered", null) ?: prefs.getString("endpoint", null)
            val editor = prefs.edit().remove("endpoint").remove("registered").remove("registered_for")
                .putString("mode", MODE_SYNC)
            if (before != null) {
                editor.putString("stale", (stale(context) + before).distinct().takeLast(MAX_STALE).joinToString("\n"))
            }
            editor.commit()
        }
        if (reconcileNow) reconcile(context, force = true)
    }

    private fun pending(context: Context): Boolean {
        val endpoint = endpoint(context)
        val wanted = connecting || mode(context) == MODE_UNIFIEDPUSH
        return (
            wanted && endpoint != null &&
                (endpoint != registered(context) || unregistered(context, endpoint).isNotEmpty())
            ) ||
            stale(context).isNotEmpty()
    }

    /// Bring the homeserver's pushers in line with what the distributor
    /// last said: point it at the current endpoint, then remove the
    /// pushers of the endpoints that one replaced.
    ///
    /// Called when an endpoint arrives, and from the room-list listener,
    /// whose first delivery is the proof that a session is up — which is
    /// what picks the work up again in a later process. Costs one read of
    /// the preferences when there is nothing to do. Unforced, it tries at
    /// most once a minute, so a homeserver that keeps refusing is not
    /// asked on every room-list update.
    fun reconcile(context: Context, force: Boolean = false) {
        val appContext = context.applicationContext
        if (!pending(appContext)) return
        val now = SystemClock.elapsedRealtime()
        if (!force && lastAttempt != 0L && now - lastAttempt < RETRY_GAP_MS) return
        if (!reconciling.compareAndSet(false, true)) return
        lastAttempt = now
        thread {
            val awake = holdAwake(appContext, "commune:pusher", PUSHER_HOLD_MS)
            try {
                // Again for as long as the endpoint moves under the work.
                var rounds = 0
                while (pending(appContext) && rounds++ < 3) {
                    if (!reconcileOnce(appContext)) break
                }
            } catch (failure: Exception) {
                Log.w(TAG, "Could not update the pusher", failure)
            } finally {
                reconciling.set(false)
                awake?.let { if (it.isHeld) it.release() }
            }
            // An endpoint that arrived as the loop was leaving, with the
            // onboarding page waiting on the answer.
            if (connecting && pending(appContext)) reconcile(appContext, force = true)
        }
    }

    /// One pass; false when it failed and trying again now is pointless.
    private fun reconcileOnce(context: Context): Boolean {
        val app = (context as CommuneApplication).state.app
        // In a process the distributor itself started, the sessions are
        // still restoring; the pusher requests need one.
        var waited = 0
        while (app.sessionUserId() == null && waited++ < SESSION_WAIT_ROUNDS) {
            Thread.sleep(SESSION_WAIT_STEP_MS)
        }

        val endpoint = endpoint(context)
        val wanted = connecting || mode(context) == MODE_UNIFIEDPUSH
        val accounts = if (wanted && endpoint != null) unregistered(context, endpoint) else emptyList()
        if (wanted && endpoint != null && (accounts.isNotEmpty() || endpoint != registered(context))) {
            // Each account signed in gets its own pusher at the one
            // endpoint. An installation from before that was so has
            // `registered` and no `registered_for`, so its first start
            // goes round every account once; the core makes that no
            // change at all for a pusher that is already as it should be.
            var error: String? = if (accounts.isEmpty()) "No session" else null
            val done = ArrayList<String>()
            for (account in accounts) {
                try {
                    runBlocking {
                        withTimeout(PUSHER_REQUEST_MS) {
                            app.setPushGatewayAs(account, gatewayFor(endpoint), endpoint)
                        }
                    }
                    done += account
                } catch (failure: Exception) {
                    error = failure.message?.removePrefix("msg=") ?: "Could not set up the pusher"
                    Log.w(TAG, "Could not point an account's homeserver at the endpoint: $error")
                }
            }
            if (done.isNotEmpty()) {
                synchronized(lock) {
                    // Only if it is still the endpoint: a newer one that
                    // arrived meanwhile is the next round's.
                    if (endpoint(context) == endpoint) {
                        val before =
                            if (registered(context) == endpoint) registeredFor(context) else emptySet()
                        prefs(context).edit()
                            .putString("registered", endpoint)
                            .putString("registered_for", (before + done).joinToString("\n"))
                            .commit()
                    }
                }
                Log.i(TAG, "${done.size} account(s) are now pushed for at the current endpoint")
            }
            if (connecting) {
                connecting = false
                onRegistered?.invoke(error)
            }
            if (error != null) return false
        }

        // The old pushers go only once the new one is in place, so there
        // is no moment with none.
        for (old in stale(context)) {
            if (old == endpoint(context)) {
                dropStale(context, old)
                continue
            }
            try {
                // From every account that is up: each had its own.
                for (account in readyAccounts(context)) {
                    runBlocking { withTimeout(PUSHER_REQUEST_MS) { app.removePushGatewayAs(account, old) } }
                }
                dropStale(context, old)
                Log.i(TAG, "Removed the pushers of a replaced endpoint")
            } catch (failure: Exception) {
                // Kept, and tried again with the next reconciliation.
                Log.w(TAG, "Could not remove the pusher of a replaced endpoint", failure)
                return false
            }
        }
        return true
    }

    private fun dropStale(context: Context, endpoint: String) = synchronized(lock) {
        val left = stale(context) - endpoint
        val editor = prefs(context).edit()
        if (left.isEmpty()) editor.remove("stale") else editor.putString("stale", left.joinToString("\n"))
        editor.commit()
    }

    /// The Matrix push gateway of the distributor's server, which ntfy
    /// serves next to the endpoint itself.
    private fun gatewayFor(endpoint: String): String {
        val url = java.net.URL(endpoint)
        return "${url.protocol}://${url.authority}/_matrix/push/v1/notify"
    }

    // Asking to be left alone by the battery saver: PushBattery.kt.

    /// Whether the system lets this application run and reach the network
    /// while the phone dozes.
    fun batteryExempt(context: Context, packageName: String = context.packageName): Boolean =
        context.getSystemService(PowerManager::class.java)
            ?.isIgnoringBatteryOptimizations(packageName) == true

    /// Whether the battery page is owed: a delivery method was chosen,
    /// something is still restricted, and the page has not been answered.
    /// It is shown once; "Not now" is an answer.
    fun batteryPromptDue(context: Context): Boolean {
        val mode = mode(context)
        if (mode == MODE_UNSET || prefs(context).getBoolean("battery_prompt_seen", false)) return false
        if (!batteryExempt(context)) return true
        val distributor = if (mode == MODE_UNIFIEDPUSH) distributor(context) else null
        return distributor != null && !batteryExempt(context, distributor)
    }

    fun setBatteryPromptSeen(context: Context) {
        prefs(context).edit().putBoolean("battery_prompt_seen", true).apply()
    }

    /// How many replaced endpoints are remembered for removal.
    private const val MAX_STALE = 4
    private const val RETRY_GAP_MS = 60_000L
    private const val PUSHER_HOLD_MS = 60_000L
    private const val PUSHER_REQUEST_MS = 20_000L
    private const val SESSION_WAIT_ROUNDS = 16
    private const val SESSION_WAIT_STEP_MS = 500L
}

/// The UnifiedPush service the distributor delivers to.
///
/// The connector binds this service from its own broadcast receiver,
/// holding a wake lock of its own that it lets go the moment the callback
/// returns, and unbinds a few seconds later. Nothing of the connector's
/// covers work that outlives the callback, so each callback that starts
/// any takes its own lock.
class Push : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        PushManager.endpointChanged(this, endpoint.url)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        handlePush(this, message.content.toString(Charsets.UTF_8))
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        PushManager.onFailed?.invoke(reason.name)
    }

    override fun onUnregistered(instance: String) {
        // The distributor is gone; fall back to the foreground sync so
        // messages keep arriving, and retire the pusher that pointed at it.
        PushManager.distributorLost(this)
        try {
            SyncService.start(this)
        } catch (failure: Exception) {
            // A process in the background may not raise a foreground
            // service. The mode is already the sync's, and the activity
            // starts the service whenever it is next created.
            Log.w(TAG, "Could not start the sync from the background", failure)
        }
    }
}

/// A partial wake lock that lets go on its own after `timeoutMs`, or
/// sooner when the caller is done. Null when the system has no power
/// service to ask, which no phone is expected to say.
///
/// A phone in Doze ignores the wake locks of every application that is
/// not exempt from battery optimization, so this is half of the answer
/// and the battery page (PushBattery.kt) is the other.
internal fun holdAwake(context: Context, tag: String, timeoutMs: Long): PowerManager.WakeLock? {
    val power = context.getSystemService(PowerManager::class.java) ?: return null
    return power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, tag).apply {
        setReferenceCounted(false)
        acquire(timeoutMs)
    }
}

/// Whether work started now can be expected to get nowhere: the phone is
/// dozing, which takes the network away, and this application is not
/// exempt, so its wake locks are ignored too. A push that arrives in that
/// state is shown from its payload before the callback returns, because
/// after it the CPU owes this process nothing.
private fun dozing(context: Context): Boolean {
    val power = context.getSystemService(PowerManager::class.java) ?: return false
    if (power.isIgnoringBatteryOptimizations(context.packageName)) return false
    return power.isDeviceIdleMode ||
        (Build.VERSION.SDK_INT >= 33 && power.isDeviceLightIdleMode)
}

/// Act on a push: clear, hold for a sync, or announce the message it
/// names. Runs on the main thread, inside the connector's callback.
private fun handlePush(context: Context, payload: String) {
    val notification = try {
        JSONObject(payload).optJSONObject("notification")
    } catch (_: Exception) {
        null
    }

    val unread = notification?.optJSONObject("counts")?.optInt("unread", -1) ?: -1
    val roomId = notification?.optString("room_id").orEmpty()
    val eventId = notification?.optString("event_id").orEmpty()
    // Whose push this is. The endpoint is the device's and every account
    // signed in has a pusher pointing at it, so the payload alone has to
    // say: the core puts the user ID in the pusher's data, and the
    // homeserver hands a pusher's data back with every push. Null from a
    // pusher registered before that, which is then taken — as every push
    // was — to be for whichever session knows the room.
    val account = notification?.optJSONArray("devices")?.optJSONObject(0)
        ?.optJSONObject("data")?.optString(PUSHER_USER_ID_KEY)?.takeIf { it.isNotBlank() }
    val app = (context.applicationContext as CommuneApplication).state.app

    // Unread going to zero clears; everything was read elsewhere. Only
    // the message notifications: a ringing call or a verification request
    // is not something a read receipt answers. And only this account's:
    // the count is one user's, and says nothing of what the other
    // accounts on the device have read.
    if (notification != null && unread == 0) {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.activeNotifications
            .filter { isMessageChannel(it.notification.channelId) }
            .filter { account == null || it.tag == account }
            .filter { roomId.isEmpty() || it.id == roomNotificationId(roomId) }
            .forEach { cancelRoomId(manager, it.tag, it.id) }
        return
    }
    // A push without an event is badge synchronization, not a message —
    // posting it would be the generic notification next to the real one.
    // A badge above zero after a read receipt elsewhere names no room:
    // which one came down is the sync's to say, through the sidebar's
    // counts reaching the notifier. The core restores and syncs as soon
    // as the process exists, which this push made happen; holding the
    // CPU for a moment lets that sync land with the screen off.
    if (roomId.isEmpty() || eventId.isEmpty()) {
        if (notification != null && unread > 0) holdAwake(context, "commune:badge-sync", BADGE_SYNC_HOLD_MS)
        return
    }

    // A call is not a message. The push for an m.call.invite used to post
    // a plain message notification here, seconds before the sync carried
    // the invite itself to the call handler and the phone actually rang:
    // two notifications for one call, the wrong one first. Ringing belongs
    // to the handler, which is the only thing holding the offer needed to
    // answer; this keeps out of its way.
    val eventType = notification?.optString("type").orEmpty()
    if (eventType.startsWith("m.call")) {
        return
    }

    // The room on screen is being read, not announced — in the account on
    // screen; the same room in another account still is. And with the
    // account's notifications switched off the sync would only take the
    // notification down again. A push that names no account is checked
    // again once the fetch says whose it was.
    if (roomOnScreen(app, account, roomId)) return
    if (account != null && !AppForeground.notificationsEnabled(account)) return

    val message = PushedMessage(
        context.applicationContext,
        account,
        roomId,
        eventId,
        senderId = notification?.optString("sender")?.takeIf { it.isNotBlank() },
        senderName = notification?.optString("sender_display_name")?.takeIf { it.isNotBlank() },
        roomName = notification?.optString("room_name")?.takeIf { it.isNotBlank() },
        body = notification?.optJSONObject("content")?.optString("body")?.takeIf { it.isNotBlank() },
    )

    // Held from here until the notification is posted, bounded: the
    // connector's own lock ends with this callback, and the fetch below
    // outlives it by seconds.
    val awake = holdAwake(context, "commune:push-message", MESSAGE_HOLD_MS)

    // Dozing and not exempt: no network to fetch over and no CPU to wait
    // with. Say what the payload allows now; the fetch below still runs
    // whenever the process next does, and puts the real words in.
    val early = dozing(context)
    if (early) message.postFallback()

    // Every message push is fetched, not only the encrypted ones whose
    // payload carries ciphertext: the fetched event is what has a
    // timestamp, which the bookkeeping shared with the sidebar's counts
    // orders announcements by, and it names the sender and the room the
    // way the sidebar does. Element X fetches every pushed event the same
    // way. Fetching takes a request, so it leaves this callback for a
    // thread of its own.
    thread {
        try {
            runBlocking {
                val fetch = async(Dispatchers.IO) {
                    try {
                        // The core bounds the fetch itself — eight seconds
                        // for the sessions, twenty-five for the request;
                        // this is the backstop behind those.
                        Fetched(withTimeout(FETCH_LIMIT_MS) { app.fetchPushedNotification(roomId, eventId, account) }, false)
                    } catch (failure: Exception) {
                        Log.w(TAG, "Could not fetch a pushed event: ${failure.message}")
                        Fetched(null, true)
                    }
                }
                // A fetch that hangs is not a failure, and used to be
                // waited on for as long as it liked. The payload speaks
                // when it has not answered in time, and the fetch carries
                // on behind it.
                val prompt = if (early) null else withTimeoutOrNull(FALLBACK_AFTER_MS) { fetch.await() }
                if (prompt == null && !early) message.postFallback()
                message.conclude(app, prompt ?: fetch.await())
            }
        } catch (failure: Exception) {
            Log.w(TAG, "Could not announce a pushed event", failure)
        } finally {
            awake?.let { if (it.isHeld) it.release() }
        }
    }
}

/// What the fetch of a pushed event came to: the words, nothing to show,
/// or — `failed` — nobody could tell.
private class Fetched(val words: FfiPushedNotification?, val failed: Boolean)

/// One message push on its way to the shade.
///
/// It is announced once, from one of two sources: the event the core
/// fetched, or — when that fails, is slow, or cannot be expected to run —
/// the push payload, which says "New message" for an encrypted room and
/// the plain body otherwise. A payload announcement is a stand-in: when
/// the fetch does land, the real words replace it without a second sound,
/// and a fetch that says the event was nothing to show — filtered by the
/// push rules, redacted, our own — takes the stand-in down again.
///
/// `account` is the account the payload names, null when it names none.
/// The stand-in is then recorded and posted under the active account, and
/// moved if the fetch finds the room in another.
private class PushedMessage(
    private val context: Context,
    private val account: String?,
    private val roomId: String,
    private val eventId: String,
    private val senderId: String?,
    private val senderName: String?,
    private val roomName: String?,
    private val body: String?,
) {
    private var fallbackPosted = false
    private var concluded = false

    /// The account the stand-in went up under.
    private var fallbackAccount = ""

    /// Announce from the payload, stamped with now since it carries no
    /// time of its own. A late sync preview of the same message is then
    /// older and stays quiet.
    ///
    /// May run on the main thread, in the connector's callback, so it
    /// reads nothing from the store and fetches no picture: the sender is
    /// the payload's name alone until the fetch replaces the notification.
    @Synchronized
    fun postFallback() {
        if (concluded || fallbackPosted) return
        announceFromPayload()
    }

    private fun announceFromPayload() {
        val app = (context as CommuneApplication).state.app
        val account = account ?: AnnouncedMessages.account(context, app)
        if (roomOnScreen(app, account, roomId) || !AppForeground.notificationsEnabled(account)) return
        if (!AnnouncedMessages.claim(context, account, roomId, eventId, System.currentTimeMillis())) {
            return
        }
        fallbackPosted = true
        fallbackAccount = account
        val label = accountLabel(app, account)
        if (body != null) {
            // A push names the room only when it is not a direct chat;
            // one without a room name is taken as direct, its sender the
            // title.
            val name = senderName ?: senderId?.removePrefix("@")?.substringBefore(":")
            val from = name?.let { Person.Builder().setName(it).setKey(senderId ?: it).build() }
            postRoomMessage(
                context, account, label, roomId, roomName ?: name ?: "Commune", roomName == null,
                from, body, null,
                fallbackFor = eventId,
            )
        } else {
            postRoomMessage(
                context, account, label, roomId, roomName ?: senderName ?: senderId ?: "Commune",
                false, null,
                "New message", null,
                fallbackFor = eventId,
            )
        }
    }

    /// The fetch answered. Off the main thread: naming the sender reads
    /// the store and may fetch their picture.
    fun conclude(app: CoreApp, fetched: Fetched) {
        val words = fetched.words
        // Named before the lock is taken; it can take a request.
        val from = if (words == null || words.isOwn || words.body is FfiNotificationBody.Emote) {
            // An emote already reads as the sender followed by the body;
            // naming them again would double it.
            null
        } else {
            senderPerson(app, roomId, words.senderId, words.senderName, account = words.userId)
        }
        synchronized(this) {
            concluded = true
            // A stand-in that went up under the wrong account — the push
            // named none, and the room turned out to be another's — comes
            // down, and the event is announced afresh under the right one.
            if (fallbackPosted && words != null && words.userId != fallbackAccount) {
                withdrawFallback(context, fallbackAccount, roomId, eventId)
                fallbackPosted = false
            }
            when {
                // Nobody could tell what the event is: the payload speaks,
                // unless it already has.
                fetched.failed -> if (!fallbackPosted) announceFromPayload()
                // Nothing to show: filtered, redacted, gone, a call, or
                // our own message from another device, which is not news.
                words == null || words.isOwn -> {
                    if (fallbackPosted) withdrawFallback(context, fallbackAccount, roomId, eventId)
                }
                // Already said from the payload: the real words go in its
                // place, quietly, if it is still there to be replaced. A
                // stand-in the user swiped away stays away.
                fallbackPosted -> {
                    replaceFallback(
                        context, words.userId, accountLabel(app, words.userId), roomId, eventId, words.roomName, words.isDirect, from,
                        pushedSentence(words), words.timestamp.toLong(),
                        canReply = words.body !is FfiNotificationBody.Invite,
                        threadRoot = words.threadRoot,
                    )
                }
                else -> {
                    // The account the event was fetched as, which is the
                    // one the push was for.
                    val account = words.userId
                    if (roomOnScreen(app, account, roomId) || !AppForeground.notificationsEnabled(account)) return
                    val timestamp = words.timestamp.toLong()
                    if (!AnnouncedMessages.claim(context, account, roomId, eventId, timestamp)) return
                    // The push does not carry the room's count; the
                    // shade's figure plus one stands in until the next
                    // sync.
                    postRoomMessage(
                        context, account, accountLabel(app, account), roomId, words.roomName, words.isDirect,
                        from, pushedSentence(words), null, timestamp,
                        canReply = words.body !is FfiNotificationBody.Invite,
                        threadRoot = words.threadRoot, eventId = eventId,
                    )
                }
            }
        }
    }
}

/// How long a message push may keep the CPU up: the core's own bounds on
/// the fetch — eight seconds for the sessions and twenty-five for the
/// request — and room to post.
private const val MESSAGE_HOLD_MS = 45_000L

/// The backstop behind the core's bounds on the fetch.
private const val FETCH_LIMIT_MS = 40_000L

/// How long the fetch is given before the payload speaks for it. Inside
/// the ten seconds or so a process woken for a push is left running
/// before the system may freeze it again — after that, nothing here runs
/// until the application is opened, which was the complaint.
private const val FALLBACK_AFTER_MS = 6_000L

/// How long a badge push keeps the CPU up for the sync it announces. The
/// lock lets go on its own; nothing waits on the sync itself.
private const val BADGE_SYNC_HOLD_MS = 30_000L

/// The words for a fetched event — the GTK app's notification sentences.
private fun pushedSentence(words: FfiPushedNotification): String =
    notificationSentence(words.body, words.senderName, words.isDirect)

/// The sentence for what a notification says, whichever source it came
/// from: a fetched push, or an event the sync delivered.
internal fun notificationSentence(body: FfiNotificationBody, senderName: String, isDirect: Boolean): String =
    when (body) {
        is FfiNotificationBody.Text -> body.body
        is FfiNotificationBody.Emote -> "$senderName ${body.body}"
        is FfiNotificationBody.Audio -> "$senderName sent an audio file."
        is FfiNotificationBody.File -> "$senderName sent a file."
        is FfiNotificationBody.Image -> "$senderName sent an image."
        is FfiNotificationBody.Location -> "$senderName sent their location."
        is FfiNotificationBody.Video -> "$senderName sent a video."
        is FfiNotificationBody.Sticker -> "$senderName sent a sticker."
        is FfiNotificationBody.Invite -> "$senderName invited you"
        is FfiNotificationBody.IncomingCall -> if (body.video) {
            if (isDirect) {
                "Incoming video call. Use another client to answer."
            } else {
                "Incoming video call from $senderName. Use another client to answer."
            }
        } else {
            if (isDirect) {
                "Incoming call. Use another client to answer."
            } else {
                "Incoming call from $senderName. Use another client to answer."
            }
        }
    }
