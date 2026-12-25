// The Kotlin variant of Commune. Jetpack Compose, Material 3 with dynamic
// color, layout mirroring the GTK app per doc/kotlin-plan.md's UI contract.
package io.github.steeb_k.commune

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import io.github.steeb_k.commune.ui.CommuneTheme
import io.github.steeb_k.commune.ui.LoadingScreen
import io.github.steeb_k.commune.ui.LoginFlow
import io.github.steeb_k.commune.ui.MediaViewerScreen
import io.github.steeb_k.commune.ui.MembersScreen
import io.github.steeb_k.commune.ui.PinnedScreen
import io.github.steeb_k.commune.ui.DevicesScreen
import io.github.steeb_k.commune.ui.ExploreScreen
import io.github.steeb_k.commune.ui.PushOnboardingScreen
import io.github.steeb_k.commune.ui.HistoryScreen
import io.github.steeb_k.commune.ui.RoomSearchScreen
import io.github.steeb_k.commune.ui.RoomDetailsScreen
import io.github.steeb_k.commune.ui.RoomScreen
import io.github.steeb_k.commune.ui.SettingsScreen
import io.github.steeb_k.commune.ui.ThreadScreen
import io.github.steeb_k.commune.ui.VerificationDialog
import io.github.steeb_k.commune.ui.SidebarScreen
import io.github.steeb_k.commune.ui.SpaceScreen

class MainActivity : ComponentActivity() {
    companion object {
        /// The action of an intent that opens a room: a notification's
        /// tap, a launcher shortcut's.
        const val ACTION_OPEN_ROOM = "io.github.steeb_k.commune.OPEN_ROOM"
    }

    private lateinit var state: CommuneState

    /// Whether the notification prompt is up right now: two callers can
    /// ask in the same moment, and the system refuses a second request
    /// outright while the first is on screen.
    private var notificationPromptUp = false

    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            notificationPromptUp = false
        }

    private val qrScanner =
        registerForActivityResult(com.journeyapps.barcodescanner.ScanContract()) { result ->
            // Matrix QR payloads are binary; ISO-8859-1 keeps the bytes.
            result.contents?.let {
                state.submitScannedQr(it.toByteArray(Charsets.ISO_8859_1))
            }
        }

    // Several at once, as the GTK file dialog now allows: each becomes its
    // own message, previewed in turn or sent all together.
    private val attachmentPicker =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            if (uris.isNotEmpty()) state.queueAttachmentsFromUris(uris)
        }

    // The system photo picker: pictures and videos, several at once, with
    // no storage permission — it hands over only what was picked. On a
    // device without one the contract falls back to the document picker
    // by itself. What comes back goes onto the same attachment dialog as a
    // picked file.
    // One file, to take the place of the file of a message already sent.
    // A picker of its own because it has to report a cancel too: the
    // state remembers which message was meant until this answers.
    private val replacementPicker =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            state.replacementPicked(uri)
        }

    private val visualMediaPicker =
        registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(20)) { uris ->
            if (uris.isNotEmpty()) state.queueAttachmentsFromUris(uris)
        }

    /// The file the camera app was last asked to fill, until it answers.
    /// `TakePicture` reports only whether a picture was taken, not where,
    /// so the activity has to remember the URI it handed over; it is also
    /// kept across a recreation in `onSaveInstanceState`, because rotating
    /// the phone inside the camera app recreates this window behind it.
    private var cameraUri: android.net.Uri? = null

    /// The composer's "Take Photo". A shot that came back goes through
    /// `queueAttachmentsFromUris` exactly as a picked file does, so it
    /// lands in the same attachment dialog and nothing is sent until
    /// that is confirmed. A cancelled shot leaves behind the empty file the
    /// camera was given, and that is removed here rather than left to sit
    /// in the cache.
    private val photoTaker =
        registerForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
            val uri = cameraUri ?: return@registerForActivityResult
            cameraUri = null
            if (taken) {
                state.queueAttachmentsFromUris(listOf(uri))
            } else {
                cameraFile(uri)?.delete()
            }
        }

    /// The composer's "Record Video": the camera app again, asked for a
    /// video, which it writes where `takePhoto()` has photos written.
    private val videoTaker =
        registerForActivityResult(ActivityResultContracts.CaptureVideo()) { taken ->
            val uri = cameraUri ?: return@registerForActivityResult
            cameraUri = null
            if (taken) {
                state.queueAttachmentsFromUris(listOf(uri))
            } else {
                cameraFile(uri)?.delete()
            }
        }

    /// Where the camera's shots are written: under `outgoing/` with every
    /// other file on its way out, in a directory of its own because it is
    /// the one directory the FileProvider exposes for writing.
    private fun cameraDir() = java.io.File(cacheDir, "outgoing/camera")

    /// The file behind a URI this activity minted for the camera: its last
    /// path segment is the name it was given in `cameraDir()`.
    private fun cameraFile(uri: android.net.Uri): java.io.File? =
        uri.lastPathSegment?.let { java.io.File(cameraDir(), it) }

    /// Ask the camera app for one photo, after the CAMERA permission. The
    /// permission is needed even though this app never touches the camera
    /// itself: CAMERA is declared in the manifest for calls and the QR
    /// scanner, and an application that declares it and has not been
    /// granted it is refused IMAGE_CAPTURE with a SecurityException.
    private fun takePhoto() = capture(video = false)

    private fun recordVideo() = capture(video = true)

    private fun capture(video: Boolean) {
        val ensure = state.ensureCameraPermission ?: return
        ensure { granted ->
            if (!granted) {
                state.toast(
                    if (video) {
                        "Recording a video needs the camera permission"
                    } else {
                        "Taking a photo needs the camera permission"
                    }
                )
                return@ensure
            }
            val dir = cameraDir()
            // The previous shot has long been copied into `outgoing/` by
            // the time another is taken — `queueAttachmentsFromUris` copies
            // it on the spot — so the originals are cleared here rather
            // than tracked until that copy finishes.
            dir.listFiles()?.forEach { it.delete() }
            dir.mkdirs()
            val stamp = java.text.SimpleDateFormat("yyyyMMdd_HHmmss", java.util.Locale.US)
                .format(java.util.Date())
            val file = java.io.File(dir, if (video) "VID_$stamp.mp4" else "IMG_$stamp.jpg")
            val uri = androidx.core.content.FileProvider
                .getUriForFile(this, "$packageName.updates", file)
            cameraUri = uri
            try {
                if (video) videoTaker.launch(uri) else photoTaker.launch(uri)
            } catch (_: android.content.ActivityNotFoundException) {
                cameraUri = null
                file.delete()
                state.toast(
                    if (video) {
                        "There is no camera app to record a video with"
                    } else {
                        "There is no camera app to take a photo with"
                    }
                )
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        cameraUri?.let { outState.putString("camera_uri", it.toString()) }
        // Where the application is, for a process the system ends while
        // it is in the background: the rebuilt window opens the room it
        // was in, and the thread, instead of the room list.
        if (::state.isInitialized) {
            state.currentPlace()?.let { (account, roomId, threadRoot) ->
                outState.putString("place_account", account)
                outState.putString("place_room", roomId)
                outState.putString("place_thread", threadRoot)
            }
        }
    }

    private val avatarPicker =
        registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
            uri?.let { state.setAvatarFromUri(it) }
        }

    private val packImagePicker =
        registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
            uri?.let { state.packImagePicked(it) }
        }

    private val roomAvatarPicker =
        registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
            uri?.let { state.setRoomAvatarFromUri(it) }
        }

    private var micResult: ((Boolean) -> Unit)? = null
    private var locationResult: ((Boolean) -> Unit)? = null
    private var cameraResult: ((Boolean) -> Unit)? = null

    private val cameraPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            cameraResult?.invoke(granted)
            cameraResult = null
        }

    private val locationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            locationResult?.invoke(granted)
            locationResult = null
        }
    private val micPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            micResult?.invoke(granted)
            micResult = null
        }

    private val keyFilePicker =
        registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
            uri?.let { state.importKeysFromUri(it) }
        }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra("room_id")?.let {
            state.openRoomById(it, intent.getStringExtra("account"), intent.getStringExtra("thread_root"))
        }
        handleRedirect(intent)
        handleMatrixLink(intent)
        handleShare(intent)
        handleCallAction(intent)
    }

    /// Something shared to the app from elsewhere: files, one with SEND
    /// and several with SEND_MULTIPLE, or text — a link from a browser's
    /// share button. The share sheet names the room when one of the
    /// app's share targets was chosen; otherwise a room is picked here.
    private fun handleShare(intent: android.content.Intent?) {
        val action = intent?.action ?: return
        val uris: List<android.net.Uri> = when (action) {
            android.content.Intent.ACTION_SEND -> listOfNotNull(
                @Suppress("DEPRECATION")
                intent.getParcelableExtra(android.content.Intent.EXTRA_STREAM) as? android.net.Uri
            )
            android.content.Intent.ACTION_SEND_MULTIPLE ->
                @Suppress("DEPRECATION")
                intent.getParcelableArrayListExtra<android.net.Uri>(android.content.Intent.EXTRA_STREAM)
                    .orEmpty()
            else -> return
        }
        val text = intent.getStringExtra(android.content.Intent.EXTRA_TEXT)
        if (uris.isEmpty() && text.isNullOrBlank()) return
        val target = intent.getStringExtra(android.content.Intent.EXTRA_SHORTCUT_ID)
        // Handled once: the intent stays on the activity for as long as
        // this instance lives. That covers this process only — a relaunch
        // gets the system's untouched copy, which `onCreate` turns away.
        intent.action = null
        state.receiveShare(uris, text, target)
    }

    /// A Matrix link handed to the app: a matrix: URI or a matrix.to
    /// permalink. What it points at decides what opens.
    private fun handleMatrixLink(intent: android.content.Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme == "matrix" || uri.host == "matrix.to") {
            state.openMatrixLink(uri.toString())
        }
    }

    /// The answer and decline buttons on an incoming-call notification.
    private fun handleCallAction(intent: android.content.Intent?) {
        when (intent?.action) {
            IncomingCallNotification.ACTION_ANSWER -> state.answerCall()
            IncomingCallNotification.ACTION_DECLINE -> state.declineCall()
        }
    }

    /// A browser login coming back on the app's custom scheme.
    private fun handleRedirect(intent: android.content.Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme == "io.github.steeb-k.commune") {
            state.handleLoginRedirect(uri)
        }
    }

    override fun onStart() {
        super.onStart()
        if (::state.isInitialized) state.uiVisible = true
    }

    override fun onStop() {
        super.onStop()
        if (::state.isInitialized) state.uiVisible = false
    }

    override fun onResume() {
        super.onResume()
        // `Updates.install()` hands the APK to the system package installer
        // with `startActivity` and never learns whether it actually
        // installed anything — the sheet can be cancelled, or open and
        // close without a dialog. An app that gets resumed while it still
        // thinks it is being replaced was not replaced, so the row is put
        // back rather than left stuck on "Opening the installer…" forever.
        Updates.installerReturned()
    }

    override fun onDestroy() {
        super.onDestroy()
        // The state outlives this window now, so every hook that closes
        // over the activity has to be handed back — otherwise a destroyed
        // activity, and its dead result launchers, stay reachable from the
        // process-wide session. A replacement window sets its own in
        // onCreate, which Android runs after this.
        if (::state.isInitialized) {
            state.pickAttachment = null
            state.pickReplacement = null
            state.takePhoto = null
            state.pickVisualMedia = null
            state.recordVideo = null
            state.pickAvatar = null
            state.pickRoomAvatar = null
            state.pickImagePackFile = null
            state.pickKeyFile = null
            state.ensureMicPermission = null
            state.ensureLocationPermission = null
            state.ensureCameraPermission = null
            state.ensureNotificationPermission = null
            state.scanQrCode = null
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The session belongs to the process; this window only borrows it,
        // and lends it the pickers and permission prompts that need an
        // activity to run on.
        state = (application as CommuneApplication).state
        state.pickAttachment = { attachmentPicker.launch(arrayOf("*/*")) }
        state.pickReplacement = { replacementPicker.launch(arrayOf("*/*")) }
        state.takePhoto = { takePhoto() }
        state.pickVisualMedia = {
            visualMediaPicker.launch(
                androidx.activity.result.PickVisualMediaRequest(
                    ActivityResultContracts.PickVisualMedia.ImageAndVideo
                )
            )
        }
        state.recordVideo = { recordVideo() }
        savedInstanceState?.getString("camera_uri")?.let {
            cameraUri = android.net.Uri.parse(it)
        }
        state.pickAvatar = { avatarPicker.launch("image/*") }
        state.pickRoomAvatar = { roomAvatarPicker.launch("image/*") }
        state.pickImagePackFile = { packImagePicker.launch("image/*") }
        state.pickKeyFile = { keyFilePicker.launch("*/*") }
        state.ensureMicPermission = { onResult ->
            if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                onResult(true)
            } else {
                micResult = onResult
                micPermission.launch(android.Manifest.permission.RECORD_AUDIO)
            }
        }
        state.ensureLocationPermission = { onResult ->
            if (checkSelfPermission(android.Manifest.permission.ACCESS_FINE_LOCATION) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                onResult(true)
            } else {
                locationResult = onResult
                locationPermission.launch(android.Manifest.permission.ACCESS_FINE_LOCATION)
            }
        }
        state.ensureCameraPermission = { onResult ->
            if (checkSelfPermission(android.Manifest.permission.CAMERA) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                onResult(true)
            } else {
                cameraResult = onResult
                cameraPermission.launch(android.Manifest.permission.CAMERA)
            }
        }
        state.scanQrCode = {
            qrScanner.launch(
                com.journeyapps.barcodescanner.ScanOptions()
                    .setDesiredBarcodeFormats(com.journeyapps.barcodescanner.ScanOptions.QR_CODE)
                    .setPrompt("Scan the QR code shown on your other session")
                    .setBeepEnabled(false)
                    // The library's own capture activity is declared
                    // sensorLandscape; ours follows the app, portrait.
                    .setCaptureActivity(PortraitCaptureActivity::class.java)
                    .setOrientationLocked(false)
            )
        }

        // The notification permission is asked for when notifications are
        // being set up — a delivery method chosen on the notifications
        // page — and not here. It used to be the very first thing a new
        // installation showed, over the welcome page, before the person
        // had been told what the application is or logged in to anything
        // that could notify them.
        state.ensureNotificationPermission = {
            if (android.os.Build.VERSION.SDK_INT >= 33 && !notificationPromptUp &&
                checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) !=
                android.content.pm.PackageManager.PERMISSION_GRANTED
            ) {
                notificationPromptUp = true
                notificationPermission.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        if (PushManager.mode(this) != PushManager.MODE_UNIFIEDPUSH) {
            SyncService.start(this)
        }
        // The launch intent is acted on by the launch it came with and by
        // no other. Android keeps the intent an activity was started with
        // in its own record of the task, outside this process, and hands
        // that same intent back whenever it builds the activity again:
        // after the process was killed in the background, after the window
        // alone was destroyed, and when a finished task is reopened from
        // Recents. An app that was cold-started by a share therefore got
        // the share again on every such relaunch — the same photo in the
        // attachment preview each morning, for as long as the task
        // lived — and Cancel could not stop it, because nothing done to the
        // intent in here (`handleShare` clearing its action, `setIntent`)
        // reaches the system's copy. The same held for a notification's
        // room, a Matrix link, a login redirect and a call button. A saved
        // state means this is a rebuild of a window that has already had
        // its intent; the history flag means the system replayed the
        // task's first intent from Recents. `onNewIntent` needs no such
        // guard: what arrives there is never kept for a relaunch.
        val replayed = savedInstanceState != null ||
            ((intent?.flags ?: 0) and
                android.content.Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
        // A window rebuilt from saved state in a process that has no room
        // open is a process that was ended in the background and started
        // again: back to the room it was showing. A rebuild inside a
        // living process — a rotation — finds the room still open and
        // changes nothing.
        savedInstanceState?.getString("place_room")?.let { roomId ->
            state.restorePlace(
                savedInstanceState.getString("place_account"),
                roomId,
                savedInstanceState.getString("place_thread"),
            )
        }
        if (!replayed) {
            intent?.getStringExtra("room_id")?.let {
                state.openRoomById(it, intent.getStringExtra("account"), intent.getStringExtra("thread_root"))
            }
            handleRedirect(intent)
            handleMatrixLink(intent)
            handleShare(intent)
            handleCallAction(intent)
        }

        setContent {
            // Showing over the keyguard is a privilege for one situation:
            // a call ringing right now, which has to be answerable without
            // unlocking first. It used to be declared in the manifest, so
            // it applied to every launch — lock the phone with the app in
            // front and the power button handed the whole app back,
            // unlocked, to anybody holding it. Granted while ringing and
            // taken away again the moment that stops.
            val ringing = state.call?.state == CommuneState.CallPhase.Ringing
            androidx.compose.runtime.LaunchedEffect(ringing) {
                setShowWhenLocked(ringing)
                setTurnScreenOn(ringing)
            }

            // An installation that chose its delivery before the prompt
            // moved has no page left to ask from, so a session with a
            // delivery method and no permission is asked once per window.
            // The system stops showing the prompt after two refusals, so
            // this cannot nag.
            val deliveryChosen = state.phase == Phase.Session &&
                state.pushMode != PushManager.MODE_UNSET
            androidx.compose.runtime.LaunchedEffect(deliveryChosen) {
                if (deliveryChosen) state.ensureNotificationPermission?.invoke()
            }

            CommuneTheme {
                Surface(
                    modifier = Modifier.fillMaxSize(),
                    // The media viewer is black, and so is what shows
                    // behind the system bars around it.
                    color = if (state.viewerOpen) {
                        androidx.compose.ui.graphics.Color.Black
                    } else {
                        MaterialTheme.colorScheme.background
                    },
                ) {
                    // An automatic check nobody asked for is announced once,
                    // outside Settings, rather than left for somebody to
                    // stumble on there. `Updates.announcement` is cleared as
                    // soon as this shows it, so a recomposition (a rotation,
                    // say) does not show it twice.
                    val snackbarHostState = remember { SnackbarHostState() }
                    val announcement = Updates.announcement
                    androidx.compose.runtime.LaunchedEffect(announcement) {
                        val version = announcement ?: return@LaunchedEffect
                        val result = snackbarHostState.showSnackbar(
                            message = "Commune $version is available.",
                            actionLabel = "View",
                            duration = SnackbarDuration.Long,
                        )
                        Updates.dismissAnnouncement()
                        if (result == SnackbarResult.ActionPerformed) {
                            state.openAppSettings()
                        }
                    }

                    Box(Modifier.fillMaxSize()) {
                        androidx.compose.foundation.layout.Column(
                            Modifier.systemBarsPadding()
                        ) {
                            // A call put aside keeps a bar across the top of
                            // every page, so it can always be got back to and
                            // always be ended.
                            if (state.call != null && state.callMinimized) {
                                io.github.steeb_k.commune.ui.OngoingCallBar(state)
                            }
                            CommuneApp(state)
                        }
                        SnackbarHost(
                            hostState = snackbarHostState,
                            modifier = Modifier.align(Alignment.BottomCenter),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CommuneApp(state: CommuneState) {
    when (state.phase) {
        Phase.Loading -> LoadingScreen()
        Phase.Login -> LoginFlow(state)
        Phase.Session -> {
            // A call outranks every page: it is the thing happening —
            // until it is put aside on purpose, and then a bar across the
            // top of whatever page follows is the way back to it.
            if (state.call != null && !state.callMinimized) {
                io.github.steeb_k.commune.ui.CallScreen(state)
                return
            }
            VerificationDialog(state)
            io.github.steeb_k.commune.ui.MatrixLinkDialog(state)
            io.github.steeb_k.commune.ui.RefusedEditDialog(state)
            io.github.steeb_k.commune.ui.SharePickerDialog(state)
            io.github.steeb_k.commune.ui.SaveAgainDialog(state)
            val room = state.openRoom
            // A key produced from the setup screen takes over the
            // screen; one produced from settings shows in settings.
            val recoveryKey = state.recoveryKey?.takeIf { state.setupNeeded }
            if (state.addingAccount) {
                BackHandler { state.cancelAddAccount() }
                LoginFlow(state)
            } else if (recoveryKey != null) {
                io.github.steeb_k.commune.ui.RecoveryKeyScreen(state, recoveryKey)
            } else if (state.setupNeeded) {
                io.github.steeb_k.commune.ui.SessionSetupScreen(state)
            } else if (state.viewerOpen) {
                BackHandler { state.closeViewer() }
                MediaViewerScreen(state, onClose = { state.closeViewer() })
            } else if (state.pushBatteryPrompt && state.pushMode != PushManager.MODE_UNSET) {
                // Once a method is chosen: the battery question, shown once
                // and again from Settings.
                BackHandler { state.dismissPushBatteryPrompt() }
                io.github.steeb_k.commune.ui.PushBatteryPage(state)
            } else if (state.pushMode == PushManager.MODE_UNSET &&
                !AppPrefs.pushOnboardingDeferred
            ) {
                // First run. Back is "Decide Later", not the way out of
                // the application.
                BackHandler { state.deferPushOnboarding() }
                PushOnboardingScreen(state)
            } else if (state.pushSettingsOpen) {
                // The same page from Settings ▸ Notifications ▸ Delivery:
                // an ordinary page, which goes back to where it came from
                // without anything having to be chosen.
                BackHandler { state.closePushSettings() }
                PushOnboardingScreen(state, onBack = { state.closePushSettings() })
            } else if (state.appSettingsOpen) {
                BackHandler { state.closeAppSettings() }
                io.github.steeb_k.commune.ui.AppSettingsScreen(state)
            } else if (state.exploreOpen) {
                BackHandler { state.closeExplore() }
                ExploreScreen(state)
            } else if (state.devicesOpen) {
                BackHandler { state.closeDevices() }
                DevicesScreen(state)
            } else if (state.imagePacksOpen) {
                BackHandler { state.closeImagePacks() }
                io.github.steeb_k.commune.ui.ImagePacksScreen(state)
            } else if (state.ignoredUsersOpen) {
                BackHandler { state.closeIgnoredUsers() }
                io.github.steeb_k.commune.ui.IgnoredUsersScreen(state)
            } else if (state.settingsOpen) {
                BackHandler { state.settingsBack() }
                SettingsScreen(state)
            } else if (state.openSpace != null) {
                // To the space this one was opened from, when it is a
                // subspace, and to the room list otherwise.
                BackHandler { state.spaceBack() }
                SpaceScreen(state, state.openSpace!!)
            } else if (room == null) {
                SidebarScreen(state)
            } else if (room.category == io.github.steeb_k.commune.core.FfiRoomCategory.INVITED) {
                // An invitation is a question before it is a room: its own
                // page, which the room replaces once the invite is accepted.
                BackHandler { state.closeRoom() }
                io.github.steeb_k.commune.ui.InviteScreen(state, room)
            } else if (state.membersOpen) {
                BackHandler { state.closeMembers() }
                MembersScreen(state, room)
            } else if (state.historyKind != null) {
                BackHandler { state.closeHistory() }
                HistoryScreen(state, state.historyKind!!)
            } else if (state.addressesOpen) {
                BackHandler { state.closeAddresses() }
                io.github.steeb_k.commune.ui.AddressesScreen(state)
            } else if (state.serverAclOpen) {
                BackHandler { state.closeServerAcl() }
                io.github.steeb_k.commune.ui.ServerAclScreen(state)
            } else if (state.permissionsOpen) {
                BackHandler { state.closePermissions() }
                io.github.steeb_k.commune.ui.PermissionsScreen(state)
            } else if (state.roomDetailsOpen) {
                BackHandler { state.closeRoomDetails() }
                RoomDetailsScreen(state, room)
            } else if (state.roomSearchOpen) {
                BackHandler { state.closeRoomSearch() }
                RoomSearchScreen(state, room)
            } else if (state.pinnedOpen) {
                BackHandler { state.closePinned() }
                PinnedScreen(state, room)
            } else if (state.openThreadRoot != null) {
                BackHandler { state.threadBack() }
                ThreadScreen(state, room)
            } else {
                // Out of the history around a message first, to where the
                // room was before it was gone to; then out of the room.
                // Out of the history around a message first, to where the
                // room was before it was gone to — or to the search results
                // it was gone to from; then to the room a link was followed
                // out of; then out of the room.
                BackHandler { state.roomBack() }
                RoomScreen(state, room)
            }
        }
    }
}
