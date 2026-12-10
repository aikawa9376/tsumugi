package io.github.aikawa9376.tsumugi.android

import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import java.io.ByteArrayOutputStream
import java.io.IOException

private const val MaxImageEdge = 2048

internal fun fitPromptImage(width: Int, height: Int): Pair<Int, Int> {
    val longer = maxOf(width, height)
    if (longer <= MaxImageEdge) return width to height
    val scaledWidth = (width.toLong() * MaxImageEdge / longer).toInt().coerceAtLeast(1)
    val scaledHeight = (height.toLong() * MaxImageEdge / longer).toInt().coerceAtLeast(1)
    return scaledWidth to scaledHeight
}

internal fun decodeDraftBitmap(source: ImageDecoder.Source): Bitmap =
    ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        val (width, height) = fitPromptImage(info.size.width, info.size.height)
        decoder.setTargetSize(width, height)
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
    }

internal fun preparePromptImage(source: ImageDecoder.Source, maxBytes: Int): DraftImage {
    var bitmap = decodeDraftBitmap(source)
    try {
        // Encoding only the decoded pixels keeps the applied orientation and drops source metadata.
        val alpha = bitmap.hasAlpha()
        val format = if (alpha) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
        val mime = if (alpha) "image/png" else "image/jpeg"
        val encoded = ByteArrayOutputStream()
        var quality = 88
        while (true) {
            if (!bitmap.compress(format, quality, encoded)) throw IOException("Could not encode the image")
            if (encoded.size() <= maxBytes) return DraftImage(mime, encoded.toByteArray())
            encoded.reset()
            if (!alpha && quality == 88) {
                quality = 76
                continue
            }
            val smaller = Bitmap.createScaledBitmap(
                bitmap, (bitmap.width * 3 / 4).coerceAtLeast(1), (bitmap.height * 3 / 4).coerceAtLeast(1), true,
            )
            if (smaller === bitmap) throw IOException("The image could not fit the upload limit")
            bitmap.recycle()
            bitmap = smaller
            quality = 88
        }
    } finally {
        bitmap.recycle()
    }
}
