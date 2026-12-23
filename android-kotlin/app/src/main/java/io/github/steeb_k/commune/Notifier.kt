// Message notifications from the sidebar's own numbers: the server's
// per-room notification counts arrive with every room-list update, and
// the shade mirrors them — one notification per room, gone when the
// count clears. The line it shows is the room's latest message when that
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

    /// Whether notifications are wanted at all: the account setting, and
    /// the room being looked at right now never notifies.
    var enabled: Boolean = true
        set(value) {
            field = value
            AppForeground.notificationsEnabled = value
        }

    /// Mirrored where the push service can read it: it used to announce
    /// the room on screen like any other.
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

    /// Mirror the given rooms' notification counts into the shade.
    ///
    /// What counts as news is the room's latest message, by event, through
    /// the same [AnnouncedMessages] the push service uses: a count that
    /// rose is not news by itself when the message behind it was already
    /// shown by a push, or shown here and swiped away. Only a room with no
    /// readable latest message falls back on the count, since there is
    /// nothing else to tell one announcement from the next.
    fun update(rooms: List<FfiRoom>) {
        // Asked for now rather than remembered: the bookkeeping must be the
        // same account's the push service records under.
        val account = AnnouncedMessages.account(context, app())
        // What the shade holds right now. The push service posts rooms
        // this bookkeeping never saw, and a room read on another device
        // comes down whichever source put it up: the count at zero is the
        // server saying every device is done with it.
        val shown = manager.activeNotifications.mapTo(HashSet()) { it.id }
        // An account signed in to a moment ago: its backlog is recorded,
        // not announced.
        val settling = AnnouncedMessages.settling(context, account)
        for (room in rooms) {
            val id = room.roomId.hashCode()
            val count = room.notificationCount.toLong()
            if (settling) {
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
            if (count == 0L || room.roomId == visibleRoomId ||
                room.roomId == callRoomId || !enabled
            ) {
                val had = AnnouncedMessages.forget(context, account, room.roomId)
                if (had || id in shown) manager.cancel(id)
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
                        post(room, body, timestamp, count.toInt())
                    } else if (id in shown) {
                        // Already announced, and still in the shade: only
                        // the count moves. Swiped away, it stays away.
                        AnnouncedMessages.setKnown(context, account, room.roomId, count)
                        if (fallbackShownFor(context, room.roomId, eventId)) {
                            // Announced by a push that could not read it,
                            // as "New message". The sync can: its words go
                            // in, without a second sound.
                            post(room, body, timestamp, count.toInt(), replacing = eventId)
                        } else {
                            refreshRoomCount(context, room.roomId, count.toInt())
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
                        refreshRoomCount(context, room.roomId, count.toInt())
                    }
                }
                // Nothing readable to show: the count itself is the line,
                // and only more unread than last announced is news — the
                // same count after a restart is not.
                count > AnnouncedMessages.known(context, account, room.roomId) -> {
                    AnnouncedMessages.setKnown(context, account, room.roomId, count)
                    if (id in shown && !summaryShownFor(context, room.roomId)) {
                        // The shade holds a real message for the room,
                        // which says more than a count would: it keeps its
                        // words and takes the new figure.
                        refreshRoomCount(context, room.roomId, count.toInt())
                        continue
                    }
                    val countText = if (count == 1L) "1 new message" else "$count new messages"
                    postRoomMessage(
                        context,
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

    /// `replacing` is the event whose payload stand-in these words take the
    /// place of, when that is what this is rather than a new message.
    private fun post(room: FfiRoom, body: String, timestamp: Long, count: Int, replacing: String? = null) {
        val name = io.github.steeb_k.commune.ui.roomName(room)
        val senderId = room.latestEventSender
        val canReply = room.category != FfiRoomCategory.INVITED
        // Naming the sender reads the store and may fetch their picture;
        // the room-list update this rides on is on the main thread.
        thread {
            val sender = senderId?.let { senderPerson(app(), room.roomId, it) }
            if (replacing != null) {
                replaceFallback(
                    context, room.roomId, replacing, name, room.isDirect, sender, body, timestamp,
                    count = count, canReply = canReply,
                )
            } else {
                // The room may have come on screen while the sender was
                // being named.
                if (room.roomId == visibleRoomId) return@thread
                postRoomMessage(
                    context, room.roomId, name, room.isDirect, sender, body, count, timestamp,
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
