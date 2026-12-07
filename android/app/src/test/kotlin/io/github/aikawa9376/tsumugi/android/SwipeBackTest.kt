package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class SwipeBackTest {
    @Test
    fun a_drag_to_the_right_past_the_threshold_goes_back_when_released() {
        val swipe = SwipeBack(threshold = 100f)
        swipe.pull(60f)
        swipe.pull(50f)
        assertEquals(true, swipe.release())
    }

    @Test
    fun a_short_drag_does_not_go_back() {
        val swipe = SwipeBack(threshold = 100f)
        swipe.pull(99f)
        assertEquals(false, swipe.release())
    }

    @Test
    fun a_drag_back_to_the_left_takes_away_what_was_pulled() {
        val swipe = SwipeBack(threshold = 100f)
        swipe.pull(150f)
        swipe.pull(-80f)
        assertEquals(false, swipe.release())
    }

    @Test
    fun a_release_starts_the_next_drag_from_nothing() {
        val swipe = SwipeBack(threshold = 100f)
        swipe.pull(150f)
        assertEquals(true, swipe.release())
        assertEquals(false, swipe.release())
        swipe.pull(60f)
        assertEquals(false, swipe.release())
    }

    @Test
    fun a_drag_to_the_left_first_does_not_owe_anything_to_the_next_drag_to_the_right() {
        val swipe = SwipeBack(threshold = 100f)
        swipe.pull(-500f)
        swipe.pull(120f)
        assertEquals(true, swipe.release())
    }
}
