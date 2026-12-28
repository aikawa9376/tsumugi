package io.github.aikawa9376.tsumugi.android

import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.graphics.Rect
import java.io.ByteArrayOutputStream
import kotlin.math.roundToInt

private const val SIDE = 256

internal data class PictureCrop(val width: Int, val height: Int, val left: Int, val top: Int)

internal fun pictureCrop(width: Int, height: Int): PictureCrop {
    require(width in 1..16384 && height in 1..16384 && width * height <= 24_000_000)
    val scale = SIDE.toDouble() / minOf(width, height)
    val w = (width * scale).roundToInt()
    val h = (height * scale).roundToInt()
    return PictureCrop(w, h, (w - SIDE) / 2, (h - SIDE) / 2)
}

internal fun prepareBotPicture(source: ImageDecoder.Source): ByteArray {
    val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        val (width, height, left, top) = pictureCrop(info.size.width, info.size.height)
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        decoder.setTargetSize(width, height)
        decoder.setCrop(Rect(left, top, left + SIDE, top + SIDE))
    }
    try {
        val output = ByteArrayOutputStream()
        check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, output))
        return output.toByteArray()
    } finally {
        bitmap.recycle()
    }
}
