package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class BackoffTest {
    @Test
    fun even_without_a_first_result_waits_start_short_double_stop_at_the_cap_and_reset_on_change() {
        val backoff = consoleBackoff()
        assertEquals(
            listOf(4_000L, 8_000L, 16_000L, 16_000L, 4_000L, 4_000L, 8_000L),
            listOf(false, false, false, false, true, true, false).map(backoff::next),
        )
    }
}
