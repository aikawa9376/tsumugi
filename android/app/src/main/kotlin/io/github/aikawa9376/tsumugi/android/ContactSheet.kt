package io.github.aikawa9376.tsumugi.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import java.io.ByteArrayOutputStream
import kotlin.math.abs
import kotlin.math.ln

// The window draws the same sheet of a screen recording: a number changed here changes there too.
private const val OuterPad = 16
private const val Gutter = 12
private const val HeaderHeight = 32
private const val CaptionHeight = 28
private const val SheetMaxEdge = 2048
private const val MostColumns = 5
private const val MostEmptyPlaces = 2
private const val NarrowSheet = 480
private const val NarrowTile = 170

/** Where the frames of a video sit on its sheet; every tile is a caption above its frame. */
internal data class SheetLayout(
    val count: Int,
    val columns: Int,
    val rows: Int,
    val tileWidth: Int,
    val tileHeight: Int,
) {
    val width: Int get() = 2 * OuterPad + columns * tileWidth + (columns - 1) * Gutter
    val height: Int get() = 2 * OuterPad + HeaderHeight + rows * (CaptionHeight + tileHeight) + (rows - 1) * Gutter

    fun tileLeft(index: Int): Int = OuterPad + index % columns * (tileWidth + Gutter)

    fun tileTop(index: Int): Int = OuterPad + HeaderHeight + index / columns * (CaptionHeight + tileHeight + Gutter)
}

/** The grid that shows `count` frames of one size largest on a sheet no longer than `maxEdge`. */
internal fun sheetLayout(count: Int, frameWidth: Int, frameHeight: Int, maxEdge: Int = SheetMaxEdge): SheetLayout {
    val layouts = (1..minOf(count, MostColumns)).mapNotNull { columns ->
        val rows = (count + columns - 1) / columns
        if (columns * rows - count > MostEmptyPlaces) return@mapNotNull null
        val widthRoom = (maxEdge - 2 * OuterPad - Gutter * (columns - 1)) / columns
        val heightRoom = (maxEdge - 2 * OuterPad - HeaderHeight - Gutter * (rows - 1) - CaptionHeight * rows) / rows
        val widthForHeight = heightRoom.toLong() * frameWidth / frameHeight
        val width = minOf(frameWidth.toLong(), widthRoom.toLong(), widthForHeight).toInt().coerceAtLeast(1)
        val height = (width.toLong() * frameHeight / frameWidth).toInt().coerceAtLeast(1)
        SheetLayout(count, columns, rows, width, height)
    }
    return layouts.minWith(
        compareByDescending<SheetLayout> { it.tileWidth }
            .thenBy { it.columns * it.rows - it.count }
            .thenBy { abs(ln(it.width.toDouble() / it.height)) },
    )
}

/** `MM:SS.d` from the start of a video. */
internal fun frameStamp(milliseconds: Long): String {
    val tenths = milliseconds / 100
    val minutes = (tenths / 600).toString().padStart(2, '0')
    val seconds = (tenths % 600 / 10).toString().padStart(2, '0')
    return "$minutes:$seconds.${tenths % 10}"
}

private const val ShortVideoMillis = 10_000L

/** A short video is decoded to the very time asked for; a long one only where it can be opened. */
internal fun isShortVideo(durationMillis: Long): Boolean = durationMillis <= ShortVideoMillis

/** The times to look at, from the first frame to just before the end, where a frame can still be read. */
internal fun candidateTimes(durationMillis: Long): List<Long> {
    val end = (durationMillis - 100).coerceAtLeast(0)
    val count = if (isShortVideo(durationMillis)) (durationMillis / 500).toInt().coerceIn(12, 18) else 24
    return (0 until count).map { end * it / (count - 1) }.distinct()
}

internal fun mostFrames(durationMillis: Long): Int = when {
    durationMillis < 2_000 -> 4
    durationMillis < 5_000 -> 6
    else -> 9
}

/**
 * The mean difference of the colour channels of two ARGB thumbnails, 0 to 255, over the sixteenth of their
 * pixels that changed most: over all of them a menu or a panel that changes on a dark screen is lost.
 */
internal fun frameDifference(a: IntArray, b: IntArray): Double {
    if (a.size != b.size || a.isEmpty()) return 255.0
    val changes = IntArray(a.size) { i ->
        (0..16 step 8).sumOf { shift -> abs((a[i] shr shift and 0xFF) - (b[i] shr shift and 0xFF)) }
    }
    changes.sortDescending()
    val most = (changes.size / 16).coerceAtLeast(1)
    return changes.take(most).sum().toDouble() / (most * 3)
}

/** Frames that differ by less than this look the same. */
private const val SameFrame = 3.0

/**
 * Which of the thumbnails, in time order, go on the sheet: each that looks unlike the one kept before it,
 * and of more than `most` the first, the last and the largest change in each equal run between them.
 */
internal fun chooseFrames(thumbnails: List<IntArray>, most: Int): List<Int> {
    val kept = mutableListOf<Int>()
    val changes = mutableListOf<Double>()
    for ((index, thumbnail) in thumbnails.withIndex()) {
        val change = if (kept.isEmpty()) 0.0 else frameDifference(thumbnails[kept.last()], thumbnail)
        if (kept.isEmpty() || change >= SameFrame) {
            kept += index
            changes += change
        }
    }
    if (kept.size <= most) return kept
    val inner = kept.size - 2
    val runs = most - 2
    val between = (0 until runs).map { run ->
        val places = 1 + inner * run / runs until 1 + inner * (run + 1) / runs
        kept[places.maxBy { changes[it] }]
    }
    return listOf(kept.first()) + between + kept.last()
}

internal fun captionTextSize(tileWidth: Int): Int = when {
    tileWidth < NarrowTile -> 14
    tileWidth >= 800 -> 16
    else -> 15
}

/** A caption's number, dropped from a narrow tile, and its time. */
internal fun frameCaption(index: Int, milliseconds: Long, tileWidth: Int): Pair<String?, String> =
    (if (tileWidth < NarrowTile) null else "#${index + 1}") to frameStamp(milliseconds)

/** The two ends of the bar over the frames; the right one is dropped from a narrow sheet. */
internal fun sheetSummary(
    count: Int,
    durationMillis: Long,
    sourceWidth: Int,
    sourceHeight: Int,
    sheetWidth: Int,
): Pair<String, String?> = "$count frames · ${frameStamp(durationMillis)}" to
    if (sheetWidth < NarrowSheet) null else "$sourceWidth×$sourceHeight · left → right"

/** One way to write a sheet: PNG when `quality` is null, otherwise JPEG. */
internal data class SheetEncoding(val maxEdge: Int, val quality: Int?)

private val SheetEncodings = listOf(SheetMaxEdge, 1600, 1280)
    .flatMap { edge -> listOf(null, 86, 80, 74).map { SheetEncoding(edge, it) } }

/** The first encoding, sharpest first, whose bytes are at most `maxBytes`. */
internal fun firstFitting(maxBytes: Int, encode: (SheetEncoding) -> ByteArray): Pair<SheetEncoding, ByteArray>? {
    for (step in SheetEncodings) {
        val bytes = encode(step)
        if (bytes.size <= maxBytes) return step to bytes
    }
    return null
}

/** A frame read from a video, and the time it was asked for. */
internal class SheetFrame(val milliseconds: Long, val bitmap: Bitmap)

/** The sheet as an attachment, or null when none of the encodings fits. `check` throws to give up. */
internal fun encodeContactSheet(
    frames: List<SheetFrame>,
    durationMillis: Long,
    sourceWidth: Int,
    sourceHeight: Int,
    maxBytes: Int,
    check: () -> Unit,
): DraftImage? {
    var drawn: Pair<Int, Bitmap>? = null
    try {
        val (step, bytes) = firstFitting(maxBytes) { step ->
            check()
            val sheet = drawn?.takeIf { it.first == step.maxEdge }?.second ?: run {
                drawn?.second?.recycle()
                val layout = sheetLayout(frames.size, sourceWidth, sourceHeight, step.maxEdge)
                drawContactSheet(frames, layout, durationMillis, sourceWidth, sourceHeight)
                    .also { drawn = step.maxEdge to it }
            }
            val out = ByteArrayOutputStream()
            val format = if (step.quality == null) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
            sheet.compress(format, step.quality ?: 100, out)
            out.toByteArray()
        } ?: return null
        return DraftImage(if (step.quality == null) "image/png" else "image/jpeg", bytes)
    } finally {
        drawn?.second?.recycle()
    }
}

private const val SheetColor = 0xFF111318.toInt()
private const val CaptionColor = 0xFF1B1F27.toInt()
private const val LineColor = 0xFF3A404D.toInt()
private const val SummaryColor = 0xFFA0A6B2.toInt()
private const val NumberColor = 0xFF9AA0AA.toInt()
private const val StampColor = 0xFFF2F4F8.toInt()

private fun fill(color: Int) = Paint().apply { this.color = color }

private fun lettering(color: Int, size: Int, style: Int) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    this.color = color
    textSize = size.toFloat()
    typeface = Typeface.create(Typeface.MONOSPACE, style)
    fontFeatureSettings = "tnum"
}

/** The baseline that centres a line of `paint` on `middle`. */
private fun baseline(paint: Paint, middle: Float): Float = middle - (paint.ascent() + paint.descent()) / 2

private fun drawContactSheet(
    frames: List<SheetFrame>,
    layout: SheetLayout,
    durationMillis: Long,
    sourceWidth: Int,
    sourceHeight: Int,
): Bitmap {
    val sheet = Bitmap.createBitmap(layout.width, layout.height, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(sheet)
    canvas.drawColor(SheetColor)

    val summary = lettering(SummaryColor, 14, Typeface.NORMAL)
    val (frameCount, size) = sheetSummary(frames.size, durationMillis, sourceWidth, sourceHeight, layout.width)
    val middle = baseline(summary, OuterPad + HeaderHeight / 2f)
    canvas.drawText(frameCount, OuterPad.toFloat(), middle, summary)
    if (size != null) {
        val start = layout.width - OuterPad - summary.measureText(size)
        if (start >= OuterPad + summary.measureText(frameCount) + Gutter) canvas.drawText(size, start, middle, summary)
    }

    val scaled = Paint(Paint.FILTER_BITMAP_FLAG)
    val border = Paint().apply {
        color = LineColor
        style = Paint.Style.STROKE
        strokeWidth = 1f
    }
    val letters = captionTextSize(layout.tileWidth)
    val number = lettering(NumberColor, letters, Typeface.BOLD)
    val stamp = lettering(StampColor, letters, Typeface.BOLD)
    for ((index, frame) in frames.withIndex()) {
        val x = layout.tileLeft(index)
        val y = layout.tileTop(index)
        val right = x + layout.tileWidth
        val top = y + CaptionHeight
        val bottom = top + layout.tileHeight
        canvas.drawRect(Rect(x, y, right, top), fill(CaptionColor))
        canvas.drawRect(Rect(x, top - 1, right, top), fill(LineColor))
        canvas.drawBitmap(frame.bitmap, null, Rect(x, top, right, bottom), scaled)
        // Just outside the tile, so that no pixel of the frame is covered.
        canvas.drawRect(RectF(x - 0.5f, y - 0.5f, right + 0.5f, bottom + 0.5f), border)

        val (ordinal, time) = frameCaption(index, frame.milliseconds, layout.tileWidth)
        canvas.save()
        canvas.clipRect(x, y, right, top)
        val line = baseline(stamp, y + CaptionHeight / 2f)
        var at = x + 8f
        if (ordinal != null) {
            canvas.drawText(ordinal, at, line, number)
            at += number.measureText(ordinal) + 8
        }
        canvas.drawText(time, at, line, stamp)
        canvas.restore()
    }
    return sheet
}
