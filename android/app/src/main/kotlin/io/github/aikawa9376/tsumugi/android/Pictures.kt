package io.github.aikawa9376.tsumugi.android

import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.widget.ImageView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.io.IOException
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** A picture of a conversation: `whole`, or the small copy a list draws. */
internal data class PictureKey(
    val machine: String?,
    val session: String?,
    val path: String,
    val whole: Boolean = false,
    val stamp: ULong? = null,
)

internal class PictureCache<V : Any>(sizeOf: (V) -> Int) {
    private val kept = BytesCache<PictureKey, Pair<ULong?, V>>(24 * 1024 * 1024) { sizeOf(it.second) }

    operator fun get(key: PictureKey): V? =
        kept[key.copy(stamp = null)]?.takeIf { it.first == key.stamp }?.second

    fun put(key: PictureKey, value: V) = kept.put(key.copy(stamp = null), key.stamp to value)
}

internal class PictureStore {
    val bytes = PictureCache<ByteArray> { it.size }
    val thumbnails = PictureCache<ImageBitmap> { it.width * it.height * 4 }

    // Duplicate rows can start loading together. Bound the locks independently of the conversation length.
    private val locks = Array(32) { Mutex() }
    fun lock(key: PictureKey) = locks[key.path.hashCode() and (locks.size - 1)]
}

internal class PictureLoader(
    private val machine: String?,
    private val session: String?,
    private val store: PictureStore,
    private val fetch: suspend (PictureKey) -> ByteArray?,
) {
    private fun key(path: String, stamp: ULong?) = PictureKey(machine, session, path, stamp = stamp)

    fun cached(path: String, stamp: ULong?) = store.thumbnails[key(path, stamp)]

    suspend fun thumbnail(path: String, stamp: ULong?): ImageBitmap? {
        val picture = key(path, stamp)
        return store.lock(picture).withLock {
            store.thumbnails[picture]?.let { return it }
            val decoded = decodeFitting(load(picture), 512) ?: return null
            store.thumbnails.put(picture, decoded)
            decoded
        }
    }

    suspend fun whole(path: String, stamp: ULong?) = bytes(key(path, stamp).copy(whole = true))

    internal suspend fun bytes(picture: PictureKey): ByteArray? =
        store.lock(picture).withLock { load(picture) }

    private suspend fun load(picture: PictureKey): ByteArray? =
        store.bytes[picture] ?: fetch(picture)?.also {
            currentCoroutineContext().ensureActive()
            store.bytes.put(picture, it)
        }
}

internal val LocalPictures = compositionLocalOf<PictureLoader?> { null }

/** Pictures already fetched, the least recently read going first once they outgrow `maxBytes`. */
internal class BytesCache<K, V : Any>(
    private val maxBytes: Int,
    private val maxEntries: Int = Int.MAX_VALUE,
    private val sizeOf: (V) -> Int,
) {
    private val kept = LinkedHashMap<K, V>(16, 0.75f, true)
    private var size = 0

    @Synchronized
    fun clear() {
        kept.clear()
        size = 0
    }

    @Synchronized
    operator fun get(key: K): V? = kept[key]

    @Synchronized
    fun put(key: K, value: V) {
        val weight = sizeOf(value)
        if (weight > maxBytes) return
        kept.put(key, value)?.let { size -= sizeOf(it) }
        size += weight
        val oldest = kept.entries.iterator()
        while ((size > maxBytes || kept.size > maxEntries) && oldest.hasNext()) {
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

internal fun decodeWhole(bytes: ByteArray): Drawable? {
    if (bytes.isEmpty()) return null
    return try {
        ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
            decoder.setTargetSampleSize(sampleSizeFor(info.size.width, info.size.height, 2048))
        }
    } catch (_: IOException) {
        null
    }
}

/** The pictures a message carried, as thumbnails that open full screen when tapped. */
@Composable
internal fun MessagePictures(paths: List<String>, stamps: Map<String, ULong>) {
    val loader = LocalPictures.current ?: return
    var shown by remember(loader) { mutableStateOf<String?>(null) }
    // Only the ones in view are asked for: a run of work may have looked at dozens.
    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        itemsIndexed(paths, key = { index, path -> "$index:$path" }) { index, path ->
            val stamp = stamps[path]
            val thumb by produceState(loader.cached(path, stamp), loader, path, stamp) {
                loader.thumbnail(path, stamp)?.let { value = it }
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
    shown?.let { PictureViewer(it, stamps[it], loader) { shown = null } }
}

/** A picture over the whole screen, which pinching zooms and a double tap zooms in or out of. */
@Composable
internal fun PictureViewer(path: String, stamp: ULong?, loader: PictureLoader, onClose: () -> Unit) {
    var failed by remember { mutableStateOf(false) }
    val picture by produceState<Drawable?>(null, loader, path, stamp) {
        val bytes = loader.whole(path, stamp)
        value = withContext(Dispatchers.Default) { bytes?.let(::decodeWhole) }
        failed = value == null
    }
    PictureViewer(picture, failed, onClose = onClose)
}

@Composable
internal fun PictureViewer(
    shown: Drawable?,
    failed: Boolean,
    source: String? = null,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    val background = if (source == null) Color.Black else MaterialTheme.colorScheme.surface
    val foreground = if (source == null) Color.White else MaterialTheme.colorScheme.onSurface
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize().background(background)) {
            var scale by remember { mutableFloatStateOf(1f) }
            var offset by remember { mutableStateOf(Offset.Zero) }
            var view by remember { mutableStateOf(Size.Zero) }
            if (shown != null) {
                Box(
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
                ) {
                    AndroidView(
                        modifier = Modifier.fillMaxSize(),
                        factory = { context ->
                            ImageView(context).apply {
                                contentDescription = "Picture"
                                scaleType = ImageView.ScaleType.FIT_CENTER
                            }
                        },
                        update = { image ->
                            if (image.drawable !== shown) {
                                (image.drawable as? AnimatedImageDrawable)?.stop()
                                image.setImageDrawable(shown)
                                (shown as? AnimatedImageDrawable)?.start()
                            }
                        },
                        onReset = null,
                        onRelease = { image ->
                            (image.drawable as? AnimatedImageDrawable)?.stop()
                            image.setImageDrawable(null)
                        },
                    )
                }
            } else if (failed) {
                Text("This picture could not be loaded", color = Color.White, modifier = Modifier.align(Alignment.Center))
            } else {
                CircularProgressIndicator(Modifier.align(Alignment.Center))
            }
            if (source != null) {
                TextButton(
                    onClick = { copyToClipboard(context, source, "Source") },
                    modifier = Modifier.align(Alignment.TopStart),
                ) { Text("Copy source") }
            }
            IconButton(onClick = onClose, modifier = Modifier.align(Alignment.TopEnd).padding(8.dp)) {
                WorkspaceIcon(R.drawable.ic_x, Modifier.size(24.dp), description = "Close", tint = foreground)
            }
        }
    }
}
