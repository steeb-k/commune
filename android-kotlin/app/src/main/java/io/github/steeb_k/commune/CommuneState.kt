// The bridge between the Rust core and Compose: the core's listeners and
// suspend calls on one side, snapshot state the UI recomposes from on the
// other.
package io.github.steeb_k.commune

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.steeb_k.commune.core.AccountRoomsListener
import io.github.steeb_k.commune.core.CoreApp
import io.github.steeb_k.commune.core.FfiCoreConfig
import io.github.steeb_k.commune.core.FfiDevice
import io.github.steeb_k.commune.core.FfiEventKind
import io.github.steeb_k.commune.core.FfiMediaKind
import io.github.steeb_k.commune.core.FfiRoomNotificationMode
import io.github.steeb_k.commune.core.FfiGif
import io.github.steeb_k.commune.core.FfiHistoryEvent
import io.github.steeb_k.commune.core.FfiHistoryKind
import io.github.steeb_k.commune.core.FfiMember
import io.github.steeb_k.commune.core.FfiPagination
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiRecoveryState
import io.github.steeb_k.commune.core.FfiSasEmoji
import io.github.steeb_k.commune.core.FfiPublicRoom
import io.github.steeb_k.commune.core.FfiRoomCategory
import io.github.steeb_k.commune.core.FfiSearchResult
import io.github.steeb_k.commune.core.FfiSessionSettings
import io.github.steeb_k.commune.core.FfiSticker
import io.github.steeb_k.commune.core.FfiStickerPack
import io.github.steeb_k.commune.core.FfiSpaceChild
import io.github.steeb_k.commune.core.FfiTargetRoomCategory
import io.github.steeb_k.commune.core.FfiTimelineItem
import io.github.steeb_k.commune.core.Native
import io.github.steeb_k.commune.core.MemberListListener
import io.github.steeb_k.commune.core.RoomListListener
import io.github.steeb_k.commune.core.TimelineListener
import io.github.steeb_k.commune.core.TypingListener
import io.github.steeb_k.commune.core.VerificationListener
import io.github.steeb_k.commune.core.initCore
import io.github.steeb_k.commune.ui.dividedByLocalDay
import kotlin.concurrent.thread
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

/// Where the app is, at the top level.
enum class Phase {
    /// Restoring the stored sessions.
    Loading,
    /// No session; the login flow is showing.
    Login,
    /// A session is up (or coming up) and the session UI is showing.
    Session,
}

/// Where the file behind one page of the media viewer stands.
sealed interface MediaLoad {
    /// Being fetched.
    data object Loading : MediaLoad

    /// On the device, at `path`.
    data class Ready(val path: String) : MediaLoad

    /// Not fetched. `gone` when the homeserver answered and refused, so
    /// asking again is unlikely to help; otherwise it could not be reached.
    data class Failed(val gone: Boolean) : MediaLoad
}

/// How far the fetch of a viewer page has got: the bytes that have arrived,
/// out of `total` when the homeserver said how many there would be.
/// `resumedFrom` is how many of them an earlier fetch that stopped short had
/// already brought in, which this one did not ask for again; zero for a
/// fetch that began at the beginning.
data class MediaProgress(val received: Long, val total: Long?, val resumedFrom: Long = 0)

/// One page of the media viewer: what tells it apart, what its bar says
/// about it, the small picture to show while the file is on its way, and
/// how the file is got once its page comes on screen.
class ViewerPage(
    val key: String,
    /// The file name, for the bar and for a save or a share.
    val title: String = "",
    /// Who sent it and when, for the bar.
    val subtitle: String = "",
    val mime: String? = null,
    /// The size the sender declared, in bytes.
    val size: Long? = null,
    /// A video or an audio, played rather than shown.
    val isVideo: Boolean = false,
    /// The event to record as saved, when the page is saved.
    val eventId: String? = null,
    /// When the event was sent, in milliseconds since the Unix epoch: the
    /// date a saved file is given. Zero when there is no event.
    val timestamp: Long = 0L,
    val preview: (suspend () -> String?)? = null,
    val load: suspend () -> MediaLoad,
)

class CommuneState(context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val appContext = context.applicationContext
    private val notifier = Notifier(appContext) { app }

    /// Where saved media goes, and the saving of new media on its own.
    val mediaSaver = MediaSaver(appContext) { app }

    /// The filling of the search index in the background, and when it may
    /// use the connection.
    val searchFill = SearchIndexFill(appContext) { app }

    /// The saves of whole rooms, which run in the background and carry on
    /// across restarts.
    val saveJobs = MediaSaveJobs(appContext, { app }, mediaSaver)

    /// The rooms offered on other apps' share sheets; lazily, since it
    /// needs the core.
    private val shareShortcuts by lazy { ShareShortcuts(appContext, app) }

    /// Whether the activity is in the foreground; backgrounded, the open
    /// room notifies like any other. False until a window says otherwise:
    /// the process can now exist with no activity at all, woken by a push.
    var uiVisible: Boolean = false
        set(value) {
            field = value
            notifier.visibleRoomId = if (value) openRoom?.roomId else null
            // A window is what allows the save service to be raised, if a
            // background start of the process could not.
            if (value) saveJobs.wake()
            // Coming to the front over the room history reads it, as the
            // GTK history sends its receipts when its window turns active.
            if (value) markReadIfActive()
            // Coming back to the foreground is the moment the session's
            // connectivity knowledge went stale: the background froze the
            // process mid-claim, and the claim would otherwise be sleeping
            // out a backoff against a network that no longer exists.
            if (value) {
                app.recheckConnectivity()
                // On screen now, a pending verification shows as its sheet,
                // so its notification has done its job.
                if (verificationFlowId != null) VerificationNotification.dismiss(appContext)
            }
        }

    /// Set by the activity: opens the system file picker for an attachment.
    var pickAttachment: (() -> Unit)? = null

    /// Set by the activity: opens a picker for one file and answers
    /// through `replacementPicked`, with null when nothing was picked.
    var pickReplacement: (() -> Unit)? = null

    /// Set by the activity: hands the system camera app a file to fill,
    /// and queues the shot through `queueAttachmentsFromUris` like a pick.
    var takePhoto: (() -> Unit)? = null

    /// Set by the activity: opens the system photo picker for pictures and
    /// videos, and the camera app for a video.
    var pickVisualMedia: (() -> Unit)? = null
    var recordVideo: (() -> Unit)? = null

    /// Set by the activity: opens the QR scanner for verification.
    var scanQrCode: (() -> Unit)? = null

    val app: CoreApp

    var phase by mutableStateOf(Phase.Loading)
        private set
    var rooms by mutableStateOf<List<FfiRoom>>(emptyList())
        private set
    var timeline by mutableStateOf<List<FfiTimelineItem>>(emptyList())
        private set
    var timelineLoading by mutableStateOf(false)
        private set
    var openRoom by mutableStateOf<FfiRoom?>(null)
        private set
    var loginBusy by mutableStateOf(false)
        private set
    var loginError by mutableStateOf<String?>(null)
        private set
    /// What the core actually said when `loginError` was set: the raw
    /// text, for the login pages' "Details".
    var loginErrorDetail by mutableStateOf<String?>(null)
        private set

    private fun loginFailed(failure: Exception, stage: LoginStage) {
        val described = describeLoginFailure(failure, stage)
        loginError = described.message
        loginErrorDetail = described.detail
    }

    /// Leaving a login page takes its error with it.
    fun clearLoginError() {
        loginError = null
        loginErrorDetail = null
    }
    /// Whether the room list has been delivered for the current
    /// session: an account with no rooms is loaded, not loading.
    var roomsLoaded by mutableStateOf(false)
        private set

    var ownUserId by mutableStateOf<String?>(null)
        private set
    var typingUsers by mutableStateOf<List<String>>(emptyList())
        private set
    var settingsOpen by mutableStateOf(false)
        private set
    var openThreadRoot by mutableStateOf<String?>(null)
        private set
    var threadItems by mutableStateOf<List<FfiTimelineItem>>(emptyList())
        private set
    var pinnedOpen by mutableStateOf(false)
        private set
    var pinnedItems by mutableStateOf<List<FfiTimelineItem>>(emptyList())
        private set
    var settings by mutableStateOf<FfiSessionSettings?>(null)
        private set
    /// Whether the homeserver can refuse every invitation and whether it
    /// is asked to; null until Account Settings has asked.
    var inviteBlocking by mutableStateOf<io.github.steeb_k.commune.core.FfiInviteBlocking?>(null)
        private set
    /// Whether the media viewer is up. It opens at once, before the file
    /// it shows has been fetched: `viewerLoads` says where each page is.
    var viewerOpen by mutableStateOf(false)
        private set
    /// The pages of the viewer: the one it opened on and, for a picture,
    /// the others of the screen it came from, in the order they sit there.
    var viewerPages by mutableStateOf<List<ViewerPage>>(emptyList())
        private set
    var viewerIndex by mutableStateOf(0)
        private set
    /// Where the file of each viewer page stands, by the page's key.
    val viewerLoads = mutableStateMapOf<String, MediaLoad>()
    /// How far the fetch of each page being fetched has got, once the core
    /// has said. A page the core found on the device never gets an entry.
    val viewerProgress = mutableStateMapOf<String, MediaProgress>()
    var roomDetailsOpen by mutableStateOf(false)
        private set
    var membersOpen by mutableStateOf(false)
        private set
    var members by mutableStateOf<List<FfiMember>>(emptyList())
        private set

    /// The event whose long-press action sheet is showing, if any.
    var actionSheetEvent by mutableStateOf<FfiTimelineItem.Event?>(null)
        private set

    /// A Matrix link waiting on the person: a room to join or a user to
    /// chat with, as the GTK app's room preview and profile dialog ask.
    var pendingLink by mutableStateOf<io.github.steeb_k.commune.core.FfiMatrixLink?>(null)
        private set

    /// The event a reply is being composed to, if any.
    var replyingTo by mutableStateOf<FfiTimelineItem.Event?>(null)
        private set

    /// The event whose text is being edited, if any.
    var editing by mutableStateOf<FfiTimelineItem.Event?>(null)
        private set

    /// The room-list bridge. The core binds a listener to one session, so
    /// it must be re-armed whenever a new session replaces an old one —
    /// after a fresh login, not just at startup.
    private var savesWoken = false

    /// Where the active session stands with its homeserver, as the core
    /// last said: what the bar under the room list's header reads, beside
    /// what the device says about its network.
    var connection by mutableStateOf(io.github.steeb_k.commune.core.FfiConnectionState.CONNECTING)
        private set

    private val connectionListener = object : io.github.steeb_k.commune.core.ConnectionListener {
        override fun onConnectionState(state: io.github.steeb_k.commune.core.FfiConnectionState) {
            main.post {
                connection = state
                if (state == io.github.steeb_k.commune.core.FfiConnectionState.OFFLINE) retryConnection()
            }
        }
    }

    /// The text of an edit that was refused and undone, with what to say
    /// about it: shown until it is dismissed, so the words can be kept.
    var refusedEdit by mutableStateOf<Pair<String, String>?>(null)
        private set

    fun dismissRefusedEdit() {
        refusedEdit = null
    }

    /// A reaction, an edit or the like that the homeserver refused is taken
    /// back by the core, and nothing in the timeline says so: this does.
    private val refusedSendListener = object : io.github.steeb_k.commune.core.RefusedSendListener {
        override fun onRefused(refused: io.github.steeb_k.commune.core.FfiRefusedSend) {
            val message = refusedSendMessage(refused)
            val text = refused.text
            if (text == null) {
                toast(message)
            } else {
                main.post { refusedEdit = message to text }
            }
        }
    }

    private fun refusedSendMessage(refused: io.github.steeb_k.commune.core.FfiRefusedSend): String {
        val notAllowed = refused.reason == io.github.steeb_k.commune.core.FfiSendFailure.NOT_ALLOWED
        return when (refused.action) {
            io.github.steeb_k.commune.core.FfiRefusedAction.REACTION ->
                if (notAllowed) "You do not have permission to react in this room"
                else "Your reaction was not sent"
            io.github.steeb_k.commune.core.FfiRefusedAction.EDIT -> when (refused.reason) {
                io.github.steeb_k.commune.core.FfiSendFailure.NOT_ALLOWED ->
                    "You do not have permission to edit messages in this room."
                io.github.steeb_k.commune.core.FfiSendFailure.TOO_LARGE ->
                    "The message is too long."
                else -> "The server refused it."
            }
            io.github.steeb_k.commune.core.FfiRefusedAction.REMOVAL -> "Could not remove the message"
            io.github.steeb_k.commune.core.FfiRefusedAction.POLL ->
                if (notAllowed) "You do not have permission to answer polls in this room"
                else "Your poll answer was not sent"
            io.github.steeb_k.commune.core.FfiRefusedAction.OTHER -> "Something you did was not sent"
        }
    }

    /// Whether our own member may send messages in the open room. Yes until
    /// the core says otherwise, so the composer does not blink on opening.
    var canSendMessages by mutableStateOf(true)
        private set

    /// Whether a message of the open room that was not sent is holding back
    /// the ones written after it.
    var sendsBlocked by mutableStateOf(false)
        private set

    private var retryingConnection = false

    /// While the homeserver cannot be reached, ask it every few seconds
    /// whether it can be now. The core retries a failed sync on a backoff
    /// that reaches half a minute, and the bar that says "retrying" stayed
    /// up for that long after the link was back; the first answer to this
    /// starts the sync again and takes the bar down. Only while a window
    /// is up: in the background the backoff is the right pace.
    private fun retryConnection() {
        if (retryingConnection) return
        retryingConnection = true
        thread {
            try {
                while (uiVisible &&
                    connection == io.github.steeb_k.commune.core.FfiConnectionState.OFFLINE
                ) {
                    Thread.sleep(CONNECTION_RETRY_MS)
                    val back = try {
                        runBlocking { app.retryConnection() }
                    } catch (_: Exception) {
                        false
                    }
                    if (back) break
                }
            } finally {
                main.post {
                    retryingConnection = false
                    // Still offline with a window up: the answer raced a
                    // new failure, or the window came back meanwhile.
                    if (uiVisible &&
                        connection == io.github.steeb_k.commune.core.FfiConnectionState.OFFLINE
                    ) {
                        main.postDelayed({ if (connection == io.github.steeb_k.commune.core.FfiConnectionState.OFFLINE) retryConnection() }, CONNECTION_RETRY_MS)
                    }
                }
            }
        }
    }

    /// Follow the connection of the session that is active now. Like the
    /// room-list listener, the core's task follows one session, so this is
    /// called again whenever the account changes.
    private fun watchConnection() {
        connection = io.github.steeb_k.commune.core.FfiConnectionState.CONNECTING
        app.setConnectionListener(connectionListener)
        app.setRefusedSendListener(refusedSendListener)
    }

    /// Which arming of the room-list listener is the current one. A
    /// delivery says nothing of the account it is about, and one from the
    /// previous account's task that was already on its way when the
    /// listener was armed again could land after the new account's first
    /// list, and show the old account's rooms under the new one.
    private val roomListArming = java.util.concurrent.atomic.AtomicInteger(0)

    /// A listener for the room list, to arm the core with: a fresh one for
    /// every arming, which is what lets a late delivery to the last one be
    /// told from this one's.
    private fun roomListListener(): RoomListListener = object : RoomListListener {
        private val arming = roomListArming.incrementAndGet()

        override fun onUpdate(rooms: List<FfiRoom>) {
            main.post {
                if (arming != roomListArming.get()) return@post
                this@CommuneState.rooms = rooms
                // The open room rides along with its list entry, so a
                // category flip (accepted invite) reaches the screen.
                openRoom?.let { current ->
                    rooms.find { it.roomId == current.roomId }?.let { openRoom = it }
                }
                // The list arrived, so this session is ready — even
                // when it carries no rooms at all.
                roomsLoaded = true
                if (ownUserId == null) ownUserId = app.sessionUserId()
                if (settings == null) settings = app.sessionSettings()
                // The first delivery proves the session is ready; the
                // profile fetch and the encryption check at startup can
                // both have been too early.
                if (profileName == null) loadProfile()
                if (securityState == null) checkSessionSetup()
                shareShortcuts.update(rooms)
                mediaSaver.onRooms(rooms)
                searchFill.start()
                // The session is ready, so a save that was cut off by the
                // last end of the process can carry on.
                if (!savesWoken) {
                    savesWoken = true
                    saveJobs.wake()
                }
            }
        }
    }

    /// Every account's rooms, for the notifier: the listener above follows
    /// the account on screen, and a notifier fed by it was silent for
    /// every other account signed in. Armed once; the core adds an account
    /// that signs in later and says when one leaves.
    private val accountRoomsListener = object : AccountRoomsListener {
        override fun onUpdate(
            sessionId: String,
            userId: String,
            notificationsEnabled: Boolean,
            rooms: List<FfiRoom>,
        ) {
            main.post {
                notifier.update(userId, notificationsEnabled, rooms)
                // A session is up: an endpoint that changed while none
                // was, or an account that has no pusher yet, gets to the
                // homeserver now. One read when there is nothing to do.
                PushManager.reconcile(appContext)
            }
        }

        override fun onNotification(notification: io.github.steeb_k.commune.core.FfiSyncNotification) {
            main.post { notifier.announce(notification) }
        }

        override fun onGone(sessionId: String, userId: String) {
            main.post {
                notifier.accountGone(userId)
                PushManager.accountLeft(appContext, userId)
                // The account on screen, gone without being asked to: its
                // token revoked from another device, say. The core then
                // resolves every call to the first session left, so the
                // room still on screen would send as the other account.
                // Leave it the way a logout does.
                if (userId == ownUserId && phase == Phase.Session && !leaving) {
                    toast("$userId was signed out")
                    thread {
                        val next = remainingSession(sessionId)
                        main.post {
                            if (userId == ownUserId) {
                                closeRoom()
                                leftSession(next)
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether the stored sessions have been read, so that an account can
    /// be found by its user ID.
    private var sessionsRestored = false

    /// A notification tapped before then: its account and its room.
    private var pendingNotification: Triple<String, String, String?>? = null

    init {
        Native.seed(context.applicationContext)
        initCore(
            FfiCoreConfig(
                // The id this build actually has: the debug one carries a
                // .skeleton suffix and the release one does not. Hardcoding
                // the debug value meant every release build registered its
                // pusher under an application id no release build uses —
                // set_push_gateway retires that old registration.
                appId = context.packageName,
                // Only the Linux secret backend reads this; on Android it
                // is inert.
                profile = "skeleton",
                // `versionCode`, which build.gradle.kts takes from
                // `git rev-list --count HEAD` — the same number the desktop
                // and macOS builds use. It is what the update check orders
                // two builds of one version by; see doc/updates-plan.md.
                buildNumber = BuildConfig.VERSION_CODE.toULong(),
                dataDir = context.noBackupFilesDir.resolve("commune").absolutePath,
                cacheDir = context.cacheDir.resolve("commune").absolutePath,
                // From the `communeKlipyApiKey` Gradle property, which is
                // empty unless the person building set one. Null rather than
                // empty so the core reads it the same way the desktop's
                // empty Meson option reads: the GIF search is not available.
                klipyApiKey = BuildConfig.KLIPY_API_KEY.ifEmpty { null },
            )
        )
        // The core is up as soon as `initCore()` returns, and that is the
        // only thing the updater needs: it reads its own settings straight
        // through the core, not through the session. Started here rather
        // than only from `SettingsScreen`'s `UpdateRows()` so an
        // installation nobody opens Settings on still checks — mirrors the
        // GTK application, which starts its `Updates` object immediately
        // after `commune_core::config::init()` in `application.rs`, not
        // after the session restores. `Updates.start()` is idempotent, so
        // `UpdateRows()` calling it again is harmless.
        Updates.start()

        app = CoreApp()

        // The account that was on screen when the application last ran.
        // Named before anything asks for "the" session; a session that is
        // gone, or not restored yet, falls back to the first that is.
        val lastActive = AppPrefs.activeSession(appContext)
        lastActive?.let { app.setActiveSession(it) }

        app.setRoomListListener(roomListListener())
        app.setAccountRoomsListener(accountRoomsListener)

        watchConnection()

        thread {
            runBlocking {
                app.restoreSessions()
                main.post {
                    sessionsRestored = true
                    phase = if (app.hasSessions()) Phase.Session else Phase.Login
                    if (phase == Phase.Session) {
                        if (lastActive != null) {
                            // The listeners armed above follow whichever
                            // session was ready first, which need not be
                            // the chosen one: arm them again now that
                            // every session has been restored.
                            app.setRoomListListener(roomListListener())
                            watchConnection()
                        }
                        // Known as soon as a session is ready, which is
                        // usually now; the room list fills it in otherwise.
                        if (ownUserId == null) ownUserId = app.sessionUserId()
                        watchVerifications()
                        watchCalls()
                        loadProfile()
                        pendingNotification?.let { (account, roomId, threadRoot) ->
                            pendingNotification = null
                            openRoomById(roomId, account, threadRoot)
                        }
                    }
                }
            }
        }
    }

    fun login(homeserver: String, username: String, password: String) {
        loginBusy = true
        loginError = null

        thread {
            runBlocking {
                try {
                    app.loginWithPassword(homeserver, username, password)
                    main.post { finishLogin() }
                } catch (failure: Exception) {
                    main.post {
                        loginBusy = false
                        loginFailed(failure, LoginStage.Login)
                    }
                }
            }
        }
    }

    // The post-login setup: where this session stands on encryption,
    // and the screen that offers the way out when it is not settled.
    var securityState by mutableStateOf<io.github.steeb_k.commune.core.FfiSecurityState?>(null)
        private set
    var setupNeeded by mutableStateOf(false)
        private set
    var setupBusy by mutableStateOf(false)
        private set
    var setupError by mutableStateOf<String?>(null)
        private set
    private var setupDismissed = false

    /// Set once a recovery key has been produced for this session in this
    /// process. The SDK settles its recovery state a moment after the key
    /// exists, so a check made straight away can still read "not set up" —
    /// and the setup page that came back on the strength of that offered
    /// "Set Up Recovery" again, which made a second key and killed the one
    /// just written down.
    private var recoveryJustEnabled = false

    /// Read the encryption state and decide whether to ask, mirroring
    /// the application's session_setup_view: verified plus recovery
    /// enabled needs nothing, and an unknown state waits rather than
    /// nagging.
    fun checkSessionSetup(confirmation: Int = 0) {
        thread {
            runBlocking {
                val security = try {
                    app.securityState()
                } catch (_: Exception) {
                    null
                }
                main.post {
                    securityState = security
                    val verified = security?.verification ==
                        io.github.steeb_k.commune.core.FfiVerificationState.VERIFIED
                    val recovered = recoveryJustEnabled || security?.recovery ==
                        io.github.steeb_k.commune.core.FfiRecoveryState.ENABLED
                    val unknown = security == null ||
                        security.verification ==
                        io.github.steeb_k.commune.core.FfiVerificationState.UNKNOWN
                    val wanted = !(verified && recovered) && !unknown && !setupDismissed
                    // A login a moment old reads "not verified" while the
                    // SDK is still making the account's identity: a
                    // brand-new account, which has no cross-signing on the
                    // server, is given one and comes out verified a second
                    // or two later. Deciding on the first answer asked
                    // somebody who had registered a minute before for a
                    // recovery key that does not exist. So after a login,
                    // and only then, "not verified" is asked a few more
                    // times before the page says so. A launch decides at
                    // once, as it always has.
                    if (wanted && !verified && !setupNeeded && settlingLogin &&
                        confirmation < SETUP_CONFIRMATIONS
                    ) {
                        main.postDelayed({ checkSessionSetup(confirmation + 1) }, SETUP_CONFIRM_MS)
                        return@post
                    }
                    settlingLogin = false
                    setupNeeded = wanted
                    // What the page says is read again while it is up, so
                    // that it follows a state that settles under it — it
                    // then offers to set up recovery, or goes away — instead
                    // of holding on to the first answer for good.
                    if (wanted && !setupWatching) {
                        setupWatching = true
                        main.postDelayed({
                            setupWatching = false
                            if (setupNeeded && !setupBusy && !recoveryBusy) {
                                checkSessionSetup(SETUP_CONFIRMATIONS)
                            }
                        }, SETUP_WATCH_MS)
                    }
                }
            }
        }
    }

    /// Set by a login until its first decision about the setup page.
    private var settlingLogin = false
    private var setupWatching = false

    fun skipSessionSetup() {
        setupDismissed = true
        setupNeeded = false
        setupError = null
    }

    fun bootstrapCrossSigning(password: String) {
        setupBusy = true
        setupError = null
        thread {
            runBlocking {
                val error = try {
                    app.bootstrapCrossSigning(password)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not set up encryption")
                }
                main.post {
                    setupBusy = false
                    setupError = error
                    if (error == null) checkSessionSetup()
                }
            }
        }
    }

    /// The setup screen's recovery-key entry: the same recover() the
    /// settings page uses, with the setup check afterwards.
    fun submitRecoveryKey(key: String) {
        recover(key)
        for (delay in listOf(3000L, 6000L)) {
            main.postDelayed({ checkSessionSetup() }, delay)
        }
    }

    /// The tail of every successful login, whatever authenticated it.
    private fun finishLogin() {
        loginBusy = false
        addingAccount = false
        phase = Phase.Session
        rooms = emptyList()
        roomsLoaded = false
        ownUserId = null
        profileName = null
        profileAvatarPath = null
        settings = null
        savedScroll.clear()
        sidebarList = androidx.compose.foundation.lazy.LazyListState()
        thread { AppPrefs.changeActiveSession(appContext, activeSessionId()) }
        // The new account's backlog is not news (see `settling`).
        try {
            AnnouncedMessages.beginSettling(appContext, app.sessionUserId().orEmpty())
        } catch (_: Exception) {
        }
        // The device's endpoint needs a pusher for this account too; not
        // left to the once-a-minute pace of the unforced reconciliation.
        PushManager.reconcile(appContext, force = true)
        // The old listener task died with the old session.
        app.setRoomListListener(roomListListener())
        watchConnection()
        watchVerifications()
        watchCalls()
        loadProfile()
        refreshAccounts()
        setupDismissed = false
        recoveryJustEnabled = false
        // A new login is asked how it wants its notifications, whatever an
        // earlier one answered.
        AppPrefs.changePushOnboardingDeferred(appContext, false)
        settlingLogin = true
        checkSessionSetup()
    }

    // The account switcher: every session on the device, the active one
    // marked, switching re-arming the listeners like a login does.
    var accountSwitcherOpen by mutableStateOf(false)
        private set
    var accounts by mutableStateOf<List<io.github.steeb_k.commune.core.FfiSessionInfo>>(
        emptyList()
    )
        private set
    var addingAccount by mutableStateOf(false)
        private set

    /// Forget a session that could not be restored — the GTK account
    /// switcher's way out of a broken one.
    fun removeSession(sessionId: String) {
        thread {
            runBlocking {
                try {
                    app.removeSession(sessionId)
                } catch (_: Exception) {
                }
            }
            refreshAccounts()
        }
    }

    fun refreshAccounts() {
        thread {
            val list = app.sessions()
            main.post {
                accounts = list
            }
        }
    }

    fun openAccountSwitcher() {
        refreshAccounts()
        accountSwitcherOpen = true
    }

    fun closeAccountSwitcher() {
        accountSwitcherOpen = false
    }

    fun switchAccount(sessionId: String) {
        closeAccountSwitcher()
        closeRoom()
        app.setActiveSession(sessionId)
        AppPrefs.changeActiveSession(appContext, sessionId)
        // Everything session-scoped belongs to the account that was
        // active; the new one's arrives with its first room list.
        rooms = emptyList()
        roomsLoaded = false
        ownUserId = null
        profileName = null
        profileAvatarPath = null
        settings = null
        savedScroll.clear()
        sidebarList = androidx.compose.foundation.lazy.LazyListState()
        app.setRoomListListener(roomListListener())
        watchConnection()
        watchVerifications()
        watchCalls()
        loadProfile()
        refreshAccounts()
        setupDismissed = false
        recoveryJustEnabled = false
        securityState = null
        setupNeeded = false
        checkSessionSetup()
    }

    fun startAddAccount() {
        closeAccountSwitcher()
        addingAccount = true
    }

    fun cancelAddAccount() {
        addingAccount = false
    }

    /// What the homeserver said it offers, after discovery.
    var loginMethods by mutableStateOf<io.github.steeb_k.commune.core.FfiLoginMethods?>(null)
        private set

    fun discoverLogin(homeserver: String, onDone: (Boolean) -> Unit) {
        loginBusy = true
        loginError = null
        thread {
            runBlocking {
                try {
                    val methods = app.discoverLogin(homeserver)
                    main.post {
                        loginBusy = false
                        loginMethods = methods
                        onDone(true)
                    }
                } catch (failure: Exception) {
                    main.post {
                        loginBusy = false
                        loginFailed(failure, LoginStage.Discover)
                        onDone(false)
                    }
                }
            }
        }
    }

    /// Open the SSO (or OAuth) page in the browser; the redirect comes
    /// back through the app's custom scheme.
    fun startBrowserLogin(oauth: Boolean) {
        thread {
            runBlocking {
                try {
                    val url = if (oauth) app.oauthLoginUrl() else app.ssoLoginUrl()
                    main.post {
                        val intent = android.content.Intent(
                            android.content.Intent.ACTION_VIEW,
                            android.net.Uri.parse(url),
                        ).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
                        appContext.startActivity(intent)
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not set up login"))
                }
            }
        }
    }

    /// A redirect landed on the app's login scheme: a Matrix SSO login
    /// token, or an OAuth authorization response.
    fun handleLoginRedirect(uri: android.net.Uri) {
        val loginToken = uri.getQueryParameter("loginToken")
        loginBusy = true
        loginError = null
        thread {
            runBlocking {
                try {
                    if (loginToken != null) {
                        app.finishSsoLogin(loginToken)
                    } else {
                        app.finishOauthLogin(uri.encodedQuery.orEmpty())
                    }
                    main.post { finishLogin() }
                } catch (failure: Exception) {
                    main.post {
                        loginBusy = false
                        loginFailed(failure, LoginStage.Login)
                    }
                }
            }
        }
    }

    fun register(username: String, password: String) {
        loginBusy = true
        loginError = null
        thread {
            runBlocking {
                try {
                    app.registerUser(username, password)
                    main.post { finishLogin() }
                } catch (failure: Exception) {
                    main.post {
                        loginBusy = false
                        loginFailed(failure, LoginStage.Register)
                    }
                }
            }
        }
    }

    /// The reset flow's server-side session, once the email was asked.
    var resetHandle by mutableStateOf<io.github.steeb_k.commune.core.FfiResetHandle?>(null)
        private set

    fun requestPasswordReset(email: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    val handle = app.requestPasswordReset(email)
                    main.post { resetHandle = handle }
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not send the email")
                }
                main.post { onDone(error) }
            }
        }
    }

    fun resetPassword(newPassword: String, onDone: (String?) -> Unit) {
        val handle = resetHandle ?: return
        thread {
            runBlocking {
                val error = try {
                    app.resetPassword(newPassword, handle)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not reset the password")
                }
                main.post {
                    if (error == null) resetHandle = null
                    onDone(error)
                }
            }
        }
    }

    var openSpace by mutableStateOf<FfiRoom?>(null)
        private set
    var spaceChildren by mutableStateOf<List<FfiSpaceChild>>(emptyList())
        private set
    var spaceLoading by mutableStateOf(false)
        private set

    /// The spaces the open one was reached through, outermost first, so
    /// that Back from a subspace is its parent and not the room list.
    private val spaceTrail = ArrayList<FfiRoom>()

    fun openSpace(space: FfiRoom) {
        openSpace?.let { current ->
            if (current.roomId != space.roomId) spaceTrail.add(current)
        }
        showSpace(space)
    }

    /// Back from a space: to the space it was opened from, when there is
    /// one, and out of the space view otherwise.
    fun spaceBack() {
        val parent = spaceTrail.removeLastOrNull()
        if (parent == null) closeSpace() else showSpace(parent)
    }

    private fun showSpace(space: FfiRoom) {
        openSpace = space
        spaceChildren = emptyList()
        spaceLoading = true
        thread {
            runBlocking {
                val children = try {
                    app.spaceChildren(space.roomId)
                } catch (_: Exception) {
                    emptyList()
                }
                main.post {
                    if (openSpace?.roomId == space.roomId) {
                        spaceChildren = children
                        spaceLoading = false
                    }
                }
            }
        }
    }

    fun closeSpace() {
        openSpace = null
        spaceChildren = emptyList()
        spaceTrail.clear()
    }

    /// The open room's members, for the composer's mention completion.
    var composerMembers by mutableStateOf<List<FfiMember>>(emptyList())
        private set

    /// Where each room's timeline was left, when it was left away from the
    /// bottom: room id → (anchor event id, pixel offset). A room left at
    /// the bottom has no entry and opens at the newest message.
    val savedScroll = mutableMapOf<String, Pair<String, Int>>()

    /// Where the open room's timeline is scrolled to, and whether it is
    /// holding the newest message. It lives here and not in the screen
    /// because the screen leaves composition whenever something covers
    /// it — the picture viewer above all — and a screen that came back
    /// with a new list would land at the bottom again, however far up the
    /// reader had been. A room opens with a new one, at the newest message.
    class TimelineScroll {
        val list = androidx.compose.foundation.lazy.LazyListState()
        var stickToBottom by mutableStateOf(true)
        var positioned by mutableStateOf(false)
    }

    var timelineScroll by mutableStateOf(TimelineScroll())
        private set

    /// Whether the room screen is the one on the display: set by the
    /// screen itself as it enters and leaves composition. A member list,
    /// the media history or a thread over the room takes it off, and no
    /// receipt goes out while it is — the GTK history's `is_active`, which
    /// asks that the history be mapped and its window active with no
    /// dialog over it.
    var roomScreenMapped by mutableStateOf(false)
        private set

    fun roomScreenShown(mapped: Boolean) {
        roomScreenMapped = mapped
        if (mapped) markReadIfActive()
    }

    /// Whether looking at the open room counts as reading it right now.
    ///
    /// Not while the screen shows a window into the history around a
    /// message that was gone to: what arrives at the bottom of the room
    /// meanwhile is not on the display.
    private fun roomHistoryActive(): Boolean =
        uiVisible && roomScreenMapped && focusedEventId == null

    private fun markReadIfActive() {
        val room = openRoom ?: return
        if (roomHistoryActive()) markRead(room.roomId)
    }

    /// Whether a page of older history is being fetched for the open room.
    /// The timeline reads it: it draws the spinner at the top, and asks for
    /// the next page when this one ends and the top is still in view — a
    /// page can hold nothing the timeline shows, a run of thread replies
    /// for one, and stopping there looked like the start of the room.
    var paginatingOlder by mutableStateOf(false)
        private set

    /// Whether there is nothing older to ask for: the start of the room is
    /// loaded, or the last request failed and is not to be repeated at
    /// once.
    var olderExhausted by mutableStateOf(false)
        private set

    /// How many requests for a page of history have ended — the room's, a
    /// focused timeline's in either direction and a thread's alike,
    /// whatever they came to.
    ///
    /// A timeline asks for the next page when one ends with its top still
    /// in view, and it cannot learn that a page ended from `paginatingOlder`
    /// and its like going up and coming down again: a page that the event
    /// cache answers from the device is over within a millisecond, before
    /// anything watching the flag has been run to see it up, and when such a
    /// page also adds no row — an edit, a reaction — nothing on screen
    /// changes at all. This changes with every page, seen or not.
    var pagesEnded by mutableStateOf(0)
        private set

    /// Whether `olderExhausted` is the pause after a failed request rather
    /// than the start of the room: only its timer ends that.
    private var olderBackingOff = false

    /// Which opening of a room the request in flight belongs to, so that
    /// one that ends after the room was left changes nothing.
    private var roomVisit = 0

    /// Pull one more page of history into the open room's timeline.
    fun paginateOlder() {
        val room = openRoom ?: return
        if (paginatingOlder || olderExhausted) return
        paginatingOlder = true
        val visit = roomVisit
        thread {
            val outcome = try {
                runBlocking { app.paginateBackwards(room.roomId) }
            } catch (_: Exception) {
                FfiPagination.FAILED
            }
            main.post {
                if (visit != roomVisit) return@post
                paginatingOlder = false
                pagesEnded++
                when (outcome) {
                    FfiPagination.MORE -> {}
                    FfiPagination.REACHED_START -> olderExhausted = true
                    FfiPagination.FAILED -> {
                        // Not again at once: the timeline would ask for
                        // the same page for as long as the top is in view.
                        olderExhausted = true
                        olderBackingOff = true
                        main.postDelayed({
                            if (visit == roomVisit) {
                                olderBackingOff = false
                                olderExhausted = false
                            }
                        }, 5_000)
                    }
                }
            }
        }
    }

    /// One step of the way back from a room that a link led to: the room
    /// that was open, and the thread over it when there was one.
    private class Place(val roomId: String, val threadRoot: String?)

    /// The rooms links were followed out of, oldest first. Following a
    /// link from one room into another used to forget the first: Back went
    /// to the linked room and then to the room list, and the conversation
    /// the link was read in had to be found again. Short on purpose — it
    /// is a way back, not a history.
    private val roomBackStack = ArrayDeque<Place>()

    /// What Back does on the room screen: back to the search results a
    /// message was gone to from, then out of the history around a message,
    /// then to where the room was read before a message in it was gone to,
    /// then to the room a link was followed out of, then to the room list.
    fun roomBack() {
        if (returnToSearch()) return
        if (leaveFocus()) return
        if (returnFromJump()) return
        val previous = roomBackStack.removeLastOrNull()
        val room = previous?.let { place -> rooms.find { it.roomId == place.roomId } }
        if (room == null) {
            closeRoom()
            return
        }
        openRoom(room, keepBackStack = true)
        previous.threadRoot?.let { openThread(it) }
    }

    /// What Back does on the thread screen: the thread closes, onto the
    /// search results when it was opened from one of them.
    fun threadBack() {
        if (returnToSearch()) return
        closeThread()
    }

    /// The place the application was in when its process was last ended
    /// under it, handed back by the window that was rebuilt: the room, and
    /// the thread over it. Opened once the room list has the room.
    private var restoreThread: Place? = null

    fun restorePlace(account: String?, roomId: String, threadRoot: String?) {
        if (openRoom != null) return
        openRoomById(roomId, account, threadRoot)
    }

    /// The account, room and thread on screen, for the window to save.
    fun currentPlace(): Triple<String?, String, String?>? {
        val room = openRoom ?: return null
        return Triple(ownUserId, room.roomId, openThreadRoot)
    }

    fun openRoom(room: FfiRoom, keepBackStack: Boolean = false) {
        if (room.category == FfiRoomCategory.SPACE) {
            openSpace(room)
            return
        }
        if (!keepBackStack) roomBackStack.clear()
        if (openRoom?.roomId != room.roomId) forgetSearchReturn()
        // A room opened from inside a space must replace the space view,
        // which outranks the room in the routing chain.
        closeSpace()
        if (openRoom?.roomId != room.roomId) {
            replyingTo = null
            editing = null
            // The pages over a room are that room's. A notification or a
            // link that opened another room used to leave them up: the
            // old room's thread drawn under the new room's ID, where a
            // reply was lost and Remove, Pin and Kick went to the wrong
            // room.
            if (openThreadRoot != null) closeThread()
            if (pinnedOpen) closePinned()
            if (membersOpen) closeMembers()
            if (roomSearchOpen) closeRoomSearch()
            if (roomDetailsOpen) closeRoomDetails()
            actionSheetEvent = null
            clearSelection()
            // Nor a poll being written, nor a vote still on its way.
            closePollComposer()
            pendingPollVotes.clear()
        }
        openRoom = room
        timelineScroll = TimelineScroll()
        forgetJumpReturns()
        roomVisit++
        paginatingOlder = false
        olderExhausted = false
        olderBackingOff = false
        roomNotifMode = FfiRoomNotificationMode.DEFAULT
        loadRoomNotificationMode()
        timeline = emptyList()
        timelineLoading = true
        composerMembers = emptyList()
        messagePermissions = null
        loadMessagePermissions()
        closeFocus()
        pendingJump = null
        jumpTarget = null
        jumpSeeking = false
        highlightedEventId = null
        thread {
            runBlocking {
                val members = app.roomMembers(room.roomId)
                main.post {
                    if (openRoom?.roomId == room.roomId) composerMembers = members
                }
            }
        }
        if (uiVisible) notifier.visibleRoomId = room.roomId

        app.setTimelineListener(
            room.roomId,
            object : TimelineListener {
                override fun onUpdate(items: List<FfiTimelineItem>) {
                    @Suppress("NAME_SHADOWING")
                    val items = dividedByLocalDay(items)
                    main.post {
                        if (openRoom?.roomId == room.roomId) {
                            // Something of ours is on its way out — a
                            // message, a file, a voice message — and it is
                            // at the bottom of the room, which a window
                            // into the history does not show.
                            val newest = items.lastOrNull() as? FfiTimelineItem.Event
                            if (focusedEventId != null && newest != null && newest.isOwn &&
                                newest.sendState ==
                                io.github.steeb_k.commune.core.FfiSendState.SENDING &&
                                (timeline.lastOrNull() as? FfiTimelineItem.Event)?.uniqueId !=
                                newest.uniqueId
                            ) {
                                jumpToLatest()
                            }
                            timeline = items
                            timelineLoading = false
                            // A message that was to be gone to as the room
                            // opened — a link to it was followed — is
                            // looked for now that there is a list to look
                            // in.
                            pendingJump?.let { eventId ->
                                pendingJump = null
                                resolveJump(eventId, room.roomId)
                            }
                            // The SDK starts a timeline over after a gap
                            // it could not fill, and its start is unknown
                            // again; the start item is how it says so.
                            // Not during the pause after a failure, which
                            // every event received would otherwise end,
                            // each with a request that fails again.
                            if (!olderBackingOff && items.isNotEmpty() &&
                                items.first() !is FfiTimelineItem.TimelineStart
                            ) {
                                olderExhausted = false
                            }
                            // The room is on screen: reading it is what
                            // looking at it means — except during a
                            // notification-opened visit, which keeps
                            // the read marker where it was until the
                            // room is left, and except while another
                            // screen covers the room.
                            markReadIfActive()
                        }
                    }
                }
            },
        )

        canSendMessages = true
        sendsBlocked = false
        try {
            app.setRoomSendListener(
                room.roomId,
                object : io.github.steeb_k.commune.core.RoomSendListener {
                    override fun onUpdate(canSendMessage: Boolean, isBlocked: Boolean) {
                        main.post {
                            if (openRoom?.roomId == room.roomId) {
                                canSendMessages = canSendMessage
                                sendsBlocked = isBlocked
                            }
                        }
                    }
                },
            )
        } catch (_: Exception) {
            // The room is gone; the homeserver will say what is refused.
        }

        app.setTypingListener(
            room.roomId,
            object : TypingListener {
                override fun onUpdate(userIds: List<String>) {
                    main.post {
                        if (openRoom?.roomId == room.roomId) typingUsers = userIds
                    }
                }
            },
        )

        // Pull a first page of history in behind the cached events.
        paginateOlder()
        loadComposerEmoticons()
        loadSchedulingSupport()

        restoreThread?.let { place ->
            restoreThread = null
            if (place.roomId == room.roomId) place.threadRoot?.let { openThread(it) }
        }
    }

    fun closeRoom() {
        openRoom?.let { room ->
            app.sendTyping(room.roomId, false)
        }
        openRoom = null
        roomBackStack.clear()
        forgetJumpReturns()
        forgetSearchReturn()
        roomVisit++
        paginatingOlder = false
        olderBackingOff = false
        // Nothing shows them now, and the core would go on converting
        // every update of the room for a listener that drops it — and,
        // across an account switch or a logout, keep that account's
        // session alive to do it.
        app.clearTimelineListener()
        app.clearTypingListener()
        app.clearRoomSendListener()
        notifier.visibleRoomId = null
        timeline = emptyList()
        typingUsers = emptyList()
        pendingJump = null
        closeFocus()
        closeThread()
        closeMembers()
        closePinned()
        closeRoomSearch()
        closeHistory()
        clearSelection()
        closeEventSource()
        // Files picked for this room are not carried into the next one.
        cancelPendingAttachments()
        cancelJump()
        if (recordingVoice) stopVoiceRecording(send = false)
        // Nor is a reply or an edit begun here: it named a message of this
        // room, and the next room's composer was offering to answer it.
        replyingTo = null
        editing = null
        closeAddresses()
        closeServerAcl()
        closePermissions()
        joinRuleInfo = null
        historyVisibilityInfo = null
        upgradeInfo = null
        roomDetailsOpen = false
    }

    var detailsError by mutableStateOf<String?>(null)
        private set

    fun setRoomDetails(name: String, topic: String, onDone: () -> Unit) {
        val room = openRoom ?: return
        detailsError = null
        thread {
            runBlocking {
                try {
                    app.setRoomDetails(room.roomId, name, topic)
                    main.post { onDone() }
                } catch (failure: Exception) {
                    main.post {
                        detailsError = failure.message?.removePrefix("msg=")
                            ?: "Could not save"
                    }
                }
            }
        }
    }

    var roomSearchOpen by mutableStateOf(false)
        private set
    var roomSearchResults by mutableStateOf<List<FfiSearchResult>>(emptyList())
        private set
    var roomSearchBusy by mutableStateOf(false)
        private set


    /// The term the results on screen were found for: what the result rows
    /// highlight, and what tells "nothing searched yet" from "nothing
    /// found". Null until a search has come back.
    var roomSearchTerm by mutableStateOf<String?>(null)
        private set

    /// What went wrong with the last search, when something did.
    var roomSearchError by mutableStateOf<String?>(null)
        private set

    /// What is typed in the search field, and where the results are
    /// scrolled to: the state's, so that the page comes back as it was
    /// left when a result has been looked at.
    var roomSearchQuery by mutableStateOf("")
    var roomSearchList by mutableStateOf(androidx.compose.foundation.lazy.LazyListState())
        private set

    /// Whether the room is showing a message that was gone to from the
    /// search results, which Back then returns to.
    private var searchReturn = false

    fun openRoomSearch() {
        roomSearchOpen = true
        searchReturn = false
        roomSearchResults = emptyList()
        roomSearchTerm = null
        roomSearchError = null
        roomSearchQuery = ""
        roomSearchList = androidx.compose.foundation.lazy.LazyListState()
    }

    fun closeRoomSearch() {
        roomSearchOpen = false
        searchReturn = false
        roomSearchResults = emptyList()
        roomSearchTerm = null
        roomSearchError = null
        roomSearchBusy = false
        roomSearchQuery = ""
    }

    /// Go to a search result's message, keeping the results for the way
    /// back. They used to be thrown away by the tap, so that looking at a
    /// second hit meant searching again.
    fun openSearchResult(eventId: String) {
        roomSearchOpen = false
        searchReturn = true
        // Back from a result is the results, which is all the way back
        // there needs to be.
        jumpToEvent(eventId, remember = false)
    }

    /// Back to the search results from the message one of them led to.
    /// False when the room was not reached that way.
    private fun returnToSearch(): Boolean {
        if (!searchReturn || openRoom == null) return false
        searchReturn = false
        if (openThreadRoot != null) closeThread()
        closeFocus()
        cancelJump()
        roomSearchOpen = true
        return true
    }

    private fun forgetSearchReturn() {
        if (!searchReturn) return
        searchReturn = false
        roomSearchResults = emptyList()
        roomSearchTerm = null
        roomSearchQuery = ""
    }

    fun searchRoom(query: String) {
        val room = openRoom ?: return
        if (query.isBlank()) return
        roomSearchBusy = true
        roomSearchError = null
        thread {
            runBlocking {
                var failure: String? = null
                val results = try {
                    app.searchRoom(room.roomId, query)
                } catch (e: Exception) {
                    failure = coreMessage(e, "The search did not work")
                    emptyList()
                }
                main.post {
                    if (roomSearchOpen) {
                        roomSearchResults = results
                        roomSearchList = androidx.compose.foundation.lazy.LazyListState()
                        roomSearchTerm = query
                        roomSearchError = failure
                        roomSearchBusy = false
                    }
                }
            }
        }
    }

    // Going to a message: from a search result, the pinned list, the quote
    // of a reply, a link to the message.
    //
    // A message the room's own timeline has loaded is scrolled to there,
    // which is the desktop's preference too (`doc/search.md`): that
    // timeline is the one that goes on receiving. Any other is opened in a
    // timeline of its own, focused on it — a window into the history with
    // the message in the middle, which loads further in both directions as
    // it is scrolled and is left by "Jump to latest".

    /// The event the timeline on screen is to scroll to, once it holds it.
    var jumpTarget by mutableStateOf<String?>(null)
        private set

    /// Whether the timeline around a message is being fetched.
    var jumpSeeking by mutableStateOf(false)
        private set

    /// The message drawn highlighted, for a moment after it was gone to.
    var highlightedEventId by mutableStateOf<String?>(null)
        private set

    /// The message to go to once the room that was just opened has a
    /// timeline to look for it in.
    private var pendingJump: String? = null

    /// The event the room screen's focused timeline is centered on; null
    /// when the screen shows the room's own timeline.
    var focusedEventId by mutableStateOf<String?>(null)
        private set

    /// The items of the focused timeline.
    var focusItems by mutableStateOf<List<FfiTimelineItem>>(emptyList())
        private set

    /// Where the focused timeline is scrolled to; see `TimelineScroll`.
    /// A new one with each focus, which never holds the bottom.
    var focusScroll by mutableStateOf(TimelineScroll())
        private set

    /// The focused timeline's `paginatingOlder` and `olderExhausted`, and
    /// the same two for its other end.
    var paginatingFocusOlder by mutableStateOf(false)
        private set
    var focusOlderExhausted by mutableStateOf(false)
        private set
    var paginatingFocusNewer by mutableStateOf(false)
        private set
    var focusNewerExhausted by mutableStateOf(false)
        private set

    /// Which focus the request in flight belongs to.
    private var focusVisit = 0

    /// The call that is building the focused timeline, for Cancel.
    private var focusJob: kotlinx.coroutines.Job? = null

    /// What the room screen lists: the focused timeline while there is
    /// one, the room's own otherwise.
    val roomItems: List<FfiTimelineItem>
        get() = if (focusedEventId != null) focusItems else timeline

    /// `remember` is whether Back should come back to where the room was
    /// being read: yes for a tap on something in the room, no for a jump
    /// that has its own way back.
    fun jumpToEvent(eventId: String, remember: Boolean = true) {
        val room = openRoom ?: return
        if (roomSearchOpen) closeRoomSearch()
        if (pinnedOpen) closePinned()
        if (openThreadRoot != null) closeThread()
        if (timelineLoading) {
            // The room has only just been opened. Its first items decide
            // whether the message is among them.
            pendingJump = eventId
            return
        }
        resolveJump(eventId, room.roomId, remember)
    }

    /// A place in the room's own timeline: the key of the item at the top
    /// of the list and how far it was scrolled past, or the bottom.
    class ScrollPlace(val anchor: Any?, val offset: Int, val atBottom: Boolean)

    /// Where the room's own timeline was each time a message it holds was
    /// gone to, oldest first. A message the timeline has loaded is
    /// scrolled to in place, with no focused timeline to leave, and Back
    /// used to have nothing to undo: it left the room from wherever the
    /// quote of a reply had taken the reader. The more history the device
    /// keeps, the more jumps are of this kind.
    private val jumpReturns = ArrayDeque<ScrollPlace>()

    /// The place the room's own timeline is to scroll back to; the list
    /// takes it and says so with `scrollRestored()`.
    var scrollRestore by mutableStateOf<ScrollPlace?>(null)
        private set

    fun scrollRestored(place: ScrollPlace) {
        if (scrollRestore === place) scrollRestore = null
    }

    private fun rememberJumpOrigin() {
        val scroll = timelineScroll
        val first = scroll.list.layoutInfo.visibleItemsInfo.firstOrNull()
        val place = ScrollPlace(
            anchor = first?.key,
            offset = scroll.list.firstVisibleItemScrollOffset,
            atBottom = scroll.stickToBottom || first == null,
        )
        jumpReturns.addLast(place)
        while (jumpReturns.size > ROOM_BACK_STACK) jumpReturns.removeFirst()
    }

    /// Back to where the room was being read before the last jump inside
    /// its own timeline. False when there was none.
    private fun returnFromJump(): Boolean {
        val place = jumpReturns.removeLastOrNull() ?: return false
        jumpTarget = null
        highlightedEventId = null
        scrollRestore = place
        if (place.atBottom) markReadIfActive()
        return true
    }

    /// The reader went to the newest message themselves, or left the
    /// room: there is nowhere to go back to.
    fun forgetJumpReturns() {
        jumpReturns.clear()
        scrollRestore = null
    }

    /// Counts the jumps asked for, so that the answer to an older one —
    /// its thread lookup can be a request to the homeserver — does not
    /// open a thread or a focus after the reader has gone somewhere else.
    private var jumpVisit = 0

    /// Go to the event wherever it is shown: in the list on screen, in its
    /// thread, or in a timeline built around it.
    private fun resolveJump(eventId: String, roomId: String, remember: Boolean = false) {
        jumpVisit++
        val visit = jumpVisit
        if (holds(timeline, eventId) || holds(focusItems, eventId)) {
            goToEvent(eventId, roomId, remember)
            return
        }
        // A reply in a thread is in neither: the room's timelines leave
        // those to the thread, so that is where it is gone to. Asking
        // costs one lookup, of an event the device usually holds.
        val opened = roomVisit
        thread {
            val root = try {
                runBlocking { app.eventThreadRoot(roomId, eventId) }
            } catch (_: Exception) {
                null
            }
            main.post {
                if (visit != jumpVisit || opened != roomVisit) return@post
                if (openRoom?.roomId != roomId) return@post
                if (root != null) {
                    closeFocus()
                    openThread(root)
                    threadJump = eventId
                    jumpTarget = eventId
                    seekInThread()
                } else {
                    goToEvent(eventId, roomId)
                }
            }
        }
    }

    /// The reply the open thread was opened to show, until the thread's
    /// list holds it: a long thread arrives a page at a time, newest
    /// first, and the reply may be pages back.
    private var threadJump: String? = null

    /// Keep paging the thread back until the reply it was opened for is
    /// in it, or the thread is whole and it is not.
    private fun seekInThread() {
        val target = threadJump ?: return
        when {
            openThreadRoot == null || jumpTarget != target -> threadJump = null
            holds(threadItems, target) -> threadJump = null
            // The thread is whole, by the pagination's account — which
            // can arrive before the list update that carries its last
            // page. Giving up here at once lost the race every time in a
            // thread of one page, so the list gets a moment to catch up.
            threadExhausted -> main.postDelayed({
                if (threadJump == target && !holds(threadItems, target)) {
                    threadJump = null
                    jumpMissed(target)
                }
            }, 2_000)
            else -> paginateThread()
        }
    }

    fun cancelJump() {
        jumpVisit++
        focusJob?.cancel()
        focusJob = null
        if (jumpSeeking) focusVisit++
        jumpSeeking = false
        jumpTarget = null
        pendingJump = null
    }

    private fun holds(items: List<FfiTimelineItem>, eventId: String): Boolean =
        items.any { it is FfiTimelineItem.Event && it.eventId == eventId }

    private fun goToEvent(eventId: String, roomId: String, remember: Boolean = false) {
        if (openRoom?.roomId != roomId) return
        if (focusedEventId != null && holds(focusItems, eventId)) {
            // Somewhere else in the window that is already open.
            jumpTarget = eventId
            return
        }
        if (holds(timeline, eventId)) {
            closeFocus()
            if (remember) rememberJumpOrigin()
            scrollRestore = null
            // Let go of the bottom before the list is drawn again: a list
            // that was holding it would go there first.
            timelineScroll.stickToBottom = false
            jumpTarget = eventId
            return
        }
        openFocus(eventId, roomId)
    }

    /// Open the timeline focused on the given event in place of the
    /// room's own. The bar over the composer says it is being fetched, and
    /// its Cancel stops the fetch.
    private fun openFocus(eventId: String, roomId: String) {
        // The core keeps one focused timeline, and opening the next lets
        // go of the last; so does this side, rather than show a list that
        // nothing feeds while the next is fetched.
        closeFocus()
        focusVisit++
        val visit = focusVisit
        jumpSeeking = true
        // What the listener was given before the call returned: the first
        // items can arrive either side of it.
        var early: List<FfiTimelineItem>? = null
        val listener = object : TimelineListener {
            override fun onUpdate(items: List<FfiTimelineItem>) {
                @Suppress("NAME_SHADOWING")
                val items = dividedByLocalDay(items)
                main.post {
                    if (visit != focusVisit) return@post
                    if (focusedEventId == eventId && !jumpSeeking) {
                        focusItems = items
                    } else {
                        early = items
                    }
                }
            }
        }
        focusJob = viewerScope.launch {
            val failure = try {
                app.openFocusedTimeline(roomId, eventId, listener)
                null
            } catch (e: kotlinx.coroutines.CancellationException) {
                // The call can have finished in the core just as it was
                // canceled here, and then nothing below runs: let go of
                // the timeline it opened, unless a newer focus is using
                // the slot or about to.
                main.post {
                    if (focusedEventId == null && !jumpSeeking) app.clearFocusedListener()
                }
                throw e
            } catch (e: Exception) {
                coreMessage(e, "Could not load that message")
            }
            main.post {
                if (visit != focusVisit) {
                    // Canceled, or the room was left, while the call was
                    // on its way back: a newer focus owns the core's slot
                    // if there is one, and otherwise nothing should.
                    if (focusedEventId == null && !jumpSeeking) app.clearFocusedListener()
                    return@post
                }
                jumpSeeking = false
                if (failure != null) {
                    // Whatever a canceled call before this one left open.
                    app.clearFocusedListener()
                    toast(failure)
                    return@post
                }
                focusScroll = TimelineScroll().apply { stickToBottom = false }
                paginatingFocusOlder = false
                focusOlderExhausted = false
                paginatingFocusNewer = false
                focusNewerExhausted = false
                focusItems = early ?: emptyList()
                focusedEventId = eventId
                jumpTarget = eventId
                clearSelection()
            }
        }
    }

    /// Leave the focused timeline for the room's own: what "Jump to
    /// latest" does from inside one, and what sending a message does,
    /// since the message lands at the bottom of the room.
    fun closeFocus() {
        focusJob?.cancel()
        focusJob = null
        focusVisit++
        jumpSeeking = false
        // Whether or not this side got as far as showing one: a fetch
        // canceled as it finished leaves a timeline open in the core that
        // nothing here knows of.
        app.clearFocusedListener()
        if (focusedEventId == null) return
        focusedEventId = null
        focusItems = emptyList()
        jumpTarget = null
        paginatingFocusOlder = false
        paginatingFocusNewer = false
        clearSelection()
    }

    /// What Back does in the focused timeline: leave it for the room's own,
    /// which is where it was before the message was gone to. False when
    /// there was no focused timeline to leave.
    fun leaveFocus(): Boolean {
        if (focusedEventId == null) return false
        closeFocus()
        markReadIfActive()
        return true
    }

    /// Back to the newest message of the room from the focused timeline.
    fun jumpToLatest() {
        closeFocus()
        timelineScroll.stickToBottom = true
        markReadIfActive()
    }

    /// Pull one more page into the focused timeline, at its start or at
    /// its end.
    fun paginateFocus(newer: Boolean) {
        val room = openRoom ?: return
        val eventId = focusedEventId ?: return
        if (newer) {
            if (paginatingFocusNewer || focusNewerExhausted) return
            paginatingFocusNewer = true
        } else {
            if (paginatingFocusOlder || focusOlderExhausted) return
            paginatingFocusOlder = true
        }
        val visit = focusVisit
        thread {
            val outcome = try {
                runBlocking {
                    if (newer) {
                        app.paginateFocusedForwards(room.roomId, eventId)
                    } else {
                        app.paginateFocusedBackwards(room.roomId, eventId)
                    }
                }
            } catch (_: Exception) {
                FfiPagination.FAILED
            }
            main.post {
                if (visit != focusVisit) return@post
                if (newer) paginatingFocusNewer = false else paginatingFocusOlder = false
                pagesEnded++
                when (outcome) {
                    FfiPagination.MORE -> {}
                    // The end of the history in the direction asked.
                    FfiPagination.REACHED_START ->
                        if (newer) focusNewerExhausted = true else focusOlderExhausted = true
                    FfiPagination.FAILED -> {
                        // Not again at once, as `paginateOlder()`.
                        if (newer) focusNewerExhausted = true else focusOlderExhausted = true
                        main.postDelayed({
                            if (visit == focusVisit) {
                                if (newer) {
                                    focusNewerExhausted = false
                                } else {
                                    focusOlderExhausted = false
                                }
                            }
                        }, 5_000)
                    }
                }
            }
        }
    }

    /// The timeline on screen will not be showing the message it was
    /// asked to scroll to.
    fun jumpMissed(eventId: String) {
        if (jumpTarget == eventId) jumpTarget = null
    }

    /// The timeline scrolled to the message it was asked to: highlight it
    /// for three seconds, as the desktop history does.
    fun jumpLanded(eventId: String) {
        if (jumpTarget == eventId) jumpTarget = null
        highlightedEventId = eventId
        main.postDelayed({
            if (highlightedEventId == eventId) highlightedEventId = null
        }, 3_000)
    }

    // The GIF picker — searches KLIPY through the core, previews cached
    // per-URL so scrolling back does not re-download.
    var gifPickerOpen by mutableStateOf(false)
        private set
    var gifResults by mutableStateOf<List<FfiGif>>(emptyList())
        private set
    var gifBusy by mutableStateOf(false)
        private set
    var gifHasNext by mutableStateOf(false)
        private set
    private var gifQuery = ""
    private var gifPage = 0
    val gifPreviews = mutableStateMapOf<String, ByteArray>()

    /// The term the results on screen were found for; null until a search
    /// has come back, which is what tells "search for something" from
    /// "nothing found".
    var gifSearchedTerm by mutableStateOf<String?>(null)
        private set

    /// What went wrong with the last GIF search, when something did.
    var gifError by mutableStateOf<String?>(null)
        private set

    /// The tab the picker was last on — 0 stickers, 1 GIFs — or null when
    /// it has never been opened, kept across launches. The picker decides
    /// what null means once it knows whether there are any sticker packs.
    var pickerTab by mutableStateOf(
        appContext.getSharedPreferences("app", Context.MODE_PRIVATE)
            .getInt("picker_tab", -1).takeIf { it >= 0 }
    )
        private set

    fun rememberPickerTab(tab: Int) {
        if (pickerTab == tab) return
        pickerTab = tab
        appContext.getSharedPreferences("app", Context.MODE_PRIVATE)
            .edit().putInt("picker_tab", tab).apply()
    }

    fun openGifPicker() {
        gifPickerOpen = true
    }

    fun closeGifPicker() {
        gifPickerOpen = false
        gifResults = emptyList()
        gifHasNext = false
        gifQuery = ""
        gifPage = 0
        gifBusy = false
        gifSearchedTerm = null
        gifError = null
        gifPreviews.clear()
    }

    fun searchGifs(query: String) {
        if (query.isBlank()) return
        gifQuery = query
        gifPage = 1
        gifResults = emptyList()
        gifSearchedTerm = null
        gifError = null
        gifPreviews.clear()
        fetchGifPage(replace = true)
    }

    fun loadMoreGifs() {
        if (gifBusy || !gifHasNext) return
        gifPage += 1
        fetchGifPage(replace = false)
    }

    private fun fetchGifPage(replace: Boolean) {
        val query = gifQuery
        val page = gifPage
        gifBusy = true
        thread {
            runBlocking {
                var failure: String? = null
                val result = try {
                    app.searchGifs(query, page.toUInt())
                } catch (e: Exception) {
                    android.util.Log.w("Commune", "GIF search failed", e)
                    failure = "Could not reach the GIF service. Check the connection and try again."
                    null
                }
                main.post {
                    if (gifPickerOpen && query == gifQuery) {
                        if (result != null) {
                            gifResults = if (replace) result.gifs else gifResults + result.gifs
                            gifHasNext = result.hasNext
                        } else {
                            // A page that failed is not asked for again by
                            // the grid's last row coming back into view.
                            gifHasNext = false
                        }
                        gifSearchedTerm = query
                        gifError = failure
                        gifBusy = false
                    }
                }
                // Previews arrive one by one, each posted as it lands.
                result?.gifs?.forEach { gif ->
                    if (gifPreviews.containsKey(gif.previewUrl)) return@forEach
                    val bytes = try {
                        app.fetchGifPreview(gif.previewUrl)
                    } catch (_: Exception) {
                        return@forEach
                    }
                    main.post {
                        if (gifPickerOpen) gifPreviews[gif.previewUrl] = bytes
                    }
                }
            }
        }
    }

    /// A brief user-facing notice — refusals the timeline cannot show,
    /// like the upload-size preflight turning a file down.
    fun toast(message: String) {
        main.post {
            android.widget.Toast
                .makeText(appContext, message, android.widget.Toast.LENGTH_LONG)
                .show()
        }
    }

    private fun coreMessage(error: Exception, fallback: String): String =
        (error as? io.github.steeb_k.commune.core.CoreException.Failed)?.msg ?: fallback

    // The event menu extras: link, source, report, forward, discard,
    // save, and the selection mode.
    fun copyEventLink(eventId: String) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    val link = app.eventPermalink(room.roomId, eventId)
                    main.post {
                        val clipboard = appContext
                            .getSystemService(android.content.ClipboardManager::class.java)
                        clipboard.setPrimaryClip(
                            android.content.ClipData.newPlainText("Message link", link)
                        )
                        toast("Message link copied to clipboard")
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not build the link"))
                }
            }
        }
    }

    /// The raw JSON on show in the properties dialog; null when closed.
    var eventSource by mutableStateOf<String?>(null)
        private set

    fun openEventSource(eventId: String) {
        val room = openRoom ?: return
        eventSource = "Loading…"
        thread {
            runBlocking {
                val source = try {
                    app.eventSource(room.roomId, eventId)
                } catch (e: Exception) {
                    coreMessage(e, "Could not fetch the event")
                }
                main.post { if (eventSource != null) eventSource = source }
            }
        }
    }

    fun closeEventSource() {
        eventSource = null
    }

    fun reportEvent(eventId: String, reason: String, onDone: (String?) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.reportEvent(room.roomId, eventId, reason.ifBlank { null })
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not report the event")
                }
                main.post { onDone(error) }
            }
        }
    }

    fun forwardEvent(eventId: String, targetRoomId: String) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.forwardEvent(room.roomId, eventId, targetRoomId)
                    toast("Message forwarded")
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not forward the message"))
                }
            }
        }
    }

    fun discardEcho(uniqueId: String) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.discardLocalEcho(room.roomId, uniqueId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not discard the message"))
                }
            }
        }
    }

    /// The name of the file a media message carries: the event's
    /// `filename` where it has one — the body is then a caption — and the
    /// body otherwise.
    fun mediaFileName(event: FfiTimelineItem.Event): String =
        (event.kind as? FfiEventKind.Media)?.filename?.takeIf { it.isNotBlank() } ?: event.body

    /// A save that was asked for of something already saved, waiting on
    /// the answer to "again?". The save folder got a second copy, named
    /// "… (1)", for every press of Save and said "Saved" each time as
    /// though it were the first.
    var saveAgain by mutableStateOf<(() -> Unit)?>(null)
        private set

    fun confirmSaveAgain() {
        val save = saveAgain ?: return
        saveAgain = null
        save()
    }

    fun cancelSaveAgain() {
        saveAgain = null
    }

    /// Run a save, or ask first when the event's file was saved before.
    private fun saveOnce(eventId: String?, save: () -> Unit) {
        if (eventId != null && mediaSaver.wasSaved(eventId)) {
            saveAgain = save
        } else {
            save()
        }
    }

    fun saveEventMedia(event: FfiTimelineItem.Event) = saveOnce(event.eventId) {
        saveEventMediaNow(event)
    }

    private fun saveEventMediaNow(event: FfiTimelineItem.Event) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val name = mediaFileName(event)
                beginSave(name, 0, 1)
                val path = try {
                    app.getTimelineMedia(room.roomId, event.uniqueId)
                } catch (_: Exception) {
                    null
                }
                val saved = path != null &&
                    mediaSaver.save(path, name, null, event.eventId, event.timestamp.toLong())
                endSave()
                if (saved) {
                    toast("Saved to ${mediaSaver.folderLabel}")
                } else {
                    toast("Could not save the file")
                }
            }
        }
    }

    /// Where a save stands: how many files are done, how many there are,
    /// and which one is being fetched. Null when nothing is saving. A
    /// single file counts as one of one, and its bar moves without a
    /// fraction, so a long fetch is visibly alive. A whole room is not
    /// saved through this: that is a job in `saveJobs`.
    data class SaveProgress(val done: Int, val total: Int, val name: String)

    var saveProgress by mutableStateOf<SaveProgress?>(null)
        private set

    @Volatile
    private var saveCancelled = false

    /// Stop a batch after the file in flight; that one cannot be cut short.
    fun cancelSave() {
        saveCancelled = true
    }

    private fun beginSave(name: String, done: Int, total: Int) {
        main.post { saveProgress = SaveProgress(done, total, name) }
    }

    private fun endSave() {
        main.post { saveProgress = null }
    }

    /// The timeline's selection mode: the set of selected unique IDs.
    var selectedIds by mutableStateOf<Set<String>>(emptySet())
        private set
    var selectMode by mutableStateOf(false)
        private set

    fun startSelection(uniqueId: String) {
        selectMode = true
        selectedIds = setOf(uniqueId)
    }

    fun toggleSelected(uniqueId: String) {
        selectedIds = if (uniqueId in selectedIds) {
            selectedIds - uniqueId
        } else {
            selectedIds + uniqueId
        }
        if (selectedIds.isEmpty()) selectMode = false
    }

    fun clearSelection() {
        selectMode = false
        selectedIds = emptySet()
    }

    /// The selected events, in timeline order.
    fun selectedEvents(): List<FfiTimelineItem.Event> = roomItems
        .filterIsInstance<FfiTimelineItem.Event>()
        .filter { it.uniqueId in selectedIds }

    fun copySelectedText() {
        val text = selectedEvents().joinToString("\n") { it.body }
        val clipboard = appContext
            .getSystemService(android.content.ClipboardManager::class.java)
        clipboard.setPrimaryClip(
            android.content.ClipData.newPlainText("Messages", text)
        )
        toast("Copied")
        clearSelection()
    }

    fun removeSelected() {
        // The room they were selected in, read once: read on each turn of
        // the loop, a switch of rooms half way sent the rest of the
        // removals to the new room.
        val roomId = openRoom?.roomId ?: return
        val ids = selectedEvents().mapNotNull { it.eventId }
        clearSelection()
        thread {
            runBlocking {
                for (eventId in ids) {
                    try {
                        app.redactEvent(roomId, eventId)
                    } catch (e: Exception) {
                        toast(coreMessage(e, "Could not remove a message"))
                    }
                }
            }
        }
    }

    fun forwardSelected(targetRoomId: String) {
        val room = openRoom ?: return
        val ids = selectedEvents().mapNotNull { it.eventId }
        clearSelection()
        thread {
            runBlocking {
                for (eventId in ids) {
                    try {
                        app.forwardEvent(room.roomId, eventId, targetRoomId)
                    } catch (e: Exception) {
                        toast(coreMessage(e, "Could not forward a message"))
                    }
                }
                toast("Forwarded")
            }
        }
    }

    fun sendGif(gif: FfiGif) {
        val room = openRoom ?: return
        val threadRoot = openThreadRoot
        closeGifPicker()
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.sendThreadGif(room.roomId, threadRoot, gif)
                    } else {
                        app.sendGif(room.roomId, gif)
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the GIF"))
                }
            }
        }
    }

    // The media history pages under room details: one paginated list per
    // kind, walked backward through /messages as the user scrolls.
    var historyKind by mutableStateOf<FfiHistoryKind?>(null)
        private set
    var historyEvents by mutableStateOf<List<FfiHistoryEvent>>(emptyList())
        private set
    var historyBusy by mutableStateOf(false)
        private set
    private var historyNextToken: String? = null
    private var historyDone = false

    fun openHistory(kind: FfiHistoryKind) {
        historyKind = kind
        historyEvents = emptyList()
        historyNextToken = null
        historyDone = false
        loadMoreHistory()
    }

    fun closeHistory() {
        historyKind = null
        historyEvents = emptyList()
    }

    fun loadMoreHistory() {
        val room = openRoom ?: return
        val kind = historyKind ?: return
        if (historyBusy || historyDone) return
        historyBusy = true
        thread {
            runBlocking {
                val page = try {
                    app.roomMediaHistory(room.roomId, historyNextToken)
                } catch (_: Exception) {
                    null
                }
                main.post {
                    if (historyKind == kind) {
                        if (page != null) {
                            historyEvents = historyEvents + page.events.filter { it.kind == kind }
                            historyNextToken = page.nextToken
                            historyDone = page.nextToken == null
                        }
                        historyBusy = false
                    }
                }
            }
        }
    }

    /// The small pictures the media grid draws, by event ID, once fetched:
    /// a scaled copy of an image, the still a video carries. A video
    /// without one is remembered as absent so it is not asked twice; an
    /// image that failed is asked for again the next time its cell shows.
    val historyThumbnails = mutableStateMapOf<String, String?>()

    fun fetchHistoryThumbnail(eventId: String, isVideo: Boolean = true) {
        val room = openRoom ?: return
        if (historyThumbnails.containsKey(eventId)) return
        thread {
            runBlocking {
                val path = try {
                    app.getHistoryMediaPreview(room.roomId, eventId, 360u)
                } catch (_: Exception) {
                    null
                }
                main.post {
                    if (path != null || isVideo) historyThumbnails[eventId] = path
                }
            }
        }
    }

    // The public room directory — the GTK Explore page.
    var exploreOpen by mutableStateOf(false)
        private set
    var exploreRooms by mutableStateOf<List<FfiPublicRoom>>(emptyList())
        private set
    var exploreBusy by mutableStateOf(false)
        private set
    private var exploreQuery: String? = null
    private var exploreNextBatch: String? = null
    private var exploreDone = false

    fun openExplore() {
        exploreOpen = true
        searchExplore(null)
    }

    fun closeExplore() {
        exploreOpen = false
        exploreRooms = emptyList()
    }

    fun searchExplore(query: String?) {
        exploreQuery = query?.takeIf { it.isNotBlank() }
        exploreRooms = emptyList()
        exploreNextBatch = null
        exploreDone = false
        loadMoreExplore()
    }

    fun loadMoreExplore() {
        if (exploreBusy || exploreDone) return
        val query = exploreQuery
        exploreBusy = true
        thread {
            runBlocking {
                val page = try {
                    app.exploreRooms(query, exploreNextBatch)
                } catch (_: Exception) {
                    null
                }
                main.post {
                    if (exploreOpen && query == exploreQuery) {
                        if (page != null) {
                            exploreRooms = exploreRooms + page.rooms
                            exploreNextBatch = page.nextBatch
                            exploreDone = page.nextBatch == null
                        }
                        exploreBusy = false
                    }
                }
            }
        }
    }

    /// Join a room from the directory, flipping its row when the server
    /// confirms.
    fun joinExploreRoom(room: FfiPublicRoom, onFailed: () -> Unit = {}) {
        thread {
            runBlocking {
                try {
                    app.joinRoom(room.roomId)
                    main.post {
                        exploreRooms = exploreRooms.map {
                            if (it.roomId == room.roomId) it.copy(isJoined = true) else it
                        }
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not join the room"))
                    main.post { onFailed() }
                }
            }
        }
    }

    /// Wake the send queue back up so failed messages go out again.
    fun retrySends() {
        thread { runBlocking { try { app.retrySends() } catch (_: Exception) {} } }
    }

    /// Save the given history events into the save folder. Calls back
    /// with how many were saved and how many could not be.
    ///
    /// Every file is asked of the core, which hands back the cached copy
    /// when it is really there and fetches it again when it is not. This
    /// used to trust the paths in `historyMedia`; the system had trimmed
    /// the cache, they named files that were gone, and a selection "saved"
    /// as a row of empty pending files in Downloads and a toast that
    /// counted none of it.
    fun downloadHistoryEvents(
        events: List<FfiHistoryEvent>,
        onDone: (saved: Int, failed: Int) -> Unit,
    ) {
        val room = openRoom ?: return
        thread {
            var saved = 0
            var failed = 0
            saveCancelled = false
            runBlocking {
                for ((index, event) in events.withIndex()) {
                    if (saveCancelled) break
                    beginSave(event.body, index, events.size)
                    val fetched = try {
                        app.fetchHistoryMediaForSave(room.roomId, event.eventId)
                    } catch (_: Exception) {
                        null
                    }
                    if (fetched !is io.github.steeb_k.commune.core.FfiMediaFetch.Fetched) {
                        failed += 1
                        continue
                    }
                    val sent = event.timestamp.toLong()
                    if (mediaSaver.save(fetched.path, event.body, event.mimeType, event.eventId, sent)) {
                        saved += 1
                    } else {
                        failed += 1
                    }
                    // Fetched for this alone, so not left behind.
                    if (fetched.temporary) java.io.File(fetched.path).delete()
                }
            }
            endSave()
            main.post { onDone(saved, failed) }
        }
    }

    // How notifications arrive: UnifiedPush (ntfy) preferred, the
    // foreground sync as fallback. MODE_UNSET means the onboarding page
    // has not been answered yet.
    var pushMode by mutableStateOf(PushManager.mode(context.applicationContext))
        private set
    var pushError by mutableStateOf<String?>(null)
        private set
    var pushBusy by mutableStateOf(false)
        private set

    /// Whether the battery page is up: once, unasked, after a delivery
    /// method is chosen while something is still battery-restricted, and
    /// whenever [showPushBatteryPrompt] asks for it. See ui/PushBattery.kt.
    var pushBatteryPrompt by mutableStateOf(PushManager.batteryPromptDue(context.applicationContext))
        private set

    fun showPushBatteryPrompt() {
        pushBatteryPrompt = true
    }

    fun dismissPushBatteryPrompt() {
        PushManager.setBatteryPromptSeen(appContext)
        pushBatteryPrompt = false
    }

    fun refreshPushMode() {
        pushMode = PushManager.mode(appContext)
    }

    /// Register with the distributor; [PushManager] points the homeserver
    /// at its Matrix gateway when the endpoint arrives, as it does for
    /// every later endpoint whether or not this page is there to hear.
    fun connectUnifiedPush() {
        pushBusy = true
        pushError = null
        PushManager.onRegistered = { error ->
            main.post {
                pushBusy = false
                if (error == null) {
                    PushManager.setMode(appContext, PushManager.MODE_UNIFIEDPUSH)
                    pushMode = PushManager.MODE_UNIFIEDPUSH
                    appContext.stopService(
                        android.content.Intent(appContext, SyncService::class.java)
                    )
                    pushBatteryPrompt = PushManager.batteryPromptDue(appContext)
                } else {
                    pushError = error
                }
            }
        }
        PushManager.onFailed = { reason ->
            main.post {
                pushBusy = false
                pushError = "Registration failed: $reason"
            }
        }
        PushManager.connect(appContext)
    }

    /// Keep the foreground sync; it is already running.
    fun chooseBackgroundSync() {
        // A Connect that got an endpoint and then failed leaves a
        // registration with the distributor that nothing will use.
        if (PushManager.endpoint(appContext) != null) PushManager.disconnect(appContext)
        PushManager.setMode(appContext, PushManager.MODE_SYNC)
        pushMode = PushManager.MODE_SYNC
        pushBatteryPrompt = PushManager.batteryPromptDue(appContext)
    }

    /// Re-open the onboarding page, from settings. Leaving UnifiedPush
    /// removes the pusher and restarts the sync first.
    fun reopenPushOnboarding() {
        val endpoint = PushManager.endpoint(appContext)
        if (pushMode == PushManager.MODE_UNIFIEDPUSH && endpoint != null) {
            thread { PushManager.removePushers(app, endpoint) }
            PushManager.disconnect(appContext)
            SyncService.start(appContext)
        }
        PushManager.setMode(appContext, PushManager.MODE_UNSET)
        pushMode = PushManager.MODE_UNSET
    }

    // The account: profile, and the way out.
    var profileName by mutableStateOf<String?>(null)
        private set
    var profileAvatarPath by mutableStateOf<String?>(null)
        private set

    fun loadProfile() {
        thread {
            runBlocking {
                val profile = try {
                    app.accountProfile()
                } catch (_: Exception) {
                    null
                }
                main.post { profileName = profile?.displayName }
                val avatarPath = profile?.avatarUrl?.let { url ->
                    try {
                        app.getMxcMedia(url)
                    } catch (_: Exception) {
                        null
                    }
                }
                main.post { profileAvatarPath = avatarPath }
            }
        }
    }

    fun setDisplayName(name: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.setDisplayName(name)
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not change the display name"
                }
                main.post {
                    if (error == null) profileName = name.trim()
                    onDone(error)
                }
            }
        }
    }

    /// Set by the activity: opens the image picker for a new avatar.
    var pickAvatar: (() -> Unit)? = null

    fun setAvatarFromUri(uri: android.net.Uri) {
        val resolver = appContext.contentResolver
        val mime = resolver.getType(uri) ?: "image/jpeg"
        thread {
            try {
                val dir = java.io.File(appContext.cacheDir, "outgoing")
                dir.mkdirs()
                val file = java.io.File(dir, "avatar")
                resolver.openInputStream(uri)?.use { input ->
                    file.outputStream().use { output -> input.copyTo(output) }
                } ?: return@thread
                runBlocking { app.setAccountAvatar(file.absolutePath, mime) }
            } catch (_: Exception) {
            }
        }
    }

    /// Set by the activity: opens the image picker for a new room avatar.
    var pickRoomAvatar: (() -> Unit)? = null

    fun setRoomAvatarFromUri(uri: android.net.Uri) {
        val room = openRoom ?: return
        val resolver = appContext.contentResolver
        val mime = resolver.getType(uri) ?: "image/jpeg"
        thread {
            try {
                val dir = java.io.File(appContext.cacheDir, "outgoing")
                dir.mkdirs()
                val file = java.io.File(dir, "room-avatar")
                resolver.openInputStream(uri)?.use { input ->
                    file.outputStream().use { output -> input.copyTo(output) }
                } ?: return@thread
                // The event's info carries the picture's dimensions.
                val bounds = android.graphics.BitmapFactory.Options()
                    .apply { inJustDecodeBounds = true }
                android.graphics.BitmapFactory.decodeFile(file.absolutePath, bounds)
                runBlocking {
                    app.setRoomAvatar(
                        room.roomId,
                        file.absolutePath,
                        mime,
                        bounds.outWidth.takeIf { it > 0 }?.toUInt(),
                        bounds.outHeight.takeIf { it > 0 }?.toUInt(),
                    )
                }
            } catch (e: Exception) {
                toast(coreMessage(e, "Could not change the avatar"))
            }
        }
    }

    fun removeRoomAvatar() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.removeRoomAvatar(room.roomId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not remove the avatar"))
                }
            }
        }
    }

    // The room-settings subpages and dialogs under room details.
    var joinRuleInfo by mutableStateOf<io.github.steeb_k.commune.core.FfiJoinRuleInfo?>(null)
        private set

    fun loadJoinRule() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val info = try {
                    app.roomJoinRule(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { joinRuleInfo = info }
            }
        }
    }

    fun setJoinRule(
        value: io.github.steeb_k.commune.core.FfiJoinRuleValue,
        allowSpaceId: String?,
        onDone: (String?) -> Unit,
    ) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.setRoomJoinRule(room.roomId, value, allowSpaceId)
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not change who can join")
                }
                main.post {
                    onDone(error)
                    if (error == null) loadJoinRule()
                }
            }
        }
    }

    var historyVisibilityInfo by mutableStateOf<
        io.github.steeb_k.commune.core.FfiHistoryVisibilityInfo?,
    >(null)
        private set

    fun loadHistoryVisibility() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val info = try {
                    app.roomHistoryVisibility(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { historyVisibilityInfo = info }
            }
        }
    }

    fun setHistoryVisibility(
        value: io.github.steeb_k.commune.core.FfiHistoryVisibility,
        onDone: (String?) -> Unit,
    ) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.setRoomHistoryVisibility(room.roomId, value)
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not change the history visibility")
                }
                main.post {
                    onDone(error)
                    if (error == null) loadHistoryVisibility()
                }
            }
        }
    }

    var addressesOpen by mutableStateOf(false)
        private set
    var addresses by mutableStateOf<io.github.steeb_k.commune.core.FfiRoomAddresses?>(null)
        private set

    fun openAddresses() {
        addressesOpen = true
        refreshAddresses()
    }

    fun closeAddresses() {
        addressesOpen = false
        addresses = null
    }

    fun refreshAddresses() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val current = try {
                    app.roomAddresses(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { if (addressesOpen) addresses = current }
            }
        }
    }

    fun addressAction(action: io.github.steeb_k.commune.core.FfiAddressAction) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.setRoomAddress(room.roomId, action)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not change the addresses"))
                }
                main.post { refreshAddresses() }
            }
        }
    }

    var serverAclOpen by mutableStateOf(false)
        private set
    var serverAcl by mutableStateOf<io.github.steeb_k.commune.core.FfiServerAcl?>(null)
        private set

    fun openServerAcl() {
        serverAclOpen = true
        val room = openRoom ?: return
        thread {
            runBlocking {
                val current = try {
                    app.roomServerAcl(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { if (serverAclOpen) serverAcl = current }
            }
        }
    }

    fun closeServerAcl() {
        serverAclOpen = false
        serverAcl = null
    }

    fun saveServerAcl(
        allow: List<String>,
        deny: List<String>,
        allowIpLiterals: Boolean,
        onDone: (String?) -> Unit,
    ) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.setRoomServerAcl(room.roomId, allow, deny, allowIpLiterals)
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not change the server ACL")
                }
                main.post { onDone(error) }
            }
        }
    }

    var permissionsOpen by mutableStateOf(false)
        private set
    var permissionsMatrix by mutableStateOf<
        io.github.steeb_k.commune.core.FfiPowerLevelsMatrix?,
    >(null)
        private set

    fun openPermissions() {
        permissionsOpen = true
        val room = openRoom ?: return
        thread {
            runBlocking {
                val current = try {
                    app.roomPermissionsMatrix(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { if (permissionsOpen) permissionsMatrix = current }
            }
        }
    }

    fun closePermissions() {
        permissionsOpen = false
        permissionsMatrix = null
    }

    fun savePermissions(
        matrix: io.github.steeb_k.commune.core.FfiPowerLevelsMatrix,
        onDone: (String?) -> Unit,
    ) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.setRoomPermissionsMatrix(room.roomId, matrix)
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not save the permissions")
                }
                main.post { onDone(error) }
            }
        }
    }

    var upgradeInfo by mutableStateOf<io.github.steeb_k.commune.core.FfiUpgradeInfo?>(null)
        private set

    fun loadUpgradeInfo() {
        val room = openRoom ?: return
        upgradeInfo = null
        thread {
            runBlocking {
                val info = try {
                    app.roomUpgradeInfo(room.roomId)
                } catch (_: Exception) {
                    null
                }
                main.post { upgradeInfo = info }
            }
        }
    }

    fun upgradeRoom(version: String, onDone: (String?) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.upgradeRoom(room.roomId, version)
                    null
                } catch (e: Exception) {
                    coreMessage(e, "Could not upgrade the room")
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Log out: pusher first (its removal needs the access token that
    /// logout invalidates), then the session, then back to the login page.
    /// A logout or a deactivation the user asked for is under way, and
    /// will leave the session itself when it is done.
    private var leaving = false

    fun logout() {
        leaving = true
        // They name rooms of the session that is about to go.
        saveJobs.cancelAll()
        thread {
            runBlocking {
                val gone = activeSessionId()
                val others = remainingSession(gone) != null
                PushManager.endpoint(appContext)?.let { endpoint ->
                    try {
                        app.removePushGateway(endpoint)
                    } catch (_: Exception) {
                    }
                }
                try {
                    app.logout()
                } catch (failure: Exception) {
                    // The session is still here: the core keeps one whose
                    // logout the homeserver did not answer. Going to the
                    // Welcome page regardless left it syncing and
                    // notifying behind a page that said nobody was signed
                    // in, and signed in again at the next start.
                    val why = failure.message?.removePrefix("msg=")
                    main.post {
                        leaving = false
                        // The core's own sentence for this is "Could not
                        // log the session out", and the toast used to put
                        // "Could not log out: " in front of it.
                        toast(
                            if (why == null || why.startsWith("Could not log")) {
                                "Could not log out — the homeserver did not answer"
                            } else {
                                "Could not log out: $why"
                            }
                        )
                    }
                    PushManager.reconcile(appContext, force = true)
                    return@runBlocking
                }
                // The distributor's registration is the device's, and
                // another account still signed in goes on using it. After
                // the logout, which may fail and leave everything as it
                // was.
                if (!others && pushMode == PushManager.MODE_UNIFIEDPUSH) {
                    PushManager.disconnect(appContext)
                }
                val next = remainingSession(gone)
                main.post { leftSession(next) }
            }
        }
    }

    private fun activeSessionId(): String? = try {
        app.sessions().firstOrNull { it.active }?.sessionId
    } catch (_: Exception) {
        null
    }

    /// The session to fall back on once the one with the given ID is
    /// gone, if the device is signed in to another account.
    private fun remainingSession(gone: String?): String? = try {
        app.sessions().firstOrNull { it.sessionId != gone }?.sessionId
    } catch (_: Exception) {
        null
    }

    /// The active session has been logged out or its account deactivated.
    ///
    /// With another account on the device the application goes to it, and
    /// what belongs to the device stays as it was: the delivery choice, the
    /// distributor, the sync service. Logging out of one of two accounts
    /// used to reset the delivery choice, stop the service the other
    /// account's notifications came from, and show the Welcome page as if
    /// nobody were signed in. Only the last account leaving does that.
    private fun leftSession(next: String?) {
        leaving = false
        shareShortcuts.clear()
        timeline = emptyList()
        settingsOpen = false
        if (next != null) {
            switchAccount(next)
            return
        }
        PushManager.setMode(appContext, PushManager.MODE_UNSET)
        pushMode = PushManager.MODE_UNSET
        appContext.stopService(
            android.content.Intent(appContext, SyncService::class.java)
        )
        // The last account is gone, and a listener left armed would keep
        // its session alive behind the login page.
        app.clearTimelineListener()
        app.clearTypingListener()
        app.clearRoomSendListener()
        openRoom = null
        rooms = emptyList()
        ownUserId = null
        phase = Phase.Login
    }

    /// Invite a user to the open room.
    fun inviteUser(userId: String, onDone: (String?) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    app.inviteUser(room.roomId, userId)
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not invite"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Create a room and open it once it appears in the list.
    fun createRoom(
        name: String,
        topic: String,
        public: Boolean,
        encrypted: Boolean,
        alias: String,
        isSpace: Boolean,
        onDone: (String?) -> Unit,
    ) {
        thread {
            runBlocking {
                val result = try {
                    app.createRoom(
                        name,
                        topic.ifBlank { null },
                        public,
                        encrypted,
                        alias.ifBlank { null },
                        isSpace,
                    )
                } catch (failure: Exception) {
                    main.post { onDone(failure.message ?: "Could not create the room") }
                    return@runBlocking
                }
                main.post {
                    onDone(null)
                    openRoomWhenListed(result)
                }
            }
        }
    }

    // The users the account ignores, and the safety subpage showing them.
    var ignoredUsersOpen by mutableStateOf(false)
        private set
    var ignoredUsers by mutableStateOf<List<String>>(emptyList())
        private set

    fun openIgnoredUsers() {
        ignoredUsersOpen = true
        refreshIgnoredUsers()
    }

    fun closeIgnoredUsers() {
        ignoredUsersOpen = false
    }

    fun refreshIgnoredUsers() {
        thread {
            runBlocking {
                val list = try {
                    app.ignoredUsers()
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { ignoredUsers = list }
            }
        }
    }

    fun ignoreUser(userId: String) {
        thread {
            runBlocking {
                try {
                    app.ignoreUser(userId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not ignore the user"))
                }
                main.post { refreshIgnoredUsers() }
            }
        }
    }

    fun unignoreUser(userId: String) {
        thread {
            runBlocking {
                try {
                    app.unignoreUser(userId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not stop ignoring the user"))
                }
                main.post { refreshIgnoredUsers() }
            }
        }
    }

    // The keywords that trigger notifications.
    var notificationKeywords by mutableStateOf<List<String>>(emptyList())
        private set

    fun loadNotificationKeywords() {
        thread {
            runBlocking {
                val list = try {
                    app.notificationKeywords()
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { notificationKeywords = list }
            }
        }
    }

    fun addNotificationKeyword(keyword: String) {
        thread {
            runBlocking {
                try {
                    val list = app.addNotificationKeyword(keyword)
                    main.post { notificationKeywords = list }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not add the keyword"))
                }
            }
        }
    }

    fun removeNotificationKeyword(keyword: String) {
        thread {
            runBlocking {
                try {
                    val list = app.removeNotificationKeyword(keyword)
                    main.post { notificationKeywords = list }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not remove the keyword"))
                }
            }
        }
    }

    // The account's sessions.
    var devicesOpen by mutableStateOf(false)
        private set
    var devices by mutableStateOf<List<FfiDevice>>(emptyList())
        private set
    var devicesBusy by mutableStateOf(false)
        private set

    fun openDevices() {
        devicesOpen = true
        refreshDevices()
    }

    fun closeDevices() {
        devicesOpen = false
        devices = emptyList()
    }

    fun refreshDevices() {
        devicesBusy = true
        thread {
            runBlocking {
                val list = try {
                    app.listDevices()
                } catch (_: Exception) {
                    emptyList()
                }
                main.post {
                    if (devicesOpen) {
                        devices = list
                        devicesBusy = false
                    }
                }
            }
        }
    }

    fun renameDevice(deviceId: String, name: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.renameDevice(deviceId, name)
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not rename"
                }
                main.post {
                    onDone(error)
                    if (error == null) refreshDevices()
                }
            }
        }
    }

    fun signOutDevice(deviceId: String, password: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.signOutDevice(deviceId, password)
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not sign out"
                }
                main.post {
                    onDone(error)
                    if (error == null) refreshDevices()
                }
            }
        }
    }

    // The open room's notification mode.
    var roomNotifMode by mutableStateOf(FfiRoomNotificationMode.DEFAULT)
        private set

    fun loadRoomNotificationMode() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val mode = try {
                    app.roomNotificationMode(room.roomId)
                } catch (_: Exception) {
                    FfiRoomNotificationMode.DEFAULT
                }
                main.post {
                    if (openRoom?.roomId == room.roomId) roomNotifMode = mode
                }
            }
        }
    }

    fun setRoomNotificationMode(mode: FfiRoomNotificationMode) {
        val room = openRoom ?: return
        roomNotifMode = mode
        thread {
            runBlocking {
                try {
                    app.setRoomNotificationMode(room.roomId, mode)
                } catch (_: Exception) {
                }
            }
        }
    }

    // Moderation, from the members page.
    fun kickUser(userId: String, onDone: (String?) -> Unit) {
        moderate(onDone) { app.kickUser(it, userId, null) }
    }

    fun banUser(userId: String, onDone: (String?) -> Unit) {
        moderate(onDone) { app.banUser(it, userId, null) }
    }

    fun setMemberPower(userId: String, level: Long, onDone: (String?) -> Unit) {
        moderate(onDone) { app.setMemberPowerLevel(it, userId, level) }
    }

    private fun moderate(onDone: (String?) -> Unit, action: suspend (String) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val error = try {
                    action(room.roomId)
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not do that"
                }
                main.post { onDone(error) }
            }
        }
    }

    // Room-key export and import — the file goes through Downloads on the
    // way out and the document picker on the way in.
    fun exportKeys(passphrase: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    val dir = java.io.File(appContext.cacheDir, "outgoing")
                    dir.mkdirs()
                    val file = java.io.File(dir, "commune-keys.txt")
                    app.exportRoomKeys(file.absolutePath, passphrase)
                    if (!mediaSaver.saveToDownloads(
                            file.absolutePath,
                            "commune-keys.txt",
                            "text/plain",
                        )
                    ) {
                        throw RuntimeException("Could not write to Downloads")
                    }
                    file.delete()
                    null
                } catch (failure: Exception) {
                    failure.message ?: "Could not export the keys"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Set by the activity: opens the document picker for a key file.
    var pickKeyFile: (() -> Unit)? = null

    /// The passphrase the pending import will use, set before the picker.
    var pendingImportPassphrase: String? = null

    /// Where the last import ended up, for the settings page to show.
    var importResult by mutableStateOf<String?>(null)
        private set

    fun importKeysFromUri(uri: android.net.Uri) {
        val passphrase = pendingImportPassphrase ?: return
        pendingImportPassphrase = null
        thread {
            runBlocking {
                val result = try {
                    val dir = java.io.File(appContext.cacheDir, "outgoing")
                    dir.mkdirs()
                    val file = java.io.File(dir, "incoming-keys.txt")
                    appContext.contentResolver.openInputStream(uri)?.use { input ->
                        file.outputStream().use { output -> input.copyTo(output) }
                    } ?: throw RuntimeException("Could not read the file")
                    val count = app.importRoomKeys(file.absolutePath, passphrase)
                    file.delete()
                    "Imported $count keys"
                } catch (failure: Exception) {
                    failure.message ?: "Could not import the keys"
                }
                main.post { importResult = result }
            }
        }
    }

    fun clearImportResult() {
        importResult = null
    }

    // Sticker packs from the account's image packs, for the picker.
    var stickerPacks by mutableStateOf<List<FfiStickerPack>>(emptyList())
        private set
    var stickerPacksLoaded by mutableStateOf(false)
        private set
    val stickerMedia = mutableStateMapOf<String, String>()

    fun loadStickerPacks() {
        thread {
            runBlocking {
                val packs = try {
                    app.stickerPacks()
                } catch (_: Exception) {
                    emptyList()
                }
                main.post {
                    stickerPacks = packs
                    stickerPacksLoaded = true
                }
                for (pack in packs) {
                    for (sticker in pack.stickers) {
                        if (stickerMedia.containsKey(sticker.url)) continue
                        val path = try {
                            app.getMxcMedia(sticker.url)
                        } catch (_: Exception) {
                            null
                        } ?: continue
                        main.post { stickerMedia[sticker.url] = path }
                    }
                }
            }
        }
    }

    fun sendSticker(sticker: FfiSticker) {
        val room = openRoom ?: return
        val threadRoot = openThreadRoot
        closeGifPicker()
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.sendThreadSticker(room.roomId, threadRoot, sticker)
                    } else {
                        app.sendSticker(room.roomId, sticker)
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the sticker"))
                }
            }
        }
    }

    // Voice messages: MediaRecorder into the outgoing cache, then the
    // core sends it with the voice marker.
    var recordingVoice by mutableStateOf(false)
        private set
    private var recorder: android.media.MediaRecorder? = null
    private var recordingFile: java.io.File? = null
    var recordingStarted = 0L
        private set

    /// Set by the activity: asks for the microphone permission; calls
    /// back with whether it is granted.
    var ensureMicPermission: ((onResult: (Boolean) -> Unit) -> Unit)? = null

    /// The loudness of the recording so far, sampled ten times a second
    /// from the recorder: what the waveform of the message is folded from.
    private val recordingLevels = mutableListOf<Float>()

    /// Whether the microphone has been asked for and the answer is still
    /// out: a second tap on the button must not ask twice.
    private var voiceStarting = false

    private val sampleRecordingLevel = object : Runnable {
        override fun run() {
            val active = recorder ?: return
            val amplitude = try {
                active.maxAmplitude
            } catch (_: Exception) {
                0
            }
            recordingLevels += (amplitude / 32767f).coerceIn(0f, 1f)
            main.postDelayed(this, 100)
        }
    }

    fun startVoiceRecording() {
        if (recordingVoice || voiceStarting) return
        val begin = begin@{
            voiceStarting = false
            if (recordingVoice) return@begin
            var newRecorder: android.media.MediaRecorder? = null
            var file: java.io.File? = null
            try {
                val dir = java.io.File(appContext.cacheDir, "outgoing")
                dir.mkdirs()
                file = java.io.File(dir, "voice-${System.currentTimeMillis()}.ogg")
                @Suppress("DEPRECATION")
                newRecorder = if (android.os.Build.VERSION.SDK_INT >= 31) {
                    android.media.MediaRecorder(appContext)
                } else {
                    android.media.MediaRecorder()
                }
                newRecorder.setAudioSource(android.media.MediaRecorder.AudioSource.MIC)
                // Ogg Opus, the codec the desktop app records voice in.
                newRecorder.setOutputFormat(android.media.MediaRecorder.OutputFormat.OGG)
                newRecorder.setAudioEncoder(android.media.MediaRecorder.AudioEncoder.OPUS)
                newRecorder.setAudioEncodingBitRate(64000)
                newRecorder.setAudioSamplingRate(48000)
                newRecorder.setOutputFile(file.absolutePath)
                newRecorder.prepare()
                newRecorder.start()
                recorder = newRecorder
                recordingFile = file
                recordingStarted = android.os.SystemClock.elapsedRealtime()
                recordingLevels.clear()
                recordingVoice = true
                main.postDelayed(sampleRecordingLevel, 100)
            } catch (e: Exception) {
                android.util.Log.w("Commune", "Could not start the voice recording", e)
                try {
                    newRecorder?.release()
                } catch (_: Exception) {
                }
                file?.delete()
                recorder = null
                recordingFile = null
                toast("Could not start recording. Is the microphone in use?")
            }
        }
        val ask = ensureMicPermission
        if (ask == null) {
            begin()
            return
        }
        voiceStarting = true
        ask { granted ->
            if (!granted) {
                voiceStarting = false
                toast("Recording a voice message needs the microphone permission")
                return@ask
            }
            // The answer to the permission prompt is delivered while the
            // window is still on its way back to the front, and a recorder
            // started in that moment is started by an application the
            // system does not yet count as being in the foreground: the
            // first recording after the prompt came out unusable. Posting
            // lets the window finish resuming; a permission that was
            // already there is answered at once and loses nothing by it.
            main.post {
                if (uiVisible) {
                    begin()
                } else {
                    main.postDelayed({ begin() }, 300)
                }
            }
        }
    }

    /// Fold the sampled loudness into at most a hundred samples, each the
    /// loudest of its stretch, scaled so that the loudest of all is 1 — the
    /// shape the desktop's `normalize_waveform` hands the SDK.
    private fun voiceWaveform(levels: List<Float>): List<Float> {
        if (levels.isEmpty()) return emptyList()
        val buckets = minOf(100, maxOf(30, levels.size))
        val folded = List(buckets) { bucket ->
            val from = bucket * levels.size / buckets
            val to = maxOf(from + 1, (bucket + 1) * levels.size / buckets)
            var loudest = 0f
            for (index in from until minOf(to, levels.size)) {
                loudest = maxOf(loudest, levels[index])
            }
            // Fewer samples than buckets: the nearest one stands in.
            if (from >= levels.size) levels.last() else loudest
        }
        val peak = folded.max()
        return if (peak <= 0f) folded else folded.map { it / peak }
    }

    fun stopVoiceRecording(send: Boolean) {
        val activeRecorder = recorder ?: return
        val file = recordingFile
        val durationMs = android.os.SystemClock.elapsedRealtime() - recordingStarted
        main.removeCallbacks(sampleRecordingLevel)
        val waveform = voiceWaveform(recordingLevels.toList())
        recordingLevels.clear()
        recorder = null
        recordingFile = null
        recordingVoice = false
        try {
            activeRecorder.stop()
        } catch (e: Exception) {
            // The recorder throws from `stop()` when it was given no sound
            // at all, and what it wrote is then not a file to send.
            android.util.Log.w("Commune", "The voice recording did not finish", e)
            activeRecorder.release()
            file?.delete()
            if (send) toast("The recording could not be saved, so nothing was sent")
            return
        }
        activeRecorder.release()

        if (!send) {
            file?.delete()
            return
        }
        val room = openRoom
        if (room == null || file == null) {
            file?.delete()
            toast("The voice message was not sent: the room is no longer open")
            return
        }
        if (durationMs < 500) {
            file.delete()
            toast("That was too short to send. Hold on a little longer.")
            return
        }
        if (!file.exists() || file.length() == 0L) {
            file.delete()
            toast("The recording came out empty, so nothing was sent")
            return
        }
        // A recording made on a thread's page is a reply in that thread.
        // The thread cannot have changed under it: opening or leaving one
        // discards a recording, as leaving the room does.
        val threadRoot = openThreadRoot
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.sendThreadVoiceMessage(
                            room.roomId,
                            threadRoot,
                            file.absolutePath,
                            "audio/ogg",
                            durationMs.toULong(),
                            waveform,
                        )
                    } else {
                        app.sendVoiceMessageWithWaveform(
                            room.roomId,
                            file.absolutePath,
                            "audio/ogg",
                            durationMs.toULong(),
                            waveform,
                        )
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the voice message"))
                }
            }
        }
    }

    fun openRoomDetails() {
        roomDetailsOpen = true
    }

    fun closeRoomDetails() {
        roomDetailsOpen = false
    }

    fun openMembers() {
        val room = openRoom ?: return
        membersOpen = true
        members = emptyList()

        app.setMemberListListener(
            room.roomId,
            object : MemberListListener {
                override fun onUpdate(members: List<FfiMember>) {
                    main.post {
                        if (membersOpen) this@CommuneState.members = members
                    }
                }
            },
        )
    }

    fun closeMembers() {
        membersOpen = false
        members = emptyList()
        app.clearMemberListListener()
    }

    /// Which opening of the pinned list a delivery belongs to, as
    /// `threadVisit` is for a thread: one from the list of the room before
    /// must not fill this room's.
    private var pinnedVisit = 0

    fun openPinned() {
        val room = openRoom ?: return
        pinnedVisit++
        val visit = pinnedVisit
        pinnedOpen = true
        pinnedItems = emptyList()

        app.setPinnedListener(
            room.roomId,
            object : TimelineListener {
                override fun onUpdate(items: List<FfiTimelineItem>) {
                    @Suppress("NAME_SHADOWING")
                    val items = dividedByLocalDay(items)
                    main.post {
                        if (pinnedOpen && visit == pinnedVisit) pinnedItems = items
                    }
                }
            },
        )
    }

    fun closePinned() {
        pinnedVisit++
        pinnedOpen = false
        // A sheet armed in the pinned list must not open over the room on
        // the way back, as `closeThread()` already saw to for threads.
        actionSheetEvent = null
        pinnedItems = emptyList()
        app.clearPinnedListener()
    }

    /// Whether the open thread has shown nothing yet and is still being
    /// fetched: the thread screen draws its loading face on it.
    var threadLoading by mutableStateOf(false)
        private set

    /// Whether the open thread could not be fetched at all.
    var threadFailed by mutableStateOf(false)
        private set

    /// The thread's own `paginatingOlder` and `olderExhausted`.
    var paginatingThread by mutableStateOf(false)
        private set
    var threadExhausted by mutableStateOf(false)
        private set

    /// Which opening of a thread the request in flight belongs to.
    private var threadVisit = 0

    /// Open the thread rooted at the given event — or, for a message that
    /// has no replies yet, the view a first reply starts one from.
    fun openThread(rootEventId: String) {
        val room = openRoom ?: return
        dropComposerWork()
        threadVisit++
        val visit = threadVisit
        openThreadRoot = rootEventId
        threadItems = emptyList()
        threadLoading = true
        threadFailed = false
        paginatingThread = false
        threadExhausted = false

        app.setThreadListener(
            room.roomId,
            rootEventId,
            object : TimelineListener {
                override fun onUpdate(items: List<FfiTimelineItem>) {
                    @Suppress("NAME_SHADOWING")
                    val items = dividedByLocalDay(items)
                    main.post {
                        if (visit == threadVisit) {
                            threadItems = items
                            if (items.isNotEmpty()) threadLoading = false
                            seekInThread()
                        }
                    }
                }
            },
        )

        // A thread's timeline starts with what the device already holds of
        // it, which for a thread never opened is nothing: its replies, and
        // after the oldest of them its root, come from asking.
        paginateThread()
    }

    /// Pull one more page of the open thread in, older replies first and
    /// the root after the oldest of them.
    fun paginateThread() {
        val room = openRoom ?: return
        val root = openThreadRoot ?: return
        if (paginatingThread || threadExhausted) return
        paginatingThread = true
        val visit = threadVisit
        thread {
            val outcome = try {
                runBlocking { app.paginateThreadBackwards(room.roomId, root) }
            } catch (_: Exception) {
                FfiPagination.FAILED
            }
            main.post {
                if (visit != threadVisit) return@post
                paginatingThread = false
                pagesEnded++
                when (outcome) {
                    // With nothing on screen there is no list to scroll
                    // and so nothing to ask for the next page.
                    FfiPagination.MORE ->
                        if (threadItems.isEmpty()) paginateThread() else seekInThread()
                    FfiPagination.REACHED_START -> {
                        threadExhausted = true
                        threadLoading = false
                        seekInThread()
                    }
                    FfiPagination.FAILED -> {
                        threadExhausted = true
                        threadLoading = false
                        threadFailed = true
                        main.postDelayed({
                            if (visit == threadVisit) threadExhausted = false
                        }, 5_000)
                    }
                }
            }
        }
    }

    private var markingThreadRead = false
    private var threadReadAgain = false

    /// The open thread's newest reply is on the display: send the
    /// thread's read receipt, which is its own — the room's receipt is for
    /// the room's timeline, and without this one the server went on
    /// counting a thread's replies as unread however often it was read.
    /// Not while the application is in the background, as the room's is
    /// not. Bursts are coalesced, and a reply that arrives while a receipt
    /// is on its way gets one of its own after it.
    fun threadReadToEnd() {
        val room = openRoom ?: return
        val root = openThreadRoot ?: return
        if (!uiVisible) return
        if (markingThreadRead) {
            threadReadAgain = true
            return
        }
        markingThreadRead = true
        thread {
            runBlocking {
                try {
                    app.markThreadRead(room.roomId, root)
                } catch (_: Exception) {
                    // The next reply, or the next visit, tries again.
                }
            }
            main.post {
                markingThreadRead = false
                if (threadReadAgain) {
                    threadReadAgain = false
                    threadReadToEnd()
                }
            }
        }
    }

    /// Drop what a composer was in the middle of — files in the attachment
    /// dialog, a location being confirmed, a recording, the sticker picker
    /// — when the page it belongs to is left: the room's composer and a
    /// thread's send to different places, and neither takes over what was
    /// started on the other.
    private fun dropComposerWork() {
        cancelPendingAttachments()
        cancelPendingLocation()
        closePollComposer()
        closeGifPicker()
        if (recordingVoice) stopVoiceRecording(send = false)
    }

    fun closeThread() {
        dropComposerWork()
        threadVisit++
        openThreadRoot = null
        if (threadJump != null) {
            threadJump = null
            jumpTarget = null
        }
        // The sheet, and an edit armed from it, are the thread's: neither
        // follows the reader back to the room.
        actionSheetEvent = null
        if (editing != null) cancelComposerAction()
        threadItems = emptyList()
        threadLoading = false
        threadFailed = false
        paginatingThread = false
        app.clearThreadListener()
    }

    fun showActionSheet(event: FfiTimelineItem.Event) {
        actionSheetEvent = event
        refreshQuickReactions()
        // Power levels change; the sheet asks again each time it opens and
        // draws from the last answer meanwhile.
        loadMessagePermissions()
    }

    /// What our own member may do to messages in the open room: null until
    /// the core has answered, and the sheet then offers only what was
    /// always allowed.
    var messagePermissions by mutableStateOf<
        io.github.steeb_k.commune.core.FfiMessagePermissions?
    >(null)
        private set

    fun loadMessagePermissions() {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val answer = try {
                    app.messagePermissions(room.roomId)
                } catch (_: Exception) {
                    return@runBlocking
                }
                main.post {
                    if (openRoom?.roomId == room.roomId) messagePermissions = answer
                }
            }
        }
    }

    /// Whether the given message is one we may remove.
    fun canRemove(event: FfiTimelineItem.Event): Boolean {
        if (event.eventId == null) return false
        if (event.kind is FfiEventKind.Redacted) return false
        val permissions = messagePermissions
        return if (event.isOwn) {
            permissions?.canRedactOwn ?: true
        } else {
            permissions?.canRedactOther ?: false
        }
    }

    /// Whether the given message is a poll we may end: one that is still
    /// open, and either our own or in a room that lets us remove other
    /// people's messages — the specification's test, and the core's.
    fun canEndPoll(event: FfiTimelineItem.Event): Boolean {
        val poll = (event.kind as? FfiEventKind.Poll)?.poll ?: return false
        if (event.eventId == null || poll.isEnded) return false
        return event.isOwn || messagePermissions?.canRedactOther == true
    }

    fun endPoll(eventId: String) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.endPoll(room.roomId, eventId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not end the poll"))
                }
            }
        }
    }

    /// Who voted for each answer of the given poll of the open room, by the
    /// ID of the answer; null when the core could not say. The lists are
    /// empty while the poll's results are kept back.
    suspend fun pollVoters(eventId: String): Map<String, List<String>>? {
        val room = openRoom ?: return null
        return try {
            app.pollVoters(room.roomId, eventId).associate { it.answerId to it.userIds }
        } catch (_: Exception) {
            null
        }
    }

    /// Our own votes that are on their way, by the event ID of the poll:
    /// the answers chosen, shown as chosen before the server has counted
    /// them. An entry goes when the count catches up, when the send fails,
    /// or after a while whatever happened.
    val pendingPollVotes = androidx.compose.runtime.mutableStateMapOf<String, List<String>>()

    /// Which press on a poll an entry above belongs to, so that the end of
    /// an earlier send does not clear a later one.
    private val pollVoteTurns = HashMap<String, Int>()

    /// An answer of a poll was tapped: choose it, or take it back if it was
    /// chosen. The core's rule decides what the selections become — one
    /// answer replaces another in a single-choice poll, and a
    /// multiple-choice poll takes answers until it is full — and the whole
    /// of them is sent, since a vote replaces the one before it.
    fun pressPollAnswer(
        event: FfiTimelineItem.Event,
        poll: io.github.steeb_k.commune.core.FfiPoll,
        answerId: String,
    ) {
        val room = openRoom ?: return
        val eventId = event.eventId ?: return
        val current = pendingPollVotes[eventId]
            ?: poll.answers.filter { it.isOwnVote }.map { it.id }
        val next = io.github.steeb_k.commune.core.pollSelectionsAfterPress(
            poll,
            current,
            answerId,
        )
        if (next == null) {
            if (!poll.isEnded) {
                toast("This poll takes up to ${poll.maxSelections} answers")
            }
            return
        }

        pendingPollVotes[eventId] = next
        val turn = (pollVoteTurns[eventId] ?: 0) + 1
        pollVoteTurns[eventId] = turn
        thread {
            runBlocking {
                try {
                    app.votePoll(room.roomId, eventId, next)
                } catch (e: Exception) {
                    main.post {
                        if (pollVoteTurns[eventId] == turn) pendingPollVotes.remove(eventId)
                    }
                    toast(coreMessage(e, "Could not send the vote"))
                    return@runBlocking
                }
                // The vote is in the send queue. If the count never comes
                // back with it — the send failed later, or somebody ended
                // the poll first — the poll goes back to what the server
                // says rather than show a vote that was not counted.
                main.postDelayed({
                    if (pollVoteTurns[eventId] == turn) pendingPollVotes.remove(eventId)
                }, 15_000)
            }
        }
    }

    /// The server's count has the vote that was on its way.
    fun pollVoteSettled(eventId: String) {
        pendingPollVotes.remove(eventId)
    }

    /// Whether the page a poll is written on is open, and whether the poll
    /// written on it is being sent.
    var pollComposerOpen by mutableStateOf(false)
        private set
    var pollSending by mutableStateOf(false)
        private set

    fun openPollComposer() {
        if (openRoom == null) return
        pollComposerOpen = true
    }

    fun closePollComposer() {
        pollComposerOpen = false
    }

    /// Send the poll written on the page to the open room, or into the
    /// open thread when the page was opened from one. The page closes when
    /// the core has taken the poll, and stays, with what was written, when
    /// it has not.
    fun sendPoll(question: String, answers: List<String>, disclosed: Boolean, multiple: Boolean) {
        val room = openRoom ?: return
        val threadRoot = openThreadRoot
        if (pollSending) return
        // "Multiple" is as many as there are answers: the page asks whether
        // more than one may be chosen, not how many.
        val written = answers.count { it.isNotBlank() }
        val maxSelections = if (multiple) written.toULong() else 1uL
        pollSending = true
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.createThreadPoll(
                            room.roomId,
                            threadRoot,
                            question,
                            answers,
                            disclosed,
                            maxSelections,
                        )
                    } else {
                        app.createPoll(room.roomId, question, answers, disclosed, maxSelections)
                    }
                    main.post {
                        pollSending = false
                        pollComposerOpen = false
                    }
                } catch (e: Exception) {
                    main.post { pollSending = false }
                    toast(coreMessage(e, "Could not send the poll"))
                }
            }
        }
    }

    /// The current state of the message with the given ID, in whichever
    /// list is on screen: the sheet holds the event as it was when it was
    /// pressed, and its reactions and pin may have moved since.
    fun currentEvent(event: FfiTimelineItem.Event): FfiTimelineItem.Event {
        val list = when {
            openThreadRoot != null -> threadItems
            pinnedOpen -> pinnedItems
            else -> roomItems
        }
        return list.firstOrNull {
            it is FfiTimelineItem.Event && it.uniqueId == event.uniqueId
        } as? FfiTimelineItem.Event ?: event
    }

    fun dismissActionSheet() {
        actionSheetEvent = null
    }

    /// What the account takes on this device, once Settings has asked;
    /// `storageBusy` says what is running, for the row to show.
    var storageUsage by mutableStateOf<io.github.steeb_k.commune.core.FfiStorageUsage?>(null)
        private set
    var storageBusy by mutableStateOf<String?>(null)
        private set

    /// Measure the storage, after doing the given work if there is any.
    /// One at a time: the three buttons share the stores.
    private fun storageJob(label: String, failure: String?, work: (suspend () -> Unit)?) {
        if (storageBusy != null) return
        storageBusy = label
        thread {
            runBlocking {
                if (work != null) {
                    try {
                        work()
                    } catch (e: Exception) {
                        toast(coreMessage(e, failure ?: "Could not do that"))
                    }
                }
                val fresh = try {
                    app.storageUsage()
                } catch (_: Exception) {
                    null
                }
                main.post {
                    if (fresh != null) storageUsage = fresh
                    storageBusy = null
                }
            }
        }
    }

    fun measureStorage() = storageJob("Measuring…", null, null)

    fun clearMediaCache() =
        storageJob("Clearing…", "Could not clear the cached media") { app.clearMediaCache() }

    /// Whether the homeserver keeps a message and sends it at a chosen
    /// time; the composer offers Send Later only when it does. Asked when
    /// a room opens, false until it has answered.
    var schedulingSupported by mutableStateOf(false)
        private set

    fun loadSchedulingSupport() {
        thread {
            runBlocking {
                val supported = try {
                    app.schedulingSupported()
                } catch (_: Exception) {
                    false
                }
                main.post { schedulingSupported = supported }
            }
        }
    }

    /// Set when a message was scheduled, until the composer has emptied
    /// itself of the words that went.
    var scheduledDraftSent by mutableStateOf(false)
        private set

    fun takeScheduledDraftSent() {
        scheduledDraftSent = false
    }

    /// Whether the composer's message can be scheduled, saying why when
    /// it cannot: only a message of its own can.
    fun canSchedule(body: String): Boolean {
        if (replyingTo != null || editing != null) {
            toast("A reply or an edit cannot be scheduled")
            return false
        }
        if (body.isBlank()) {
            toast("Write the message first, then choose when to send it")
            return false
        }
        return true
    }

    /// Hand the composer's message to the homeserver to send at `sendAtMs`.
    fun scheduleMessage(body: String, sendAtMs: Long) {
        val room = openRoom ?: return
        val mentions = composerMembers
            .filter { body.contains("@" + it.displayName) || body.contains(it.userId) }
            .map { io.github.steeb_k.commune.core.FfiMention(it.userId, it.displayName) }
        val emoticons = composerEmoticons
            .filter { body.contains(":" + it.shortcode + ":") }
        setTyping(false)
        thread {
            runBlocking {
                try {
                    app.scheduleMessage(
                        room.roomId, body, mentions, emoticons, sendAtMs.toULong(),
                    )
                    main.post { scheduledDraftSent = true }
                    toast("Message scheduled")
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not schedule the message"))
                }
            }
        }
    }

    /// The messages the homeserver is holding, for the sheet that lists
    /// them: `messages` is null while they are being fetched.
    class ScheduledList(
        val messages: List<io.github.steeb_k.commune.core.FfiScheduledMessage>?,
        val failed: Boolean = false,
        val busy: Boolean = false,
    )

    var scheduledList by mutableStateOf<ScheduledList?>(null)
        private set

    fun showScheduledMessages() {
        scheduledList = ScheduledList(null)
        refreshScheduledMessages()
    }

    fun dismissScheduledMessages() {
        scheduledList = null
    }

    private fun refreshScheduledMessages() {
        thread {
            runBlocking {
                val next = try {
                    ScheduledList(app.scheduledMessages())
                } catch (_: Exception) {
                    ScheduledList(emptyList(), failed = true)
                }
                // Still wanted: the sheet may have been closed meanwhile.
                main.post { if (scheduledList != null) scheduledList = next }
            }
        }
    }

    /// Send the given scheduled message now, or drop it unsent.
    fun changeScheduledMessage(delayId: String, sendNow: Boolean) {
        val current = scheduledList ?: return
        if (current.busy) return
        scheduledList = ScheduledList(current.messages, busy = true)
        thread {
            runBlocking {
                try {
                    if (sendNow) {
                        app.sendScheduledMessageNow(delayId)
                    } else {
                        app.cancelScheduledMessage(delayId)
                    }
                } catch (e: Exception) {
                    toast(
                        coreMessage(
                            e,
                            if (sendNow) "Could not send the message"
                            else "Could not cancel the message",
                        )
                    )
                }
                refreshScheduledMessages()
            }
        }
    }

    /// The versions of an edited message, for the sheet that lists them:
    /// `versions` is null while they are being fetched.
    class EditHistory(
        val versions: List<io.github.steeb_k.commune.core.FfiEditRevision>?,
        val failed: Boolean = false,
    )

    var editHistory by mutableStateOf<EditHistory?>(null)
        private set

    /// Open the sheet with the versions of the given message. It opens at
    /// once and fills when they arrive: the homeserver may have to be
    /// asked.
    fun showEditHistory(event: FfiTimelineItem.Event) {
        val roomId = openRoom?.roomId ?: return
        val eventId = event.eventId ?: return
        val pending = EditHistory(null)
        editHistory = pending
        thread {
            runBlocking {
                val fresh = try {
                    EditHistory(app.editHistory(roomId, eventId))
                } catch (_: Exception) {
                    EditHistory(emptyList(), failed = true)
                }
                // Not if the sheet was closed, or opened for another
                // message, in the meantime.
                main.post { if (editHistory === pending) editHistory = fresh }
            }
        }
    }

    fun dismissEditHistory() {
        editHistory = null
    }

    /// The quick reactions the action sheet offers, in the core's order:
    /// the account's most used first, the defaults filling out the seven.
    /// Kept between openings so the sheet never opens on an empty row.
    var quickReactions by mutableStateOf<List<String>>(emptyList())

    /// The event the full emoji chooser is open for.
    var reactionChooserEvent by mutableStateOf<FfiTimelineItem.Event?>(null)

    fun refreshQuickReactions() {
        thread {
            runBlocking {
                val list = try {
                    app.quickReactions()
                } catch (_: Exception) {
                    return@runBlocking
                }
                main.post { quickReactions = list }
            }
        }
    }

    /// Replace the action sheet with the emoji chooser, as the GTK context
    /// menu gives way to its chooser.
    fun showReactionChooser(event: FfiTimelineItem.Event) {
        actionSheetEvent = null
        reactionChooserEvent = event
    }

    fun dismissReactionChooser() {
        reactionChooserEvent = null
    }

    fun startReply(event: FfiTimelineItem.Event) {
        editing = null
        replyingTo = event
    }

    /// What the composer is given to edit, while a message is being
    /// edited: its body with each mention written the way the composer
    /// writes one, `@Name`.
    var editText by mutableStateOf<String?>(null)
        private set

    /// The mentions the message being edited already carried, by the name
    /// `editText` gives them.
    private var editMentions: List<io.github.steeb_k.commune.core.FfiMention> = emptyList()

    fun startEdit(event: FfiTimelineItem.Event) {
        replyingTo = null
        val (text, mentions) = editSource(event)
        editText = text
        editMentions = mentions
        editing = event
    }

    /// The text to edit a message from, and the mentions found in it.
    ///
    /// A mention is a pill in the message and only its name in the plain
    /// body, with nothing to tell it from the same word typed. So the
    /// names of the message's pills are looked for in the body, in order,
    /// and each is rewritten `@Name` — what the composer's completion
    /// writes, and what `send` and `sendEdit` find a mention by. It is the
    /// GTK composer's `set_edit_source`, and as unreliable in the same
    /// place: a pill whose name also stands earlier in the text as a plain
    /// word puts the mention on that word.
    private fun editSource(
        event: FfiTimelineItem.Event,
    ): Pair<String, List<io.github.steeb_k.commune.core.FfiMention>> {
        var text = event.body
        val mentions = mutableListOf<io.github.steeb_k.commune.core.FfiMention>()
        var from = 0
        for (block in event.rich) {
            for (inline in block.inlines) {
                val pill = inline as? io.github.steeb_k.commune.core.FfiRichInline.Mention
                    ?: continue
                val user = pill.kind as? io.github.steeb_k.commune.core.FfiRichMention.User
                    ?: continue
                if (pill.name.isEmpty()) continue
                // Other clients write the ID, or its localpart, where this
                // one writes the name.
                val found = listOf(pill.name, user.userId, user.userId.removePrefix("@").substringBefore(':'))
                    .firstNotNullOfOrNull { written ->
                        text.indexOf(written, from).takeIf { it >= 0 }?.let { it to written }
                    } ?: continue
                val (at, written) = found
                val start =
                    if (at > 0 && text[at - 1] == '@' && !written.startsWith("@")) at - 1 else at
                val named = "@" + pill.name
                text = text.substring(0, start) + named + text.substring(at + written.length)
                from = start + named.length
                mentions += io.github.steeb_k.commune.core.FfiMention(user.userId, pill.name)
            }
        }
        return text to mentions
    }

    fun cancelComposerAction() {
        replyingTo = null
        editing = null
        editText = null
        editMentions = emptyList()
    }

    /// Send the composer's text: as a reply or edit when one is armed,
    /// as a plain message otherwise.
    fun sendFromComposer(body: String) {
        val reply = replyingTo
        val edit = editing
        val kept = editMentions
        cancelComposerAction()
        when {
            reply?.eventId != null -> sendReply(reply.eventId!!, body)
            edit?.eventId != null -> sendEdit(edit.eventId!!, body, kept)
            else -> send(body)
        }
    }

    private fun sendReply(inReplyTo: String, body: String) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.sendReply(room.roomId, inReplyTo, body)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the reply"))
                }
            }
        }
    }

    /// Send an edit. Its mentions are the ones still written in the text:
    /// those the message carried before, which may name somebody who is
    /// not among the room's members any more, and any the completion
    /// added since — as `send` finds them.
    private fun sendEdit(
        eventId: String,
        body: String,
        kept: List<io.github.steeb_k.commune.core.FfiMention>,
    ) {
        val room = openRoom ?: return
        val mentions = (
            kept + composerMembers.map {
                io.github.steeb_k.commune.core.FfiMention(it.userId, it.displayName)
            }
            )
            .filter { body.contains("@" + it.displayName) || body.contains(it.userId) }
            .distinctBy { it.userId }
        val emoticons = composerEmoticons
            .filter { body.contains(":" + it.shortcode + ":") }
        thread {
            runBlocking {
                try {
                    app.editMessage(room.roomId, eventId, body, mentions, emoticons)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not edit the message"))
                }
            }
        }
    }

    fun redact(eventId: String, reason: String? = null) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.redactEventBecause(room.roomId, eventId, reason)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not remove the message"))
                }
            }
        }
    }

    /// Busy/error state of the create-or-join dialogs.
    var conversationBusy by mutableStateOf(false)
        private set
    var conversationError by mutableStateOf<String?>(null)
        private set

    fun clearConversationError() {
        conversationError = null
    }

    /// Pin the event, or unpin it if it is pinned.
    fun togglePin(event: FfiTimelineItem.Event, onDone: (String?) -> Unit) {
        val eventId = event.eventId ?: return
        moderate(onDone) {
            if (event.isPinned) app.unpinEvent(it, eventId) else app.pinEvent(it, eventId)
        }
    }

    /// Enable encryption in the open room. It cannot be disabled later.
    fun enableEncryption(onDone: (String?) -> Unit) {
        moderate(onDone) { app.enableRoomEncryption(it) }
    }

    /// Lift a ban in the open room.
    fun unbanUser(userId: String, onDone: (String?) -> Unit) {
        moderate(onDone) { app.unbanUser(it, userId, null) }
    }

    /// The joined spaces holding the open room.
    fun parentSpaces(onDone: (List<FfiRoom>) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val spaces = try {
                    app.parentSpaces(room.roomId)
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { onDone(spaces) }
            }
        }
    }

    /// Put the open room inside the given space.
    fun addRoomToSpace(spaceId: String, onDone: (String?) -> Unit) {
        moderate(onDone) { app.addRoomToSpace(it, spaceId) }
    }

    /// Take the open room out of the given space.
    fun removeRoomFromSpace(spaceId: String, onDone: (String?) -> Unit) {
        moderate(onDone) { app.removeRoomFromSpace(it, spaceId) }
    }

    /// Reset the crypto identity, the password answering the homeserver.
    fun resetCrossSigning(password: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.resetCrossSigning(password)
                    null
                } catch (failure: Exception) {
                    failure.message?.removePrefix("msg=") ?: "Could not reset the crypto identity"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Change the account's password; the current one answers the
    /// homeserver's password stage.
    fun changePassword(newPassword: String, currentPassword: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.changePassword(newPassword, currentPassword)
                    null
                } catch (failure: Exception) {
                    failure.message?.removePrefix("msg=") ?: "Could not change password"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Deactivate the account, then leave the session the way a logout
    /// does: the homeserver has already forgotten it.
    fun deactivateAccount(currentPassword: String, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val gone = activeSessionId()
                val error = try {
                    app.deactivateAccount(currentPassword)
                    null
                } catch (failure: Exception) {
                    failure.message?.removePrefix("msg=") ?: "Could not deactivate account"
                }
                val next = if (error == null) remainingSession(gone) else null
                main.post {
                    onDone(error)
                    if (error == null) {
                        toast("Account successfully deactivated")
                        leftSession(next)
                    }
                }
            }
        }
    }

    /// The email addresses and phone numbers on the account.
    fun thirdPartyIds(
        onDone: (io.github.steeb_k.commune.core.FfiThirdPartyIds?, String?) -> Unit,
    ) {
        thread {
            runBlocking {
                val result = try {
                    Pair(app.thirdPartyIds(), null)
                } catch (failure: Exception) {
                    Pair(null, failure.message?.removePrefix("msg=") ?: "Could not load the addresses")
                }
                main.post { onDone(result.first, result.second) }
            }
        }
    }

    /// Remove an address from the account.
    fun deleteThirdPartyId(address: String, isEmail: Boolean, onDone: (String?) -> Unit) {
        thread {
            runBlocking {
                val error = try {
                    app.deleteThirdPartyId(address, isEmail)
                    null
                } catch (failure: Exception) {
                    failure.message?.removePrefix("msg=") ?: "Could not remove address"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Ask for the validation link of an email address; passing the
    /// previous answer resends it.
    fun requestEmailValidation(
        address: String,
        previous: io.github.steeb_k.commune.core.FfiPendingEmail?,
        onDone: (io.github.steeb_k.commune.core.FfiPendingEmail?, String?) -> Unit,
    ) {
        thread {
            runBlocking {
                val result = try {
                    Pair(app.requestEmailValidation(address, previous), null)
                } catch (failure: Exception) {
                    Pair(null, failure.message?.removePrefix("msg=") ?: "Could not send the validation email")
                }
                main.post { onDone(result.first, result.second) }
            }
        }
    }

    /// Add the validated email address, the current password answering
    /// the homeserver's password stage.
    fun addPendingEmail(
        pending: io.github.steeb_k.commune.core.FfiPendingEmail,
        currentPassword: String,
        onDone: (String?) -> Unit,
    ) {
        thread {
            runBlocking {
                val error = try {
                    app.addPendingEmail(pending, currentPassword)
                    null
                } catch (failure: Exception) {
                    failure.message?.removePrefix("msg=") ?: "Could not add the address"
                }
                main.post { onDone(error) }
            }
        }
    }

    /// Add the loaded messages of the open room to its search index, then
    /// search again — how an encrypted room's history becomes searchable.
    fun reindexRoomSearch(query: String) {
        val room = openRoom ?: return
        roomSearchBusy = true
        thread {
            runBlocking {
                try {
                    app.reindexRoomSearch(room.roomId)
                } catch (_: Exception) {
                }
                main.post {
                    if (query.isNotBlank()) searchRoom(query) else roomSearchBusy = false
                }
            }
        }
    }

    /// Open what the given Matrix link points at: a room we are in opens
    /// in place; anything else waits on the person in a dialog. Returns
    /// `false` if the string is not a Matrix link at all.
    fun openMatrixLink(uri: String): Boolean {
        val link = io.github.steeb_k.commune.core.parseMatrixLink(uri) ?: return false

        if (link is io.github.steeb_k.commune.core.FfiMatrixLink.Room) {
            val room = rooms.find { it.roomId == link.roomIdOrAlias }
            if (room != null) {
                closeSettings()
                closeImagePacks()
                closeIgnoredUsers()
                closeDevices()
                closeExplore()
                closeAccountSwitcher()
                pendingLink = null
                val eventId = link.eventId
                // A link followed out of one room into another: Back
                // returns to the room, and the thread, it was read in.
                val from = openRoom?.takeIf { it.roomId != room.roomId }
                if (from != null) {
                    roomBackStack.addLast(Place(from.roomId, openThreadRoot))
                    while (roomBackStack.size > ROOM_BACK_STACK) roomBackStack.removeFirst()
                }
                if (eventId == null) {
                    if (openRoom?.roomId != room.roomId) openRoom(room, keepBackStack = true)
                } else {
                    // A link to a message: the room it is in, at the
                    // message. The room that is already open is not opened
                    // again, which would put its timeline back at the end.
                    if (openRoom?.roomId != room.roomId) openRoom(room, keepBackStack = true)
                    jumpToEvent(eventId)
                }
                return true
            }
        }

        pendingLink = link
        return true
    }

    /// Put the pending Matrix link away.
    fun dismissLink() {
        pendingLink = null
        clearConversationError()
    }

    /// Search the user directory for the given term, as the GTK app's
    /// invite page and direct chat dialog do while one types.
    fun searchUsers(
        term: String,
        onResult: (List<io.github.steeb_k.commune.core.FfiUserSearchResult>) -> Unit,
    ) {
        thread {
            runBlocking {
                val results = try {
                    app.searchUsers(term, 10u)
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { onResult(results) }
            }
        }
    }

    /// Open (or create) the direct chat with the given user, then show it
    /// once it reaches the room list.
    fun startDirectChat(userId: String, onDone: () -> Unit) {
        conversationBusy = true
        conversationError = null
        thread {
            runBlocking {
                try {
                    val roomId = app.createDirectChat(userId.trim())
                    main.post {
                        conversationBusy = false
                        onDone()
                        openRoomWhenListed(roomId)
                    }
                } catch (failure: Exception) {
                    main.post {
                        conversationBusy = false
                        conversationError = failure.message?.removePrefix("msg=") ?: "Could not open the chat"
                    }
                }
            }
        }
    }

    /// Join the room with the given ID or alias, then show it once it
    /// reaches the room list.
    fun joinRoom(idOrAlias: String, onDone: () -> Unit) {
        conversationBusy = true
        conversationError = null
        thread {
            runBlocking {
                try {
                    val roomId = app.joinRoom(idOrAlias.trim())
                    main.post {
                        conversationBusy = false
                        onDone()
                        openRoomWhenListed(roomId)
                    }
                } catch (failure: Exception) {
                    main.post {
                        conversationBusy = false
                        conversationError = failure.message?.removePrefix("msg=") ?: "Could not join the room"
                    }
                }
            }
        }
    }

    /// Open the given room as soon as the room list carries it — freshly
    /// created rooms arrive with the next sync.
    /// Open the room with the given ID as soon as the list carries it —
    /// how a notification tap lands in its room.
    ///
    /// `account` is the user ID of the account the notification was for.
    /// When that is not the one on screen the window goes to it first, as
    /// the GTK application's does when a notification names another
    /// session, and the room opens there.
    ///
    /// `threadRoot` is the thread to open over the room: the one a
    /// notification's reply is in, or the one the application was ended
    /// in. The tap on a thread reply's notification used to open the room,
    /// where the reply is not shown and its thread stayed unread.
    fun openRoomById(roomId: String, account: String? = null, threadRoot: String? = null) {
        restoreThread = threadRoot?.let { Place(roomId, it) }
        // A notification tap outranks whatever page happens to be open:
        // the routing chain is first-match, so those have to close.
        closeSettings()
        closeImagePacks()
        closeIgnoredUsers()
        closeDevices()
        closeExplore()
        closeAccountSwitcher()
        if (!account.isNullOrEmpty()) {
            if (!sessionsRestored) {
                // The tap started the process; nobody knows the accounts
                // yet. The restore picks this up when it does.
                pendingNotification = Triple(account, roomId, threadRoot)
                return
            }
            if (account != app.sessionUserId()) {
                val target = try {
                    app.sessions().firstOrNull { it.userId == account }?.sessionId
                } catch (_: Exception) {
                    null
                }
                // An account that has since left the device has no room
                // to open; opening the same room in whoever is on screen
                // would be the wrong account's.
                if (target == null) return
                switchAccount(target)
            }
        }
        openRoomWhenListed(roomId)
    }

    private fun openRoomWhenListed(roomId: String, attempt: Int = 0) {
        val room = rooms.find { it.roomId == roomId }
        when {
            room != null -> openRoom(room)
            attempt < 20 ->
                main.postDelayed({ openRoomWhenListed(roomId, attempt + 1) }, 500)
        }
    }

    /// Move any room to a category from the sidebar's long-press menu.
    fun changeRoomCategory(roomId: String, category: FfiTargetRoomCategory) {
        thread {
            runBlocking {
                try {
                    app.changeRoomCategory(roomId, category)
                } catch (_: Exception) {
                    // The sidebar reflects what actually happened.
                }
            }
        }
    }

    fun acceptInvite(onFailed: () -> Unit = {}) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                try {
                    app.changeRoomCategory(room.roomId, FfiTargetRoomCategory.NORMAL)
                } catch (e: Exception) {
                    // The sidebar reflects what actually happened; the
                    // invitation page is told, so it can offer Accept again.
                    toast(coreMessage(e, "Could not accept the invitation"))
                    main.post { onFailed() }
                }
            }
        }
    }

    fun declineInvite() {
        val room = openRoom ?: return
        main.post { closeRoom() }
        thread {
            runBlocking {
                try {
                    app.changeRoomCategory(room.roomId, FfiTargetRoomCategory.LEFT)
                } catch (_: Exception) {
                    // The sidebar reflects what actually happened.
                }
            }
        }
    }

    // Room actions that are not tied to the open room: the room list's
    // long-press menu, Room Details, the invite page and the member
    // profile all reach these.

    /// Leave the given room, or space, closing whichever view shows it.
    fun leaveRoom(roomId: String) {
        if (openRoom?.roomId == roomId) closeRoom()
        if (openSpace?.roomId == roomId) spaceBack()
        thread {
            runBlocking {
                try {
                    app.changeRoomCategory(roomId, FfiTargetRoomCategory.LEFT)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not leave the room"))
                }
            }
        }
    }

    /// Mark the given room as unread; reading it takes the mark off.
    fun markUnread(roomId: String) {
        thread { runBlocking { try { app.markRoomUnread(roomId) } catch (_: Exception) {} } }
    }

    /// Put a matrix.to link to the given room on the clipboard.
    fun copyRoomLink(roomId: String) {
        thread {
            runBlocking {
                try {
                    val link = app.roomPermalink(roomId)
                    main.post { copyText("Room link", link, "Room link copied to clipboard") }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not build the link"))
                }
            }
        }
    }

    /// Put the given text on the clipboard and say so.
    fun copyText(label: String, text: String, notice: String) {
        appContext.getSystemService(android.content.ClipboardManager::class.java)
            .setPrimaryClip(android.content.ClipData.newPlainText(label, text))
        toast(notice)
    }

    /// Hand a link to the given room to the system share sheet.
    fun shareRoomLink(roomId: String) {
        thread {
            runBlocking {
                try {
                    val link = app.roomPermalink(roomId)
                    main.post {
                        val send = android.content.Intent(android.content.Intent.ACTION_SEND)
                            .setType("text/plain")
                            .putExtra(android.content.Intent.EXTRA_TEXT, link)
                        appContext.startActivity(
                            android.content.Intent.createChooser(send, null)
                                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
                        )
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not build the link"))
                }
            }
        }
    }

    /// Report the given room to the homeserver's administrator.
    fun reportRoom(roomId: String, reason: String) {
        thread {
            runBlocking {
                try {
                    app.reportRoom(roomId, reason)
                    toast("Room reported")
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not report the room"))
                }
            }
        }
    }

    /// Report the given user to the homeserver's administrator.
    fun reportUser(userId: String, reason: String) {
        thread {
            runBlocking {
                try {
                    app.reportUser(userId, reason)
                    toast("User reported")
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not report the user"))
                }
            }
        }
    }

    /// Set the notification mode of a room that need not be the open one.
    fun setNotificationModeOf(roomId: String, mode: FfiRoomNotificationMode) {
        if (openRoom?.roomId == roomId) roomNotifMode = mode
        thread {
            runBlocking {
                try {
                    app.setRoomNotificationMode(roomId, mode)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not change the notifications"))
                }
            }
        }
    }

    /// Open the given room's details straight from the room list. Back
    /// from them lands in the room, which is where they belong to.
    fun openRoomDetailsOf(room: FfiRoom) {
        openRoom(room)
        roomDetailsOpen = true
    }

    /// Decline the open invite and ignore whoever sent it, which also
    /// hides every other invite of theirs.
    fun declineInviteAndIgnore(inviterId: String) {
        declineInvite()
        ignoreUser(inviterId)
    }

    fun toggleReaction(eventId: String, key: String) {
        val room = openRoom ?: return
        // A reply in a thread is not in the room's own timeline, and the
        // SDK reacts through a timeline that holds the event.
        // The pinned list is neither: the facade finds the timeline that
        // holds the event among the ones that are open, its own included.
        val threadRoot = openThreadRoot.takeIf { !pinnedOpen }
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.toggleThreadReaction(room.roomId, threadRoot, eventId, key)
                    } else {
                        app.toggleReaction(room.roomId, eventId, key)
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the reaction"))
                }
            }
        }
    }

    fun sendAttachmentFromUri(uri: android.net.Uri) {
        queueAttachmentsFromUris(listOf(uri))
    }

    /// Copy the picked files under the cache and queue them for the open
    /// room: the first is previewed, the rest wait behind it, each to be
    /// its own message in the order picked — the GTK toolbar's batch.
    fun queueAttachmentsFromUris(uris: List<android.net.Uri>) {
        if (openRoom == null) return
        val resolver = appContext.contentResolver
        // Where the files were picked for: the room, or the thread whose
        // page the picker was opened from.
        val threadRoot = openThreadRoot

        thread {
            val picked = mutableListOf<PendingAttachment>()
            for (uri in uris) {
                try {
                    val mime = resolver.getType(uri) ?: "application/octet-stream"
                    var name = "attachment"
                    resolver.query(uri, null, null, null, null)?.use { cursor ->
                        val index =
                            cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                        if (index >= 0 && cursor.moveToFirst()) {
                            name = cursor.getString(index) ?: name
                        }
                    }

                    val dir = java.io.File(appContext.cacheDir, "outgoing")
                    dir.mkdirs()
                    // Two picks with one name must not overwrite each other
                    // while both wait in the queue.
                    var file = java.io.File(dir, name)
                    var attempt = 1
                    while (file.exists() || picked.any { it.path == file.absolutePath } ||
                        file.isDirectory
                    ) {
                        file = java.io.File(dir, "${attempt++}-$name")
                    }
                    resolver.openInputStream(uri)?.use { input ->
                        file.outputStream().use { output -> input.copyTo(output) }
                    } ?: continue

                    picked += PendingAttachment(
                        path = file.absolutePath,
                        name = name,
                        mime = mime,
                        size = file.length(),
                    )
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not read the file"))
                }
            }

            // Show the preview first; sending is its confirm.
            main.post {
                if (openThreadRoot == threadRoot) {
                    pendingAttachments = pendingAttachments + picked
                } else {
                    // The page they were picked on was left while they
                    // were being copied; its attachment dialog went with it.
                    picked.forEach { java.io.File(it.path).delete() }
                }
            }
        }
    }

    /// What another app shared into this one: files, text, or both.
    data class ShareContent(
        val uris: List<android.net.Uri>,
        val text: String?,
    )

    /// A share waiting for its room.
    var pendingShare by mutableStateOf<ShareContent?>(null)
        private set

    /// The room the share sheet named, while the room list has yet to
    /// carry it — a cold start takes a moment to list the rooms.
    private var pendingShareTarget by mutableStateOf<String?>(null)

    /// Whether the share needs a room picked here: nothing was chosen on
    /// the share sheet. A room being open says nothing about where the
    /// share was meant to go, as every other messenger has it.
    val sharePickerNeeded: Boolean
        get() = pendingShare != null && pendingShareTarget == null

    /// Text handed to the room's composer by a share, until it takes it.
    var pendingComposerText by mutableStateOf<String?>(null)
        private set

    fun takeComposerText() {
        pendingComposerText = null
    }

    /// Take what another app shared: into the room the share sheet named
    /// with `targetRoomId`, or into the room picked next.
    fun receiveShare(uris: List<android.net.Uri>, text: String?, targetRoomId: String?) {
        val content = ShareContent(uris, text?.takeIf { it.isNotBlank() })
        if (content.uris.isEmpty() && content.text == null) return
        pendingShare = content
        pendingShareTarget = null
        if (targetRoomId != null) shareWhenListed(targetRoomId)
    }

    private fun shareWhenListed(roomId: String, attempt: Int = 0) {
        if (pendingShare == null) return
        when {
            rooms.any { it.roomId == roomId } -> {
                pendingShareTarget = null
                shareTo(roomId)
            }
            attempt < 20 -> {
                pendingShareTarget = roomId
                main.postDelayed({ shareWhenListed(roomId, attempt + 1) }, 500)
            }
            // The room never came — another account's, or left since the
            // shortcut was made: the picker takes over.
            else -> pendingShareTarget = null
        }
    }

    /// The room the share goes to: files queue for it as picked
    /// attachments do, text goes into its composer to be finished there.
    fun shareTo(roomId: String) {
        val share = pendingShare ?: return
        val room = rooms.find { it.roomId == roomId } ?: return
        pendingShare = null
        pendingShareTarget = null
        // Whatever page covers the room has to go: the routing chain is
        // first-match, and the composer has to be in front.
        closeSettings()
        closeImagePacks()
        closeIgnoredUsers()
        closeDevices()
        closeExplore()
        closeAccountSwitcher()
        // The viewer too, when the share came from its own Share button:
        // it stayed over the room, and over the attachment dialog.
        closeViewer()
        closeRoom()
        openRoom(room)
        if (share.uris.isNotEmpty()) queueAttachmentsFromUris(share.uris)
        pendingComposerText = share.text
    }

    fun cancelShare() {
        pendingShare = null
        pendingShareTarget = null
    }

    /// Send the composer's text as a reply in the open thread, with the
    /// mentions and emoticons written in it, as `send` finds them.
    fun sendInThread(body: String) {
        val room = openRoom ?: return
        val root = openThreadRoot ?: return
        val mentions = composerMembers
            .filter { body.contains("@" + it.displayName) || body.contains(it.userId) }
            .map { io.github.steeb_k.commune.core.FfiMention(it.userId, it.displayName) }
        val emoticons = composerEmoticons
            .filter { body.contains(":" + it.shortcode + ":") }
        setTyping(false)
        thread {
            runBlocking {
                try {
                    app.sendThreadMessage(room.roomId, root, body, mentions, emoticons)
                } catch (_: Exception) {
                    // The next update reflects reality either way.
                }
            }
        }
    }

    private var wasTyping = false

    /// Tell the room whether we are typing; only state changes go out.
    fun setTyping(typing: Boolean) {
        val room = openRoom ?: return
        if (typing == wasTyping) return
        wasTyping = typing
        app.sendTyping(room.roomId, typing)
    }

    /// The stages of the one verification flow shown at a time.
    var verificationFlowId by mutableStateOf<String?>(null)
        private set
    var verificationUser by mutableStateOf<String?>(null)
        private set
    var verificationEmojis by mutableStateOf<List<FfiSasEmoji>>(emptyList())
        private set
    var verificationDone by mutableStateOf(false)
        private set
    var verificationOutgoing by mutableStateOf(false)
        private set

    /// Whether we accepted the request and wait for the other side to
    /// pick a method — when our QR code is worth showing.
    var verificationAccepted by mutableStateOf(false)
        private set

    /// Start following verification requests; harmless to call again.
    fun watchVerifications() {
        app.setVerificationListener(object : VerificationListener {
            override fun onRequest(flowId: String, userId: String) {
                main.post {
                    verificationFlowId = flowId
                    verificationUser = userId
                    verificationEmojis = emptyList()
                    verificationDone = false
                    verificationOutgoing = false
                    verificationAccepted = false
                    verificationScanned = false
                    // The sheet is already showing when the app is on
                    // screen; when it is not, this is the only sign the
                    // request arrived, the way the desktop posts one.
                    if (!uiVisible) {
                        VerificationNotification.show(appContext, userId)
                    }
                }
            }

            override fun onEmojis(flowId: String, emojis: List<FfiSasEmoji>) {
                main.post {
                    if (verificationFlowId == flowId) verificationEmojis = emojis
                }
            }

            override fun onDone(flowId: String) {
                main.post {
                    if (verificationFlowId == flowId) {
                        verificationDone = true
                        VerificationNotification.dismiss(appContext)
                    }
                }
            }

            override fun onCancelled(flowId: String, reason: String) {
                main.post {
                    if (verificationFlowId == flowId) dismissVerification()
                }
            }
        })
    }

    /// Ask the account's other (verified) sessions to verify this one.
    fun requestUserVerification(userId: String) {
        thread {
            runBlocking {
                try {
                    val flowId = app.requestUserVerification(userId)
                    main.post {
                        verificationFlowId = flowId
                        verificationUser = userId
                        verificationEmojis = emptyList()
                        verificationDone = false
                        verificationOutgoing = true
                        verificationAccepted = false
                        verificationScanned = false
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not request verification"))
                }
            }
        }
    }

    fun requestVerification() {
        thread {
            runBlocking {
                try {
                    val flowId = app.requestVerification()
                    main.post {
                        verificationFlowId = flowId
                        verificationUser = null
                        verificationEmojis = emptyList()
                        verificationDone = false
                        verificationOutgoing = true
                        verificationAccepted = false
                        verificationScanned = false
                    }
                } catch (_: Exception) {
                    // Nothing to wait for.
                }
            }
        }
    }

    /// Whether the other session's QR code was scanned and taken: what is
    /// left is for that session to confirm it.
    var verificationScanned by mutableStateOf(false)
        private set

    /// Feed the scanned QR payload into the pending verification.
    fun submitScannedQr(data: ByteArray) {
        val flowId = verificationFlowId ?: return
        thread {
            runBlocking {
                try {
                    app.scanQr(flowId, data)
                    main.post { if (verificationFlowId == flowId) verificationScanned = true }
                } catch (e: Exception) {
                    // A code that is not a verification's, or not this
                    // one's: the request is still there to try again.
                    toast(coreMessage(e, "That QR code could not be used"))
                }
            }
        }
    }

    /// Start the emoji comparison, once the request was accepted by both.
    fun compareEmoji() {
        val flowId = verificationFlowId ?: return
        thread {
            runBlocking {
                try {
                    app.startSasVerification(flowId)
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not start the emoji comparison"))
                }
            }
        }
    }

    fun acceptVerification() {
        val flowId = verificationFlowId ?: return
        verificationAccepted = true
        thread { runBlocking { app.acceptVerification(flowId) } }
    }

    fun confirmVerification() {
        val flowId = verificationFlowId ?: return
        thread { runBlocking { app.confirmVerification(flowId) } }
    }

    fun cancelVerification() {
        val flowId = verificationFlowId ?: return
        dismissVerification()
        thread { runBlocking { app.cancelVerification(flowId) } }
    }

    fun dismissVerification() {
        verificationFlowId = null
        verificationUser = null
        verificationEmojis = emptyList()
        verificationDone = false
        verificationOutgoing = false
        verificationAccepted = false
        verificationScanned = false
        VerificationNotification.dismiss(appContext)
    }

    var recoveryState by mutableStateOf(FfiRecoveryState.UNKNOWN)
        private set
    var recoveryKey by mutableStateOf<String?>(null)
        private set
    var recoveryBusy by mutableStateOf(false)
        private set
    var recoveryError by mutableStateOf<String?>(null)
        private set

    fun refreshRecoveryState() {
        thread {
            runBlocking {
                val state = app.recoveryState()
                main.post { recoveryState = state }
            }
        }
    }

    fun enableRecovery() {
        recoveryBusy = true
        recoveryError = null
        thread {
            runBlocking {
                try {
                    val key = app.enableRecovery()
                    main.post {
                        recoveryBusy = false
                        recoveryJustEnabled = true
                        recoveryKey = key
                    }
                } catch (failure: Exception) {
                    main.post {
                        recoveryBusy = false
                        recoveryError = failure.message?.removePrefix("msg=")
                            ?: "Could not set up recovery"
                    }
                }
                main.post { refreshRecoveryState() }
            }
        }
    }

    fun recover(key: String) {
        recoveryBusy = true
        recoveryError = null
        thread {
            runBlocking {
                try {
                    app.recover(key)
                    main.post { recoveryBusy = false }
                } catch (failure: Exception) {
                    main.post {
                        recoveryBusy = false
                        recoveryError = failure.message?.removePrefix("msg=")
                            ?: "Could not recover"
                    }
                }
                // The SDK settles its recovery state a moment after the
                // secrets arrive; look again until it does.
                for (delay in listOf(0L, 2000L, 5000L)) {
                    main.postDelayed({ refreshRecoveryState() }, delay)
                }
            }
        }
    }

    /// The key has been saved. Recovery is set up from here on, so the
    /// setup page is asked again whether it still has anything to say —
    /// it used to be left believing what it believed before the key
    /// existed, and came straight back offering to make another one.
    fun dismissRecoveryKey() {
        recoveryKey = null
        if (setupNeeded) {
            val verified = securityState?.verification ==
                io.github.steeb_k.commune.core.FfiVerificationState.VERIFIED
            if (verified && recoveryJustEnabled) setupNeeded = false
            checkSessionSetup()
        }
    }

    /// Put the recovery key on the clipboard, marked sensitive so the
    /// system's clipboard preview does not print it across the screen.
    fun copyRecoveryKey(key: String) {
        val clipboard = appContext.getSystemService(android.content.ClipboardManager::class.java)
        val clip = android.content.ClipData.newPlainText("Recovery key", key)
        clip.description.extras = android.os.PersistableBundle().apply {
            putBoolean("android.content.extra.IS_SENSITIVE", true)
        }
        clipboard.setPrimaryClip(clip)
        // Android 13 and later show their own confirmation for a copy;
        // earlier versions show nothing, and nothing is what the button
        // used to appear to do.
        if (android.os.Build.VERSION.SDK_INT < 33) toast("Recovery key copied")
    }

    /// Where Account Settings is scrolled to, kept while a page opened
    /// from it is in front; a fresh visit starts at the top.
    var settingsScroll by mutableStateOf(androidx.compose.foundation.ScrollState(0))
        private set

    /// Where the room list is scrolled to. Kept here because the list is
    /// not composed while a room is open; a different account's list
    /// starts at its top.
    var sidebarList by mutableStateOf(androidx.compose.foundation.lazy.LazyListState())
        private set

    /// Whether Account Settings was opened from the Settings page, which
    /// is then where Back from it goes.
    private var settingsFromApp = false

    /// Account Settings, for the selected account.
    fun openSettings(fromAppSettings: Boolean = false) {
        settingsScroll = androidx.compose.foundation.ScrollState(0)
        settings = app.sessionSettings()
        settingsOpen = true
        settingsFromApp = fromAppSettings
        refreshInviteBlocking()
        refreshRecoveryState()
        refreshSecurityState()
    }

    fun closeSettings() {
        settingsOpen = false
        settingsFromApp = false
    }

    /// What Back does on Account Settings: to the Settings page when that
    /// is where it was opened from, and to the room list otherwise. It
    /// used to be the room list either way, which from Settings is two
    /// pages back for one press.
    fun settingsBack() {
        val toApp = settingsFromApp
        closeSettings()
        if (toApp) openAppSettings()
    }

    /// Read the encryption state again without deciding anything about
    /// the setup page: Account Settings shows it and must not be replaced
    /// by that page for having looked.
    private fun refreshSecurityState() {
        thread {
            runBlocking {
                val security = try {
                    app.securityState()
                } catch (_: Exception) {
                    return@runBlocking
                }
                main.post { securityState = security }
            }
        }
    }

    // The application's own settings — the ones that belong to the device
    // and not to an account (doc/android-settings.md) — and the
    // notification delivery page that hangs off them.
    var appSettingsOpen by mutableStateOf(false)
        private set
    var pushSettingsOpen by mutableStateOf(false)
        private set

    fun openAppSettings() {
        appSettingsOpen = true
    }

    fun closeAppSettings() {
        appSettingsOpen = false
        pushSettingsOpen = false
    }

    /// Open the delivery page from Settings. Opening it changes nothing:
    /// it used to tear the current delivery down first, which left the
    /// page with no way out except choosing again.
    fun openPushSettings() {
        pushError = null
        pushSettingsOpen = true
    }

    fun closePushSettings() {
        pushSettingsOpen = false
    }

    /// "Decide Later" on the first-run notifications page. The mode stays
    /// unset, which runs the background sync; Settings is where it is
    /// chosen for good.
    fun deferPushOnboarding() {
        AppPrefs.changePushOnboardingDeferred(appContext, true)
    }

    /// Choose background sync from the delivery page, whatever was chosen
    /// before: leaving UnifiedPush removes the pusher and starts the sync
    /// again first, as `reopenPushOnboarding` did on the way in.
    fun useBackgroundSync() {
        val endpoint = PushManager.endpoint(appContext)
        if (pushMode == PushManager.MODE_UNIFIEDPUSH) {
            if (endpoint != null) {
                thread { PushManager.removePushers(app, endpoint) }
            }
            PushManager.disconnect(appContext)
            SyncService.start(appContext)
        }
        chooseBackgroundSync()
    }

    /// Set by the activity: asks for the notification permission if it
    /// has not been granted. Called when a delivery method is chosen,
    /// which is the moment the question means something.
    var ensureNotificationPermission: (() -> Unit)? = null

    /// Open the viewer on a file that is already on the device.
    fun openViewer(path: String, isVideo: Boolean = false, title: String = "") {
        showViewer(
            listOf(
                ViewerPage(path, title = title, isVideo = isVideo) { MediaLoad.Ready(path) }
            ),
            0,
        )
    }

    /// Open a picture of the timeline, with the timeline's other pictures
    /// a swipe away on either side, in the order the list shows them.
    ///
    /// It opens at once, on the small picture the bubble was already
    /// showing, and each page fetches its own file once it comes on
    /// screen. It used to be handed the path of a file already fetched,
    /// which is why a picture could not be opened until all of it was
    /// there.
    fun openTimelineImage(items: List<FfiTimelineItem>, event: FfiTimelineItem.Event) {
        val roomId = openRoom?.roomId ?: return
        val pages = items
            .filterIsInstance<FfiTimelineItem.Event>()
            // A sticker is drawn like a picture and is not one of the
            // room's pictures: it made "1 of 5" of a room with two.
            .filter {
                val media = it.kind as? FfiEventKind.Media
                media?.kind == FfiMediaKind.IMAGE && !media.isSticker
            }
            .map { timelinePage(roomId, it) }
        val index = pages.indexOfFirst { it.key == event.uniqueId }
        if (index >= 0) {
            showViewer(pages, index)
        } else {
            // A bubble drawn outside a list of its own: the picture alone.
            showViewer(listOf(timelinePage(roomId, event)), 0)
        }
    }

    /// Fetch the file of a message some list shows, streamed to the cache.
    ///
    /// By its unique ID first, which the core takes back to the timeline
    /// that drew it — the room's, a thread's, the pinned messages' or the
    /// one focused on a message — and where an encrypted file comes with
    /// its keys at no cost. That timeline can be gone by the time the file
    /// is asked for: a viewer outlives the list it was opened from. The
    /// message is then fetched by its event ID, from the event cache or
    /// the homeserver.
    private suspend fun fetchEventMedia(
        roomId: String,
        event: FfiTimelineItem.Event,
        listener: io.github.steeb_k.commune.core.MediaProgressListener?,
    ): io.github.steeb_k.commune.core.FfiMediaFetch {
        val fetched = app.fetchTimelineMediaStreamed(roomId, event.uniqueId, listener)
        val eventId = event.eventId
        return if (fetched is io.github.steeb_k.commune.core.FfiMediaFetch.Gone && eventId != null) {
            app.fetchHistoryMediaStreamed(roomId, eventId, listener)
        } else {
            fetched
        }
    }

    /// The viewer page of one media event of the timeline.
    private fun timelinePage(roomId: String, event: FfiTimelineItem.Event): ViewerPage {
        val media = event.kind as? FfiEventKind.Media
        val uniqueId = event.uniqueId
        return ViewerPage(
            key = uniqueId,
            title = mediaFileName(event),
            subtitle = viewerSubtitle(
                event.senderDisplayName ?: event.sender,
                event.timestamp.toLong(),
            ),
            mime = media?.mimeType,
            size = media?.size?.toLong(),
            isVideo = media?.kind == FfiMediaKind.VIDEO || media?.kind == FfiMediaKind.AUDIO,
            eventId = event.eventId,
            timestamp = event.timestamp.toLong(),
            preview = {
                try {
                    app.getTimelineMediaPreview(roomId, uniqueId, 720u)
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (_: Exception) {
                    null
                }
            },
        ) {
            mediaLoad {
                fetchEventMedia(roomId, event, viewerProgressListener(uniqueId))
            }
        }
    }

    /// Open a picture of the media history, with the grid's other pictures
    /// a swipe away on either side, in the order the grid shows them.
    fun openHistoryImage(eventId: String) {
        val roomId = openRoom?.roomId ?: return
        val pages = historyEvents
            .filter { it.kind == FfiHistoryKind.MEDIA && !it.isVideo }
            .map { historyPage(roomId, it) }
        val index = pages.indexOfFirst { it.key == eventId }
        if (index >= 0) showViewer(pages, index)
    }

    /// Open a video or an audio of the media history to play, fetching it
    /// with the viewer already up.
    fun openHistoryPlayer(event: FfiHistoryEvent) {
        val roomId = openRoom?.roomId ?: return
        showViewer(listOf(historyPage(roomId, event, isVideo = true)), 0)
    }

    /// The viewer page of one event of the media history.
    private fun historyPage(
        roomId: String,
        event: FfiHistoryEvent,
        isVideo: Boolean = event.isVideo,
    ): ViewerPage {
        val eventId = event.eventId
        return ViewerPage(
            key = eventId,
            title = event.body,
            // The history names its senders by ID alone; the room's
            // members say what they are called, so that the viewer reads
            // the same from the grid as from the timeline.
            subtitle = viewerSubtitle(
                composerMembers.firstOrNull { it.userId == event.sender }
                    ?.displayName?.takeIf { it.isNotBlank() }
                    ?: event.sender,
                event.timestamp.toLong(),
            ),
            mime = event.mimeType,
            size = event.size?.toLong(),
            isVideo = isVideo,
            eventId = eventId,
            timestamp = event.timestamp.toLong(),
            preview = {
                historyThumbnails[eventId] ?: try {
                    app.getHistoryMediaPreview(roomId, eventId, 360u)
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (_: Exception) {
                    null
                }
            },
        ) {
            mediaLoad {
                app.fetchHistoryMediaStreamed(roomId, eventId, viewerProgressListener(eventId))
            }
        }
    }

    /// What the core tells how far the fetch of the viewer page `key` has
    /// got. It calls from a thread of its own, about a hundred times for a
    /// file of any size; a call that arrives after the page's fetch was
    /// stopped is dropped.
    ///
    /// The first call says where the fetch begins, which is not zero when
    /// the core goes on from what an earlier fetch of the same file left
    /// on the device (doc/media-saving.md, "Resuming a download").
    private fun viewerProgressListener(
        key: String,
    ) = object : io.github.steeb_k.commune.core.MediaProgressListener {
        private val generation = viewerGeneration

        @Volatile
        private var begin: Long? = null

        override fun onProgress(received: ULong, total: ULong?) {
            val start = begin ?: received.toLong().also { begin = it }
            // A file that was already whole on the device begins at its
            // end, and resumed nothing anybody would wait for.
            val resumedFrom = if (total != null && start >= total.toLong()) 0 else start
            main.post {
                if (generation == viewerGeneration && viewerLoads[key] == MediaLoad.Loading) {
                    viewerProgress[key] =
                        MediaProgress(received.toLong(), total?.toLong(), resumedFrom)
                }
            }
        }
    }

    /// Who sent a viewer page and when, as its bar says it.
    private fun viewerSubtitle(sender: String, timestamp: Long): String {
        val name = if (sender.startsWith("@")) {
            sender.removePrefix("@").substringBefore(':')
        } else {
            sender
        }
        val time = io.github.steeb_k.commune.ui.Clock.dated("MMM d, yyyy", timestamp)
        return "$name · $time"
    }

    /// One checked fetch of the core, as the viewer reads it.
    private suspend fun mediaLoad(
        fetch: suspend () -> io.github.steeb_k.commune.core.FfiMediaFetch,
    ): MediaLoad = try {
        when (val fetched = fetch()) {
            is io.github.steeb_k.commune.core.FfiMediaFetch.Fetched ->
                MediaLoad.Ready(fetched.path)
            is io.github.steeb_k.commune.core.FfiMediaFetch.Gone ->
                MediaLoad.Failed(gone = true)
            is io.github.steeb_k.commune.core.FfiMediaFetch.Unreachable ->
                MediaLoad.Failed(gone = false)
        }
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (_: Exception) {
        MediaLoad.Failed(gone = false)
    }

    // The fetches behind the viewer's pages. They belong to the viewer and
    // not to the page that asked: a page that scrolls out of the pager and
    // back, or a screen rebuilt underneath, finds the fetch it started
    // rather than starting another, and closing the viewer stops every one
    // of them — the core's checked fetch ends when its call is cancelled —
    // so nothing arrives for a viewer that is no longer there.
    private val viewerScope = kotlinx.coroutines.CoroutineScope(
        kotlinx.coroutines.SupervisorJob() + kotlinx.coroutines.Dispatchers.IO
    )
    private val viewerJobs = HashMap<String, kotlinx.coroutines.Job>()
    /// Counts the viewers there have been, so that a fetch that ends
    /// after its viewer closed is not taken for one of the next viewer's.
    private var viewerGeneration = 0

    private fun showViewer(pages: List<ViewerPage>, index: Int) {
        stopViewerLoads()
        viewerPages = pages
        viewerIndex = index
        viewerOpen = true
    }

    private fun stopViewerLoads() {
        viewerGeneration += 1
        viewerJobs.values.forEach { it.cancel() }
        viewerJobs.clear()
        viewerLoads.clear()
        viewerProgress.clear()
    }

    /// Fetch the file of a viewer page, unless it is being fetched or is
    /// already there. A page that failed stays failed until `retry` asks.
    /// Main thread only.
    fun loadViewerPage(page: ViewerPage, retry: Boolean = false) {
        if (!viewerOpen) return
        if (viewerJobs[page.key]?.isActive == true) return
        when (val current = viewerLoads[page.key]) {
            is MediaLoad.Ready -> if (java.io.File(current.path).exists()) return
            is MediaLoad.Failed -> if (!retry) return
            else -> {}
        }
        viewerLoads[page.key] = MediaLoad.Loading
        viewerProgress.remove(page.key)
        val generation = viewerGeneration
        viewerJobs[page.key] = viewerScope.launch {
            val result = page.load()
            main.post {
                if (generation == viewerGeneration) {
                    viewerLoads[page.key] = result
                    viewerProgress.remove(page.key)
                }
            }
        }
    }

    /// Save the file of a viewer page to the save folder.
    fun saveViewerPage(page: ViewerPage, path: String) = saveOnce(page.eventId) {
        thread {
            val saved = mediaSaver.save(
                path,
                page.title,
                page.mime ?: MediaFiles.mimeOf(page.title),
                page.eventId,
                page.timestamp,
            )
            toast(
                if (saved) "Saved to ${mediaSaver.folderLabel}" else "Could not save the file"
            )
        }
    }

    // A file of the timeline, opened in whatever the system has for it.

    /// The files being fetched to be opened, by unique ID: what a file
    /// bubble shows a spinner for, and what keeps a second tap from
    /// starting a second fetch.
    val openingFiles = mutableStateMapOf<String, Boolean>()

    /// Fetch the file of the given timeline event into the cache and hand
    /// it to the system to open. Main thread only.
    fun openTimelineFile(event: FfiTimelineItem.Event) {
        val roomId = openRoom?.roomId ?: return
        val uniqueId = event.uniqueId
        if (openingFiles.containsKey(uniqueId)) return
        openingFiles[uniqueId] = true
        val mime = (event.kind as? FfiEventKind.Media)?.mimeType
        viewerScope.launch {
            // Streamed to the cache rather than held in memory first; the
            // bubble shows a spinner, so nobody is told how far it has got.
            val load = mediaLoad { fetchEventMedia(roomId, event, null) }
            val problem = when (load) {
                is MediaLoad.Ready -> MediaFiles.view(appContext, load.path, mediaFileName(event), mime)
                is MediaLoad.Failed ->
                    if (load.gone) {
                        "This file is no longer available"
                    } else {
                        "Could not download the file"
                    }
                MediaLoad.Loading -> null
            }
            main.post { openingFiles.remove(uniqueId) }
            problem?.let { toast(it) }
        }
    }

    /// Fetch the media behind the given timeline item, then open it as
    /// video or audio playback.
    // The account's own image packs, and their editing.
    var imagePacksOpen by mutableStateOf(false)
        private set
    var ownedPacks by mutableStateOf<List<io.github.steeb_k.commune.core.FfiOwnedPack>>(
        emptyList()
    )
        private set
    var packsError by mutableStateOf<String?>(null)
        private set

    /// Set by the activity: opens the image picker for a pack image.
    var pickImagePackFile: (() -> Unit)? = null

    /// The picked file waiting for the shortcode that names it.
    var pendingPackImage by mutableStateOf<PendingPackImage?>(null)
        private set

    data class PendingPackImage(
        val stateKey: String,
        val path: String,
        val mime: String,
        val name: String,
    )

    private var packTarget: String? = null

    fun openImagePacks() {
        imagePacksOpen = true
        loadOwnedPacks()
    }

    fun closeImagePacks() {
        imagePacksOpen = false
        packsError = null
    }

    fun loadOwnedPacks() {
        thread {
            runBlocking {
                val packs = try {
                    app.myImagePacks()
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { ownedPacks = packs }
            }
        }
    }

    /// Reload after an edit: the state event we just sent reaches the
    /// local store through sync, a moment after the send returns.
    private fun reloadPacksSoon() {
        loadOwnedPacks()
        for (delay in listOf(1500L, 4000L)) {
            main.postDelayed({ if (imagePacksOpen) loadOwnedPacks() }, delay)
        }
    }

    fun createImagePack(name: String) {
        thread {
            runBlocking {
                val error = try {
                    app.createImagePack(name)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not create the pack")
                }
                main.post {
                    packsError = error
                    reloadPacksSoon()
                }
            }
        }
    }

    fun renameImagePack(stateKey: String, name: String) {
        thread {
            runBlocking {
                val error = try {
                    app.renameImagePack(stateKey, name)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not rename the pack")
                }
                main.post {
                    packsError = error
                    reloadPacksSoon()
                }
            }
        }
    }

    fun deleteImagePack(stateKey: String) {
        thread {
            runBlocking {
                val error = try {
                    app.deleteImagePack(stateKey)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not delete the pack")
                }
                main.post {
                    packsError = error
                    reloadPacksSoon()
                }
            }
        }
    }

    fun removePackImage(stateKey: String, shortcode: String) {
        thread {
            runBlocking {
                val error = try {
                    app.removePackImage(stateKey, shortcode)
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not remove the image")
                }
                main.post {
                    packsError = error
                    reloadPacksSoon()
                }
            }
        }
    }

    /// Pick a picture for the given pack; the shortcode is asked for
    /// once the file is in hand.
    fun pickPackImage(stateKey: String) {
        packTarget = stateKey
        pickImagePackFile?.invoke()
    }

    fun packImagePicked(uri: android.net.Uri) {
        val stateKey = packTarget ?: return
        val resolver = appContext.contentResolver
        val mime = resolver.getType(uri) ?: "image/png"
        thread {
            try {
                var name = "image"
                resolver.query(uri, null, null, null, null)?.use { cursor ->
                    val index =
                        cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                    if (index >= 0 && cursor.moveToFirst()) {
                        name = cursor.getString(index) ?: name
                    }
                }
                val dir = java.io.File(appContext.cacheDir, "outgoing")
                dir.mkdirs()
                val file = java.io.File(dir, "pack-image")
                resolver.openInputStream(uri)?.use { input ->
                    file.outputStream().use { output -> input.copyTo(output) }
                } ?: return@thread
                main.post {
                    pendingPackImage = PendingPackImage(
                        stateKey = stateKey,
                        path = file.absolutePath,
                        mime = mime,
                        name = name.substringBeforeLast('.'),
                    )
                }
            } catch (e: Exception) {
                toast(coreMessage(e, "Could not read the file"))
            }
        }
    }

    fun confirmPackImage(shortcode: String) {
        val pending = pendingPackImage ?: return
        pendingPackImage = null
        thread {
            runBlocking {
                val error = try {
                    app.addPackImage(
                        pending.stateKey,
                        shortcode,
                        pending.name,
                        pending.path,
                        pending.mime,
                    )
                    null
                } catch (failure: Exception) {
                    coreMessage(failure, "Could not add the image")
                }
                main.post {
                    packsError = error
                    reloadPacksSoon()
                    // The composer's completion should see it too.
                    loadComposerEmoticons()
                    loadSchedulingSupport()
                }
            }
        }
    }

    fun cancelPackImage() {
        pendingPackImage = null
    }

    /// A pack image's local file, fetched by its mxc URI.
    suspend fun fetchMxcPath(mxcUri: String): String? = try {
        app.getMxcMedia(mxcUri)
    } catch (_: Exception) {
        null
    }

    // Calls. The core carries the m.call.* events; CallEngine carries
    // the sound. This holds the one call a phone can be in at a time.
    private val callState = mutableStateOf<ActiveCall?>(null)

    var call: ActiveCall?
        get() = callState.value
        private set(value) {
            callState.value = value
            // A call announces itself; the room it is in must not also
            // announce the same event as unread messages.
            notifier.callRoomId = value?.roomId
        }

    /// Whether the call has been pushed aside to read the room behind it.
    /// The call carries on; only its screen steps out of the way, and the
    /// banner at the top of every page brings it back.
    var callMinimized by mutableStateOf(false)
        private set

    fun minimizeCall() {
        callMinimized = true
    }

    fun restoreCall() {
        callMinimized = false
    }

    data class ActiveCall(
        val callId: String,
        val roomId: String,
        val peer: String,
        val outgoing: Boolean,
        val state: CallPhase,
        val muted: Boolean = false,
        /// Whether this end is sending pictures.
        val cameraOn: Boolean = false,
        /// Whether the other end is.
        val remoteVideo: Boolean = false,
    )

    enum class CallPhase { Ringing, Dialing, Connecting, Connected, Ended }

    private var engine: CallEngine? = null

    /// Set by the activity: asks for the microphone before a call.
    /// (Shared with voice messages.)
    private fun withMicrophone(onGranted: () -> Unit) {
        val ensure = ensureMicPermission
        if (ensure == null) {
            onGranted()
            return
        }
        ensure { granted ->
            if (granted) {
                onGranted()
            } else {
                toast("A call needs the microphone")
            }
        }
    }

    /// Follow calls: an invite arriving is a phone ringing.
    fun watchCalls() {
        app.setCallListener(object : io.github.steeb_k.commune.core.CallListener {
            override fun onIncoming(
                callId: String,
                roomId: String,
                caller: String,
                sdp: String,
            ) {
                main.post {
                    // The same invite arriving twice is one call, not
                    // two; only a genuinely different call is declined.
                    if (call?.callId == callId) return@post
                    // One call at a time: a second invite is declined
                    // rather than silently dropped.
                    if (call != null) {
                        thread { runBlocking { try { app.rejectCall(callId) } catch (_: Exception) {} } }
                        return@post
                    }
                    pendingOffer = sdp
                    call = ActiveCall(
                        callId = callId,
                        roomId = roomId,
                        peer = caller,
                        outgoing = false,
                        state = CallPhase.Ringing,
                    )
                    Ringtone.start(appContext)
                    // The app may not be on screen; Android's own
                    // incoming-call treatment reaches the person there.
                    IncomingCallNotification.show(appContext, caller)
                }
            }

            override fun onAnswer(callId: String, sdp: String) {
                main.post {
                    if (call?.callId != callId) return@post
                    call = call?.copy(state = CallPhase.Connecting)
                    engine?.acceptAnswer(sdp)
                }
            }

            override fun onCandidates(
                callId: String,
                candidates: List<io.github.steeb_k.commune.core.FfiIceCandidate>,
            ) {
                main.post {
                    if (call?.callId != callId) return@post
                    engine?.addRemoteCandidates(candidates)
                }
            }

            override fun onNegotiate(callId: String, sdp: String, sessionType: String) {
                main.post {
                    if (call?.callId != callId) return@post
                    engine?.acceptRenegotiation(sdp, sessionType) { answer ->
                        thread {
                            runBlocking {
                                try {
                                    app.sendCallNegotiate(callId, answer, "answer")
                                } catch (_: Exception) {
                                }
                            }
                        }
                    }
                }
            }

            override fun onEnded(
                callId: String,
                reason: io.github.steeb_k.commune.core.FfiCallEnd,
            ) {
                main.post {
                    if (call?.callId != callId) return@post
                    val message = when (reason) {
                        io.github.steeb_k.commune.core.FfiCallEnd.DECLINED -> "Call declined"
                        io.github.steeb_k.commune.core.FfiCallEnd.ANSWERED_ELSEWHERE ->
                            "Answered on another session"
                        else -> null
                    }
                    message?.let { toast(it) }
                    tearDownCall()
                }
            }
        })
    }

    /// The offer an incoming call arrived with, until it is answered.
    private var pendingOffer: String? = null

    /// The candidates gathered before the call had an ID to send under.
    private val gatheredCandidates =
        mutableListOf<io.github.steeb_k.commune.core.FfiIceCandidate>()

    /// Gathering that finished before the call had an ID.
    private var pendingGatheringDone = false

    /// Send what was gathered while the call had no ID yet.
    private fun flushGatheredCandidates(callId: String) {
        if (gatheredCandidates.isNotEmpty()) {
            sendCandidates(callId, gatheredCandidates.toList(), false)
            gatheredCandidates.clear()
        }
        if (pendingGatheringDone) {
            pendingGatheringDone = false
            sendCandidates(callId, emptyList(), true)
        }
    }

    private fun buildEngine(onReady: (CallEngine) -> Unit) {
        thread {
            val servers = try {
                runBlocking { app.turnServers() }
            } catch (_: Exception) {
                null
            }
            val iceServers = buildList {
                servers?.uris?.forEach { uri ->
                    add(
                        org.webrtc.PeerConnection.IceServer.builder(uri)
                            .setUsername(servers.username)
                            .setPassword(servers.password)
                            .createIceServer()
                    )
                }
            }
            main.post {
                val built = CallEngine(
                    context = appContext,
                    iceServers = iceServers,
                    onCandidate = { candidate ->
                        main.post {
                            // An outgoing call has no ID until the
                            // invite comes back; candidates gathered
                            // before then wait for it.
                            val callId = call?.callId
                            if (callId.isNullOrEmpty()) {
                                gatheredCandidates.add(candidate)
                            } else {
                                sendCandidates(callId, listOf(candidate), false)
                            }
                        }
                    },
                    onGatheringDone = {
                        main.post {
                            val callId = call?.callId
                            if (callId.isNullOrEmpty()) {
                                pendingGatheringDone = true
                            } else {
                                sendCandidates(callId, emptyList(), true)
                            }
                        }
                    },
                    onConnected = {
                        main.post {
                            engine?.armRenegotiation()
                            if (call?.state != CallPhase.Ended) {
                                call = call?.copy(state = CallPhase.Connected)
                            }
                        }
                    },
                    onFailed = {
                        main.post {
                            toast("The call could not connect")
                            hangUp()
                        }
                    },
                    onRemoteVideo = {
                        main.post { call = call?.copy(remoteVideo = true) }
                    },
                    onNeedsRenegotiation = {
                        main.post { renegotiate() }
                    },
                )
                engine = built
                onReady(built)
            }
        }
    }

    private fun sendCandidates(
        callId: String,
        candidates: List<io.github.steeb_k.commune.core.FfiIceCandidate>,
        end: Boolean,
    ) {
        thread {
            runBlocking {
                try {
                    app.sendCallCandidates(callId, candidates, end)
                } catch (_: Exception) {
                    // A candidate that cannot be sent is one path fewer.
                }
            }
        }
    }

    /// Call the other member of a direct chat.
    fun placeCallInRoom(room: FfiRoom, video: Boolean = false) {
        thread {
            val members = try {
                runBlocking { app.roomMembers(room.roomId) }
            } catch (_: Exception) {
                emptyList()
            }
            val peer = members.map { it.userId }.firstOrNull { it != ownUserId }
            main.post {
                if (peer == null) {
                    toast("Nobody to call in this room")
                } else {
                    placeCall(room.roomId, peer, video)
                }
            }
        }
    }

    /// Place a call to the person in the open direct chat.
    fun placeCall(roomId: String, peer: String, video: Boolean = false) {
        if (call != null) return
        withMicrophone {
            call = ActiveCall(
                callId = "",
                roomId = roomId,
                peer = peer,
                outgoing = true,
                state = CallPhase.Dialing,
            )
            audioForCall(true)
            buildEngine { engine ->
                // A video call offers pictures from the start.
                if (video && engine.setCameraEnabled(true)) {
                    call = call?.copy(cameraOn = true)
                }
                engine.createOffer(
                    onSdp = { sdp ->
                        thread {
                            runBlocking {
                                try {
                                    val callId = app.placeCall(roomId, peer, sdp)
                                    main.post {
                                        call = call?.copy(callId = callId)
                                        CallService.start(appContext, peer)
                                        // Anything gathered before the
                                        // invite had an ID goes now.
                                        flushGatheredCandidates(callId)
                                    }
                                } catch (failure: Exception) {
                                    main.post {
                                        toast(coreMessage(failure, "Could not place the call"))
                                        tearDownCall()
                                    }
                                }
                            }
                        }
                    },
                    onError = { error ->
                        main.post {
                            toast(error)
                            tearDownCall()
                        }
                    },
                )
            }
        }
    }

    /// Answer the call that is ringing.
    fun answerCall() {
        val current = call ?: return
        val offer = pendingOffer ?: return
        Ringtone.stop()
        IncomingCallNotification.dismiss(appContext)
        withMicrophone {
            call = current.copy(state = CallPhase.Connecting)
            audioForCall(true)
            buildEngine { engine ->
                engine.acceptOffer(
                    sdp = offer,
                    onSdp = { sdp ->
                        thread {
                            runBlocking {
                                try {
                                    app.answerCall(current.callId, sdp)
                                    main.post {
                                        CallService.start(appContext, current.peer)
                                        flushGatheredCandidates(current.callId)
                                    }
                                } catch (failure: Exception) {
                                    main.post {
                                        toast(coreMessage(failure, "Could not answer"))
                                        tearDownCall()
                                    }
                                }
                            }
                        }
                    },
                    onError = { error ->
                        main.post {
                            toast(error)
                            tearDownCall()
                        }
                    },
                )
            }
        }
    }

    /// Decline a ringing call.
    fun declineCall() {
        val current = call ?: return
        Ringtone.stop()
        thread {
            runBlocking {
                try {
                    app.rejectCall(current.callId)
                } catch (_: Exception) {
                }
            }
        }
        tearDownCall()
    }

    /// Hang up a call in progress.
    fun hangUp() {
        val current = call ?: return
        thread {
            runBlocking {
                try {
                    if (current.callId.isNotEmpty()) app.hangupCall(current.callId)
                } catch (_: Exception) {
                }
            }
        }
        tearDownCall()
    }

    /// This end changed what it sends: offer the other end a new
    /// description, as the application does when a camera comes on.
    private fun renegotiate() {
        val current = call ?: return
        val engine = engine ?: return
        if (current.callId.isEmpty()) return
        engine.createRenegotiationOffer { sdp ->
            thread {
                runBlocking {
                    try {
                        app.sendCallNegotiate(current.callId, sdp, "offer")
                    } catch (_: Exception) {
                        // The call carries on with what it had.
                    }
                }
            }
        }
    }

    /// Turn this end's camera on or off. Adding the track is what makes
    /// WebRTC ask for the renegotiation that tells the other end.
    fun toggleCamera() {
        val current = call ?: return
        val engine = engine ?: return
        withCamera {
            val wanted = !current.cameraOn
            if (!engine.setCameraEnabled(wanted)) {
                toast("No camera to use")
                return@withCamera
            }
            call = current.copy(cameraOn = wanted)
            sendStreamMetadata()
        }
    }

    fun switchCamera() {
        engine?.switchCamera()
    }

    /// Tell the other end what is muted here.
    private fun sendStreamMetadata() {
        val current = call ?: return
        val engine = engine ?: return
        if (current.callId.isEmpty()) return
        thread {
            runBlocking {
                try {
                    app.sendCallStreamMetadata(
                        current.callId,
                        engine.localStreamId,
                        current.muted,
                        !current.cameraOn,
                    )
                } catch (_: Exception) {
                }
            }
        }
    }

    /// Wire a renderer to the far end's pictures.
    fun initRemoteRenderer(renderer: org.webrtc.SurfaceViewRenderer) {
        val engine = engine ?: return
        renderer.init(engine.eglContext, null)
        renderer.setEnableHardwareScaler(true)
        engine.attachRemoteVideo(renderer)
    }

    /// Wire a renderer to this end's own picture.
    fun initLocalRenderer(renderer: org.webrtc.SurfaceViewRenderer) {
        val engine = engine ?: return
        renderer.init(engine.eglContext, null)
        renderer.setEnableHardwareScaler(true)
        renderer.setZOrderMediaOverlay(true)
        engine.attachLocalVideo(renderer)
    }

    /// Set by the activity: asks for the camera before showing a face.
    var ensureCameraPermission: (((Boolean) -> Unit) -> Unit)? = null

    private fun withCamera(onGranted: () -> Unit) {
        val ensure = ensureCameraPermission
        if (ensure == null) {
            onGranted()
            return
        }
        ensure { granted ->
            if (granted) onGranted() else toast("A video call needs the camera")
        }
    }

    fun toggleMute() {
        val current = call ?: return
        val muted = !current.muted
        engine?.setMicrophoneEnabled(!muted)
        call = current.copy(muted = muted)
        sendStreamMetadata()
    }

    fun setSpeakerphone(on: Boolean) {
        val manager = appContext.getSystemService(android.media.AudioManager::class.java)
        manager.isSpeakerphoneOn = on
    }

    /// Put the audio stack in and out of call mode.
    private fun audioForCall(active: Boolean) {
        val manager = appContext.getSystemService(android.media.AudioManager::class.java)
        manager.mode = if (active) {
            android.media.AudioManager.MODE_IN_COMMUNICATION
        } else {
            android.media.AudioManager.MODE_NORMAL
        }
    }

    private fun tearDownCall() {
        Ringtone.stop()
        IncomingCallNotification.dismiss(appContext)
        engine?.release()
        engine = null
        pendingOffer = null
        gatheredCandidates.clear()
        pendingGatheringDone = false
        call = null
        callMinimized = false
        audioForCall(false)
        CallService.stop(appContext)
    }

    /// Fetch one timeline media file and hand back its local path —
    /// what the in-bubble audio player plays from.
    fun fetchMediaPath(uniqueId: String, onReady: (String?) -> Unit) {
        val room = openRoom ?: return
        thread {
            runBlocking {
                val path = try {
                    app.getTimelineMedia(room.roomId, uniqueId)
                } catch (_: Exception) {
                    null
                }
                main.post { onReady(path) }
            }
        }
    }

    /// Open a video or an audio of the timeline to play.
    ///
    /// The viewer comes up at once and shows the fetch — the still, a
    /// spinner, the size, a way out — where this used to wait for the
    /// whole file in silence and then put a player up over whatever was
    /// on screen by then.
    fun openMediaPlayer(event: FfiTimelineItem.Event) {
        val roomId = openRoom?.roomId ?: return
        showViewer(listOf(timelinePage(roomId, event)), 0)
    }

    fun closeViewer() {
        stopViewerLoads()
        viewerOpen = false
        viewerPages = emptyList()
        viewerIndex = 0
    }

    fun setNotificationsEnabled(enabled: Boolean) {
        app.setNotificationsEnabled(enabled)
        settings = app.sessionSettings()
        // This account's alone: the others keep their own switch.
        app.sessionUserId()?.let { notifier.setEnabled(it, enabled) }
    }

    fun setPublicReadReceiptsEnabled(enabled: Boolean) {
        app.setPublicReadReceiptsEnabled(enabled)
        settings = app.sessionSettings()
    }

    fun setSharePresence(share: Boolean) {
        thread {
            runBlocking {
                try {
                    app.setSharePresence(share)
                } catch (_: Exception) {
                }
                val fresh = app.sessionSettings()
                main.post { settings = fresh }
            }
        }
    }

    private fun refreshInviteBlocking() {
        thread {
            runBlocking {
                val fresh = try {
                    app.inviteBlocking()
                } catch (_: Exception) {
                    null
                }
                main.post { inviteBlocking = fresh }
            }
        }
    }

    /// Ask the homeserver to refuse every invitation, or to stop.
    fun setInvitesBlocked(blocked: Boolean) {
        // Shown at once; what the homeserver took is read back after.
        inviteBlocking = inviteBlocking?.copy(blocked = blocked)
        thread {
            runBlocking {
                val failed = try {
                    app.setInvitesBlocked(blocked)
                    false
                } catch (_: Exception) {
                    true
                }
                val fresh = try {
                    app.inviteBlocking()
                } catch (_: Exception) {
                    null
                }
                main.post {
                    inviteBlocking = fresh
                    if (failed) {
                        toast(
                            if (blocked) {
                                "Could not block invitations"
                            } else {
                                "Could not stop blocking invitations"
                            },
                        )
                    }
                }
            }
        }
    }

    fun setUrlPreviewsEnabled(enabled: Boolean) {
        app.setUrlPreviewsEnabled(enabled)
        settings = app.sessionSettings()
    }

    /// The open timelines follow by themselves: the core hands their items
    /// over again when this changes.
    fun setShowRemovedMessages(show: Boolean) {
        app.setShowRemovedMessages(show)
        settings = app.sessionSettings()
    }

    fun setTypingEnabled(enabled: Boolean) {
        app.setTypingEnabled(enabled)
        settings = app.sessionSettings()
    }

    /// The phone went to another time zone: the lists on display get their
    /// days divided where they now are. The lists that come from the core
    /// after this are divided as they arrive.
    fun followTimeZone() {
        timeline = dividedByLocalDay(timeline)
        focusItems = dividedByLocalDay(focusItems)
        threadItems = dividedByLocalDay(threadItems)
        pinnedItems = dividedByLocalDay(pinnedItems)
    }

    /// Mark the given room as read with every thread in it: what the badge
    /// in the room list counts, and so what its Mark as Read has to be
    /// about. Opening a room reads the room's own timeline alone.
    fun markRoomAndThreadsRead(roomId: String) {
        thread {
            runBlocking {
                try {
                    app.markRoomAndThreadsRead(roomId)
                } catch (_: Exception) {
                    // The room stays unread, which is the truth.
                }
            }
        }
    }

    private var markingRead = false

    /// Send a read receipt for the given room, coalescing bursts.
    fun markRead(roomId: String) {
        if (markingRead) return
        markingRead = true
        thread {
            runBlocking {
                try {
                    app.markRoomRead(roomId)
                } catch (_: Exception) {
                    // Nothing to do; the next update tries again.
                }
            }
            main.post { markingRead = false }
        }
    }

    fun send(body: String) {
        val room = openRoom ?: return
        val mentions = composerMembers
            .filter { body.contains("@" + it.displayName) || body.contains(it.userId) }
            .map { io.github.steeb_k.commune.core.FfiMention(it.userId, it.displayName) }
        // A completed emoticon reads `:shortcode:` in the draft; the core
        // turns each one into the application's image tag.
        val emoticons = composerEmoticons
            .filter { body.contains(":" + it.shortcode + ":") }
        setTyping(false)
        thread {
            runBlocking {
                try {
                    app.sendMessage(room.roomId, body, mentions, emoticons)
                } catch (_: Exception) {
                    // The send queue retries; a failed-send surface comes
                    // with its own chunk.
                }
            }
        }
    }

    /// The emoticons of the account's packs, for the composer's
    /// `:shortcode:` completion; loaded when a room opens.
    var composerEmoticons by mutableStateOf<List<FfiSticker>>(emptyList())
        private set

    fun loadComposerEmoticons() {
        thread {
            runBlocking {
                val emoticons = try {
                    app.emoticonPacks().flatMap { it.stickers }
                } catch (_: Exception) {
                    emptyList()
                }
                main.post { composerEmoticons = emoticons }
            }
        }
    }

    /// What has been picked and not yet sent, in the order picked. The
    /// first is the one the attachment dialog is asking about; the rest
    /// wait behind it, and nothing goes until it is confirmed there.
    var pendingAttachments by mutableStateOf<List<PendingAttachment>>(emptyList())
        private set

    data class PendingAttachment(
        val path: String,
        val name: String,
        val mime: String,
        val size: Long,
    )

    /// One thread for every attachment send, so the messages land in the
    /// order the files were picked: Send on the second file can be
    /// pressed while the first is still being measured, and a thread for
    /// each would let the smaller file overtake.
    private val attachmentSends = java.util.concurrent.Executors.newSingleThreadExecutor()

    /// The message whose file the next picked file takes the place of,
    /// with the caption it has now: `doc/replace-attachment.md`. Set from
    /// the action sheet, and cleared when the picker is cancelled, when
    /// the dialog is, and when the replacement is sent.
    class ReplaceTarget(val roomId: String, val eventId: String, val caption: String?)

    var replaceTarget by mutableStateOf<ReplaceTarget?>(null)
        private set

    /// Ask for the file that takes the place of the one in the given
    /// message of this account.
    fun startReplaceFile(event: FfiTimelineItem.Event) {
        val roomId = openRoom?.roomId ?: return
        val eventId = event.eventId ?: return
        val pick = pickReplacement ?: return
        val caption = (event.kind as? FfiEventKind.Media)?.caption
        replaceTarget = ReplaceTarget(roomId, eventId, caption)
        pick()
    }

    /// The answer of the picker `startReplaceFile` opened.
    fun replacementPicked(uri: android.net.Uri?) {
        if (uri == null || replaceTarget == null) {
            replaceTarget = null
            return
        }
        queueAttachmentsFromUris(listOf(uri))
    }

    /// Send the file the dialog is showing, with the caption typed under
    /// it, and move on to the next. With `all`, everything behind it goes
    /// too without being asked about — those have no caption, as on the
    /// desktop (`send_files_inner` in the GTK toolbar).
    fun sendPendingAttachment(caption: String, all: Boolean = false) {
        val room = openRoom ?: return
        val threadRoot = openThreadRoot
        val queue = pendingAttachments
        if (queue.isEmpty()) return
        val replacing = replaceTarget
        if (replacing != null) {
            // One file, in the place of another: nothing behind it.
            val pending = queue.first()
            pendingAttachments = emptyList()
            replaceTarget = null
            val words = caption.trim().takeIf { it.isNotEmpty() }
            attachmentSends.execute {
                try {
                    val info =
                        MediaMeasure.measure(appContext, pending.path, pending.mime, pending.size)
                    runBlocking {
                        app.replaceAttachment(
                            replacing.roomId,
                            replacing.eventId,
                            pending.path,
                            pending.mime,
                            info,
                            words,
                        )
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not replace the file"))
                } finally {
                    java.io.File(pending.path).delete()
                    queue.drop(1).forEach { java.io.File(it.path).delete() }
                }
            }
            return
        }
        val batch = if (all) queue else queue.take(1)
        pendingAttachments = queue.drop(batch.size)
        val words = caption.trim().takeIf { it.isNotEmpty() }
        attachmentSends.execute {
            batch.forEachIndexed { index, pending ->
                try {
                    // What the GTK toolbar measures before sending —
                    // dimensions, a video's still — measured here.
                    val info = MediaMeasure.measure(appContext, pending.path, pending.mime, pending.size)
                    val caption = if (index == 0) words else null
                    runBlocking {
                        if (threadRoot != null) {
                            app.sendThreadAttachment(
                                room.roomId,
                                threadRoot,
                                pending.path,
                                pending.mime,
                                info,
                                caption,
                            )
                        } else {
                            app.sendAttachmentCaptioned(
                                room.roomId,
                                pending.path,
                                pending.mime,
                                info,
                                caption,
                            )
                        }
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send ${pending.name}"))
                } finally {
                    // The core has read the file by the time the call is
                    // back — the send queue keeps its own copy — so the one
                    // under the cache goes. Left behind, it also took its
                    // name: the next pick of the same picture was copied
                    // to "1-name.jpg", and that is the name it was sent
                    // under.
                    java.io.File(pending.path).delete()
                }
            }
        }
    }

    /// Leave out the file the dialog is showing and go on to the next.
    /// Offered only while there is a next one.
    fun skipPendingAttachment() {
        val queue = pendingAttachments
        if (queue.size < 2 || replaceTarget != null) return
        val skipped = queue.first()
        pendingAttachments = queue.drop(1)
        thread { java.io.File(skipped.path).delete() }
    }

    /// Stop at the file the dialog is showing: it and everything behind
    /// it are dropped. What was already sent stays sent.
    fun cancelPendingAttachments() {
        val dropped = pendingAttachments
        pendingAttachments = emptyList()
        replaceTarget = null
        thread { dropped.forEach { java.io.File(it.path).delete() } }
    }

    /// Set by the activity: asks for the location permission.
    var ensureLocationPermission: (((Boolean) -> Unit) -> Unit)? = null

    /// The location preview dialog's state: null closed, blank loading,
    /// a geo URI once a fix arrives.
    var pendingLocation by mutableStateOf<String?>(null)
        private set

    fun shareLocation() {
        val ensure = ensureLocationPermission ?: return
        ensure { granted ->
            if (!granted) {
                toast("Location permission was not given")
                return@ensure
            }
            pendingLocation = ""
            val manager = appContext
                .getSystemService(android.location.LocationManager::class.java)
            val provider = when {
                manager.isProviderEnabled(android.location.LocationManager.GPS_PROVIDER) ->
                    android.location.LocationManager.GPS_PROVIDER
                manager.isProviderEnabled(
                    android.location.LocationManager.NETWORK_PROVIDER
                ) -> android.location.LocationManager.NETWORK_PROVIDER
                else -> {
                    pendingLocation = null
                    toast("Location is unavailable")
                    return@ensure
                }
            }
            try {
                manager.getCurrentLocation(
                    provider,
                    null,
                    appContext.mainExecutor,
                ) { location ->
                    if (pendingLocation == null) return@getCurrentLocation
                    if (location == null) {
                        pendingLocation = null
                        toast("Could not find your location")
                    } else {
                        // The geo URI the application sends: coordinates,
                        // with the accuracy when it is known.
                        val uri = "geo:${location.latitude},${location.longitude}" +
                            if (location.hasAccuracy()) ";u=${location.accuracy}" else ""
                        pendingLocation = uri
                    }
                }
            } catch (_: SecurityException) {
                pendingLocation = null
                toast("Location permission was not given")
            }
        }
    }

    fun confirmPendingLocation() {
        val geoUri = pendingLocation?.takeIf { it.isNotBlank() } ?: return
        val room = openRoom ?: return
        val threadRoot = openThreadRoot
        pendingLocation = null
        thread {
            runBlocking {
                try {
                    if (threadRoot != null) {
                        app.sendThreadLocation(room.roomId, threadRoot, geoUri)
                    } else {
                        app.sendLocation(room.roomId, geoUri)
                    }
                } catch (e: Exception) {
                    toast(coreMessage(e, "Could not send the location"))
                }
            }
        }
    }

    fun cancelPendingLocation() {
        pendingLocation = null
    }
}

/// How many more times a login asks whether its session is verified
/// before believing that it is not, and how long it waits between them.
private const val SETUP_CONFIRMATIONS = 3
private const val SETUP_CONFIRM_MS = 1_500L

/// How often the setup page reads the encryption state again while it is
/// on screen.
private const val SETUP_WATCH_MS = 4_000L

/// How many rooms the way back from followed links remembers.
private const val ROOM_BACK_STACK = 8

/// How often the homeserver is asked whether it is back while the offline
/// bar is up.
private const val CONNECTION_RETRY_MS = 4_000L
