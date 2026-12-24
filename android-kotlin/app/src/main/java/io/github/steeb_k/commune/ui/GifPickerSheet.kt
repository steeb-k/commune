// The sticker/GIF picker: a bottom sheet with the account's sticker
// packs on one tab and the KLIPY GIF search on the other — the GTK
// sticker picker's two halves. Previews arrive as bytes or cache files
// from the core, decoded small; the full media shows in the room.
package io.github.steeb_k.commune.ui

import android.graphics.ImageDecoder
import android.graphics.drawable.Animatable
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.R
import io.github.steeb_k.commune.core.FfiGif
import io.github.steeb_k.commune.core.FfiSticker
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GifPickerSheet(state: CommuneState) {
    LaunchedEffect(Unit) { state.loadStickerPacks() }

    // The tab it was last on. An account that has never chosen opens on
    // the stickers when it has any and on the GIFs when it has none —
    // which, until the packs have loaded, is the GIFs when there is a GIF
    // service at all: the button used to open on an empty sticker tab for
    // everybody without packs, which is most people.
    val gifs = remember { io.github.steeb_k.commune.core.gifSearchAvailable() }
    val tab = when {
        !gifs -> 0
        state.pickerTab != null -> state.pickerTab ?: 0
        state.stickerPacksLoaded && state.stickerPacks.isNotEmpty() -> 0
        else -> 1
    }

    ModalBottomSheet(onDismissRequest = { state.closeGifPicker() }) {
        if (gifs) {
            TabRow(selectedTabIndex = tab) {
                Tab(
                    selected = tab == 0,
                    onClick = { state.rememberPickerTab(0) },
                    text = { Text("Stickers") },
                )
                Tab(
                    selected = tab == 1,
                    onClick = { state.rememberPickerTab(1) },
                    text = { Text("GIFs") },
                )
            }
        }

        when (tab) {
            0 -> StickerTab(state)
            else -> GifTab(state)
        }
    }
}

/// What a tab says when it has nothing to show: a line, and under it what
/// to do about it.
@Composable
private fun PickerNotice(title: String, detail: String? = null, error: Boolean = false) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
        modifier = Modifier.fillMaxWidth().height(240.dp).padding(horizontal = 32.dp),
    ) {
        Text(
            title,
            style = MaterialTheme.typography.titleMedium,
            color = if (error) {
                MaterialTheme.colorScheme.error
            } else {
                MaterialTheme.colorScheme.onSurface
            },
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
        if (detail != null) {
            Text(
                detail,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                modifier = Modifier.padding(top = 6.dp),
            )
        }
    }
}

@Composable
private fun StickerTab(state: CommuneState) {
    when {
        !state.stickerPacksLoaded ->
            LoadingRing(modifier = Modifier.fillMaxWidth().height(280.dp))

        state.stickerPacks.isEmpty() -> PickerNotice(
            "No stickers yet",
            "Make a sticker pack in Settings, under Stickers and Emoji, or turn on a " +
                "pack that a room you are in shares. Packs made in other apps show up " +
                "here too.",
        )

        else -> LazyVerticalGrid(
            columns = GridCells.Fixed(4),
            modifier = Modifier.fillMaxWidth().height(420.dp).padding(horizontal = 12.dp),
        ) {
            for (pack in state.stickerPacks) {
                item(key = "pack:${pack.name}", span = { GridItemSpan(maxLineSpan) }) {
                    Text(
                        pack.name,
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.padding(vertical = 8.dp),
                    )
                }
                items(pack.stickers.size, key = { "${pack.name}:${pack.stickers[it].url}" }) {
                    StickerCell(state, pack.stickers[it])
                }
            }
        }
    }
}

@Composable
private fun StickerCell(state: CommuneState, sticker: FfiSticker) {
    val path = state.stickerMedia[sticker.url]

    Box(
        modifier = Modifier
            .padding(4.dp)
            .fillMaxWidth()
            .aspectRatio(1f)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .clickable { state.sendSticker(sticker) },
        contentAlignment = Alignment.Center,
    ) {
        if (path != null) {
            MediaImage(
                path,
                contentDescription = sticker.body,
                modifier = Modifier.fillMaxWidth(),
                targetSizePx = 216,
            )
        }
    }
}

@Composable
private fun GifTab(state: CommuneState) {
    var query by remember { mutableStateOf("") }
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    val search = {
        if (query.isNotBlank() && !state.gifBusy) {
            keyboard?.hide()
            state.searchGifs(query.trim())
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            placeholder = { Text("Search GIFs") },
            singleLine = true,
            modifier = Modifier.weight(1f),
            // The keyboard's own key searches, as its magnifying glass
            // promises.
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                imeAction = androidx.compose.ui.text.input.ImeAction.Search,
            ),
            keyboardActions = androidx.compose.foundation.text.KeyboardActions(
                onSearch = { search() },
            ),
        )
        IconButton(
            enabled = query.isNotBlank() && !state.gifBusy,
            onClick = search,
        ) {
            Icon(
                painterResource(R.drawable.ic_system_search_symbolic),
                contentDescription = "Search",
            )
        }
    }

    when {
        state.gifResults.isEmpty() && state.gifBusy ->
            LoadingRing(modifier = Modifier.fillMaxWidth().height(280.dp))

        state.gifResults.isEmpty() && state.gifError != null -> PickerNotice(
            "The search did not work",
            state.gifError,
            error = true,
        )

        state.gifResults.isEmpty() && state.gifSearchedTerm != null -> PickerNotice(
            "No GIFs found",
            "Nothing matched \u201c${state.gifSearchedTerm}\u201d. Try other words.",
        )

        state.gifResults.isEmpty() -> PickerNotice(
            "Search for a GIF",
            "Type a word or two above and it is sent as soon as you tap one.",
        )

        else -> LazyVerticalGrid(
            columns = GridCells.Fixed(2),
            modifier = Modifier.fillMaxWidth().height(420.dp).padding(horizontal = 12.dp),
        ) {
            items(state.gifResults.size, key = { state.gifResults[it].id }) { index ->
                GifCell(state, state.gifResults[index])
                // The last row coming into view asks for the next page.
                if (index == state.gifResults.size - 1 && state.gifHasNext) {
                    LaunchedEffect(index) { state.loadMoreGifs() }
                }
            }
            // The next page on its way, or the reason it did not come.
            if (state.gifBusy) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    LoadingRing(modifier = Modifier.fillMaxWidth().height(56.dp))
                }
            } else if (state.gifError != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Text(
                        "Could not load more.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.padding(12.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun GifCell(state: CommuneState, gif: FfiGif) {
    val bytes = state.gifPreviews[gif.previewUrl]
    val drawable by produceState<Drawable?>(null, bytes) {
        value = bytes?.let { withContext(Dispatchers.IO) { decodePreview(it) } }
    }
    val ratio = if (gif.previewHeight > 0u) {
        gif.previewWidth.toFloat() / gif.previewHeight.toFloat()
    } else {
        1f
    }

    Box(
        modifier = Modifier
            .padding(4.dp)
            .fillMaxWidth()
            .aspectRatio(ratio.coerceIn(0.5f, 2f))
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .clickable { state.sendGif(gif) },
        contentAlignment = Alignment.Center,
    ) {
        drawable?.let { AnimatedPreview(it, gif.title, Modifier.matchParentSize()) }
    }
}

/// Decode a preview with the platform's decoder, which keeps the frames of
/// an animated WebP or GIF. `BitmapFactory` returns only the first one.
private fun decodePreview(bytes: ByteArray): Drawable? = try {
    ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes)))
} catch (_: Exception) {
    null
}

/// A picture that plays while it is on screen, cropped to fill its frame.
/// Drawn by Compose rather than by an `ImageView`, which paints past its
/// cell inside a lazy grid.
@Composable
private fun AnimatedPreview(drawable: Drawable, description: String?, modifier: Modifier) {
    var frame by remember(drawable) { mutableIntStateOf(0) }

    DisposableEffect(drawable) {
        val handler = Handler(Looper.getMainLooper())
        drawable.callback = object : Drawable.Callback {
            override fun invalidateDrawable(who: Drawable) {
                frame++
            }

            override fun scheduleDrawable(who: Drawable, what: Runnable, time: Long) {
                handler.postAtTime(what, who, time)
            }

            override fun unscheduleDrawable(who: Drawable, what: Runnable) {
                handler.removeCallbacks(what, who)
            }
        }
        (drawable as? Animatable)?.start()

        onDispose {
            (drawable as? Animatable)?.stop()
            drawable.callback = null
            handler.removeCallbacksAndMessages(drawable)
        }
    }

    Canvas(modifier.semantics { description?.let { contentDescription = it } }) {
        // Read so that a new frame draws again.
        frame
        val width = drawable.intrinsicWidth.coerceAtLeast(1)
        val height = drawable.intrinsicHeight.coerceAtLeast(1)
        val scale = maxOf(size.width / width, size.height / height)

        drawable.setBounds(0, 0, width, height)
        withTransform({
            translate((size.width - width * scale) / 2, (size.height - height * scale) / 2)
            scale(scale, scale, pivot = Offset.Zero)
        }) {
            drawable.draw(drawContext.canvas.nativeCanvas)
        }
    }
}
