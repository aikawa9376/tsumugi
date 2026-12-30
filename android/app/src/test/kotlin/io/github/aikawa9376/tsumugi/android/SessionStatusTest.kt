package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertTrue
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.Prompt
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class SessionStatusTest {
    @Test
    fun only_working_dots_pulse_and_only_with_motion_enabled_in_the_foreground() {
        for (tone in StatusTone.entries) {
            assertEquals(tone == StatusTone.Working, tone.pulses)
        }
        assertEquals(false, pulseEnabled(0, 1f))
        assertEquals(false, pulseEnabled(2, 0f))
        assertEquals(true, pulseEnabled(2, 1f))
    }

    @Test
    fun a_pulse_goes_through_its_period_in_a_few_steps_rather_than_every_frame() = runTest {
        val shown = mutableListOf<Float>()
        val pulsing = launch { pulse(1_200) { shown += it } }
        advanceTimeBy(1_201)
        pulsing.cancel()
        assertEquals((0 until PULSE_STEPS).map { it / 12f } + 0f, shown)
    }

    @Test
    fun a_pulsing_dot_fades_to_a_third_halfway_through_and_is_full_at_rest() {
        assertEquals(1f, dotAlpha(0f), 1e-6f)
        assertEquals(0.3f, dotAlpha(0.5f), 1e-6f)
        assertEquals(1f, dotAlpha(1f), 1e-6f)
        assertEquals(dotAlpha(0.25f), dotAlpha(0.75f), 1e-6f)
    }

    @Test
    fun a_session_waiting_on_the_user_says_what_it_waits_for_in_the_attention_tone() {
        val cases = listOf(
            session("waiting", Prompt.AtWindow("permission prompt")) to "Waiting for permission",
            session("waiting", Prompt.AtWindow("waiting for input")) to "Waiting for input",
            session("waiting", Prompt.AtWindow("a login")) to "Waiting for a login",
            session("done", Prompt.Reply(3uL)) to "Waiting for your reply",
            session("waiting", Prompt.Question(3uL, listOf(PendingQuestion("", "Which?", emptyList(), false, true, secrets = emptyList())))) to "Choice needed",
        )
        for ((entry, label) in cases) {
            assertEquals(SessionStatusInfo(label, StatusTone.Attention), sessionStatus(entry))
        }
    }

    @Test
    fun the_other_states_are_toned_by_whether_they_run_rest_or_have_failed() {
        val cases = mapOf(
            "working" to (StatusTone.Working to "Working"),
            "background" to (StatusTone.Working to "In background"),
            "starting" to (StatusTone.Working to "Starting"),
            "done" to (StatusTone.Idle to "Idle"),
            "idle" to (StatusTone.Idle to "Idle"),
            "sleeping" to (StatusTone.Idle to "Sleeping"),
            "failed" to (StatusTone.Error to "Failed"),
            "exited" to (StatusTone.Error to "Exited"),
        )
        for ((state, expected) in cases) {
            val (tone, label) = expected
            assertEquals(state, SessionStatusInfo(label, tone), sessionStatus(session(state, Prompt.Message)))
        }
    }

    @Test
    fun a_turn_that_ended_with_a_report_is_idle_and_one_that_waits_for_a_reply_is_not() {
        val reports = session("done", Prompt.Message)
        assertEquals(SessionStatusInfo("Idle", StatusTone.Idle), sessionStatus(reports))
        val asks = session("done", Prompt.Reply(3uL))
        assertEquals(SessionStatusInfo("Waiting for your reply", StatusTone.Attention), sessionStatus(asks))
    }

    @Test
    fun a_session_waiting_on_its_workers_is_idle_whoever_it_is() {
        assertEquals(
            SessionStatusInfo("Waiting for workers", StatusTone.Idle),
            sessionStatus(session("awaiting", Prompt.Message)),
        )
        val leader = session("awaiting", Prompt.Message).copy(requestedBy = "Reviewer")
        assertEquals(SessionStatusInfo("Waiting for workers", StatusTone.Idle), sessionStatus(leader))
        val worker = session("awaiting", Prompt.Message).copy(parent = "lead", parentName = "Leader")
        assertEquals(SessionStatusInfo("Waiting on Leader", StatusTone.Idle), sessionStatus(worker))
    }

    @Test
    fun a_tone_from_the_core_is_given_the_matching_colour() {
        val tones = listOf(
            MobileStatusTone.WORKING to StatusTone.Working,
            MobileStatusTone.ATTENTION to StatusTone.Attention,
            MobileStatusTone.DONE to StatusTone.Done,
            MobileStatusTone.IDLE to StatusTone.Idle,
            MobileStatusTone.ERROR to StatusTone.Error,
            MobileStatusTone.DROPPED to StatusTone.Dropped,
        )
        assertEquals(MobileStatusTone.entries, tones.map { it.first })
        for ((core, colour) in tones) assertEquals(colour, core.toStatusTone())
    }

    @Test
    fun a_task_status_the_agent_recorded_is_coloured_like_the_rollup_above_it() {
        assertEquals(StatusTone.Working, timelineTaskTone("in progress"))
        assertEquals(StatusTone.Done, timelineTaskTone("completed"))
        assertEquals(StatusTone.Error, timelineTaskTone("blocked"))
        assertEquals(StatusTone.Idle, timelineTaskTone("not started"))
    }

    @Test
    fun a_choice_and_a_reply_are_worded_apart() {
        val choice = Prompt.Question(3uL, listOf(PendingQuestion("", "Which?", emptyList(), false, true, secrets = emptyList())))
        assertEquals("Choice needed", sessionStatus(session("waiting", choice)).label)
        assertEquals("Waiting for your reply", sessionStatus(session("done", Prompt.Reply(3uL))).label)
    }

    @Test
    fun every_tone_has_a_colour_of_its_own_in_both_themes() {
        for (tone in StatusTone.entries) {
            for (colors in listOf(lightStatusColors, darkStatusColors)) {
                val palette = colors.of(tone)
                assertEquals(false, palette.container == palette.content)
            }
        }
        for (colors in listOf(lightStatusColors, darkStatusColors)) {
            val containers = StatusTone.entries.map { colors.of(it).container }
            assertEquals(containers.size, containers.toSet().size)
        }
    }

    @Test
    fun status_ink_is_readable_and_done_is_distinct_from_selection() {
        for ((scheme, colors) in listOf(light to lightStatusColors, dark to darkStatusColors)) {
            assertTrue(colors.done.container != scheme.primaryContainer)
            for (tone in StatusTone.entries) {
                val palette = colors.of(tone)
                val ink = palette.content.luminance() + 0.05f
                for (surface in listOf(palette.container, scheme.surface, scheme.background)) {
                    val paper = surface.luminance() + 0.05f
                    assertTrue("$tone on $surface", maxOf(ink, paper) / minOf(ink, paper) >= 4.5f)
                }
            }
        }
    }

    private fun session(state: String, prompt: Prompt) = testSession(state, state, prompt)
}
