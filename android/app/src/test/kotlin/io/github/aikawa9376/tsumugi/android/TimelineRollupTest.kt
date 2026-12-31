package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.RollupCard
import io.github.aikawa9376.tsumugi.core.RollupStanding
import io.github.aikawa9376.tsumugi.core.RollupSummary
import io.github.aikawa9376.tsumugi.core.TimelineRollup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TimelineRollupTest {
    private fun card(
        key: String,
        depth: UInt = 0u,
        standing: RollupStanding = RollupStanding.RUNNING,
        session: String? = key,
        cut: UInt = 0u,
        below: UInt = 0u,
    ) = RollupCard(
        key = key,
        depth = depth,
        task = false,
        title = "title $key",
        standing = standing,
        word = when (standing) {
            RollupStanding.RUNNING -> "Running"
            RollupStanding.AWAITING_USER -> "Awaiting you"
            RollupStanding.BLOCKED -> "Blocked"
            RollupStanding.WAITING -> "Not started"
            RollupStanding.DONE -> "Done"
            RollupStanding.FAILED -> "Failed"
        },
        tone = MobileStatusTone.IDLE,
        percent = null,
        code = null,
        session = session,
        startedMs = null,
        endedMs = null,
        below = below,
        cut = cut,
        steps = emptyList(),
        expandable = below > 0u,
        progressLabel = null,
        current = null,
        open = standing in listOf(RollupStanding.RUNNING, RollupStanding.AWAITING_USER, RollupStanding.BLOCKED),
    )

    private fun summary(
        running: UInt = 0u, awaiting: UInt = 0u, blocked: UInt = 0u,
        waiting: UInt = 0u, done: UInt = 0u, failed: UInt = 0u,
    ) = RollupSummary(running, awaiting, blocked, waiting, done, failed)

    private fun rollup(vararg cards: RollupCard, cut: UInt = 0u, overall: UInt? = null) =
        TimelineRollup(summary(), cards.toList(), overall, cut, cards.size > 1)

    @Test
    fun completed_trees_are_hidden_until_requested_then_limited_to_the_recent_page() {
        assertEquals(emptyList<Int>(), completedPage(listOf(1,2,3), false, 2u))
        assertEquals(listOf(1,2), completedPage(listOf(1,2,3), true, 2u))
    }

    private fun keys(items: List<RollupItem>) = items.map {
        when (it) {
            is RollupItem.Card -> it.card.key + if (it.unfolded) "+" else "-"
            is RollupItem.More -> "more:${it.count}@${it.depth}"
        }
    }

    @Test
    fun a_running_blocked_or_awaiting_card_starts_unfolded_and_a_done_or_failed_one_folded() {
        val all = RollupStanding.entries.mapIndexed { i, standing -> card("c$i", standing = standing) }
        val items = rollupItems(rollup(*all.toTypedArray()), emptyMap())
        assertEquals(listOf("c0+", "c1+", "c2+", "c3-", "c4-", "c5-"), keys(items))
    }

    @Test
    fun a_tap_on_the_arrow_folds_or_unfolds_a_card_over_how_it_starts() {
        val running = card("a", standing = RollupStanding.RUNNING)
        val done = card("b", standing = RollupStanding.DONE)
        val chosen = mapOf("a" to false, "b" to true)
        assertFalse(isUnfolded(running, chosen))
        assertTrue(isUnfolded(done, chosen))
        assertTrue(isUnfolded(running, emptyMap()))
        assertFalse(isUnfolded(done, emptyMap()))
    }

    @Test
    fun a_folded_card_hides_everything_below_it_and_an_unfolded_one_shows_it() {
        val cards = arrayOf(
            card("a", standing = RollupStanding.DONE, below = 2u),
            card("a/b", depth = 1u, standing = RollupStanding.RUNNING, below = 1u),
            card("a/b/c", depth = 2u, standing = RollupStanding.RUNNING),
            card("d", standing = RollupStanding.RUNNING),
        )
        assertEquals(listOf("a-", "d+"), keys(rollupItems(rollup(*cards), emptyMap())))
        assertEquals(
            listOf("a+", "a/b+", "a/b/c+", "d+"),
            keys(rollupItems(rollup(*cards), mapOf("a" to true))),
        )
        assertEquals(
            listOf("a+", "a/b-", "d+"),
            keys(rollupItems(rollup(*cards), mapOf("a" to true, "a/b" to false))),
        )
    }

    @Test
    fun the_finished_ones_left_out_are_said_after_what_an_unfolded_card_holds_and_not_for_a_folded_one() {
        val cards = arrayOf(
            card("a", standing = RollupStanding.RUNNING, cut = 3u, below = 4u),
            card("a/b", depth = 1u, standing = RollupStanding.DONE),
            card("c", standing = RollupStanding.DONE, cut = 9u),
        )
        assertEquals(
            listOf("a+", "a/b-", "more:3@1", "c-"),
            keys(rollupItems(rollup(*cards), emptyMap())),
        )
        assertEquals(
            listOf("a-", "c-"),
            keys(rollupItems(rollup(*cards), mapOf("a" to false))),
        )
        assertEquals(
            listOf("a+", "a/b-", "more:3@1", "c+", "more:9@1"),
            keys(rollupItems(rollup(*cards), mapOf("c" to true))),
        )
    }

    @Test
    fun the_finished_ones_left_out_of_the_top_level_are_said_last() {
        val items = rollupItems(rollup(card("a", standing = RollupStanding.DONE), cut = 4u), emptyMap())
        assertEquals(listOf("a-", "more:4@0"), keys(items))
        assertEquals("4 more finished", moreFinishedText(4u))
    }

    @Test
    fun a_card_opens_the_session_it_stands_for_and_a_waiting_task_opens_nothing() {
        assertEquals(CatchUpDestination.Session("listed"), card("a", session = "listed").destination())
        assertNull(card("t", standing = RollupStanding.WAITING, session = null).copy(code = null).destination())
    }

    @Test
    fun a_card_whose_session_ended_opens_its_summary_by_its_code() {
        assertEquals(CatchUpDestination.Ended("f9vu"), card("a", session = null).copy(code = "f9vu").destination())
    }

    @Test
    fun only_blocked_and_awaiting_cards_stand_out() {
        assertTrue(standsOut(RollupStanding.BLOCKED))
        assertTrue(standsOut(RollupStanding.AWAITING_USER))
        assertFalse(standsOut(RollupStanding.RUNNING))
        assertFalse(standsOut(RollupStanding.FAILED))
        assertTrue(timelineNeedsClock(true, rollup(card("run")), emptyList()))
    }

    @Test
    fun current_step_is_hidden_only_when_the_list_is_visible() {
        assertTrue(showCurrentStep(false, true))
        assertTrue(showCurrentStep(true, false))
        assertFalse(showCurrentStep(true, true))
    }

    @Test
    fun descendants_keep_their_sections_even_without_a_plan() {
        assertEquals(listOf("Active", "Below", "Subagents", "Completed"),
            timelineSections(true, true, true, true).map { it.name })
        assertEquals(listOf("Below", "Subagents"),
            timelineSections(false, true, true, false).map { it.name })
        assertFalse(standsOut(RollupStanding.DONE))
        assertFalse(standsOut(RollupStanding.WAITING))
    }

    @Test
    fun how_long_a_card_took_runs_until_it_ended_or_until_now() {
        assertNull(elapsedText(null, null, 1_000_000L))
        assertEquals("<1 min", elapsedText(1_000uL, null, 30_000L))
        assertEquals("12 min", elapsedText(0uL, null, 12 * 60_000L + 5_000))
        assertEquals("2 h 5 min", elapsedText(0uL, 125uL * 60_000uL, 9_999_999_999L))
        assertEquals("1 d 3 h", elapsedText(0uL, null, (27 * 60 * 60_000L)))
        assertNull(belowText(0u))
        assertEquals("3 below", belowText(3u))
    }

    @Test
    fun the_overall_share_is_told_in_percent_and_clamped_for_the_bar() {
        assertEquals("75%", overallText(75u))
        assertEquals(0.75f, overallFraction(75u), 0.0001f)
        assertEquals(1f, overallFraction(130u), 0.0001f)
        assertNull(rollup(card("a"), overall = null).overall)
        assertEquals(40u, rollup(card("a"), overall = 40u).overall)
    }
}
