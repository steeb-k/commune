// Message notifications from the sidebar's own numbers: the server's
// per-room notification counts arrive with every room-list update, and
// the shade mirrors them — one notification per room and account, gone
// when the count clears.
//
// Every account signed in on the device is mirrored, not only the one on
// screen: the GTK application gives each session a notifications object of
// its own, and until 22 December 2026 this was fed by the room-list
// listener, which follows the active session, so a message for any other
// account said nothing until that account was switched to. The line it shows is the room's latest message when that
// is readable, announced by event through the record the push service
// shares (MessageNotifications.kt); the counts are what the server
// already vouches for.
package io.github.steeb_k.commune

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiRoomCategory
import kotlin.concurrent.thread

/// `app` is the core, asked for when a message is posted: the notifier
/// is built before the core is.
class Notifier(private val context: Context, private val app: () -> CoreApp) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    /// What each account last delivered, so that its own switch can be
    /// applied the moment it is flipped rather than at its next sync.
    private class Delivered(val enabled: Boolean, val rooms: List<FfiRoom>)

    private val delivered = HashMap<String, Delivered>()

    /// The room on screen, which never notifies — for the account on
    /// screen, and for no other. Mirrored where the push service can read
    /// it: it used to announce the room on screen like any other.
    var visibleRoomId: String? = null
        set(value) {
            field = value
            AppForeground.visibleRoomId = value
        }

    /// The room a call is happening in, which announces itself: an
    /// m.call.invite notifies by push rule like any other event, so a
    /// ringing phone was also posting "1 new message" for the same call.
    /// The call handler owns that announcement; this stays quiet.
    var callRoomId: String? = null

    init {
        createMessageChannels(manager)
    }

    /// The account's "Enable Notifications for This Account" was flipped.
    /// What it last delivered is gone through again, which takes its
    /// notifications down at once when it was switched off.
    fun setEnabled(account: String, enabled: Boolean) {
        val rooms = delivered[account]?.rooms ?: return
        update(account, enabled, rooms)
    }

    /// The account left the device: its notifications come down and its
    /// record goes, and every other account's stay exactly as they are.
    fun accountGone(account: String) {
        delivered.remove(account)
        AppForeground.disabledAccounts = AppForeground.disabledAccounts - account
        manager.activeNotifications
            .filter { it.tag == account && isMessageChannel(it.notification.channelId) }
            .forEach { manager.cancel(it.tag, it.id) }
        AnnouncedMessages.forgetAccount(context, account)
        relabel(app())
    }

    /// How many accounts the notifications in the shade were last labeled
    /// for.
    private var labeledFor = 0

    /// When the number of accounts changes, so does whether a notification
    /// says whose it is — for the ones already in the shade as well.
    private fun relabel(core: CoreApp) {
        val accounts = try {
            core.sessions().size
        } catch (_: Exception) {
            return
        }
        if (accounts == labeledFor) return
        labeledFor = accounts
        relabelRoomNotifications(context, core)
    }

    /// Mirror one account's notification counts into the shade. `account`
    /// is its user ID and `enabled` its own notification switch. Called on
    /// the main thread, for every account signed in, each with its own
    /// rooms.
    ///
    /// What counts as news is the room's latest message, by event, through
    /// the same [AnnouncedMessages] the push service uses: a count that
    /// rose is not news by itself when the message behind it was already
    /// shown by a push, or shown here and swiped away. Only a room with no
    /// readable latest message falls back on the count, since there is
    /// nothing else to tell one announcement from the next.
    fun update(account: String, enabled: Boolean, rooms: List<FfiRoom>) {
        val core = app()
        // A list that was already on its way when the account left: its
        // notifications have been taken down and must not come back.
        val signedIn = try {
            core.sessions().any { it.userId == account }
        } catch (_: Exception) {
            false
        }
        if (!signedIn) return
        delivered[account] = Delivered(enabled, rooms)
        AppForeground.disabledAccounts =
            if (enabled) AppForeground.disabledAccounts - account else AppForeground.disabledAccounts + account
        // Kept where the push service finds it for a push that names no
        // account: the active one's is what such a push is taken to be for.
        AnnouncedMessages.account(context, core)
        // Only the account on screen has a room on screen, or a call.
        val onScreen = account == core.sessionUserId()
        val visibleRoomId = if (onScreen) visibleRoomId else null
        val callRoomId = if (onScreen) callRoomId else null
        relabel(core)
        // Null with one account signed in: nothing to tell apart.
        val label = accountLabel(core, account)
        // What the shade holds for this account right now. The push
        // service posts rooms this bookkeeping never saw, and a room read
        // on another device comes down whichever source put it up: the
        // count at zero is the server saying every device is done with it.
        val shown = manager.activeNotifications.filter { it.tag == account }.mapTo(HashSet()) { it.id }
        // An account signed in to a moment ago: its backlog is recorded,
        // not announced.
        val settling = AnnouncedMessages.settling(context, account)
        for (room in rooms) {
            val id = roomNotificationId(room.roomId)
            val count = room.notificationCount.toLong()
            // Or an account whose own switch is off. What arrives while
            // it is off is recorded the same way, so that switching it
            // back on announces what comes next and not the backlog: on
            // the emulator, re-enabling an account whose records had been
            // dropped put five rooms' old messages in the shade at once.
            if (settling || !enabled) {
                if (!enabled && id in shown) manager.cancel(account, id)
                if (count > 0) {
                    room.latestEventId?.let {
                        AnnouncedMessages.claim(
                            context, account, room.roomId, it, room.latestEventTimestamp.toLong(),
                        )
                    }
                    AnnouncedMessages.setKnown(context, account, room.roomId, count)
                }
                continue
            }
            if (count == 0L && room.roomId != visibleRoomId && room.roomId != callRoomId &&
                id in shown && predatesAnnounced(account, room)
            ) {
                // A zero from before the message the shade is showing: the
                // push announced it and the sync has not caught up. Taking
                // it for "read everywhere" removed the notification a
                // push had just posted, in a process the push itself
                // started, and the message waited for the phone to be
                // picked up.
                continue
            }
            if (count == 0L || room.roomId == visibleRoomId || room.roomId == callRoomId) {
                val had = AnnouncedMessages.forget(context, account, room.roomId)
                if (had || id in shown) manager.cancel(account, id)
                continue
            }
            // The account's backlog from before it was signed in to here,
            // turning up after the quiet minute: recorded, not announced.
            if (AnnouncedMessages.beforeLogin(
                    context, account, room.latestEventTimestamp.toLong(),
                )
            ) {
                room.latestEventId?.let {
                    AnnouncedMessages.claim(
                        context, account, room.roomId, it, room.latestEventTimestamp.toLong(),
                    )
                }
                AnnouncedMessages.setKnown(context, account, room.roomId, count)
                continue
            }

            // The latest message, when it is readable, with its sender. Our
            // own message is never shown: the count that raised this
            // notification is always for someone else, but the room list can
            // carry a reply we just sent as the latest event before that
            // message settles, which is how our own words came to appear on
            // an incoming notification.
            val body = room.latestEventBody?.takeIf { !room.latestEventIsOwn }
            val eventId = room.latestEventId
            when {
                body != null && eventId != null -> {
                    val timestamp = room.latestEventTimestamp.toLong()
                    if (AnnouncedMessages.claim(context, account, room.roomId, eventId, timestamp)) {
                        AnnouncedMessages.setKnown(context, account, room.roomId, count)
                        post(account, label, room, body, timestamp, count.toInt())
                    } else if (id in shown) {
                        // Already announced, and still in the shade: only
                        // the count moves. Swiped away, it stays away.
                        AnnouncedMessages.setKnown(context, account, room.roomId, count)
                        if (fallbackShownFor(context, account, room.roomId, eventId)) {
                            // Announced by a push that could not read it,
                            // as "New message". The sync can: its words go
                            // in, without a second sound.
                            post(account, label, room, body, timestamp, count.toInt(), replacing = eventId)
                        } else {
                            refreshRoomCount(context, account, room.roomId, count.toInt())
                        }
                    }
                }
                // No readable latest message from somebody else, but the
                // latest event is one a push already announced, or our own
                // — a reply from the notification, say, in the moment
                // before its read receipt lands. Either way the count
                // rising is not news: a push that showed "bob: hello" used
                // to be overwritten here, with a second sound, by "1 new
                // message" for the same hello.
                room.latestEventIsOwn ||
                    (eventId != null && AnnouncedMessages.announced(context, account, room.roomId, eventId)) -> {
                    if (id in shown) {
                        AnnouncedMessages.setKnown(context, account, room.roomId, count)
                        refreshRoomCount(context, account, room.roomId, count.toInt())
                    }
                }
                // Nothing readable to show: the count itself is the line,
                // and only more unread than last announced is news — the
                // same count after a restart is not.
                count > AnnouncedMessages.known(context, account, room.roomId) -> {
                    AnnouncedMessages.setKnown(context, account, room.roomId, count)
                    if (id in shown && !summaryShownFor(context, account, room.roomId)) {
                        // The shade holds a real message for the room,
                        // which says more than a count would: it keeps its
                        // words and takes the new figure.
                        refreshRoomCount(context, account, room.roomId, count.toInt())
                        continue
                    }
                    val countText = if (count == 1L) "1 new message" else "$count new messages"
                    postRoomMessage(
                        context,
                        account,
                        label,
                        room.roomId,
                        io.github.steeb_k.commune.ui.roomName(room),
                        room.isDirect,
                        null,
                        countText,
                        count.toInt(),
                        summary = true,
                        // A count line already in the shade is corrected
                        // in place: the same line with a new figure does
                        // not sound again.
                        update = id in shown,
                        canReply = room.category != FfiRoomCategory.INVITED,
                    )
                }
            }
        }
    }

    /// Whether the room as the list has it is older than what was last
    /// announced for it: its latest event is not one that was announced,
    /// and is stamped before the newest that was. Bounded at ten minutes
    /// from that message, so a room whose list entry never names a latest
    /// event cannot keep a notification up for good after it was read on
    /// another device.
    private fun predatesAnnounced(account: String, room: FfiRoom): Boolean {
        val newest = AnnouncedMessages.newest(context, account, room.roomId)
        if (newest == 0L) return false
        val latest = room.latestEventId
        if (latest != null && AnnouncedMessages.announced(context, account, room.roomId, latest)) {
            return false
        }
        if (room.latestEventTimestamp.toLong() >= newest) return false
        return System.currentTimeMillis() - newest < 600_000
    }

    /// `replacing` is the event whose payload stand-in these words take the
    /// place of, when that is what this is rather than a new message.
    private fun post(
        account: String,
        label: String?,
        room: FfiRoom,
        body: String,
        timestamp: Long,
        count: Int,
        replacing: String? = null,
    ) {
        val name = io.github.steeb_k.commune.ui.roomName(room)
        val senderId = room.latestEventSender
        val canReply = room.category != FfiRoomCategory.INVITED
        // Naming the sender reads the store and may fetch their picture;
        // the room-list update this rides on is on the main thread.
        thread {
            val sender = senderId?.let { senderPerson(app(), room.roomId, it, account = account) }
            if (replacing != null) {
                replaceFallback(
                    context, account, label, room.roomId, replacing, name, room.isDirect, sender, body, timestamp,
                    count = count, canReply = canReply,
                )
            } else {
                // The room may have come on screen while the sender was
                // being named.
                if (roomOnScreen(app(), account, room.roomId)) return@thread
                postRoomMessage(
                    context, account, label, room.roomId, name, room.isDirect, sender, body, count, timestamp,
                    canReply = canReply,
                )
            }
        }
    }
}

/// The lock-screen stand-in: app name and "New message", nothing else.
internal fun redactedNotification(context: Context, channelId: String): Notification =
    Notification.Builder(context, channelId)
        .setSmallIcon(R.drawable.ic_notify_symbolic)
        .setContentTitle("Commune")
        .setContentText("New message")
        .build()
