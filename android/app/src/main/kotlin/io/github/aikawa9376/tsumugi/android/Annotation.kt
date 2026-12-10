package io.github.aikawa9376.tsumugi.android

import kotlin.math.hypot

internal data class ImagePoint(val x: Float, val y: Float)

internal enum class AnnotationColor { Red, Yellow, Blue }
internal enum class AnnotationWidth(val fraction: Float, val minimum: Float) {
    Thin(.004f, 1f), Thick(.01f, 2f),
}

internal sealed interface AnnotationShape {
    val color: AnnotationColor

    data class Pen(
        val points: List<ImagePoint>,
        override val color: AnnotationColor,
        val width: AnnotationWidth,
    ) : AnnotationShape

    data class Rectangle(
        val start: ImagePoint,
        val end: ImagePoint,
        override val color: AnnotationColor,
        val width: AnnotationWidth,
    ) : AnnotationShape

    data class Arrow(
        val start: ImagePoint,
        val end: ImagePoint,
        override val color: AnnotationColor,
        val width: AnnotationWidth,
    ) : AnnotationShape

    data class Pin(
        val at: ImagePoint,
        override val color: AnnotationColor,
        val note: String,
    ) : AnnotationShape
}

internal data class ImageAnnotations(
    val originalMime: String,
    val originalBytes: ByteArray,
    val shapes: List<AnnotationShape>,
)

internal fun List<AnnotationShape>.pinNumbers(): List<Int?> {
    var next = 1
    return map { if (it is AnnotationShape.Pin) next++ else null }
}

internal data class AnnotationHistory(
    val shapes: List<AnnotationShape>,
    private val past: List<List<AnnotationShape>> = emptyList(),
    private val future: List<List<AnnotationShape>> = emptyList(),
) {
    val canUndo: Boolean get() = past.isNotEmpty()
    val canRedo: Boolean get() = future.isNotEmpty()

    fun edit(shapes: List<AnnotationShape>): AnnotationHistory =
        if (shapes == this.shapes) this else AnnotationHistory(shapes, past + listOf(this.shapes))

    fun undo(): AnnotationHistory =
        if (!canUndo) this else AnnotationHistory(past.last(), past.dropLast(1), future + listOf(shapes))

    fun redo(): AnnotationHistory =
        if (!canRedo) this else AnnotationHistory(future.last(), past + listOf(shapes), future.dropLast(1))
}

internal enum class AnnotationGesture {
    Draw, Move;

    fun withPointers(pressed: Int): AnnotationGesture = if (pressed >= 2) Move else this
}

internal data class AnnotationGeometry(val width: Float, val height: Float) {
    private val longer = maxOf(width, height)
    val pinRadius: Float get() = maxOf(longer * .025f, 4f)

    fun pixel(point: ImagePoint) = ImagePoint(point.x * width, point.y * height)
    fun stroke(width: AnnotationWidth): Float = maxOf(longer * width.fraction, width.minimum)

    fun pinCenter(point: ImagePoint): ImagePoint {
        val at = pixel(point)
        val insetX = minOf(pinRadius, width / 2)
        val insetY = minOf(pinRadius, height / 2)
        return ImagePoint(at.x.coerceIn(insetX, width - insetX), at.y.coerceIn(insetY, height - insetY))
    }

    fun hitsPin(tap: ImagePoint, pin: ImagePoint, minimumRadius: Float): Boolean {
        val at = pixel(tap)
        val center = pinCenter(pin)
        return hypot(at.x - center.x, at.y - center.y) <= maxOf(pinRadius, minimumRadius)
    }

    fun arrowHead(start: ImagePoint, end: ImagePoint, width: AnnotationWidth): Pair<ImagePoint, ImagePoint>? {
        val dx = end.x - start.x
        val dy = end.y - start.y
        val length = hypot(dx, dy)
        if (length == 0f) return null
        val head = minOf(length * .55f, maxOf(stroke(width) * 3.5f, longer * .025f))
        val baseX = end.x - dx / length * head
        val baseY = end.y - dy / length * head
        val wingX = dy / length * head * .55f
        val wingY = dx / length * head * .55f
        return ImagePoint(baseX + wingX, baseY - wingY) to ImagePoint(baseX - wingX, baseY + wingY)
    }
}

internal class AnnotationViewport private constructor(
    private val viewWidth: Float,
    private val viewHeight: Float,
    private val imageWidth: Int,
    private val imageHeight: Int,
    private val fittedScale: Float,
    private val zoom: Float,
    val left: Float,
    val top: Float,
) {
    val scale: Float get() = fittedScale * zoom
    val width: Float get() = imageWidth * scale
    val height: Float get() = imageHeight * scale

    fun imagePoint(x: Float, y: Float): ImagePoint? =
        if (x < left || y < top || x > left + width || y > top + height) null else clampedImagePoint(x, y)

    fun clampedImagePoint(x: Float, y: Float) =
        ImagePoint(((x - left) / width).coerceIn(0f, 1f), ((y - top) / height).coerceIn(0f, 1f))

    fun transform(x: Float, y: Float, panX: Float, panY: Float, zoomChange: Float): AnnotationViewport {
        val nextZoom = (zoom * zoomChange).coerceIn(1f, 6f)
        val ratio = nextZoom / zoom
        return AnnotationViewport(
            viewWidth, viewHeight, imageWidth, imageHeight, fittedScale, nextZoom,
            bound(x + panX + (left - x) * ratio, viewWidth, width * ratio),
            bound(y + panY + (top - y) * ratio, viewHeight, height * ratio),
        )
    }

    fun resize(viewWidth: Float, viewHeight: Float): AnnotationViewport {
        val center = clampedImagePoint(this.viewWidth / 2, this.viewHeight / 2)
        val scale = minOf(viewWidth / imageWidth, viewHeight / imageHeight)
        val width = imageWidth * scale * zoom
        val height = imageHeight * scale * zoom
        return AnnotationViewport(
            viewWidth, viewHeight, imageWidth, imageHeight, scale, zoom,
            bound(viewWidth / 2 - center.x * width, viewWidth, width),
            bound(viewHeight / 2 - center.y * height, viewHeight, height),
        )
    }

    companion object {
        fun fit(viewWidth: Float, viewHeight: Float, imageWidth: Int, imageHeight: Int): AnnotationViewport {
            val scale = minOf(viewWidth / imageWidth, viewHeight / imageHeight)
            return AnnotationViewport(
                viewWidth, viewHeight, imageWidth, imageHeight, scale, 1f,
                (viewWidth - imageWidth * scale) / 2, (viewHeight - imageHeight * scale) / 2,
            )
        }

        private fun bound(position: Float, viewport: Float, image: Float): Float =
            if (image <= viewport) (viewport - image) / 2 else position.coerceIn(viewport - image, 0f)
    }
}
