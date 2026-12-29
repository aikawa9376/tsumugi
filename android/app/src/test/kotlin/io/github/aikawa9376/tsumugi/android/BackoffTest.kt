package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class BackoffTest {
    @Test
    fun after_input_the_first_read_follows_settling_then_reads_slow_to_sixteen_seconds() {
        val waits = consoleBackoff(followUp = true)
        assertEquals(
            listOf(350L, 1000L, 2000L, 4000L, 8000L, 16000L, 16000L),
            listOf(CONSOLE_KEY_SETTLE_MS) + List(6) { waits.next(false) },
        )
        assertEquals(4000L, waits.next(true))
    }

    @Test
    fun a_manual_refresh_reads_immediately_then_checks_again_after_settling() {
        val waits = consoleBackoff(followUp = true, manual = true)
        assertEquals(listOf(350L, 1000L, 2000L, 4000L), List(4) { waits.next(true) })
    }

    @Test
    fun even_without_a_first_result_waits_start_short_double_stop_at_the_cap_and_reset_on_change() {
        val backoff = consoleBackoff()
        assertEquals(
            listOf(4_000L, 8_000L, 16_000L, 16_000L, 4_000L, 4_000L, 8_000L),
            listOf(false, false, false, false, true, true, false).map(backoff::next),
        )
    }
}
