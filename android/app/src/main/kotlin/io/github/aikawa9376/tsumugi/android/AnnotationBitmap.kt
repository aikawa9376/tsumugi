package io.github.aikawa9376.tsumugi.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.nio.ByteBuffer

internal fun DraftImage.decodeForAnnotation(): Bitmap {
    val original = annotations?.originalBytes ?: bytes
    return decodeDraftBitmap(ImageDecoder.createSource(ByteBuffer.wrap(original)))
}

internal fun DraftImage.flattenAnnotations(bitmap: Bitmap, shapes: List<AnnotationShape>, maxBytes: Int): DraftImage {
    var width = bitmap.width
    var height = bitmap.height
    val renderer = AnnotationRenderer()
    val bytes = BoundedPng(maxBytes)
    while (true) {
        val output = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        try {
            val canvas = Canvas(output)
            canvas.scale(width.toFloat() / bitmap.width, height.toFloat() / bitmap.height)
            renderer.draw(canvas, bitmap, shapes)
            if (!output.compress(Bitmap.CompressFormat.PNG, 100, bytes)) throw IOException("Could not encode the image")
            if (!bytes.exceededLimit) {
                val editable = ImageAnnotations(annotations?.originalMime ?: mime, annotations?.originalBytes ?: this.bytes, shapes)
                return DraftImage("image/png", bytes.toByteArray(), editable)
            }
        } finally {
            output.recycle()
        }
        if (width == 1 && height == 1) throw IOException("The annotated image could not fit the upload limit")
        width = (width * 3 / 4).coerceAtLeast(1)
        height = (height * 3 / 4).coerceAtLeast(1)
        bytes.reset()
    }
}

/** Let the encoder finish without retaining bytes from an oversized attempt. */
private class BoundedPng(private val limit: Int) : ByteArrayOutputStream() {
    var exceededLimit = false
        private set

    override fun write(value: Int) {
        if (size() == limit) exceededLimit = true
        if (!exceededLimit) super.write(value)
    }

    override fun write(bytes: ByteArray, offset: Int, length: Int) {
        if (length > limit - size()) exceededLimit = true
        if (!exceededLimit) super.write(bytes, offset, length)
    }

    override fun reset() {
        super.reset()
        exceededLimit = false
    }
}

internal val AnnotationColor.argb: Int get() = when (this) {
    AnnotationColor.Red -> 0xffef3038.toInt()
    AnnotationColor.Yellow -> 0xffffd037.toInt()
    AnnotationColor.Blue -> 0xff2979ff.toInt()
}

/** The preview and PNG share the same geometry even when the PNG is smaller. */
internal class AnnotationRenderer {
    private val pixelPaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT_BOLD
    }
    private val path = Path()

    fun draw(
        canvas: Canvas,
        bitmap: Bitmap,
        shapes: List<AnnotationShape>,
        pending: AnnotationShape? = null,
    ) {
        val geometry = AnnotationGeometry(bitmap.width.toFloat(), bitmap.height.toFloat())
        val bounds = RectF(0f, 0f, geometry.width, geometry.height)
        val saved = canvas.save()
        try {
            canvas.clipRect(bounds)
            canvas.drawBitmap(bitmap, null, bounds, pixelPaint)
            for ((index, number) in shapes.pinNumbers().withIndex()) {
                drawShape(canvas, geometry, shapes[index], number)
            }
            pending?.let { drawShape(canvas, geometry, it, null) }
        } finally {
            canvas.restoreToCount(saved)
        }
    }

    private fun drawShape(canvas: Canvas, geometry: AnnotationGeometry, shape: AnnotationShape, number: Int?) {
        strokePaint.color = shape.color.argb
        fillPaint.color = shape.color.argb
        when (shape) {
            is AnnotationShape.Pen -> {
                val first = shape.points.firstOrNull()?.let(geometry::pixel) ?: return
                strokePaint.strokeWidth = geometry.stroke(shape.width)
                if (shape.points.size == 1) {
                    canvas.drawCircle(first.x, first.y, strokePaint.strokeWidth / 2, fillPaint)
                    return
                }
                path.rewind()
                path.moveTo(first.x, first.y)
                for (index in 1 until shape.points.size) {
                    val point = geometry.pixel(shape.points[index])
                    path.lineTo(point.x, point.y)
                }
                canvas.drawPath(path, strokePaint)
            }
            is AnnotationShape.Rectangle -> {
                val start = geometry.pixel(shape.start)
                val end = geometry.pixel(shape.end)
                strokePaint.strokeWidth = geometry.stroke(shape.width)
                canvas.drawRect(
                    minOf(start.x, end.x), minOf(start.y, end.y), maxOf(start.x, end.x), maxOf(start.y, end.y), strokePaint,
                )
            }
            is AnnotationShape.Arrow -> {
                val start = geometry.pixel(shape.start)
                val end = geometry.pixel(shape.end)
                val (left, right) = geometry.arrowHead(start, end, shape.width) ?: return
                strokePaint.strokeWidth = geometry.stroke(shape.width)
                canvas.drawLine(start.x, start.y, end.x, end.y, strokePaint)
                path.rewind()
                path.moveTo(left.x, left.y)
                path.lineTo(end.x, end.y)
                path.lineTo(right.x, right.y)
                canvas.drawPath(path, strokePaint)
            }
            is AnnotationShape.Pin -> drawPin(canvas, geometry, shape, requireNotNull(number))
        }
    }

    private fun drawPin(canvas: Canvas, geometry: AnnotationGeometry, pin: AnnotationShape.Pin, number: Int) {
        val center = geometry.pinCenter(pin.at)
        val radius = geometry.pinRadius
        canvas.drawCircle(center.x, center.y, radius, fillPaint)

        val label = number.toString()
        textPaint.color = if (pin.color == AnnotationColor.Yellow) Color.BLACK else Color.WHITE
        textPaint.textAlign = Paint.Align.CENTER
        textPaint.textSize = radius * 1.25f
        val labelWidth = textPaint.measureText(label)
        if (labelWidth > radius * 1.7f) textPaint.textSize *= radius * 1.7f / labelWidth
        canvas.drawText(label, center.x, centeredBaseline(center.y), textPaint)
        if (pin.note.isBlank()) return

        val padding = radius * .35f
        val rightStart = center.x + radius + padding
        val leftEnd = center.x - radius - padding
        textPaint.textAlign = Paint.Align.LEFT
        textPaint.textSize = radius
        val noteWidth = textPaint.measureText(pin.note) + padding * 2
        val toRight = rightStart + noteWidth <= geometry.width || geometry.width - rightStart >= leftEnd
        val space = if (toRight) geometry.width - rightStart else leftEnd
        if (space <= padding * 2) return
        val note = TextUtils.ellipsize(pin.note, textPaint, space - padding * 2, TextUtils.TruncateAt.END).toString()
        if (note.isEmpty()) return
        val width = textPaint.measureText(note) + padding * 2
        val left = if (toRight) rightStart else leftEnd - width
        val halfHeight = minOf(radius * .8f, geometry.height / 2)
        val y = center.y.coerceIn(halfHeight, geometry.height - halfHeight)
        fillPaint.color = 0xe6000000.toInt()
        canvas.drawRoundRect(left, y - halfHeight, left + width, y + halfHeight, padding, padding, fillPaint)
        textPaint.color = Color.WHITE
        canvas.drawText(note, left + padding, centeredBaseline(y), textPaint)
    }

    private fun centeredBaseline(y: Float): Float = y - (textPaint.ascent() + textPaint.descent()) / 2
}
