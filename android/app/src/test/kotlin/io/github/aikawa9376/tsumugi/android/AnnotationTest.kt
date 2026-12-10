package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AnnotationTest {
    private val first = ImagePoint(.25f, .25f)
    private val second = ImagePoint(.75f, .75f)
    private val third = ImagePoint(.75f, .25f)

    @Test
    fun zoom_and_pan_preserve_image_coordinates() {
        val fitted = AnnotationViewport.fit(1000f, 1000f, 800, 400)
        assertEquals(ImagePoint(0f, 0f), fitted.imagePoint(0f, 250f))
        assertEquals(ImagePoint(1f, 1f), fitted.imagePoint(1000f, 750f))
        assertNull(fitted.imagePoint(500f, 249f))
        assertEquals(ImagePoint(.5f, 0f), fitted.clampedImagePoint(500f, 249f))

        val landscape = AnnotationViewport.fit(1000f, 600f, 800, 400)
        val zoomed = landscape.transform(250f, 175f, 0f, 0f, 2f)
        assertEquals(first, zoomed.imagePoint(250f, 175f))
        val panned = zoomed.transform(250f, 175f, -50f, 50f, 1f)
        assertEquals(first, panned.imagePoint(200f, 225f))
        val clamped = panned.transform(0f, 0f, 10_000f, -10_000f, 1f)
        assertEquals(ImagePoint(0f, 1f), clamped.imagePoint(0f, 600f))

        val center = panned.imagePoint(500f, 300f)
        val resized = panned.resize(1000f, 500f)
        assertEquals(center, resized.imagePoint(500f, 250f))
    }

    @Test
    fun stroke_width_and_pin_radius_follow_the_longer_edge() {
        for (size in listOf(800 to 400, 400 to 800)) {
            val geometry = AnnotationGeometry(size.first.toFloat(), size.second.toFloat())
            assertEquals(ImagePoint(size.first * .25f, size.second * .25f), geometry.pixel(first))
            assertEquals(3.2f, geometry.stroke(AnnotationWidth.Thin), .001f)
            assertEquals(8f, geometry.stroke(AnnotationWidth.Thick), .001f)
            assertEquals(20f, geometry.pinRadius, .001f)
        }
    }

    @Test
    fun small_images_keep_visible_strokes_and_pins_stay_inside_the_image() {
        val geometry = AnnotationGeometry(30f, 20f)
        assertEquals(1f, geometry.stroke(AnnotationWidth.Thin), .001f)
        assertEquals(2f, geometry.stroke(AnnotationWidth.Thick), .001f)
        assertEquals(ImagePoint(4f, 16f), geometry.pinCenter(ImagePoint(0f, 1f)))
        assertTrue(geometry.hitsPin(ImagePoint(4f / 30f, 16f / 20f), ImagePoint(0f, 1f), 0f))
    }

    @Test
    fun arrowhead_points_back_along_the_shaft_and_handles_a_tap() {
        val geometry = AnnotationGeometry(800f, 400f)
        val start = geometry.pixel(first)
        val end = geometry.pixel(third)
        val (upper, lower) = checkNotNull(geometry.arrowHead(start, end, AnnotationWidth.Thick))
        assertTrue(upper.x < end.x && lower.x < end.x)
        assertTrue(upper.y < end.y && lower.y > end.y)
        assertNull(geometry.arrowHead(start, start, AnnotationWidth.Thick))
    }

    @Test
    fun pins_follow_placement_order_and_are_renumbered_after_delete_undo_and_redo() {
        val pin1 = AnnotationShape.Pin(first, AnnotationColor.Red, "start")
        val pin2 = AnnotationShape.Pin(second, AnnotationColor.Blue, "")
        val arrow = AnnotationShape.Arrow(second, third, AnnotationColor.Yellow, AnnotationWidth.Thin)
        val history = AnnotationHistory(listOf(pin1, arrow, pin2))
        assertEquals(listOf(1, null, 2), history.shapes.pinNumbers())

        val withoutFirst = history.edit(history.shapes - pin1)
        assertEquals(listOf(null, 1), withoutFirst.shapes.pinNumbers())
        val undone = withoutFirst.undo()
        assertEquals(listOf(pin1, arrow, pin2), undone.shapes)
        assertEquals(listOf(1, null, 2), undone.shapes.pinNumbers())
        assertEquals(listOf(null, 1), undone.redo().shapes.pinNumbers())
    }

    @Test
    fun undo_and_redo_restore_clear_and_note_edits_and_new_edits_discard_redo() {
        val pin = AnnotationShape.Pin(first, AnnotationColor.Red, "")
        val noted = pin.copy(note = "look here")
        val history = AnnotationHistory(listOf(pin)).edit(listOf(noted)).edit(emptyList())
        assertTrue(history.shapes.isEmpty())
        val undoClear = history.undo()
        assertEquals(listOf(noted), undoClear.shapes)
        assertEquals(listOf(pin), undoClear.undo().shapes)
        assertTrue(undoClear.redo().shapes.isEmpty())
        assertTrue(undoClear.canRedo)
        assertFalse(undoClear.edit(listOf(pin.copy(note = "over here"))).canRedo)
        assertEquals(undoClear, undoClear.edit(undoClear.shapes))
    }

    @Test
    fun a_second_finger_cancels_the_mark_until_the_gesture_ends() {
        assertEquals(AnnotationGesture.Draw, AnnotationGesture.Draw.withPointers(1))
        val moving = AnnotationGesture.Draw.withPointers(2)
        assertEquals(AnnotationGesture.Move, moving)
        assertEquals(AnnotationGesture.Move, moving.withPointers(1))
    }
}
