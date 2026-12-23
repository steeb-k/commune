// What a picture, a video and a file look like inside a message bubble.
//
// A picture and a video take a frame of the shape the event declares from
// the first moment they are drawn, so the timeline does not move when the
// picture arrives; the frame shows the blurhash, then a small copy of the
// picture — never the original, which is fetched when it is opened — and
// it answers a tap from the start. Media that will not come says so and
// takes a tap to try again. See doc/android-room-screen.md.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.outlined.BrokenImage
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.MediaFiles
import io.github.steeb_k.commune.R
import io.github.steeb_k.commune.core.FfiEventKind
import io.github.steeb_k.commune.core.FfiRoom
import io.github.steeb_k.commune.core.FfiTimelineItem
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.roundToInt

/// The tallest a picture or a video stands in a bubble.
private val MAX_MEDIA_HEIGHT = 420.dp

/// The side of the small copy a bubble asks for, in pixels.
private const val PREVIEW_SIZE = 720

/// Width over height, as the event declares it; null when it does not, or
/// declares something no picture is.
private fun declaredRatio(media: FfiEventKind.Media): Float? {
    val width = media.width?.toFloat() ?: return null
    val height = media.height?.toFloat() ?: return null
    if (width <= 0f || height <= 0f) return null
    return (width / height).takeIf { it in 0.05f..20f }
}

/// Take the size a picture of the given shape has in a bubble, whatever is
/// inside: as wide as the bubble allows and as tall as that makes it, or
/// the tallest allowed and as wide as that makes it. Knowing this before
/// the picture is there is the whole point — the frame is the same size
/// with a blurhash in it as with the picture.
///
/// `natural` is how wide the picture itself is, when the frame should not
/// be drawn any wider than that: a small picture keeps its size instead of
/// being blown up to the width of the bubble.
private fun Modifier.mediaFrame(
    ratio: Float,
    maxHeight: Dp = MAX_MEDIA_HEIGHT,
    natural: Dp? = null,
): Modifier =
    layout { measurable, constraints ->
        val bounded = if (constraints.hasBoundedWidth) {
            constraints.maxWidth
        } else {
            320.dp.roundToPx()
        }
        val widest = if (natural != null) {
            minOf(bounded, natural.roundToPx())
        } else {
            bounded
        }
        val tallest = maxHeight.roundToPx()
        var width = widest
        var height = (width / ratio).roundToInt()
        if (height > tallest) {
            height = tallest
            // A very tall picture is cropped rather than drawn as a sliver.
            width = (height * ratio).roundToInt()
                .coerceAtLeast(minOf(120.dp.roundToPx(), widest))
                .coerceAtMost(widest)
        }
        height = height.coerceAtLeast(48.dp.roundToPx())
        val placeable = measurable.measure(Constraints.fixed(width, height))
        layout(width, height) { placeable.place(0, 0) }
    }

/// Whether the file may move: the kinds the platform decoder animates. A
/// small copy of one is a still, so these are followed by the original.
private fun mayAnimate(media: FfiEventKind.Media, name: String): Boolean {
    val mime = media.mimeType?.lowercase()
    if (mime == "image/gif" || mime == "image/webp") return true
    val lower = name.lowercase()
    return mime == null && (lower.endsWith(".gif") || lower.endsWith(".webp"))
}

/// The narrowest a small picture is drawn, so that it can still be seen
/// and pressed, and the widest a sticker is.
private val MIN_PICTURE_WIDTH = 96.dp
private val MAX_STICKER_WIDTH = 160.dp

/// How wide a picture is drawn at most, from the width it declares: a
/// pixel of the picture to a density-independent pixel of the screen, so a
/// 64-pixel emoji-sized image stays small and a photo, which is always
/// wider than the bubble, still fills it. A sticker stops at sticker size
/// whatever it declares. Null when the event declares no width.
private fun naturalWidth(media: FfiEventKind.Media): Dp? {
    val declared = media.width?.toInt()?.takeIf { it > 0 }
    return when {
        media.isSticker -> minOf(declared ?: Int.MAX_VALUE, MAX_STICKER_WIDTH.value.toInt()).dp
        declared == null -> null
        else -> declared.dp
    }?.coerceAtLeast(MIN_PICTURE_WIDTH)
}

/// The name of the file behind a media message: its `filename`, and the
/// body only where the event has none.
private fun fileName(event: FfiTimelineItem.Event): String =
    (event.kind as? FfiEventKind.Media)?.filename?.takeIf { it.isNotBlank() } ?: event.body

/// What a frame says when its media did not come.
@Composable
private fun BrokenNotice(text: String) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier.padding(12.dp),
    ) {
        Icon(
            Icons.Outlined.BrokenImage,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.size(32.dp),
        )
        Spacer(Modifier.height(6.dp))
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            "Tap to try again",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

/// A picture in a bubble — an image, a GIF or a sticker.
///
/// `tap` is the bubble's own wrapper for a child's tap, which selects the
/// message instead while messages are being selected. The tap and the long
/// press are taken by a layer over the picture rather than by the picture:
/// a moving picture is drawn by a platform view, and a GIF could not be
/// opened.
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ImageBubble(
    state: CommuneState,
    room: FfiRoom,
    event: FfiTimelineItem.Event,
    tap: (() -> Unit) -> () -> Unit,
    onLongPress: () -> Unit,
    onOpen: () -> Unit,
) {
    val media = event.kind as? FfiEventKind.Media ?: return
    var path by remember(event.uniqueId) { mutableStateOf<String?>(null) }
    var failed by remember(event.uniqueId) { mutableStateOf(false) }
    var attempt by remember(event.uniqueId) { mutableIntStateOf(0) }

    LaunchedEffect(event.uniqueId, attempt) {
        failed = false
        val small = try {
            state.app.getTimelineMediaPreview(room.roomId, event.uniqueId, PREVIEW_SIZE.toUInt())
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }
        if (small == null) {
            failed = path == null
            return@LaunchedEffect
        }
        path = small
        if (mayAnimate(media, fileName(event))) {
            val original = try {
                state.app.getTimelineMedia(room.roomId, event.uniqueId)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
            if (original != null) path = original
        }
    }

    val ratio = declaredRatio(media)
    val current = path
    val broken = failed && current == null
    Box(
        modifier = Modifier
            .padding(bottom = 4.dp)
            .then(
                when {
                    ratio != null -> Modifier.mediaFrame(ratio, natural = naturalWidth(media))
                    // No declared size: a stand-in until the picture says
                    // what shape it is. This is the one case that still
                    // moves the timeline, once.
                    current == null -> Modifier.fillMaxWidth().height(200.dp)
                    else -> Modifier.fillMaxWidth().heightIn(max = MAX_MEDIA_HEIGHT)
                }
            )
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        if (ratio != null || current == null) {
            media.blurhash?.let { hash ->
                BlurhashImage(hash, contentDescription = null, modifier = Modifier.matchParentSize())
            }
        }
        if (current != null) {
            // Media fills its frame. The frame is the bubble's width for
            // anything as wide as a photo and the picture's own width for
            // a small one, which used to be scaled up to the bubble.
            MediaImage(
                current,
                contentDescription = media.caption ?: fileName(event),
                modifier = if (ratio != null) {
                    Modifier.matchParentSize()
                } else {
                    Modifier.fillMaxWidth().heightIn(max = MAX_MEDIA_HEIGHT)
                },
                targetSizePx = PREVIEW_SIZE,
                fill = ratio != null,
            )
        } else if (broken) {
            BrokenNotice("Could not load the picture")
        } else if (media.blurhash == null) {
            CircularProgressIndicator(
                strokeWidth = 2.dp,
                modifier = Modifier.size(24.dp),
            )
        }
        Box(
            modifier = Modifier
                .matchParentSize()
                .combinedClickable(
                    onClick = tap { if (broken) attempt += 1 else onOpen() },
                    onLongClick = onLongPress,
                ),
        )
    }
}

/// A video in a bubble: the still the event carries, or its blurhash, or
/// a dark frame when it carries neither, with the play button over it and
/// how long it runs and how big it is in the corner. The video itself is
/// fetched only when it is played, by the viewer, which is also where a
/// video that will not come says so.
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun VideoBubble(
    state: CommuneState,
    room: FfiRoom,
    event: FfiTimelineItem.Event,
    tap: (() -> Unit) -> () -> Unit,
    onLongPress: () -> Unit,
) {
    val media = event.kind as? FfiEventKind.Media ?: return
    var poster by remember(event.uniqueId) { mutableStateOf<String?>(null) }
    LaunchedEffect(event.uniqueId) {
        poster = try {
            state.app.getTimelineMediaThumbnail(
                room.roomId,
                event.uniqueId,
                PREVIEW_SIZE.toUInt(),
            )
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }
    }

    Box(
        modifier = Modifier
            .padding(bottom = 4.dp)
            .mediaFrame(declaredRatio(media) ?: (16f / 9f))
            .clip(RoundedCornerShape(8.dp))
            .background(Color(0xFF202020)),
        contentAlignment = Alignment.Center,
    ) {
        media.blurhash?.let { hash ->
            BlurhashImage(hash, contentDescription = null, modifier = Modifier.matchParentSize())
        }
        poster?.let {
            MediaImage(
                it,
                contentDescription = media.caption ?: fileName(event),
                modifier = Modifier.matchParentSize(),
                targetSizePx = PREVIEW_SIZE,
                fill = true,
            )
        }
        Icon(
            painterResource(R.drawable.ic_play_symbolic),
            contentDescription = "Play",
            tint = Color.White,
            modifier = Modifier
                .size(56.dp)
                .clip(CircleShape)
                .background(Color.Black.copy(alpha = 0.45f))
                .padding(12.dp),
        )
        val detail = listOfNotNull(
            media.durationMs?.let { MediaFiles.formatDuration(it.toLong()) },
            media.size?.let { MediaFiles.formatSize(it.toLong()) },
        ).joinToString(" · ")
        if (detail.isNotEmpty()) {
            Text(
                detail,
                style = MaterialTheme.typography.labelSmall,
                color = Color.White,
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .padding(6.dp)
                    .clip(RoundedCornerShape(4.dp))
                    .background(Color.Black.copy(alpha = 0.55f))
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            )
        }
        Box(
            modifier = Modifier
                .matchParentSize()
                .combinedClickable(
                    onClick = tap { state.openMediaPlayer(event) },
                    onLongClick = onLongPress,
                ),
        )
    }
}

/// A file in a bubble: its name and size beside a save button, as the GTK
/// file row. A tap fetches it and hands it to whatever the system opens
/// that kind of file with; the glyph is a spinner while that is on its way.
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun FileBubbleRow(
    state: CommuneState,
    event: FfiTimelineItem.Event,
    tap: (() -> Unit) -> () -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val media = event.kind as? FfiEventKind.Media
    val opening = state.openingFiles.containsKey(event.uniqueId)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .combinedClickable(
                onClick = tap { state.openTimelineFile(event) },
                onLongClick = onLongPress,
            ),
    ) {
        if (opening) {
            CircularProgressIndicator(
                strokeWidth = 2.dp,
                modifier = Modifier.size(20.dp),
            )
        } else {
            Icon(
                Icons.AutoMirrored.Filled.InsertDriveFile,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(20.dp),
            )
        }
        Spacer(Modifier.size(6.dp))
        Column(modifier = Modifier.weight(1f, fill = false)) {
            Text(
                fileName(event),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            val detail = listOfNotNull(
                media?.size?.let { MediaFiles.formatSize(it.toLong()) },
                if (opening) "Downloading…" else null,
            ).joinToString(" · ")
            if (detail.isNotEmpty()) {
                Text(
                    detail,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Spacer(Modifier.size(4.dp))
        IconButton(
            onClick = { state.saveEventMedia(event) },
            modifier = Modifier.size(36.dp),
        ) {
            Icon(
                painterResource(R.drawable.ic_save_symbolic),
                contentDescription = "Save File",
                tint = MaterialTheme.colorScheme.primary,
            )
        }
    }
}
