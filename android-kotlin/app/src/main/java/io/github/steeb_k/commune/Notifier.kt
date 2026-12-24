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
import io.github.steeb_k.commune.core.FfiNotificationBody
import io.github.steeb_k.commune.core.FfiNotifiedEvent
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.FfiSyncNotification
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
        AccountNames.attach(context)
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
            .forEach { cancelRoomId(manager, account, it.id) }
        AnnouncedMessages.forgetAccount(context, account)
        AccountNames.forget(account)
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
        val shown = shownRoomIds(manager, account)
        AnnouncedMessages.heard(context, account)
        // An account signed in to a moment ago: its backlog is recorded,
        // not announced.
        val settling = AnnouncedMessages.settling(context, account)
        for (room in rooms) {
            val id = roomNotificationId(room.roomId)
            // The homeserver's figure, not the list's badge: the badge is
            // zero as soon as the room's own timeline has been read here,
            // and a reply in a thread — which that does not read — then
            // looked like "read on every device". Its notification came
            // down the moment it went up, and the record of what had been
            // announced was dropped with it, so the next start of the
            // process announced the room's latest message all over again.
            val count = room.serverNotificationCount.toLong()
            // Or an account whose own switch is off. What arrives while
            // it is off is recorded the same way, so that switching it
            // back on announces what comes next and not the backlog: on
            // the emulator, re-enabling an account whose records had been
            // dropped put five rooms' old messages in the shade at once.
            if (settling || !enabled) {
                if (!enabled && id in shown) cancelRoomId(manager, account, id)
                if (count > 0) {
                    // While the account settles, only its backlog is
                    // recorded as seen. What is stamped after the login is
                    // live, and [announce] says it: recording it here first
                    // is how a mention sent half a minute after signing in
                    // came to be announced by nobody.
                    val live = enabled && room.latestEventTimestamp.toLong() > 0L &&
                        !AnnouncedMessages.beforeLogin(
                            context, account, room.latestEventTimestamp.toLong(),
                        )
                    if (!live) seen(account, room)
                    AnnouncedMessages.setKnown(context, account, room.roomId, count)
                }
                continue
            }
            val onScreen = room.roomId == visibleRoomId || room.roomId == callRoomId
            if (room.category == FfiRoomCategory.INVITED && !onScreen) {
                // An invitation has no count: the server keeps none for a
                // room not joined. Its notification is [announce]'s, from
                // the invitation itself, and it stays until the invitation
                // is answered — zero here says nothing about it.
                continue
            }
            if (room.category == FfiRoomCategory.LEFT) {
                // Left, or an invitation declined: nothing of it remains.
                val had = AnnouncedMessages.forget(context, account, room.roomId)
                if (had || id in shown) cancelRoomId(manager, account, id)
                continue
            }
            if (count == 0L && !onScreen && id in shown && predatesAnnounced(account, room)) {
                // A zero from before the message the shade is showing: the
                // push announced it and the sync has not caught up. Taking
                // it for "read everywhere" removed the notification a
                // push had just posted, in a process the push itself
                // started, and the message waited for the phone to be
                // picked up.
                continue
            }
            if (count == 0L || onScreen) {
                // Read, here or on another device. The notification comes
                // down; the record stays, with the room's latest message
                // added to it as seen. It used to be dropped, and the
                // next count above zero — a reply in a thread is enough —
                // then announced that latest message as if it were the
                // news, to someone who had read it minutes before.
                if (id in shown) cancelRoomId(manager, account, id)
                seen(account, room)
                AnnouncedMessages.setKnown(context, account, room.roomId, count)
                continue
            }
            // The account's backlog from before it was signed in to here,
            // turning up after the quiet minute: recorded, not announced.
            if (AnnouncedMessages.beforeLogin(
                    context, account, room.latestEventTimestamp.toLong(),
                )
            ) {
                seen(account, room)
                AnnouncedMessages.setKnown(context, account, room.roomId, count)
                continue
            }

            if (id in shown) recheck(account, room.roomId)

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
                        // A message from before this process started is
                        // not arriving now: whatever came in while the
                        // process was gone is announced, aloud, by
                        // [announce] from the sync that catches up. What
                        // is left for this branch is a latest message
                        // nobody recorded — after an update, or one a
                        // busy room's sync skipped — and it goes up
                        // without a sound.
                        post(
                            account, label, room, body, timestamp, count.toInt(),
                            quiet = timestamp < processStart - STALE_MS,
                        )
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
                    if (id in shown && !summaryShownFor(context, account, room.roomId)) {
                        // The shade holds a real message for the room,
                        // which says more than a count would: it keeps its
                        // words and takes the new figure.
                        AnnouncedMessages.setKnown(context, account, room.roomId, count)
                        refreshRoomCount(context, account, room.roomId, count.toInt())
                        continue
                    }
                    // The event behind the count may be on its way through
                    // [announce] with its own words — the room list and the
                    // notifying events leave the core on two tasks, and
                    // the list is often first. The count line waits a
                    // moment for it, and is only posted if nothing else
                    // accounted for the count meanwhile.
                    val roomId = room.roomId
                    main.postDelayed({ countLine(account, roomId) }, COUNT_LINE_WAIT_MS)
                }
            }
        }
    }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())

    /// When this process started, near enough: the notifier is built with
    /// the application's state.
    private val processStart = System.currentTimeMillis()

    /// Record the room's latest message as seen, without announcing it.
    private fun seen(account: String, room: FfiRoom) {
        val eventId = room.latestEventId ?: return
        AnnouncedMessages.claim(context, account, room.roomId, eventId, room.latestEventTimestamp.toLong())
    }

    /// The line that is only a count, "3 new messages", for a room whose
    /// unread count rose with nothing readable behind it. Decided again
    /// from what the account delivered last: by now [announce] may have
    /// said it in words, or the room may have been read.
    private fun countLine(account: String, roomId: String) {
        val state = delivered[account] ?: return
        if (!state.enabled) return
        val core = app()
        val room = state.rooms.firstOrNull { it.roomId == roomId } ?: return
        if (room.category == FfiRoomCategory.INVITED || room.category == FfiRoomCategory.LEFT) return
        if (roomOnScreen(core, account, roomId)) return
        val count = room.serverNotificationCount.toLong()
        if (count <= AnnouncedMessages.known(context, account, roomId)) return
        AnnouncedMessages.setKnown(context, account, roomId, count)
        val shown = activeFor(account, roomId)
        if (shown && !summaryShownFor(context, account, roomId)) {
            refreshRoomCount(context, account, roomId, count.toInt())
            return
        }
        postRoomMessage(
            context,
            account,
            accountLabel(core, account),
            roomId,
            io.github.steeb_k.commune.ui.roomName(room),
            room.isDirect,
            null,
            countSentence(count.toInt()),
            count.toInt(),
            summary = true,
            // A count line already in the shade is corrected in place: the
            // same line with a new figure does not sound again.
            update = shown,
        )
    }

    /// Rooms waiting for their turn in [recheck], and the thread they take
    /// it on: every update of the list asks, and one look answers them all.
    private val rechecking = HashSet<Pair<String, String>>()
    private val recheckThread = java.util.concurrent.Executors.newSingleThreadExecutor()

    /// Look at what became of the message the shade shows for the room, and
    /// bring the notification in line: an edited message gets its new
    /// words, and one that was removed gives way to the count of what else
    /// is unread. Without a sound either way.
    private fun recheck(account: String, roomId: String) {
        val key = account to roomId
        synchronized(rechecking) { if (!rechecking.add(key)) return }
        recheckThread.execute {
            synchronized(rechecking) { rechecking.remove(key) }
            try {
                val eventId = shownEvent(context, account, roomId) ?: return@execute
                val event = kotlinx.coroutines.runBlocking { app().notifiedEventState(account, roomId, eventId) }
                when (event) {
                    is FfiNotifiedEvent.Unchanged -> {}
                    // The other kinds say what was sent and by whom, which
                    // an edit does not change; an emote's line is left as
                    // it is.
                    is FfiNotifiedEvent.Edited -> (event.body as? FfiNotificationBody.Text)?.let {
                        rewordShown(context, account, roomId, eventId, it.body)
                    }
                    is FfiNotifiedEvent.Removed -> main.post { countInstead(account, roomId, eventId) }
                }
            } catch (failure: Exception) {
                android.util.Log.w("CommuneNotify", "Could not look at a notified message again", failure)
            }
        }
    }

    /// The message the shade shows was removed. With nothing else unread the
    /// notification goes with the count, in [update]; until then it says how
    /// much there is, by what the account delivered last.
    private fun countInstead(account: String, roomId: String, eventId: String) {
        val room = delivered[account]?.rooms?.firstOrNull { it.roomId == roomId } ?: return
        val count = room.serverNotificationCount.toInt()
        if (count == 0) return
        countInPlaceOf(
            context, account, accountLabel(app(), account), roomId, eventId,
            io.github.steeb_k.commune.ui.roomName(room), room.isDirect, count,
        )
    }

    private fun activeFor(account: String, roomId: String): Boolean {
        val id = roomNotificationId(roomId)
        return id in shownRoomIds(manager, account)
    }

    /// An event the account's push rules notify for arrived with a sync:
    /// announce it, in its own words. Called on the main thread.
    ///
    /// This is what announces an invitation, which has no count for
    /// [update] to see, and every message of a sync, of which the room list
    /// names only the newest; and it is what the GTK application's
    /// notifications are made from. The newest is claimed by whichever of
    /// the two comes first, so both have to say which thread it is in. This
    /// is also the one that knows an event is arriving now rather than being found unread,
    /// which is why a new account's quiet minute does not apply to it:
    /// only what is stamped before the login is that account's backlog.
    fun announce(notification: FfiSyncNotification) {
        val core = app()
        val account = notification.userId
        val roomId = notification.roomId
        val signedIn = try {
            core.sessions().any { it.userId == account }
        } catch (_: Exception) {
            false
        }
        if (!signedIn || !AppForeground.notificationsEnabled(account)) return
        AnnouncedMessages.heard(context, account)
        val invite = notification.body is FfiNotificationBody.Invite
        val timestamp = notification.timestamp.toLong()
        // An invitation carries no time, so the core says which ones a new
        // login found waiting: those are its backlog like everything else
        // it finds. This used to go by the clock — any invitation in the
        // account's first minute — and so lost the ones that arrived in
        // that minute, which are as much news as a message is.
        if (invite && notification.backlog) return
        if (AnnouncedMessages.beforeLogin(context, account, timestamp)) return
        // Read on another device before this one caught up: the same sync
        // brought the count, and it says so.
        if (!invite && notification.unreadCount == 0uL) return
        val onScreen = account == core.sessionUserId()
        if (onScreen && (roomId == visibleRoomId || roomId == callRoomId)) return
        // An invitation is stripped state and has no event ID; who it is
        // from stands in, so that the same invitation delivered twice is
        // one notification. The record goes when the invitation is
        // declined, so a second one is news again.
        val eventId = notification.eventId ?: "invite:${notification.senderId}"
        if (!AnnouncedMessages.claim(context, account, roomId, eventId, timestamp, byEventOnly = true)) return
        val count = notification.unreadCount.toLong()
        if (count > 0) AnnouncedMessages.setKnown(context, account, roomId, count)
        val label = accountLabel(core, account)
        thread {
            // An emote already reads as the sender followed by the body;
            // naming them again would double it.
            val sender = if (notification.body is FfiNotificationBody.Emote) {
                null
            } else {
                senderPerson(core, roomId, notification.senderId, notification.senderName, account = account)
            }
            if (roomOnScreen(core, account, roomId)) return@thread
            postRoomMessage(
                context, account, label, roomId, notification.roomName, notification.isDirect, sender,
                notificationSentence(notification.body, notification.senderName, notification.isDirect),
                count.toInt().takeIf { it > 0 },
                if (timestamp > 0L) timestamp else System.currentTimeMillis(),
                canReply = !invite,
                threadRoot = notification.threadRoot,
                eventId = notification.eventId,
            )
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
        quiet: Boolean = false,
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
                    count = count, canReply = canReply, threadRoot = room.latestEventThreadRoot,
                )
            } else {
                // The room may have come on screen while the sender was
                // being named.
                if (roomOnScreen(app(), account, room.roomId)) return@thread
                postRoomMessage(
                    context, account, label, room.roomId, name, room.isDirect, sender, body, count, timestamp,
                    canReply = canReply, quiet = quiet,
                    threadRoot = room.latestEventThreadRoot, eventId = room.latestEventId,
                )
            }
        }
    }

    private companion object {
        /// How long the count line waits for the event's own words.
        const val COUNT_LINE_WAIT_MS = 2_500L

        /// How far before the start of the process a message has to be
        /// stamped to count as found rather than arriving.
        const val STALE_MS = 60_000L
    }
}

/// The lock-screen stand-in: app name and "New message", nothing else.
internal fun redactedNotification(context: Context, channelId: String): Notification =
    Notification.Builder(context, channelId)
        .setSmallIcon(R.drawable.ic_notify_symbolic)
        .setContentTitle("Commune")
        .setContentText("New message")
        .build()
