// One notification per room in the shade, in the platform's messaging
// shape — avatar, sender, group title, the lock-screen stand-in — carrying
// exactly one message: the newest. The rest of what is unread is a count
// in the title above it, "3 more", the way every other messaging
// application keeps the latest words in focus. Both sources of message notifications,
// the sidebar's counts and the push service, post through here.
//
// It used to accumulate: each post read the shade's messages back and added
// one, up to twenty-five, oldest first. Swiping that away without reading
// it left the sidebar's bookkeeping knowing a count but not which messages
// the push service had already shown, so the next sync re-announced the
// swiped message and the next real one landed underneath it. The user asked
// on 15 October 2026 for the newest message alone with the rest counted,
// and for a swiped message never to come back. [AnnouncedMessages] is the
// one record both sources consult, keyed by event, which is what makes the
// second half true.
//
// The GTK application sends one plain notification per message with no
// buttons; the conversation shape and the Mark as Read button are this
// platform's own, asked for by the user on 4 September 2026.
package io.github.steeb_k.commune

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Person
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import io.github.steeb_k.commune.core.CoreApp
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

internal const val MESSAGES_CHANNEL_ID = "messages"

/// The channel a message is posted on while the application is on screen:
/// in the shade and on the badge, with no sound and nothing sliding down
/// over the room being read. A separate channel because that is the only
/// thing Android lets decide it — whether a notification may interrupt is
/// the channel's importance, not the notification's — and because it puts
/// the choice in the system's notification settings, by name.
internal const val QUIET_MESSAGES_CHANNEL_ID = "messages_quiet"

/// Whether a notification channel is one of the two messages go on.
internal fun isMessageChannel(channelId: String?): Boolean =
    channelId == MESSAGES_CHANNEL_ID || channelId == QUIET_MESSAGES_CHANNEL_ID

/// What is on screen, for both sources of notifications. The sidebar's
/// counts knew the visible room through [Notifier]; the push service knew
/// nothing, and announced the room being read like any other.
///
/// `started` is kept by [CommuneApplication] from the activity lifecycle,
/// and `visibleRoomId` by [Notifier], whose owner already clears it when
/// the window goes away.
internal object AppForeground {
    /// How many activities are between onStart and onStop.
    @Volatile
    var started: Int = 0

    @Volatile
    var visibleRoomId: String? = null

    val visible: Boolean get() = started > 0

    /// The accounts whose own switch is off, as [Notifier] last heard it
    /// from each. Empty until a session says otherwise, which a process
    /// started by a push has not had the time to.
    @Volatile
    var disabledAccounts: Set<String> = emptySet()

    fun notificationsEnabled(account: String): Boolean = account !in disabledAccounts
}

/// Whether the room is the one being read: on screen, in the account on
/// screen. The same room in another account signed in on this device is
/// not being read by that account, and notifies — the GTK application
/// asks the same two questions of its window. A notification that names
/// no account, from before they did, is taken to be the active one's.
internal fun roomOnScreen(app: CoreApp, account: String?, roomId: String): Boolean {
    if (AppForeground.visibleRoomId != roomId) return false
    return account.isNullOrEmpty() || account == app.sessionUserId()
}

/// What a notification calls the account it is for, or null when the
/// device is signed in to one account and there is nothing to tell apart.
///
/// The display name, as the GTK application passes; the Matrix ID when
/// there is none yet or when two accounts here share one.
internal fun accountLabel(app: CoreApp, account: String): String? {
    val sessions = try {
        app.sessions()
    } catch (_: Exception) {
        return null
    }
    if (sessions.size < 2 || account.isEmpty()) return null
    val names = sessions.associate { it.userId to AccountNames.of(it) }
    val name = names[account]
    return if (name == null || names.values.count { it == name } > 1) account else name
}

/// What each account signed in here is called, kept across starts of the
/// process.
///
/// A session knows its user's display name a moment after it is ready —
/// the profile is read from the store and then from the homeserver — and
/// the first notifications of a process are posted before that moment:
/// after a restart they read "For @bob:localhost · …" where the ones
/// before it had said "For Bob Fischer · …". The name last seen is good
/// enough until the session says otherwise.
internal object AccountNames {
    private val cache = java.util.concurrent.ConcurrentHashMap<String, String>()

    @Volatile
    private var prefs: android.content.SharedPreferences? = null

    /// Called once, before anything is posted.
    fun attach(context: Context) {
        if (prefs != null) return
        val store = context.applicationContext.getSharedPreferences("account_names", Context.MODE_PRIVATE)
        for ((key, value) in store.all) if (value is String) cache[key] = value
        prefs = store
    }

    /// The session's display name, or the one it last had when it does
    /// not know yet. Null for an account that has never had one.
    fun of(session: io.github.steeb_k.commune.core.FfiSessionInfo): String? {
        if (session.userId.isEmpty()) return null
        val name = session.displayName?.takeIf { it.isNotBlank() }
        if (name == null) return cache[session.userId]
        if (cache.put(session.userId, name) != name) {
            prefs?.edit()?.putString(session.userId, name)?.apply()
        }
        return name
    }

    fun forget(account: String) {
        cache.remove(account)
        prefs?.edit()?.remove(account)?.apply()
    }
}

/// A room's notification is the pair of its account, as the tag, and this:
/// one room in two accounts on the device is two notifications, as the GTK
/// application's `{session}//{room}` makes it two.
internal fun roomNotificationId(roomId: String): Int = roomId.hashCode()

/// The request code of a room notification's intents. Two pending intents
/// that differ only in their extras are one to the system, so the account
/// has to be in what it does compare.
private fun requestCode(account: String, roomId: String): Int = "$account|$roomId".hashCode()

/// What makes one room's action intents different from another's to the
/// system, beyond the request code: that is a 32-bit hash, and two rooms
/// that shared one would share a pending intent, so that the older
/// notification's Reply went to the newer room. The receivers are named
/// explicitly and never read it.
private fun roomIntentData(account: String, roomId: String): android.net.Uri =
    android.net.Uri.Builder()
        .scheme("commune-notification")
        .authority("room")
        .appendPath(account)
        .appendPath(roomId)
        .build()

private fun activeRoomNotification(
    manager: NotificationManager,
    account: String,
    roomId: String,
): Notification? = synchronized(postLock) {
    val id = roomNotificationId(roomId)
    justPosted(account, id)
        ?: manager.activeNotifications.firstOrNull { it.id == id && it.tag == account }?.notification
}

/// A room's notification as it was handed to the system, and when.
private class Posted(val notification: Notification, val at: Long)

/// The last one of each, by account and ID, under [postLock].
private val posted = HashMap<Pair<String, Int>, Posted>()

/// How long a notification is taken from [posted] and not from the system:
/// its list of active ones follows a post some milliseconds later, and a
/// second message posted in between found an empty shade, or the state
/// before the first.
private const val POST_SETTLE_MS = 1_000L

private fun justPosted(account: String, id: Int): Notification? =
    posted[account to id]
        ?.takeIf { android.os.SystemClock.elapsedRealtime() - it.at < POST_SETTLE_MS }
        ?.notification

/// The IDs of the room notifications the shade holds for the account, the
/// ones the system has not listed yet among them.
internal fun shownRoomIds(manager: NotificationManager, account: String): Set<Int> = synchronized(postLock) {
    val shown = manager.activeNotifications.filter { it.tag == account }.mapTo(HashSet()) { it.id }
    posted.keys.filter { (owner, id) -> owner == account && justPosted(account, id) != null }
        .mapTo(shown) { it.second }
}

/// Post a room's notification, or its replacement.
private fun notifyRoom(manager: NotificationManager, account: String, id: Int, notification: Notification) =
    synchronized(postLock) {
        posted[account to id] = Posted(notification, android.os.SystemClock.elapsedRealtime())
        manager.notify(account, id, notification)
    }

/// Take a room's notification down, and forget that it was just posted.
internal fun cancelRoomId(manager: NotificationManager, account: String?, id: Int) = synchronized(postLock) {
    if (account != null) posted.remove(account to id)
    manager.cancel(account, id)
}

/// Wait, bounded, for the account's session in a process a notification's
/// button started, where the sessions are still restoring. With no
/// account — a notification from before they carried one — any session.
internal suspend fun awaitAccount(app: CoreApp, account: String?) {
    var waited = 0
    while (waited++ < 16) {
        val ready = if (account.isNullOrEmpty()) {
            app.sessionUserId() != null
        } else {
            app.sessions().any { it.ready && it.userId == account }
        }
        if (ready) return
        delay(500)
    }
}

/// Set, to the event's ID, on a notification posted from a push payload
/// while the event itself was still being fetched: the stand-in the
/// fetched words replace, or that is withdrawn when the event turns out
/// to be nothing to show.
private const val EXTRA_FALLBACK_FOR = "io.github.steeb_k.commune.FALLBACK_FOR"

/// Where a room's notification keeps how many unread messages it says
/// there are besides the one it shows. A push does not know the room's
/// count, so it reads this back and adds one; the next sync replaces it
/// with the server's figure.
private const val EXTRA_MORE = "io.github.steeb_k.commune.MORE"

/// Set on a notification whose line is the count itself ("3 new
/// messages"): saying "2 more messages" above that would count the same
/// messages twice.
private const val EXTRA_SUMMARY = "io.github.steeb_k.commune.SUMMARY"

/// The room's name and the account's label as the notification was built
/// with them, for [refreshRoomCount] to rebuild the title from: the title
/// itself is both, joined.
private const val EXTRA_ROOM_NAME = "io.github.steeb_k.commune.ROOM_NAME"
private const val EXTRA_ACCOUNT_LABEL = "io.github.steeb_k.commune.ACCOUNT_LABEL"

/// The ID of the event whose words the notification shows, for
/// [Notifier] to look again when that event is edited or removed.
private const val EXTRA_EVENT_ID = "io.github.steeb_k.commune.EVENT_ID"

/// The threads the notification has announced replies in, and the newest
/// reply of each: two arrays, side by side. A room has one notification and
/// it shows one message, so the thread of the reply before that one would
/// be forgotten without them, and Mark as Read would leave it unread. On
/// the button's intents under the same names.
private const val EXTRA_THREAD_ROOTS = "io.github.steeb_k.commune.THREAD_ROOTS"
private const val EXTRA_THREAD_EVENTS = "io.github.steeb_k.commune.THREAD_EVENTS"

/// The threads in the given extras: each root, and the newest reply.
private fun coveredThreads(extras: Bundle?): Map<String, String> {
    val roots = extras?.getStringArray(EXTRA_THREAD_ROOTS) ?: return emptyMap()
    val events = extras.getStringArray(EXTRA_THREAD_EVENTS) ?: return emptyMap()
    return roots.zip(events).toMap()
}

/// Posting reads what the shade shows — the room's "more" figure and its
/// badge — and writes it back changed; two sources on their own threads
/// take turns, or one would overwrite the other's figure.
private val postLock = Any()

/// The message a room's notification was last raised for, under [postLock].
private class RaisedMessage(
    val sender: Person?,
    val text: String,
    val timestamp: Long,
    val canReply: Boolean,
    val threadRoot: String?,
    val eventId: String,
    val raisedAt: Long,
)

private val lastRaised = HashMap<String, RaisedMessage>()

/// How long after a message was raised an older one is taken for a message
/// of the same sync, overtaken on the way here, and not for news that was
/// delayed on another server.
private const val OVERTAKEN_MS = 5_000L

/// Which messages have been announced, per account and room, shared by the
/// sidebar's counts and the push service so that neither raises what the
/// other already has.
///
/// A message is announced when its event ID has not been seen and it is not
/// well older than the newest message announced for the room. The second
/// half drops what arrives stale — a room list restored from the store
/// still carrying a latest message from before the shade moved on — since
/// the badge already counts it and the newest message is what should be in
/// focus. "Well older" is [SKEW_MS]: the timestamp is the origin server's,
/// and in a federated room two servers stamp within a few seconds of each
/// other, so a strict order would count a message from the slower server in
/// the badge and never show it. Within the allowance the event ID alone
/// decides, which is how Element X and Signal decide at all times.
///
/// Everything posted was recorded before it was posted, so a swipe needs no
/// bookkeeping of its own: what the user dismissed is already in here and
/// cannot be raised again. The record is dropped when the room's count
/// reaches zero, which is the server saying it has been read.
///
/// The account is the session's user ID, asked for by the caller at the
/// moment of use rather than set on a field: the field it replaces was only
/// set when the account switcher opened, so the record lived under two keys
/// and every switch re-announced every unread room.
internal object AnnouncedMessages {
    /// How many event IDs a room keeps. Only the newest few can still come
    /// round again; anything older is caught by the timestamp.
    private const val MAX_IDS = 50

    /// How far behind the newest announced message a message may be stamped
    /// and still count as news: the clock skew allowed between homeservers,
    /// and between the phone and the server when the push fallback stamps
    /// with the phone's clock. A stale preview is minutes or hours behind,
    /// never this close.
    private const val SKEW_MS = 60_000L

    /// Deciding and recording are one step; the two sources are on
    /// different threads.
    private val lock = Any()

    /// The file the per-count bookkeeping before this used. Its keys have
    /// no field suffix, so they cannot collide with these and are left to
    /// lie there harmlessly.
    private fun prefs(context: Context) =
        context.getSharedPreferences("notified", Context.MODE_PRIVATE)

    private fun key(account: String, roomId: String, field: String) = "$account|$roomId|$field"

    /// Whether the account has only just been signed in to on this device:
    /// the first minute after the bookkeeping first hears of it.
    ///
    /// A new account's first sync delivers every room with the unread
    /// count it has on the server, and none of it is news — adding a
    /// second account put "Family: 102 new messages" in the shade for a
    /// backlog months old. For that minute the notifier records what it
    /// is shown and announces nothing. An account the bookkeeping already
    /// has entries for, from before this was kept, is not new.
    /// A login has just completed for the account, which may be one this
    /// device knew before and was logged out of.
    fun beginSettling(context: Context, account: String) {
        if (account.isEmpty()) return
        prefs(context).edit().putLong("$account||since", System.currentTimeMillis()).apply()
    }

    fun settling(context: Context, account: String): Boolean {
        if (account.isEmpty()) return false
        val since = prefs(context).getLong("$account||since", 0L)
        return System.currentTimeMillis() - since < 60_000
    }

    /// Make sure the account has a time it was first heard of. A login
    /// records one, but only if the session already knew its user ID at
    /// that moment, and an account from before any of this was kept has
    /// none: with no time there is no telling its backlog from its news,
    /// and the first sync of a new login is all backlog.
    fun heard(context: Context, account: String) {
        if (account.isEmpty()) return
        if (prefs(context).getLong("$account||since", 0L) == 0L) beginSettling(context, account)
    }

    /// Whether something stamped with the given time is the account's
    /// backlog from before it was signed in to on this device, which is
    /// never news however late it turns up: a first sync that takes longer
    /// than the quiet minute, or an encrypted room whose old messages only
    /// become readable once the session is verified. Zero is no time at
    /// all, and decides nothing.
    fun beforeLogin(context: Context, account: String, timestamp: Long): Boolean {
        if (account.isEmpty() || timestamp <= 0L) return false
        val since = prefs(context).getLong("$account||since", 0L)
        return since > 0L && timestamp < since - SKEW_MS
    }

    /// When the newest message announced for the room was sent, or zero.
    fun newest(context: Context, account: String, roomId: String): Long =
        prefs(context).getLong(key(account, roomId, "ts"), 0L)

    @Volatile
    private var lastAccount: String? = null

    /// The account the record is kept under: the session's user ID, or —
    /// in a process a push started, whose sessions are still restoring —
    /// the one last seen. The push path may now announce from the payload
    /// before any session is up, and a claim recorded under an empty
    /// account is one the sync would not find, and would announce again.
    fun account(context: Context, app: CoreApp): String {
        val current = app.sessionUserId()
        if (current != null) {
            if (current != lastAccount) {
                lastAccount = current
                prefs(context).edit().putString("|account", current).apply()
            }
            return current
        }
        return lastAccount ?: prefs(context).getString("|account", null).orEmpty()
    }

    /// Whether the message has been announced already, without claiming it.
    fun announced(context: Context, account: String, roomId: String, eventId: String): Boolean =
        synchronized(lock) {
            prefs(context).getString(key(account, roomId, "ids"), null)
                ?.split('\n')
                ?.contains(eventId) == true
        }

    /// Whether the message is news, recording it as announced when it is.
    /// The caller posts it if and only if this says yes.
    fun claim(
        context: Context,
        account: String,
        roomId: String,
        eventId: String,
        timestamp: Long,
        // For an event that is known to be arriving now — one the sync
        // just delivered. The timestamp test is there to drop a stale
        // preview, and an arriving event is not one however it is stamped:
        // a federated message delayed by more than the allowance is still
        // news the first time it is seen.
        byEventOnly: Boolean = false,
    ): Boolean = synchronized(lock) {
        val prefs = prefs(context)
        val newest = prefs.getLong(key(account, roomId, "ts"), 0L)
        val ids = prefs.getString(key(account, roomId, "ids"), null)
            ?.split('\n')
            ?.filter { it.isNotEmpty() }
            .orEmpty()
        if (eventId in ids) return false
        if (!byEventOnly && timestamp < newest - SKEW_MS) return false
        prefs.edit()
            // Never later than now: a homeserver whose clock runs fast, or
            // one that stamps the future on purpose, would otherwise raise
            // the bar above every honest message that follows and mute the
            // room for as long as it stayed unread.
            .putLong(
                key(account, roomId, "ts"),
                maxOf(newest, minOf(timestamp, System.currentTimeMillis())),
            )
            .putString(key(account, roomId, "ids"), (ids + eventId).takeLast(MAX_IDS).joinToString("\n"))
            .apply()
        true
    }

    /// The server count last announced for the room. Only the generic line
    /// — a count with no readable message to show — goes by this.
    fun known(context: Context, account: String, roomId: String): Long =
        prefs(context).getLong(key(account, roomId, "known"), 0L)

    fun setKnown(context: Context, account: String, roomId: String, count: Long) {
        prefs(context).edit().putLong(key(account, roomId, "known"), count).apply()
    }

    /// Drop everything recorded for the account, which has left the
    /// device. Signing in to it again is then a first hearing, and
    /// [settling] gives it its quiet minute without being told.
    fun forgetAccount(context: Context, account: String) = synchronized(lock) {
        if (account.isEmpty()) return@synchronized
        val prefs = prefs(context)
        val editor = prefs.edit()
        for (key in prefs.all.keys) if (key.startsWith("$account|")) editor.remove(key)
        editor.apply()
    }

    /// Drop everything recorded for the room, saying whether there was
    /// anything.
    fun forget(context: Context, account: String, roomId: String): Boolean = synchronized(lock) {
        val prefs = prefs(context)
        val fields = listOf("ts", "ids", "known").map { key(account, roomId, it) }
        if (fields.none { prefs.contains(it) }) return false
        val editor = prefs.edit()
        for (field in fields) editor.remove(field)
        editor.apply()
        true
    }
}

/// Post the room's notification showing this one message.
///
/// Whether the message is news is [AnnouncedMessages]' to say, and the
/// caller asks before it gets here. `sender` is who the message is from, as
/// [senderPerson] builds them; null means the room itself speaks — a count
/// with no readable body, an emote that already names its sender.
///
/// `count` is the server's unread count when known: the badge, and all but
/// one of it is the "more" above the message. The push service does not
/// know it, so with null the figure is the one already in the shade plus
/// this message, or nothing when the shade holds nothing for the room.
/// `summary` says the text is itself the count, which then has no "more".
///
/// `update` says this is the same news in better words — a stand-in
/// replaced, a count line corrected — and not a new message: it makes no
/// sound, does not slide down again, and leaves "more" where it was.
/// `fallbackFor` marks a stand-in posted from a push payload, with the
/// event it stands for. `canReply` is false where there is nothing to
/// reply into, which is an invitation.
///
/// `account` is the user ID of the account the message is for. It is the
/// notification's tag, so the same room in another account is another
/// notification, and it rides on every intent, so a tap opens the room in
/// that account and the buttons act as it. `accountLabel` is what to call
/// it in the title, null with one account signed in ([accountLabel]).
///
/// While the application is on screen the notification goes on the quiet
/// channel: counted in the shade and on the badge, heard and seen by
/// nobody. The room on screen is not posted at all, which is the callers'
/// to see to.
internal fun postRoomMessage(
    context: Context,
    account: String,
    accountLabel: String?,
    roomId: String,
    roomName: String,
    isDirect: Boolean,
    sender: Person?,
    text: String,
    count: Int?,
    timestamp: Long = System.currentTimeMillis(),
    summary: Boolean = false,
    update: Boolean = false,
    fallbackFor: String? = null,
    canReply: Boolean = true,
    // Not news as of now: a message found unread when the process
    // started. Counted in the shade like any other, heard by nobody.
    quiet: Boolean = false,
    // The thread the message is a reply in, and the message itself, when
    // known: Mark as Read then also reads the thread up to it, which the
    // room's own receipt does not do, and so for the threads of the
    // messages this one takes the place of.
    threadRoot: String? = null,
    eventId: String? = null,
    // The root and the event of a thread reply that was overtaken by this
    // message, and is covered by the notification without being shown.
    overtaken: Pair<String, String>? = null,
): Unit = synchronized(postLock) {
    val manager = context.getSystemService(NotificationManager::class.java)
    createMessageChannels(manager)
    val id = roomNotificationId(roomId)
    val code = requestCode(account, roomId)

    val active = activeRoomNotification(manager, account, roomId)

    // Two messages of one sync are posted from two threads, and the older
    // could come last and take the newer one's place. It has nothing to add
    // but its thread and the count.
    if (eventId != null && !summary && !update) {
        val now = android.os.SystemClock.elapsedRealtime()
        val last = lastRaised["$account|$roomId"]
        if (active != null && last != null && last.eventId != eventId &&
            last.timestamp > timestamp && now - last.raisedAt < OVERTAKEN_MS
        ) {
            postRoomMessage(
                context, account, accountLabel, roomId, roomName, isDirect, last.sender, last.text,
                count, last.timestamp,
                update = true, canReply = last.canReply,
                threadRoot = last.threadRoot, eventId = last.eventId,
                overtaken = threadRoot?.let { it to eventId },
            )
            return@synchronized
        }
        lastRaised["$account|$roomId"] =
            RaisedMessage(sender, text, timestamp, canReply, threadRoot, eventId, now)
    }

    val more = when {
        summary -> 0
        count != null -> (count - 1).coerceAtLeast(0)
        active != null && update -> active.extras.getInt(EXTRA_MORE)
        active != null -> active.extras.getInt(EXTRA_MORE) + 1
        else -> 0
    }
    val threads = coveredThreads(active?.extras).toMutableMap()
    overtaken?.let { (root, reply) -> threads[root] = reply }
    if (threadRoot != null && eventId != null) threads[threadRoot] = eventId
    val threadRoots = threads.keys.toTypedArray()
    val threadEvents = threads.values.toTypedArray()
    // An update stays on the channel the news arrived on; anything new is
    // quiet exactly when somebody is looking at the application.
    val channel = when {
        update && active != null && isMessageChannel(active.channelId) -> active.channelId
        AppForeground.visible || quiet -> QUIET_MESSAGES_CHANNEL_ID
        else -> MESSAGES_CHANNEL_ID
    }
    // Without the server's count the badge stays as the shade had it.
    val badge = count ?: active?.number?.takeIf { it > 0 }

    // The conversation shape, unless the line is the count itself: a count
    // "from" the room read as "Invite Room: Invite Room: 5 new messages" in
    // that shape, and a plain title and line say it once.
    val style = if (summary) {
        null
    } else {
        val person = sender ?: Person.Builder().setName(roomName).setKey(roomId).build()
        Notification.MessagingStyle(Person.Builder().setName("You").build())
            .setGroupConversation(!isDirect)
            .addMessage(Notification.MessagingStyle.Message(text, timestamp, person))
            .setConversationTitle(conversationTitle(roomName, isDirect, more, accountLabel))
    }

    val openApp = PendingIntent.getActivity(
        context,
        code,
        Intent(context, MainActivity::class.java)
            .putExtra("room_id", roomId)
            .putExtra("account", account)
            // The thread the newest message is a reply in: the tap opens
            // the thread, which is where that message is shown.
            .putExtra("thread_root", threadRoot)
            .setAction("io.github.steeb_k.commune.OPEN_ROOM"),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val markRead = PendingIntent.getBroadcast(
        context,
        code,
        Intent(context, MarkReadReceiver::class.java)
            .putExtra("room_id", roomId)
            .putExtra("account", account)
            .putExtra(EXTRA_THREAD_ROOTS, threadRoots)
            .putExtra(EXTRA_THREAD_EVENTS, threadEvents)
            .setAction(MarkReadReceiver.ACTION)
            .setData(roomIntentData(account, roomId)),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    val icon = android.graphics.drawable.Icon.createWithResource(context, R.drawable.ic_notify_symbolic)
    val builder = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notify_symbolic)
        // What a count line shows, and what the conversation shape falls
        // back on; the account goes first so that a long room name cannot
        // push it off the end.
        .setContentTitle(plainTitle(roomName, accountLabel))
        .setContentText(if (sender != null && !isDirect) "${sender.name}: $text" else text)
        .setStyle(style)
        .setContentIntent(openApp)
        .setAutoCancel(true)
        .setCategory(Notification.CATEGORY_MESSAGE)
        .setOnlyAlertOnce(update)
        .addExtras(
            Bundle().apply {
                putInt(EXTRA_MORE, more)
                putBoolean(EXTRA_SUMMARY, summary)
                putString(EXTRA_ROOM_NAME, roomName)
                if (accountLabel != null) putString(EXTRA_ACCOUNT_LABEL, accountLabel)
                if (fallbackFor != null) putString(EXTRA_FALLBACK_FOR, fallbackFor)
                (eventId ?: fallbackFor)?.let { putString(EXTRA_EVENT_ID, it) }
                putStringArray(EXTRA_THREAD_ROOTS, threadRoots)
                putStringArray(EXTRA_THREAD_EVENTS, threadEvents)
            }
        )
        // Message content stays off the lock screen when the user hides
        // sensitive notifications; the OS shows this instead.
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(redactedNotification(context, channel))
    if (canReply) {
        // The typed text rides back on the intent, which is why this one
        // has to be mutable where every other is not.
        val reply = PendingIntent.getBroadcast(
            context,
            code,
            Intent(context, ReplyReceiver::class.java)
                .putExtra("room_id", roomId)
                .putExtra("account", account)
                .putExtra("room_name", roomName)
                .putExtra(EXTRA_THREAD_ROOTS, threadRoots)
                .putExtra(EXTRA_THREAD_EVENTS, threadEvents)
                .setAction(ReplyReceiver.ACTION)
                .setData(roomIntentData(account, roomId)),
            PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        builder.addAction(
            Notification.Action.Builder(icon, "Reply", reply)
                .addRemoteInput(RemoteInput.Builder(ReplyReceiver.KEY_TEXT).setLabel("Reply").build())
                .setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY)
                .setAllowGeneratedReplies(true)
                .build()
        )
    }
    builder.addAction(
        Notification.Action.Builder(icon, "Mark as read", markRead)
            .setSemanticAction(Notification.Action.SEMANTIC_ACTION_MARK_AS_READ)
            .build()
    )
    if (badge != null) builder.setNumber(badge)
    notifyRoom(manager, account, id, builder.build())
}

/// Both channels messages go on. Creating one that exists changes nothing,
/// so whoever posts first makes them.
internal fun createMessageChannels(manager: NotificationManager) {
    manager.createNotificationChannel(
        NotificationChannel(
            MESSAGES_CHANNEL_ID,
            "Messages",
            NotificationManager.IMPORTANCE_HIGH,
        )
    )
    manager.createNotificationChannel(
        NotificationChannel(
            QUIET_MESSAGES_CHANNEL_ID,
            "Messages while Commune is open",
            NotificationManager.IMPORTANCE_LOW,
        )
    )
}

/// Whether the shade still holds the stand-in a push payload posted for
/// this event.
internal fun fallbackShownFor(context: Context, account: String, roomId: String, eventId: String): Boolean {
    val manager = context.getSystemService(NotificationManager::class.java)
    return activeRoomNotification(manager, account, roomId)
        ?.extras?.getString(EXTRA_FALLBACK_FOR) == eventId
}

/// Whether what the shade holds for the room is a count line ("3 new
/// messages") rather than a message.
internal fun summaryShownFor(context: Context, account: String, roomId: String): Boolean {
    val manager = context.getSystemService(NotificationManager::class.java)
    return activeRoomNotification(manager, account, roomId)
        ?.extras?.getBoolean(EXTRA_SUMMARY) == true
}

/// Put the event's real words where its stand-in is, quietly. A stand-in
/// that is no longer there — swiped away, read, or overtaken by a newer
/// message — is left as it is: the message was announced once already.
internal fun replaceFallback(
    context: Context,
    account: String,
    accountLabel: String?,
    roomId: String,
    eventId: String,
    roomName: String,
    isDirect: Boolean,
    sender: Person?,
    text: String,
    timestamp: Long,
    count: Int? = null,
    canReply: Boolean = true,
    threadRoot: String? = null,
) = synchronized(postLock) {
    if (!fallbackShownFor(context, account, roomId, eventId)) return@synchronized
    postRoomMessage(
        context, account, accountLabel, roomId, roomName, isDirect, sender, text, count, timestamp,
        update = true, canReply = canReply, threadRoot = threadRoot, eventId = eventId,
    )
}

/// The event whose words the shade shows for the room, when it is known.
internal fun shownEvent(context: Context, account: String, roomId: String): String? {
    val manager = context.getSystemService(NotificationManager::class.java)
    return activeRoomNotification(manager, account, roomId)?.extras?.getString(EXTRA_EVENT_ID)
}

/// The event the shade shows was edited: put its new words in, quietly.
/// Nothing if it shows them already, or something else by now.
internal fun rewordShown(context: Context, account: String, roomId: String, eventId: String, text: String) =
    synchronized(postLock) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val active = activeRoomNotification(manager, account, roomId) ?: return@synchronized
        if (active.extras.getString(EXTRA_EVENT_ID) != eventId) return@synchronized
        val builder = Notification.Builder.recoverBuilder(context, active).setOnlyAlertOnce(true)
        val style = builder.style as? Notification.MessagingStyle ?: return@synchronized
        val old = style.messages.lastOrNull() ?: return@synchronized
        if (old.text?.toString() == text) return@synchronized
        style.messages.clear()
        style.addMessage(Notification.MessagingStyle.Message(text, old.timestamp, old.senderPerson))
        // The room stands in for the sender under its own ID; see
        // [postRoomMessage].
        val sender = old.senderPerson?.takeIf { style.isGroupConversation && it.key != roomId }
        builder.setContentText(if (sender != null) "${sender.name}: $text" else text)
        notifyRoom(manager, account, roomNotificationId(roomId), builder.build())
    }

/// The event the shade shows was removed, and the room has other messages
/// unread: how many is all that is left to say.
internal fun countInPlaceOf(
    context: Context,
    account: String,
    accountLabel: String?,
    roomId: String,
    eventId: String,
    roomName: String,
    isDirect: Boolean,
    count: Int,
) = synchronized(postLock) {
    if (shownEvent(context, account, roomId) != eventId) return@synchronized
    postRoomMessage(
        context, account, accountLabel, roomId, roomName, isDirect, null, countSentence(count), count,
        summary = true, update = true,
    )
}

/// The line that is only a count.
internal fun countSentence(count: Int): String =
    if (count == 1) "1 new message" else "$count new messages"

/// Take the event's stand-in down: the event turned out to be nothing to
/// show. Only the stand-in — a newer message that took its place stays.
internal fun withdrawFallback(context: Context, account: String, roomId: String, eventId: String) =
    synchronized(postLock) {
        if (!fallbackShownFor(context, account, roomId, eventId)) return@synchronized
        cancelRoomId(context.getSystemService(NotificationManager::class.java), account, roomNotificationId(roomId))
    }

/// Bring the room's notification, if the shade still holds it, in line with
/// the server's count without raising anything: the same message, a new
/// "more" and badge, and no sound. A notification the user swiped away
/// stays gone — that is the whole of the complaint this answers.
internal fun refreshRoomCount(context: Context, account: String, roomId: String, count: Int) = synchronized(postLock) {
    val manager = context.getSystemService(NotificationManager::class.java)
    val id = roomNotificationId(roomId)
    val active = activeRoomNotification(manager, account, roomId)
        ?: return@synchronized
    val summary = active.extras.getBoolean(EXTRA_SUMMARY)
    val more = if (summary) 0 else (count - 1).coerceAtLeast(0)
    if (active.number == count && active.extras.getInt(EXTRA_MORE) == more) return@synchronized
    val builder = Notification.Builder.recoverBuilder(context, active)
        .setNumber(count)
        .setOnlyAlertOnce(true)
        .addExtras(Bundle().apply { putInt(EXTRA_MORE, more) })
    // There the count is the line itself.
    if (summary) builder.setContentText(countSentence(count))
    // The recovered builder carries the style it was built with; the title
    // is the only part of it the count changes.
    (builder.style as? Notification.MessagingStyle)?.let { style ->
        val roomName = active.extras.getString(EXTRA_ROOM_NAME)
            ?: active.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val label = active.extras.getString(EXTRA_ACCOUNT_LABEL)
        style.setConversationTitle(conversationTitle(roomName, !style.isGroupConversation, more, label))
    }
    notifyRoom(manager, account, id, builder.build())
}

/// The title of a notification that is not in the conversation shape.
private fun plainTitle(roomName: String, accountLabel: String?): String =
    if (accountLabel != null) "For $accountLabel · $roomName" else roomName

/// Bring what each notification in the shade calls its account in line
/// with the accounts there are now, quietly. A second account signing in
/// gives the first one's notifications their "For …", and the last other
/// account leaving takes it off again: with one account signed in nothing
/// says whose a notification is, including the ones already up.
internal fun relabelRoomNotifications(context: Context, app: CoreApp) = synchronized(postLock) {
    val manager = context.getSystemService(NotificationManager::class.java)
    for (shown in manager.activeNotifications) {
        val account = shown.tag ?: continue
        val active = shown.notification
        if (!isMessageChannel(active.channelId)) continue
        // Only what [postRoomMessage] built; a failed reply has no room
        // name in its extras and no account in its title.
        val roomName = active.extras.getString(EXTRA_ROOM_NAME) ?: continue
        val label = accountLabel(app, account)
        if (label == active.extras.getString(EXTRA_ACCOUNT_LABEL)) continue
        val builder = Notification.Builder.recoverBuilder(context, active)
            .setOnlyAlertOnce(true)
            .setContentTitle(plainTitle(roomName, label))
            .addExtras(Bundle().apply { putString(EXTRA_ACCOUNT_LABEL, label) })
        (builder.style as? Notification.MessagingStyle)?.let { style ->
            val more = active.extras.getInt(EXTRA_MORE)
            style.setConversationTitle(conversationTitle(roomName, !style.isGroupConversation, more, label))
        }
        notifyRoom(manager, account, shown.id, builder.build())
    }
}

/// What the shade draws above the message: the room's name in a group
/// room, "weekend plans (4 unread)" when more is unread than the message
/// shown; in a direct chat nothing — the platform names the sender on its
/// own — or just "4 unread". The collapsed line of a bundled notification is
/// the platform's "title: sender text", and with the sender's name in the
/// title as well it read "bob · 2 more: bob r2 m3" on the emulator.
///
/// The subtext would be the natural place for the count, and it was the
/// first place tried; but once Android bundles two of this application's
/// notifications into a group, which two rooms notifying is enough for, a
/// child's header shows only its time and the subtext is gone. The
/// conversation title is drawn in every state the shade has.
///
/// The count is the room's unread total, capped the way the room list caps
/// its badge, and in parentheses: "Dev Chat · 234 more: Bob Fischer" is
/// what the collapsed line made of the earlier wording, which read as if
/// 234 people were called Bob Fischer.
///
/// With more than one account signed in the title also says whose the
/// message is, for the same reason the count is here and not in the
/// subtext: this is the one line every state of the shade draws. It goes
/// in front, "For Bob Fischer · Dev Chat (4 unread)", because a title
/// too long for its row loses its end, and the end must not be the only
/// thing telling two notifications for one room apart. "For", because a
/// bare name in a messaging notification reads as the sender.
private fun conversationTitle(roomName: String, isDirect: Boolean, more: Int, accountLabel: String?): String? {
    val unread = if (more >= 99) "99+" else "${more + 1}"
    val title = when {
        more > 0 && isDirect -> "$unread unread"
        more > 0 -> "$roomName ($unread unread)"
        isDirect -> null
        else -> roomName
    }
    return when {
        accountLabel == null -> title
        title == null -> "For $accountLabel"
        else -> "For $accountLabel · $title"
    }
}

/// The Mark as Read button: the room is marked read on the server and its
/// notification taken down, without the app coming to the front.
class MarkReadReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val roomId = intent.getStringExtra("room_id") ?: return
        // The account the notification was for, which need not be the one
        // on screen; the room is marked read as that account and the
        // window stays where it is.
        val account = intent.getStringExtra("account")
        val manager = context.getSystemService(NotificationManager::class.java)
        cancelRoomNotification(manager, account, roomId)
        val app = (context.applicationContext as CommuneApplication).state.app
        // The request outlives this callback, which the system allows for
        // a short while once told.
        val result = goAsync()
        thread {
            try {
                runBlocking {
                    withTimeout(MARK_READ_LIMIT_MS) {
                        // In a process this tap started, the sessions are
                        // still restoring, and the request used to be
                        // dropped for want of one.
                        awaitAccount(app, account)
                        markRoomReadAs(app, account, roomId)
                        markThreadsReadAs(app, account, roomId, coveredThreads(intent.extras))
                    }
                }
            } catch (failure: Exception) {
                // The next sync will still show the room unread, which is
                // the truth.
                Log.w("CommuneNotify", "Could not mark a room read from its notification", failure)
            } finally {
                result.finish()
            }
        }
    }

    companion object {
        const val ACTION = "io.github.steeb_k.commune.MARK_READ"

        /// Inside the ten seconds or so a broadcast is allowed.
        private const val MARK_READ_LIMIT_MS = 9_000L
    }
}

/// Take a room's notification down. One posted before notifications
/// carried their account has no tag and names none.
private fun cancelRoomNotification(manager: NotificationManager, account: String?, roomId: String) {
    cancelRoomId(manager, account, roomNotificationId(roomId))
}

/// `Notification.FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY`, which the SDK
/// documents and does not let an application name.
private const val FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY = 0x00010000

/// Take down the notification a reply was typed into. Blocks for a
/// moment; call off the main thread.
///
/// From Android 15 the system keeps a notification that was replied from
/// (`FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY`) and does not act on the
/// application's cancel while the flag is set: on the emulator, API 36,
/// the notification stayed in the shade after its reply had been sent and
/// the room marked read. An update from the application clears the flag,
/// so the notification is posted once more as it is, silently, and
/// canceled once the system has had time to take that in. The wait is a
/// fixed one because there is nothing to watch: the list of active
/// notifications answers with the update while it is still queued, and a
/// cancel that arrives before it is posted only withdraws it.
private fun cancelReplied(context: Context, manager: NotificationManager, account: String?, roomId: String) {
    val id = roomNotificationId(roomId)
    if (Build.VERSION.SDK_INT >= 35) {
        manager.activeNotifications.firstOrNull { it.id == id && it.tag == account }
            ?.notification
            ?.takeIf { it.flags and FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY != 0 }
            ?.let {
                val same = Notification.Builder.recoverBuilder(context, it).setOnlyAlertOnce(true).build()
                same.flags = same.flags and FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY.inv()
                manager.notify(account, id, same)
                Thread.sleep(REPLIED_UPDATE_SETTLE_MS)
            }
    }
    cancelRoomNotification(manager, account, roomId)
}

/// How long the system is given to post the update [cancelReplied] sends
/// before the cancel that follows it.
private const val REPLIED_UPDATE_SETTLE_MS = 600L

private suspend fun markRoomReadAs(app: CoreApp, account: String?, roomId: String) {
    if (account.isNullOrEmpty()) app.markRoomRead(roomId) else app.markRoomReadAs(account, roomId)
}

/// Mark each of the given threads as read up to its given reply. The room's
/// receipt is for the room's own timeline, and a thread keeps its count
/// until a receipt names it.
private suspend fun markThreadsReadAs(
    app: CoreApp,
    account: String?,
    roomId: String,
    threads: Map<String, String>,
) {
    if (account.isNullOrEmpty()) return
    for ((root, eventId) in threads) {
        try {
            app.markThreadReadAs(account, roomId, root, eventId)
        } catch (cancelled: kotlinx.coroutines.CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            // One that is refused does not keep the others unread.
            Log.w("CommuneNotify", "Could not mark a thread read from its notification", failure)
        }
    }
}

/// The Reply button: what was typed into the notification is sent to the
/// room as a message, the room is marked read — answering it is reading it
/// — and the notification comes down, all without the application coming
/// to the front.
///
/// The text is Markdown, as the composer's is, and goes through the same
/// `send_message`: the core's send queue takes it, so a reply typed with
/// no network is sent when there is one.
class ReplyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val roomId = intent.getStringExtra("room_id") ?: return
        // The reply goes out as the account the notification was for,
        // whichever one the window is showing.
        val account = intent.getStringExtra("account")
        val roomName = intent.getStringExtra("room_name") ?: "Commune"
        val text = RemoteInput.getResultsFromIntent(intent)
            ?.getCharSequence(KEY_TEXT)?.toString()?.trim().orEmpty()
        val appContext = context.applicationContext
        val manager = appContext.getSystemService(NotificationManager::class.java)
        if (text.isEmpty()) {
            // Nothing typed is nothing sent, but the shade is still
            // showing its spinner and only a change takes it away.
            thread { cancelReplied(appContext, manager, account, roomId) }
            return
        }
        val app = (appContext as CommuneApplication).state.app

        // The system allows a broadcast about ten seconds; the send may
        // have a session to wait for first. The broadcast is let go in
        // time, and a wake lock carries the rest.
        val result = goAsync()
        val finished = AtomicBoolean(false)
        val finish = { if (finished.compareAndSet(false, true)) result.finish() }
        Handler(Looper.getMainLooper()).postDelayed({ finish() }, BROADCAST_LIMIT_MS)
        val awake = holdAwake(appContext, "commune:reply", REPLY_LIMIT_MS + 5_000L)

        thread {
            try {
                runBlocking {
                    withTimeout(REPLY_LIMIT_MS) {
                        // In a process this tap started, the sessions are
                        // still restoring.
                        awaitAccount(app, account)
                        if (account.isNullOrEmpty()) {
                            app.sendMessage(roomId, text, emptyList(), emptyList())
                        } else {
                            app.sendMessageAs(account, roomId, text)
                        }
                    }
                }
                cancelReplied(appContext, manager, account, roomId)
                try {
                    runBlocking {
                        withTimeout(REPLY_LIMIT_MS) {
                            markRoomReadAs(app, account, roomId)
                            markThreadsReadAs(app, account, roomId, coveredThreads(intent.extras))
                        }
                    }
                } catch (_: Exception) {
                    // The room stays unread, which is the truth.
                }
            } catch (failure: Exception) {
                Log.w("CommuneReply", "Could not send a reply from the notification", failure)
                postReplyFailed(appContext, account, roomId, roomName, text)
            } finally {
                awake?.let { if (it.isHeld) it.release() }
                finish()
            }
        }
    }

    companion object {
        const val ACTION = "io.github.steeb_k.commune.REPLY"
        const val KEY_TEXT = "reply_text"
        private const val BROADCAST_LIMIT_MS = 8_000L
        private const val REPLY_LIMIT_MS = 30_000L
    }
}

/// Say that a reply typed into a notification did not go, in the place of
/// the notification it was typed into, with the words so they are not
/// lost. Tapping it opens the room.
private fun postReplyFailed(context: Context, account: String?, roomId: String, roomName: String, text: String) =
    synchronized(postLock) {
        val manager = context.getSystemService(NotificationManager::class.java)
        createMessageChannels(manager)
        val id = roomNotificationId(roomId)
        val openApp = PendingIntent.getActivity(
            context,
            requestCode(account.orEmpty(), roomId),
            Intent(context, MainActivity::class.java)
                .putExtra("room_id", roomId)
                .putExtra("account", account)
                .setAction("io.github.steeb_k.commune.OPEN_ROOM"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        manager.notify(
            account,
            id,
            Notification.Builder(context, MESSAGES_CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_notify_symbolic)
                .setContentTitle("Reply to $roomName not sent")
                .setContentText(text)
                .setStyle(Notification.BigTextStyle().bigText(text))
                .setContentIntent(openApp)
                .setAutoCancel(true)
                .setCategory(Notification.CATEGORY_ERROR)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setPublicVersion(redactedNotification(context, MESSAGES_CHANNEL_ID))
                .build(),
        )
    }
