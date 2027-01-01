package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ScheduleIcon
import io.github.aikawa9376.tsumugi.core.SessionSchedule
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScheduleSectionTest {
    private fun schedule(
        id: String = "s",
        once: Boolean = false,
        enabled: Boolean = true,
        nextMs: ULong? = null,
        heldMs: ULong? = null,
        failedMs: ULong? = null,
    ) = SessionSchedule(
        id = id,
        name = id,
        kind = "Home Chat",
        icon = ScheduleIcon.BELL_UP,
        cadence = "daily 09:00",
        timezone = "UTC",
        prompt = "",
        enabled = enabled,
        once = once,
        nextMs = nextMs,
        heldMs = heldMs,
        failedMs = failedMs,
        note = null,
    )

    @Test
    fun the_first_three_show_until_all_are_asked_for() {
        val all = listOf("a", "b", "c", "d").map { schedule(it) }
        assertEquals(listOf("a", "b", "c"), shownSchedules(all, false).map { it.id })
        assertEquals(all, shownSchedules(all, true))
        assertEquals(emptyList<SessionSchedule>(), shownSchedules(emptyList(), false))
    }

    @Test
    fun only_a_one_time_wake_is_cancelled() {
        assertTrue(offersCancel(schedule(once = true)))
        assertFalse(offersCancel(schedule()))
    }

    @Test
    fun a_row_ends_with_when_it_runs_or_why_not() {
        val minute = 60_000uL
        assertEquals("Paused", scheduleTag(schedule(enabled = false, nextMs = minute), 0))
        assertEquals("Waiting", scheduleTag(schedule(heldMs = 1uL), 0))
        assertEquals("next in 14 min", scheduleTag(schedule(nextMs = 14uL * minute), 0))
        assertEquals("in 14 min", scheduleTag(schedule(once = true, nextMs = 14uL * minute), 0))
        assertEquals("Enabled", scheduleTag(schedule(), 0))
    }

    @Test
    fun a_failure_is_said_before_a_wait() {
        assertNull(scheduleTrouble(schedule(), 0))
        assertEquals("Waiting for input · just now", scheduleTrouble(schedule(heldMs = 1uL), 2))
        assertEquals("Last run failed · just now", scheduleTrouble(schedule(heldMs = 1uL, failedMs = 1uL), 2))
    }
}
