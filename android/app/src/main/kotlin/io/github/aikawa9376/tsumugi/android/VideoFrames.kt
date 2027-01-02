package io.github.aikawa9376.tsumugi.android

import android.media.MediaMetadataRetriever
import android.media.MediaMetadataRetriever.OPTION_CLOSEST
import android.media.MediaMetadataRetriever.OPTION_CLOSEST_SYNC
import java.io.IOException

/** A video that cannot be attached, and why, in words for the draft. */
internal class VideoUnreadable(message: String) : IOException(message)

private const val CouldNotRead = "Could not read frames from this video"
private const val NoFrames = "This video has no readable frames"
private const val TooLarge = "Could not fit video frames under the attachment size limit"

/** The longer side of the copies frames are compared at. */
private const val ThumbnailEdge = 32

/**
 * The contact sheet of the video `open` gives the retriever, at most `maxBytes` long. `check` is called
 * between frames and throws to give up.
 */
internal fun videoContactSheet(maxBytes: Int, check: () -> Unit, open: MediaMetadataRetriever.() -> Unit): DraftImage {
    val retriever = MediaMetadataRetriever()
    val frames = mutableListOf<SheetFrame>()
    try {
        decoding { retriever.open() }
        val duration = retriever.number(MediaMetadataRetriever.METADATA_KEY_DURATION)
        val encodedWidth = retriever.number(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
        val encodedHeight = retriever.number(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
        if (duration <= 0 || encodedWidth <= 0 || encodedHeight <= 0) throw VideoUnreadable(NoFrames)
        // The frames come turned already; the size the video states is the one before.
        val turned = retriever.number(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION) % 180 != 0L
        val width = (if (turned) encodedHeight else encodedWidth).toInt()
        val height = (if (turned) encodedWidth else encodedHeight).toInt()

        val option = if (isShortVideo(duration)) OPTION_CLOSEST else OPTION_CLOSEST_SYNC
        val times = mutableListOf<Long>()
        val thumbnails = mutableListOf<IntArray>()
        for (time in candidateTimes(duration)) {
            check()
            val frame = retriever.frame(time, option, ThumbnailEdge) ?: continue
            val pixels = IntArray(frame.width * frame.height)
            frame.getPixels(pixels, 0, frame.width, 0, 0, frame.width, frame.height)
            frame.recycle()
            times += time
            thumbnails += pixels
        }

        val chosen = chooseFrames(thumbnails, mostFrames(duration))
        if (chosen.isEmpty()) throw VideoUnreadable(CouldNotRead)
        val layout = sheetLayout(chosen.size, width, height)
        // A square box fits a frame of either orientation at the tile's size.
        val edge = maxOf(layout.tileWidth, layout.tileHeight)
        for (index in chosen) {
            check()
            val frame = retriever.frame(times[index], option, edge) ?: continue
            frames += SheetFrame(times[index], frame)
        }
        if (frames.isEmpty()) throw VideoUnreadable(CouldNotRead)
        return encodeContactSheet(frames, duration, width, height, maxBytes, check)
            ?: throw VideoUnreadable(TooLarge)
    } finally {
        frames.forEach { it.bitmap.recycle() }
        // Some versions throw here, after everything has been read.
        runCatching { retriever.release() }
    }
}

/** A retriever refuses a file it cannot decode with whatever runtime exception comes to hand. */
private inline fun <T> decoding(call: () -> T): T = try {
    call()
} catch (_: RuntimeException) {
    throw VideoUnreadable(CouldNotRead)
}

private fun MediaMetadataRetriever.number(key: Int): Long = decoding { extractMetadata(key)?.toLongOrNull() ?: 0L }

/** The frame near `milliseconds` fitted into a square of `edge`, or null where none can be read. */
private fun MediaMetadataRetriever.frame(milliseconds: Long, option: Int, edge: Int) = try {
    getScaledFrameAtTime(milliseconds * 1000, option, edge, edge)
} catch (_: RuntimeException) {
    null
}
