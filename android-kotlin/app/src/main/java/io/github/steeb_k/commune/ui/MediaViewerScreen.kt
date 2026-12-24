// The media viewer: pictures over black, a gallery of them a swipe away
// on either side, pinch to zoom and drag the zoomed picture around inside
// its own edges, double-tap to zoom in and out, the bar's arrow, back or a
// swipe up or down to leave — the GTK media viewer's job, with the
// gestures Android hands feel around for.
//
// It opens before the file it shows has been fetched: a page draws the
// small picture the timeline already had, says that the rest is on its
// way, and says so when it did not come. A bar across the top carries the
// way back, what the page is, and saving and sharing it; a tap puts the
// bar away and brings it back.
package io.github.steeb_k.commune.ui

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import android.app.Activity
import android.content.ContextWrapper
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.outlined.BrokenImage
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.MediaFiles
import io.github.steeb_k.commune.MediaLoad
import io.github.steeb_k.commune.MediaProgress
import io.github.steeb_k.commune.R
import io.github.steeb_k.commune.ViewerPage
import kotlin.concurrent.thread
import kotlinx.coroutines.launch

/// How far a picture can be zoomed in, as a multiple of fitting the screen.
private const val MAX_SCALE = 8f
/// How far a double tap zooms in.
private const val DOUBLE_TAP_SCALE = 3f
/// How long the double-tap zoom takes, in ms.
private const val ZOOM_ANIMATION_MS = 250

@Composable
fun MediaViewerScreen(state: CommuneState, onClose: () -> Unit) {
    val gallery = state.viewerPages
    if (gallery.isEmpty()) return
    val pagerState = rememberPagerState(
        initialPage = state.viewerIndex.coerceIn(0, gallery.lastIndex),
    ) { gallery.size }
    val context = LocalContext.current

    // The bar across the top: there when the viewer opens, so there is
    // always a visible way out, and put away and brought back by a tap.
    var chrome by remember { mutableStateOf(true) }
    DarkSystemBars()

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        // The pager takes the horizontal swipes a page leaves alone: those
        // on a picture at its natural size. A zoomed picture keeps its
        // drags.
        HorizontalPager(
            state = pagerState,
            modifier = Modifier.fillMaxSize(),
            beyondViewportPageCount = 1,
            key = { gallery[it].key },
        ) { index ->
            val page = gallery[index]
            // A page asks for its own file when it is the one on screen —
            // not when it is merely next door, where it draws its small
            // copy: on a slow link two neighbors' originals would be taking
            // from the one being looked at. The state keeps the fetch, so
            // a page that comes back finds it where it stood.
            val current = pagerState.currentPage == index
            LaunchedEffect(page.key, current) {
                if (current) state.loadViewerPage(page)
            }
            val load = state.viewerLoads[page.key]
            val progress = state.viewerProgress[page.key]
            val retry = { state.loadViewerPage(page, retry = true) }
            if (page.isVideo) {
                PlayerPage(page, load, progress, retry, onClose) { chrome = it }
            } else {
                ImagePage(page, load, progress, retry, onClose) { chrome = !chrome }
            }
        }

        if (chrome) {
            val index = pagerState.currentPage.coerceIn(0, gallery.lastIndex)
            val page = gallery[index]
            val ready = (state.viewerLoads[page.key] as? MediaLoad.Ready)?.path
            ViewerBar(
                page = page,
                position = if (gallery.size > 1) "${index + 1} of ${gallery.size}" else null,
                onClose = onClose,
                onSave = ready?.let { path -> { state.saveViewerPage(page, path) } },
                onShare = ready?.let { path ->
                    {
                        // Off the main thread: offering the file may copy it.
                        thread {
                            MediaFiles.share(
                                context.applicationContext,
                                path,
                                page.title,
                                page.mime,
                            )?.let { state.toast(it) }
                        }
                        Unit
                    }
                },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

/// Light glyphs in the system bars for as long as the viewer is up: it is
/// black whatever the theme, and the bars of a light theme carried dark
/// glyphs onto it. What they were is put back on the way out.
@Composable
private fun DarkSystemBars() {
    val view = LocalView.current
    DisposableEffect(view) {
        var context = view.context
        while (context is ContextWrapper && context !is Activity) {
            context = context.baseContext
        }
        val controller = (context as? Activity)?.window?.let {
            WindowCompat.getInsetsController(it, view)
        }
        val lightStatus = controller?.isAppearanceLightStatusBars
        val lightNavigation = controller?.isAppearanceLightNavigationBars
        controller?.isAppearanceLightStatusBars = false
        controller?.isAppearanceLightNavigationBars = false
        onDispose {
            lightStatus?.let { controller?.isAppearanceLightStatusBars = it }
            lightNavigation?.let { controller?.isAppearanceLightNavigationBars = it }
        }
    }
}

/// The viewer's bar: the way back, what is on the page — its file name,
/// where it sits among the others, who sent it and when — and saving or
/// sharing it, which wait for the file to be there.
@Composable
private fun ViewerBar(
    page: ViewerPage,
    position: String?,
    onClose: () -> Unit,
    onSave: (() -> Unit)?,
    onShare: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .fillMaxWidth()
            .background(Color.Black.copy(alpha = 0.6f))
            // Its own taps, not the page's underneath.
            .pointerInput(Unit) { detectTapGestures { } }
            .padding(horizontal = 4.dp, vertical = 4.dp),
    ) {
        IconButton(onClick = onClose) {
            Icon(
                Icons.AutoMirrored.Filled.ArrowBack,
                contentDescription = "Back",
                tint = Color.White,
            )
        }
        Column(modifier = Modifier.weight(1f).padding(horizontal = 4.dp)) {
            if (page.title.isNotBlank()) {
                Text(
                    page.title,
                    style = MaterialTheme.typography.titleSmall,
                    color = Color.White,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            val detail = listOfNotNull(position, page.subtitle.ifBlank { null })
                .joinToString(" · ")
            if (detail.isNotEmpty()) {
                Text(
                    detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = Color.White.copy(alpha = 0.75f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        IconButton(onClick = { onSave?.invoke() }, enabled = onSave != null) {
            Icon(
                painterResource(R.drawable.ic_save_symbolic),
                contentDescription = "Save",
                tint = Color.White.copy(alpha = if (onSave != null) 1f else 0.35f),
            )
        }
        IconButton(onClick = { onShare?.invoke() }, enabled = onShare != null) {
            Icon(
                Icons.Filled.Share,
                contentDescription = "Share",
                tint = Color.White.copy(alpha = if (onShare != null) 1f else 0.35f),
            )
        }
    }
}

/// What a page says while its file is on the way: what is being waited
/// for and how much of it. Until the core has said anything — and for a
/// fetch it answers from the device, which never says anything — that is a
/// spinner and the size the sender declared. Once the homeserver has
/// begun to answer it is a bar that fills and "12.3 of 23.9 MB", or, from a
/// homeserver that does not say how much is coming, the spinner and what
/// has arrived so far (doc/android-room-screen.md, "Media in the room").
/// A fetch that picks up a download that stopped short begins its bar where
/// that one ended and is labeled "Resuming".
@Composable
private fun LoadingNotice(
    page: ViewerPage,
    label: String,
    progress: MediaProgress? = null,
    onCancel: (() -> Unit)? = null,
) {
    val fraction = progress?.let { MediaFiles.progressFraction(it.received, it.total) }
    val amount = when {
        progress == null -> page.size?.let { MediaFiles.formatSize(it) }
        fraction != null -> MediaFiles.formatProgress(progress.received, progress.total ?: 0)
        // No total from the homeserver: the sender's word for it, if it
        // is not already behind what has arrived.
        else -> page.size?.takeIf { it >= progress.received }
            ?.let { MediaFiles.formatProgress(progress.received, it) }
            ?: MediaFiles.formatSize(progress.received)
    }
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier
            .clip(RoundedCornerShape(12.dp))
            .background(Color.Black.copy(alpha = 0.55f))
            .padding(horizontal = 20.dp, vertical = 16.dp),
    ) {
        if (fraction != null) {
            LinearProgressIndicator(
                progress = { fraction },
                color = Color.White,
                trackColor = Color.White.copy(alpha = 0.3f),
                modifier = Modifier.width(200.dp),
            )
        } else {
            CircularProgressIndicator(color = Color.White)
        }
        Spacer(Modifier.height(12.dp))
        Text(
            // A fetch that goes on from what an earlier one left says so:
            // the bar does not begin empty, and this is why.
            listOfNotNull(
                if (progress != null && progress.resumedFrom > 0) "Resuming" else label,
                amount,
            ).joinToString(" · "),
            style = MaterialTheme.typography.bodyMedium,
            color = Color.White,
        )
        if (onCancel != null) {
            Spacer(Modifier.height(8.dp))
            TextButton(onClick = onCancel) { Text("Cancel", color = Color.White) }
        }
    }
}

/// What a page says when its file did not come, with the way to ask again.
@Composable
private fun FailedNotice(load: MediaLoad.Failed, what: String, onRetry: () -> Unit) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier
            .clip(RoundedCornerShape(12.dp))
            .background(Color.Black.copy(alpha = 0.55f))
            .padding(horizontal = 20.dp, vertical = 16.dp),
    ) {
        Icon(
            Icons.Outlined.BrokenImage,
            contentDescription = null,
            tint = Color.White,
            modifier = Modifier.size(40.dp),
        )
        Spacer(Modifier.height(12.dp))
        Text(
            if (load.gone) {
                "This $what is no longer available"
            } else {
                "Could not download the $what"
            },
            style = MaterialTheme.typography.bodyMedium,
            color = Color.White,
        )
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = onRetry) { Text("Try Again", color = Color.White) }
    }
}

/// One picture: its small copy at once, the picture itself over it when
/// that has been fetched, fitted to the page and zoomable from there.
/// Pinching zooms about the fingers and a double tap about itself; a
/// zoomed picture drags within its own edges and no further; at its
/// natural size a sideways drag is left to the pager. A single tap puts
/// the bar away or brings it back — it used to close the viewer, which is
/// what a double tap a little too slow did instead of zooming.
@Composable
private fun ImagePage(
    page: ViewerPage,
    load: MediaLoad?,
    progress: MediaProgress?,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    onTap: () -> Unit,
) {
    val preview by produceState<String?>(null, page.key) {
        value = page.preview?.invoke()
    }
    val full = (load as? MediaLoad.Ready)?.path
    // Whether the picture itself has been decoded and drawn; until then
    // the small copy stays underneath, so the page never blinks to black
    // between the two.
    var fullShown by remember(page.key, full) { mutableStateOf(false) }
    var scale by remember(page.key) { mutableFloatStateOf(1f) }
    var offset by remember(page.key) { mutableStateOf(Offset.Zero) }
    // How far a vertical swipe has pulled the picture at its natural size:
    // the GTK viewer's swipe to close, which follows the finger and lets
    // go past a quarter of the screen.
    var pull by remember(page.key) { mutableFloatStateOf(0f) }
    var imageSize by remember(page.key) { mutableStateOf<IntSize?>(null) }
    var pageSize by remember { mutableStateOf(IntSize.Zero) }
    val scope = rememberCoroutineScope()

    /// Keep the picture's edges at or beyond the page's: the size the
    /// picture fits the page at, scaled, less the page, is how far it can
    /// go either way.
    fun clamp(candidate: Offset, atScale: Float): Offset {
        val picture = imageSize
        if (picture == null || picture.width == 0 || picture.height == 0 ||
            pageSize.width == 0 || pageSize.height == 0
        ) {
            return Offset.Zero
        }
        val aspect = picture.width.toFloat() / picture.height
        val fittedWidth = minOf(pageSize.width.toFloat(), pageSize.height * aspect)
        val fittedHeight = fittedWidth / aspect
        val maxX = ((fittedWidth * atScale - pageSize.width) / 2f).coerceAtLeast(0f)
        val maxY = ((fittedHeight * atScale - pageSize.height) / 2f).coerceAtLeast(0f)
        return Offset(
            candidate.x.coerceIn(-maxX, maxX),
            candidate.y.coerceIn(-maxY, maxY),
        )
    }

    /// A double tap zooms in on the spot under it, or back out to fit,
    /// as the messaging apps around this one do.
    fun toggleZoom(tap: Offset) {
        val fromScale = scale
        val fromOffset = offset
        val toScale = if (scale > 1f) 1f else DOUBLE_TAP_SCALE
        val toOffset = if (toScale == 1f) {
            Offset.Zero
        } else {
            val center = Offset(pageSize.width / 2f, pageSize.height / 2f)
            val focus = tap - center
            clamp((fromOffset - focus) * (toScale / fromScale) + focus, toScale)
        }
        scope.launch {
            animate(0f, 1f, animationSpec = tween(ZOOM_ANIMATION_MS)) { t, _ ->
                scale = fromScale + (toScale - fromScale) * t
                offset = fromOffset + (toOffset - fromOffset) * t
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { pageSize = it }
            .pointerInput(page.key) {
                detectTapGestures(
                    onTap = { onTap() },
                    onDoubleTap = { toggleZoom(it) },
                )
            }
            .pointerInput(page.key) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    // Where a single finger has gone since it landed, and
                    // whether that became a vertical pull.
                    var travelled = Offset.Zero
                    var pulling = false
                    while (true) {
                        val event = awaitPointerEvent()
                        val pressed = event.changes.filter { it.pressed }
                        if (pressed.isEmpty()) break

                        val zoomChange = event.calculateZoom()
                        val pan = event.calculatePan()
                        if (zoomChange == 1f && pan == Offset.Zero) continue

                        val pinching = pressed.size > 1
                        if (!pinching && scale <= 1f) {
                            // A single finger on a picture at its natural
                            // size: sideways it is the pager's swipe, not
                            // ours; up or down it pulls the picture along.
                            travelled += pan
                            if (!pulling) {
                                val vertical = kotlin.math.abs(travelled.y)
                                if (vertical < viewConfiguration.touchSlop ||
                                    vertical < kotlin.math.abs(travelled.x)
                                ) {
                                    continue
                                }
                                pulling = true
                            }
                            pull += pan.y
                            event.changes.forEach {
                                if (it.positionChanged()) it.consume()
                            }
                            continue
                        }

                        val newScale = (scale * zoomChange).coerceIn(1f, MAX_SCALE)
                        // Zoom about the fingers: the spot under them stays
                        // under them, then the pan moves everything.
                        val center = Offset(size.width / 2f, size.height / 2f)
                        val focus = event.calculateCentroid() - center
                        val grown = newScale / scale
                        offset = clamp((offset - focus) * grown + focus + pan, newScale)
                        scale = newScale

                        event.changes.forEach {
                            if (it.positionChanged()) it.consume()
                        }
                    }

                    if (pulling) {
                        // Let go far enough and the picture is dismissed;
                        // otherwise it settles back where it was.
                        if (kotlin.math.abs(pull) > size.height / 4f) {
                            onClose()
                        } else {
                            val from = pull
                            scope.launch {
                                animate(from, 0f) { value, _ -> pull = value }
                            }
                        }
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer(
                    scaleX = scale,
                    scaleY = scale,
                    translationX = offset.x,
                    translationY = offset.y + pull,
                ),
        ) {
            val small = preview
            if (small != null && small != full && !fullShown) {
                MediaImage(
                    small,
                    contentDescription = null,
                    targetSizePx = 1080,
                    onSize = { if (!fullShown) imageSize = it },
                    modifier = Modifier.fillMaxSize(),
                )
            }
            if (full != null) {
                MediaImage(
                    full,
                    contentDescription = page.title.ifBlank { null },
                    targetSizePx = 2160,
                    onSize = {
                        imageSize = it
                        fullShown = true
                    },
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }

        when (load) {
            MediaLoad.Loading -> if (preview == null) {
                LoadingNotice(page, "Loading", progress)
            } else {
                // The small copy is already a picture to look at; the
                // ring only says a sharper one is coming, and fills once
                // the core says how much of it has.
                val ring = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 32.dp)
                    .size(28.dp)
                val fraction =
                    progress?.let { MediaFiles.progressFraction(it.received, it.total) }
                if (fraction != null) {
                    CircularProgressIndicator(
                        progress = { fraction },
                        color = Color.White,
                        trackColor = Color.White.copy(alpha = 0.3f),
                        strokeWidth = 3.dp,
                        modifier = ring,
                    )
                } else {
                    CircularProgressIndicator(
                        color = Color.White,
                        strokeWidth = 3.dp,
                        modifier = ring,
                    )
                }
            }
            is MediaLoad.Failed -> FailedNotice(load, "picture", onRetry)
            // Ready, or a neighbor that has not been asked for yet.
            else -> {}
        }
    }
}


/// A video or an audio: the still it carries and what the fetch is doing
/// until the file is there, then the player. Leaving the viewer stops the
/// fetch, so Cancel is the way out and nothing more.
@Composable
private fun PlayerPage(
    page: ViewerPage,
    load: MediaLoad?,
    progress: MediaProgress?,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    onControls: (Boolean) -> Unit,
) {
    if (load is MediaLoad.Ready) {
        PlayerScreen(load.path, onControls)
        return
    }

    val poster by produceState<String?>(null, page.key) {
        value = page.preview?.invoke()
    }
    // Nothing here puts the bar away, so make sure it is up.
    LaunchedEffect(page.key) { onControls(true) }
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center,
    ) {
        poster?.let {
            MediaImage(
                it,
                contentDescription = null,
                targetSizePx = 1080,
                modifier = Modifier.fillMaxSize(),
            )
        }
        when (load) {
            is MediaLoad.Failed -> FailedNotice(load, "file", onRetry)
            else -> LoadingNotice(page, "Downloading", progress, onCancel = onClose)
        }
    }
}

/// Video or audio playback over black, with the player's own controls.
/// The viewer's bar comes and goes with them.
@Composable
private fun PlayerScreen(path: String, onControls: (Boolean) -> Unit) {
    val context = LocalContext.current
    val player = remember(path) {
        androidx.media3.exoplayer.ExoPlayer.Builder(context).build().apply {
            setMediaItem(androidx.media3.common.MediaItem.fromUri(android.net.Uri.fromFile(java.io.File(path))))
            prepare()
            playWhenReady = true
        }
    }
    DisposableEffect(path) {
        onDispose { player.release() }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
        contentAlignment = Alignment.Center,
    ) {
        androidx.compose.ui.viewinterop.AndroidView(
            factory = { viewContext ->
                androidx.media3.ui.PlayerView(viewContext).apply {
                    this.player = player
                    setShowNextButton(false)
                    setShowPreviousButton(false)
                    setControllerVisibilityListener(
                        androidx.media3.ui.PlayerView.ControllerVisibilityListener { visibility ->
                            onControls(visibility == android.view.View.VISIBLE)
                        }
                    )
                }
            },
            modifier = Modifier.fillMaxSize(),
        )
    }
}
