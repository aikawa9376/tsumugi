package io.github.aikawa9376.tsumugi.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A picture of a conversation: `whole`, or the small copy a list draws. */
internal data class PictureKey(val machine: String?, val session: String?, val path: String, val whole: Boolean = false)

internal class PictureStore {
    val bytes = BytesCache<PictureKey, ByteArray>(24 * 1024 * 1024) { it.size }
    val thumbnails = BytesCache<PictureKey, ImageBitmap>(24 * 1024 * 1024) { it.width * it.height * 4 }
}

internal class PictureLoader(
    private val machine: String?,
    private val session: String?,
    private val store: PictureStore,
    private val fetch: suspend (PictureKey) -> ByteArray?,
) {
    private fun key(path: String) = PictureKey(machine, session, path)

    fun cached(path: String) = store.thumbnails[key(path)]

    suspend fun thumbnail(path: String): ImageBitmap? {
        val picture = key(path)
        store.thumbnails[picture]?.let { return it }
        val decoded = decodeFitting(bytes(picture), 512) ?: return null
        store.thumbnails.put(picture, decoded)
        return decoded
    }

    suspend fun whole(path: String) = bytes(key(path).copy(whole = true))

    private suspend fun bytes(picture: PictureKey): ByteArray? =
        store.bytes[picture] ?: fetch(picture)?.also { store.bytes.put(picture, it) }
}

internal val LocalPictures = compositionLocalOf<PictureLoader?> { null }

/** Pictures already fetched, the least recently read going first once they outgrow `maxBytes`. */
internal class BytesCache<K, V : Any>(private val maxBytes: Int, private val sizeOf: (V) -> Int) {
    private val kept = LinkedHashMap<K, V>(16, 0.75f, true)
    private var size = 0

    @Synchronized
    operator fun get(key: K): V? = kept[key]

    @Synchronized
    fun put(key: K, value: V) {
        val weight = sizeOf(value)
        if (weight > maxBytes) return
        kept.put(key, value)?.let { size -= sizeOf(it) }
        size += weight
        val oldest = kept.entries.iterator()
        while (size > maxBytes && oldest.hasNext()) {
            val entry = oldest.next()
            size -= sizeOf(entry.value)
            oldest.remove()
        }
    }
}

/** How far a picture zoomed by `scale` may be moved in a view of `view`: not past its own edges. */
internal fun clampPan(offset: Offset, view: Size, scale: Float): Offset {
    val room = Offset(view.width * (scale - 1f) / 2f, view.height * (scale - 1f) / 2f)
    return Offset(offset.x.coerceIn(-room.x, room.x), offset.y.coerceIn(-room.y, room.y))
}

/** The power of two to shrink a picture by to keep its longer side near `maxEdge`. */
internal fun sampleSizeFor(width: Int, height: Int, maxEdge: Int): Int {
    var sample = 1
    var longer = maxOf(width, height)
    while (longer / 2 >= maxEdge) {
        sample *= 2
        longer /= 2
    }
    return sample
}

private suspend fun decodeFitting(bytes: ByteArray?, maxEdge: Int): ImageBitmap? {
    if (bytes == null) return null
    return withContext(Dispatchers.Default) {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val options = BitmapFactory.Options().apply { inSampleSize = sampleSizeFor(bounds.outWidth, bounds.outHeight, maxEdge) }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
    }
}

/** The pictures a message carried, as thumbnails that open full screen when tapped. */
@Composable
internal fun MessagePictures(paths: List<String>) {
    val loader = LocalPictures.current ?: return
    var shown by remember(loader) { mutableStateOf<String?>(null) }
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((index, path) in paths.withIndex()) key(loader, path, index) {
            val thumb by produceState(loader.cached(path), path) {
                if (value == null) value = loader.thumbnail(path)
            }
            Surface(
                modifier = Modifier.size(88.dp).clickable { shown = path },
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surfaceVariant,
            ) {
                thumb?.let {
                    Image(it, contentDescription = "Picture ${index + 1}, tap to enlarge", contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                }
            }
        }
    }
    shown?.let { PictureViewer(it, loader) { shown = null } }
}

/** A picture over the whole screen, which pinching zooms and a double tap zooms in or out of. */
@Composable
private fun PictureViewer(path: String, loader: PictureLoader, onClose: () -> Unit) {
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            var failed by remember { mutableStateOf(false) }
            val picture by produceState<ImageBitmap?>(null, path) {
                val bytes = loader.whole(path)
                failed = bytes == null
                value = decodeFitting(bytes, 2048)
            }
            var scale by remember { mutableFloatStateOf(1f) }
            var offset by remember { mutableStateOf(Offset.Zero) }
            var view by remember { mutableStateOf(Size.Zero) }
            val shown = picture
            if (shown != null) {
                Image(
                    shown,
                    contentDescription = "Picture",
                    contentScale = ContentScale.Fit,
                    modifier = Modifier
                        .fillMaxSize()
                        .onSizeChanged { view = it.toSize() }
                        .pointerInput(Unit) {
                            detectTransformGestures { _, pan, zoom, _ ->
                                scale = (scale * zoom).coerceIn(1f, 6f)
                                offset = clampPan(offset + pan, view, scale)
                            }
                        }
                        .pointerInput(Unit) {
                            detectTapGestures(onDoubleTap = {
                                scale = if (scale > 1f) 1f else 2.5f
                                offset = Offset.Zero
                            })
                        }
                        .graphicsLayer(scaleX = scale, scaleY = scale, translationX = offset.x, translationY = offset.y),
                )
            } else if (failed) {
                Text("This picture could not be loaded", color = Color.White, modifier = Modifier.align(Alignment.Center))
            } else {
                CircularProgressIndicator(Modifier.align(Alignment.Center))
            }
            IconButton(onClick = onClose, modifier = Modifier.align(Alignment.TopEnd).padding(8.dp)) {
                WorkspaceIcon(R.drawable.ic_x, Modifier.size(24.dp), description = "Close", tint = Color.White)
            }
        }
    }
}
