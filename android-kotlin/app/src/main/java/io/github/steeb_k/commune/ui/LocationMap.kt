// A shared location is a place, and a place wants a picture of itself.
// The GTK app draws one with libshumate; this draws the same OpenStreetMap
// tile by hand, because the project takes no map SDK and no image-loading
// library for one bubble.
package io.github.steeb_k.commune.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Place
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.URL
import kotlin.math.PI
import kotlin.math.asinh
import kotlin.math.floor
import kotlin.math.tan

/// Close enough to read a street name, which is what a shared location is
/// for.
private const val ZOOM = 16

/// A tile is 256 pixels square, by the slippy-map convention every tile
/// server follows.
private const val TILE = 256

/// The tiles already fetched. A room full of locations must not re-fetch a
/// tile every time its bubble scrolls back into view — the OpenStreetMap
/// tile policy asks that of anybody using it, and it is the right thing
/// anyway.
private val tiles = LruCache<String, Bitmap>(32)

/// Where a point sits on the world map at [ZOOM], in tiles. The whole
/// number is which tile; the fraction is where in it.
private fun tileOf(latitude: Double, longitude: Double): Pair<Double, Double> {
    val scale = 1 shl ZOOM
    val x = (longitude + 180.0) / 360.0 * scale
    val radians = latitude * PI / 180.0
    val y = (1.0 - asinh(tan(radians)) / PI) / 2.0 * scale
    return x to y
}

/// The latitude and longitude out of a `geo:` URI, which may carry an
/// accuracy or other parameters after them.
internal fun parseGeoUri(uri: String): Pair<Double, Double>? {
    val body = uri.removePrefix("geo:").substringBefore(';').substringBefore('?')
    val parts = body.split(',')
    if (parts.size < 2) return null
    val latitude = parts[0].trim().toDoubleOrNull() ?: return null
    val longitude = parts[1].trim().toDoubleOrNull() ?: return null
    if (latitude !in -90.0..90.0 || longitude !in -180.0..180.0) return null
    return latitude to longitude
}

/// One tile, from the cache or from the tile server. Null when it could
/// not be fetched.
private fun fetchTile(column: Int, row: Int): Bitmap? {
    val scale = 1 shl ZOOM
    if (row < 0 || row >= scale) return null
    // The map wraps around the date line; it does not wrap over a pole.
    val key = "$ZOOM/${((column % scale) + scale) % scale}/$row"
    tiles.get(key)?.let { return it }
    return try {
        val connection = URL("https://tile.openstreetmap.org/$key.png")
            .openConnection() as java.net.HttpURLConnection
        // The tile policy asks that every client identify itself.
        connection.setRequestProperty(
            "User-Agent",
            "Commune/1.0 (Matrix client; +https://github.com/steeb-k/commune)",
        )
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        connection.inputStream.use { BitmapFactory.decodeStream(it) }
    } catch (_: Exception) {
        // No tile is a bubble without a picture, not a broken one.
        null
    }?.also { tiles.put(key, it) }
}

/// Which tiles a [TILE]-pixel square centered on the point covers, and
/// where each goes in it: the column, the row, and the offset of the
/// tile's corner from the square's, in pixels. One tile when the point is
/// at the very middle of its tile, four otherwise.
internal fun tilesAround(tileX: Double, tileY: Double): List<TilePlace> {
    val left = floor(tileX * TILE).toInt() - TILE / 2
    val top = floor(tileY * TILE).toInt() - TILE / 2
    val places = ArrayList<TilePlace>(4)
    for (row in Math.floorDiv(top, TILE)..Math.floorDiv(top + TILE - 1, TILE)) {
        for (column in Math.floorDiv(left, TILE)..Math.floorDiv(left + TILE - 1, TILE)) {
            places += TilePlace(column, row, column * TILE - left, row * TILE - top)
        }
    }
    return places
}

internal data class TilePlace(val column: Int, val row: Int, val x: Int, val y: Int)

/// A picture of the map with the point at its center, or null when not
/// one tile of it could be fetched.
///
/// The bubble used to show the one tile the point falls in, with the pin
/// wherever in that tile the point happened to be: at an edge as often as
/// not, and for a point near the bottom of its tile the pin, which is
/// drawn upwards from its point, was mostly outside the picture. The
/// picture is now cut out of the tiles around the point — up to four — so
/// that the point is the middle of it.
private fun centeredMap(tileX: Double, tileY: Double): Bitmap? {
    val picture = Bitmap.createBitmap(TILE, TILE, Bitmap.Config.ARGB_8888)
    val canvas = android.graphics.Canvas(picture)
    canvas.drawColor(android.graphics.Color.rgb(0xE8, 0xE4, 0xDC))
    var drawn = 0
    for (place in tilesAround(tileX, tileY)) {
        val tile = fetchTile(place.column, place.row) ?: continue
        canvas.drawBitmap(tile, place.x.toFloat(), place.y.toFloat(), null)
        drawn++
    }
    return picture.takeIf { drawn > 0 }
}

@Composable
fun LocationMap(geoUri: String, modifier: Modifier = Modifier) {
    val point = remember(geoUri) { parseGeoUri(geoUri) }
    if (point == null) {
        // Not a location this can draw; the caller still offers the link.
        return
    }
    val (latitude, longitude) = point
    val (tileX, tileY) = remember(geoUri) { tileOf(latitude, longitude) }

    var bitmap by remember(geoUri) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(geoUri) {
        bitmap = withContext(Dispatchers.IO) { centeredMap(tileX, tileY) }
    }

    BoxWithConstraints(
        modifier = modifier
            .width(240.dp)
            .background(MaterialTheme.colorScheme.surfaceVariant),
    ) {
        val side = maxWidth
        Box(modifier = Modifier.size(side)) {
            val picture = bitmap
            if (picture != null) {
                Image(
                    bitmap = picture.asImageBitmap(),
                    contentDescription = "Map of the shared location",
                    contentScale = ContentScale.FillBounds,
                    modifier = Modifier.fillMaxSize(),
                )
                // The point is the middle of the picture, and the pin's
                // point — the bottom of its drawing — goes on it.
                Icon(
                    Icons.Filled.Place,
                    contentDescription = null,
                    // The same red under either theme: the map is drawn
                    // light whatever the theme is, and the dark theme's
                    // error color is a pale pink that is lost on it.
                    tint = androidx.compose.ui.graphics.Color(0xFFD32F2F),
                    modifier = Modifier
                        .size(36.dp)
                        .offset(x = side / 2 - 18.dp, y = side / 2 - 34.dp),
                )
            } else {
                Text(
                    "Loading the map…",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.align(Alignment.Center),
                )
            }
        }
    }
}

/// A `geo:` URI as a person reads a place: the two coordinates to five
/// places, which is about a meter, and how far off they may be when the
/// URI says. Null when it is not a location.
internal fun describeGeoUri(uri: String): String? {
    val (latitude, longitude) = parseGeoUri(uri) ?: return null
    val place = String.format(java.util.Locale.US, "%.5f, %.5f", latitude, longitude)
    val accuracy = uri.substringAfter(';', "").split(';')
        .firstOrNull { it.startsWith("u=") }
        ?.removePrefix("u=")?.toDoubleOrNull()
        ?: return place
    return "$place · accurate to ${Math.round(accuracy)} m"
}

/// The tile a point falls in, at [ZOOM]. Exposed for the tests.
internal fun tileIndexFor(latitude: Double, longitude: Double): Pair<Int, Int> {
    val (x, y) = tileOf(latitude, longitude)
    return floor(x).toInt() to floor(y).toInt()
}
