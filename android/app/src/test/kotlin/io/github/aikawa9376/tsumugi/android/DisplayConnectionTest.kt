package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DisplayConnectionTest {
    @Test
    fun a_seed_and_its_initial_announcement_start_only_one_watch() {
        val display = DisplayConnection<String>()
        assertFalse(display.canConnect)
        assertTrue(display.sample("wifi"))
        assertFalse(display.start(0))
        assertTrue(display.canConnect)
        assertFalse(display.available("wifi", "wifi", initial = true))
        assertFalse(display.available("wifi", "wifi", initial = false))
    }

    @Test
    fun an_initial_announcement_queued_before_the_seed_does_not_replace_the_current_route() {
        val display = DisplayConnection<String>()
        display.sample("cellular")
        assertFalse(display.available("wifi", "cellular", initial = true))
        assertFalse(display.lost("wifi"))
    }

    @Test
    fun five_and_thirty_second_absences_keep_the_watch_and_make_old_timers_harmless() {
        for (absence in listOf(5_000L, 30_000L)) {
            val display = DisplayConnection<String>()
            display.sample("wifi")
            display.start(0)
            val pause = checkNotNull(display.stop(1_000, healthy = true))
            assertFalse(display.canConnect)
            assertTrue(display.start(1_000 + absence))
            assertTrue(display.canConnect)
            val next = checkNotNull(display.stop(1_000 + absence, healthy = true))
            assertFalse(display.expire(pause, next.until))
            assertTrue(display.expire(next, next.until))
            assertFalse(display.start(next.until))
        }
    }

    @Test
    fun returning_after_sleep_checks_the_absolute_deadline_without_a_timer() {
        val display = DisplayConnection<String>()
        display.sample("wifi")
        display.start(0)
        val pause = checkNotNull(display.stop(1_000, healthy = true))
        assertFalse(display.expire(pause, 60_999))
        assertFalse(display.start(61_000))
    }

    @Test
    fun loss_network_change_and_machine_change_discard_a_paused_watch() {
        val display = DisplayConnection<String>()
        display.sample("wifi")
        display.start(0)
        display.stop(0, healthy = true)
        assertTrue(display.lost("wifi"))
        assertFalse(display.start(5_000))
        assertFalse(display.canConnect)
        display.sample("wifi")
        display.stop(5_001, healthy = true)
        assertTrue(display.available("cellular", "cellular", initial = false))
        assertFalse(display.start(10_000))
        display.stop(10_001, healthy = true)
        display.invalidate()
        assertFalse(display.start(15_000))
    }

    @Test
    fun a_default_network_round_trip_still_invalidates_the_old_route() {
        val display = DisplayConnection<String>()
        display.sample("wifi")
        display.start(0)
        display.stop(0, healthy = true)
        assertTrue(display.available("cellular", "wifi", initial = false))
        assertFalse(display.start(5_000))
    }

    @Test
    fun a_connecting_or_lost_watch_has_no_grace_period() {
        val display = DisplayConnection<String>()
        display.sample("wifi")
        display.start(0)
        assertTrue(display.stop(0, healthy = false) == null)
        assertFalse(display.start(5_000))
    }
}
