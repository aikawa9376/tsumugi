package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.RollupCard
import io.github.aikawa9376.tsumugi.core.RollupStanding
import io.github.aikawa9376.tsumugi.core.RollupSummary
import io.github.aikawa9376.tsumugi.core.SubagentEntry
import io.github.aikawa9376.tsumugi.core.TimelineRollup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionPanesTest {
    @Test
    fun only_the_active_timeline_with_unfinished_work_needs_a_clock() {
        val agent = SubagentEntry(
            "a", "Survey", null, null, "", "running", "Running", MobileStatusTone.WORKING,
            1uL, null, null, emptyList(),
        )
        val done = agent.copy(standing = "done", endedMs = 2uL)
        val card = RollupCard(
            key = "b", depth = 0u, task = false, title = "Review", standing = RollupStanding.RUNNING,
            word = "Running", tone = MobileStatusTone.WORKING, percent = null, code = null, session = "b",
            startedMs = 1uL, endedMs = null, below = 0u, cut = 0u, steps = emptyList(), expandable = false,
            progressLabel = null, current = null, open = true,
        )
        val rollup = TimelineRollup(RollupSummary(1u, 0u, 0u, 0u, 0u, 0u), listOf(card), null, 0u, false)
        val finished = rollup.copy(cards = listOf(card.copy(standing = RollupStanding.DONE, endedMs = 2uL)))

        assertFalse(timelineNeedsClock(false, rollup, listOf(agent)))
        assertFalse(timelineNeedsClock(true, null, emptyList()))
        assertFalse(timelineNeedsClock(true, finished, listOf(done)))
        assertTrue(timelineNeedsClock(true, finished, listOf(done, agent)))
        assertTrue(timelineNeedsClock(true, rollup, listOf(done)))
    }

    @Test
    fun only_a_conversation_with_a_reply_target_moves_its_waiting_status_into_the_input_field() {
        val message = PromptTarget(SessionKey("work", "session"), "generation")
        val reply = message.copy(wait = 8uL)

        assertTrue(waitingInComposer(reply, timeline = false))
        assertFalse(waitingInComposer(reply, timeline = true))
        assertFalse(waitingInComposer(message, timeline = false))
        assertFalse(waitingInComposer(null, timeline = false))
    }

    @Test
    fun a_phone_or_narrow_split_shows_the_list_until_a_session_is_opened() {
        for (width in listOf(360f, 600f, 839f)) {
            assertEquals(SessionPanes.List, sessionPanes(width, hasSession = false))
            assertEquals(SessionPanes.Detail, sessionPanes(width, hasSession = true))
        }
    }

    @Test
    fun a_wide_window_keeps_the_list_available_before_and_after_selecting_a_session() {
        for (width in listOf(840f, 960f, 1200f)) {
            assertEquals(SessionPanes.SideBySide, sessionPanes(width, hasSession = false))
            assertEquals(SessionPanes.SideBySide, sessionPanes(width, hasSession = true))
        }
    }

    @Test
    fun the_detail_has_a_conversation_page_then_a_timeline_page_and_an_index_beyond_them_keeps_the_nearest() {
        assertEquals(listOf(DetailPage.Conversation, DetailPage.Timeline), DetailPage.pages(false))
        assertEquals(DetailPage.Conversation, DetailPage.at(0))
        assertEquals(DetailPage.Timeline, DetailPage.at(1))
        assertEquals(DetailPage.Conversation, DetailPage.at(-1))
        assertEquals(DetailPage.Timeline, DetailPage.at(5))
        assertEquals(listOf("Conversation", "Timeline"), DetailPage.pages(false).map { it.label })
    }
}
