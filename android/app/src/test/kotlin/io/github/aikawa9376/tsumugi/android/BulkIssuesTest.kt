package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.IssuePriority
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.text.TextRange

class BulkIssuesTest {
    @Test
    fun action_buttons_share_spare_pixels_but_never_squeeze_their_labels() {
        val labels = listOf(76, 108, 64)
        assertEquals(listOf(92, 124, 80), actionWidths(labels, 296))
        assertEquals(listOf(77, 109, 64), actionWidths(labels, 250))
        assertEquals(labels, actionWidths(labels, 200))
        for (screen in listOf(320, 360, 411)) {
            for (scale in listOf(100, 130, 200)) {
                val natural = labels.map { it * scale / 100 }
                val room = screen - 24 - 16
                val widths = actionWidths(natural, room)
                assertEquals(maxOf(room, natural.sum()), widths.sum())
                assertTrue(widths.zip(natural).all { (width, minimum) -> width >= minimum })
            }
        }
    }

    private fun entry(number: ULong, state: String = "open", title: String = "Title $number", id: String = "id$number") =
        IssueEntry(number, id, title, "", state, state, state, MobileStatusTone.IDLE, "normal", emptyList(), emptyList(), emptyList(), null, null, null, emptyList(), null, emptyList(), false, null)

    private fun group(kind: GroupKind, key: String, vararg issues: IssueEntry) = IssueGroup(
        kind = kind,
        key = key,
        name = key,
        project = key.takeIf { kind == GroupKind.PROJECT },
        directory = key.takeIf { kind == GroupKind.DIRECTORY },
        archived = false,
        canAdd = true,
        issues = issues.toList(),
    )

    @Test fun issuePickerSearchesBeyondTheCurrentProjectOnlyShowingHiddenAndDoneOnSearch() {
        val groups = listOf(
            group(GroupKind.DIRECTORY, "/other", entry(13uL), entry(15uL, "closed")),
            group(GroupKind.PROJECT, "here", entry(12uL)),
        )
        val hidden = listOf(group(GroupKind.PROJECT, "here", entry(14uL)))
        fun numbers(query: String) = matchingIssues(groups, hidden, "here", "/here", query).map { it.number }
        assertEquals(listOf(12uL, 13uL), numbers(""))
        assertEquals(listOf(14uL), numbers("#14"))
        assertEquals(listOf(15uL), numbers("15"))
        assertEquals(listOf(12uL, 13uL, 15uL, 14uL), numbers("tITLe"))
    }

    @Test fun issueInsertionKeepsBothSidesAndReplacesOnlyTheSelection() {
        val field = TextFieldState("前old後", TextRange(4, 1))
        field.insertIssue(entry(12uL))
        assertEquals("前 #12 後", field.text.toString())
        assertEquals(TextRange(6), field.selection)
        field.insertIssue(entry(13uL))
        assertEquals("前 #12 #13 後", field.text.toString())
        val quote = TextFieldState("「")
        quote.insertIssue(entry(0uL, title = "Old"))
        assertEquals("「Old ", quote.text.toString())
    }

    private val rules = IssueRules(
        canHide = { it !in setOf("starting", "running", "waiting") },
        moves = {
            when (it) {
                "open", "failed", "cancelled" -> listOf(IssueMove.DONE, IssueMove.CLOSE)
                "done", "closed" -> listOf(IssueMove.REOPEN)
                "queued" -> listOf(IssueMove.CANCEL)
                else -> emptyList()
            }
        },
    )

    private val a = entry(206uL)
    private val b = entry(207uL)
    private val c = entry(211uL)
    private val project = group(GroupKind.PROJECT, "api", a, b, c)
    private val repo = group(GroupKind.DIRECTORY, "/code/tsumugi", entry(1uL), entry(2uL))

    // Selection

    @Test
    fun select_starts_selecting_with_nothing_checked_and_a_tap_checks_and_unchecks() {
        val started = IssueSelection().start()
        assertTrue(started.active)
        assertEquals(0, started.count)
        val three = started.toggle(project, a).toggle(project, b).toggle(project, c)
        assertEquals(3, three.count)
        val two = three.toggle(project, b)
        assertEquals(2, two.count)
        assertTrue(two.contains(project, a.id))
        assertFalse(two.contains(project, b.id))
        assertTrue(two.active)
    }

    @Test
    fun a_selection_that_is_emptied_stays_in_selecting_until_it_is_left() {
        val emptied = IssueSelection().toggle(project, a).toggle(project, a)
        assertTrue(emptied.active)
        assertEquals(0, emptied.count)
        assertFalse(IssueSelection().toggle(project, a).cancelled().active)
        assertEquals(IssueSelection(), IssueSelection().toggle(project, a).cancelled())
    }

    @Test
    fun checking_an_issue_of_another_group_starts_a_selection_there() {
        val selection = IssueSelection().toggle(project, a).toggle(project, b).toggle(repo, repo.issues[0])
        assertEquals(IssueGroupRef(GroupKind.DIRECTORY, "/code/tsumugi"), selection.group)
        assertEquals(setOf(repo.issues[0].id), selection.ids)
        assertTrue(selection.active)
    }

    @Test
    fun the_same_key_in_a_project_and_a_directory_is_two_groups() {
        val sameKey = group(GroupKind.DIRECTORY, "api", entry(9uL))
        val selection = IssueSelection().toggle(project, a).toggle(sameKey, sameKey.issues[0])
        assertEquals(setOf(sameKey.issues[0].id), selection.ids)
    }

    @Test
    fun select_all_takes_the_issues_of_the_selected_group_only() {
        val one = IssueSelection().toggle(project, b)
        val all = one.selectAll(listOf(repo, project))
        assertEquals(setOf(a.id, b.id, c.id), all.ids)
        assertEquals(IssueGroupRef(GroupKind.PROJECT, "api"), all.group)
        // Nothing is chosen to select all of before a group has been picked.
        assertEquals(IssueSelection().start(), IssueSelection().start().selectAll(listOf(project)))
        // Unchecking all by clearing leaves selecting on.
        assertTrue(all.clearedChecks().active)
        assertEquals(0, all.clearedChecks().count)
    }

    @Test
    fun a_selection_follows_issue_ids_when_the_board_refreshes_or_sorts() {
        val selection = IssueSelection().toggle(project, a).toggle(project, c)
        val resorted = group(GroupKind.PROJECT, "api", c, a, b)
        assertEquals(selection, selection.kept(listOf(resorted)))
        assertEquals(listOf(c.id, a.id), selection.issues(listOf(resorted)).map { it.id })
    }

    @Test
    fun an_issue_that_leaves_the_list_drops_out_of_the_selection() {
        val selection = IssueSelection().toggle(project, a).toggle(project, b)
        val without = group(GroupKind.PROJECT, "api", b, c)
        val kept = selection.kept(listOf(without))
        assertEquals(setOf(b.id), kept.ids)
        assertTrue(kept.active)
    }

    @Test
    fun a_group_the_filter_leaves_out_drops_the_whole_selection_but_not_selecting() {
        val selection = IssueSelection().toggle(project, a).toggle(project, b)
        val kept = selection.kept(listOf(repo))
        assertEquals(0, kept.count)
        assertNull(kept.group)
        assertTrue(kept.active)
        // A selection that is not active has nothing to keep.
        assertEquals(IssueSelection(), IssueSelection().kept(listOf(project)))
    }

    @Test
    fun the_selected_issues_come_in_list_order_once_each() {
        val selection = IssueSelection().toggle(project, c).toggle(project, a)
        assertEquals(listOf(a.id, c.id), selection.issues(listOf(project)).map { it.id })
        assertTrue(selection.issues(listOf(repo)).isEmpty())
        assertTrue(selection.issues(emptyList()).isEmpty())
    }

    @Test
    fun an_issue_that_succeeded_leaves_the_selection_and_others_stay() {
        val selection = IssueSelection().toggle(project, a).toggle(project, b).toggle(project, c)
        val after = selection.without(setOf(a.id, c.id))
        assertEquals(setOf(b.id), after.ids)
        assertTrue(after.active)
        assertEquals(selection, selection.without(emptySet()))
    }

    @Test
    fun a_selection_is_saved_as_words_and_read_back() {
        val selection = IssueSelection().toggle(project, a).toggle(project, c)
        assertEquals(selection, IssueSelection.fromSaved(selection.toSaved()))
        assertEquals(IssueSelection(), IssueSelection.fromSaved(IssueSelection().toSaved()))
        assertEquals(IssueSelection().start(), IssueSelection.fromSaved(IssueSelection().start().toSaved()))
        assertEquals(IssueSelection(), IssueSelection.fromSaved(listOf("nonsense")))
    }

    // Copy and the draft

    @Test
    fun copy_lists_the_numbers_once_each_in_list_order() {
        val copy = copyNumbers(listOf(a, b, c, entry(206uL, id = "again")))
        assertEquals("#206、#207、#211", copy.text)
        assertEquals(0, copy.withoutNumber)
    }

    @Test
    fun copy_leaves_out_an_issue_without_a_number_and_counts_it() {
        val copy = copyNumbers(listOf(a, entry(0uL, id = "plain"), c))
        assertEquals("#206、#211", copy.text)
        assertEquals(1, copy.withoutNumber)
        assertEquals("", copyNumbers(listOf(entry(0uL, id = "plain"))).text)
    }

    @Test
    fun the_request_to_a_bot_names_only_the_selected_numbers() {
        assertEquals("#206、#211 を進めてください。", askBotAboutText(listOf(a, c)))
        assertEquals("#206 を進めてください。", askBotAboutText(listOf(a, entry(206uL, id = "again"))))
    }

    @Test
    fun the_request_names_an_issue_without_a_number_by_its_title() {
        assertEquals("#206、「Plain」 を進めてください。", askBotAboutText(listOf(a, entry(0uL, title = "Plain", id = "plain"))))
    }

    // Plan

    @Test
    fun hide_skips_an_issue_at_work_with_the_reason() {
        val running = entry(207uL, "running")
        val plan = bulkPlan(BulkAction.Hide, bulkTargets(listOf(a, running)), lookup(a, running), rules)
        assertNull(plan[0].skip)
        assertEquals("cannot be hidden while running", plan[1].skip)
        assertEquals("#207", plan[1].target.label)
    }

    @Test
    fun done_and_close_follow_the_state_menu_so_a_queued_or_finished_issue_is_skipped() {
        val queued = entry(1uL, "queued")
        val done = entry(2uL, "done")
        val failed = entry(3uL, "failed")
        val cancelled = entry(4uL, "cancelled")
        val running = entry(5uL, "running")
        val all = listOf(a, queued, done, failed, cancelled, running)
        for (action in listOf(BulkAction.Done, BulkAction.Close)) {
            val plan = bulkPlan(action, bulkTargets(all), lookup(*all.toTypedArray()), rules)
            assertEquals(listOf(true, false, false, true, true, false), plan.map { it.skip == null })
        }
        val plan = bulkPlan(BulkAction.Done, bulkTargets(all), lookup(*all.toTypedArray()), rules)
        assertEquals("cannot be marked done while queued", plan[1].skip)
        assertEquals("cannot be closed while done", bulkPlan(BulkAction.Close, bulkTargets(all), lookup(*all.toTypedArray()), rules)[2].skip)
    }

    @Test
    fun a_priority_change_skips_nothing_that_is_listed() {
        val all = listOf(a, entry(1uL, "running"), entry(2uL, "done"), entry(3uL, "queued"))
        val plan = bulkPlan(BulkAction.Priority(IssuePriority.HIGH), bulkTargets(all), lookup(*all.toTypedArray()), rules)
        assertTrue(plan.all { it.skip == null })
    }

    @Test
    fun an_issue_no_longer_listed_is_skipped_by_every_action() {
        for (action in listOf(BulkAction.Hide, BulkAction.Done, BulkAction.Close, BulkAction.Priority(IssuePriority.LOW))) {
            val plan = bulkPlan(action, bulkTargets(listOf(a)), lookup(), rules)
            assertEquals("no longer on the list", plan.single().skip)
        }
    }

    @Test
    fun the_plan_is_made_again_from_the_live_board_so_a_state_that_changed_shows() {
        val targets = bulkTargets(listOf(a, b))
        val before = bulkPlan(BulkAction.Done, targets, lookup(a, b), rules)
        assertTrue(before.all { it.skip == null })
        val after = bulkPlan(BulkAction.Done, targets, lookup(a, entry(207uL, "running")), rules)
        assertNull(after[0].skip)
        assertEquals("cannot be marked done while running", after[1].skip)
    }

    // Run

    private class Asks(private val outcomes: Map<String, IssueOutcome> = emptyMap()) {
        val sent = mutableListOf<String>()
        fun send(@Suppress("UNUSED_PARAMETER") action: BulkAction, issue: IssueEntry): IssueOutcome {
            sent += issue.id
            return outcomes[issue.id] ?: IssueOutcome.Saved
        }
    }

    private fun run(
        action: BulkAction,
        issues: List<IssueEntry>,
        live: List<IssueEntry> = issues,
        asks: Asks = Asks(),
        connected: () -> Boolean = { true },
    ): List<BulkReport> = runBulk(action, bulkTargets(issues), lookup(*live.toTypedArray()), rules, connected, asks::send)

    private fun lookup(vararg issues: IssueEntry): (String) -> IssueEntry? {
        val byId = issues.associateBy { it.id }
        return { byId[it] }
    }

    @Test
    fun a_run_sends_one_ask_for_each_eligible_issue_in_list_order() {
        val running = entry(207uL, "running")
        val asks = Asks()
        val reports = run(BulkAction.Hide, listOf(a, running, c), asks = asks)
        assertEquals(listOf(a.id, c.id), asks.sent)
        assertEquals(
            listOf(BulkResult.Succeeded, BulkResult.Skipped("cannot be hidden while running"), BulkResult.Succeeded),
            reports.map { it.result },
        )
    }

    @Test
    fun an_issue_that_started_after_the_plan_is_skipped_just_before_it_is_sent() {
        val asks = Asks()
        val reports = run(BulkAction.Done, listOf(a, b, c), live = listOf(a, entry(207uL, "running"), c), asks = asks)
        assertEquals(listOf(a.id, c.id), asks.sent)
        assertEquals(BulkResult.Skipped("cannot be marked done while running"), reports[1].result)
    }

    @Test
    fun an_issue_that_vanished_after_the_plan_is_skipped() {
        val asks = Asks()
        val reports = run(BulkAction.Priority(IssuePriority.HIGH), listOf(a, b), live = listOf(a), asks = asks)
        assertEquals(listOf(a.id), asks.sent)
        assertEquals(BulkResult.Skipped("no longer on the list"), reports[1].result)
    }

    @Test
    fun a_definite_failure_is_reported_and_the_run_goes_on() {
        val asks = Asks(mapOf(b.id to IssueOutcome.NotSaved("busy"), c.id to IssueOutcome.Refused("old host")))
        val reports = run(BulkAction.Close, listOf(a, b, c), asks = asks)
        assertEquals(listOf(a.id, b.id, c.id), asks.sent)
        assertEquals(
            listOf(
                BulkResult.Succeeded,
                BulkResult.Failed("Not changed. busy"),
                BulkResult.Failed("The work machine refused it. old host"),
            ),
            reports.map { it.result },
        )
    }

    @Test
    fun a_lost_answer_is_unknown_and_stops_the_run_without_retrying() {
        val asks = Asks(mapOf(b.id to IssueOutcome.Unknown("timed out")))
        val reports = run(BulkAction.Hide, listOf(a, b, c), asks = asks)
        assertEquals(listOf(a.id, b.id), asks.sent)
        assertEquals(BulkResult.Succeeded, reports[0].result)
        assertEquals(BulkResult.Unknown("It may have been changed, but the answer was lost. timed out"), reports[1].result)
        assertEquals(BulkResult.Skipped("an earlier change could not be confirmed"), reports[2].result)
    }

    @Test
    fun a_connection_lost_between_two_asks_skips_the_rest() {
        val asks = Asks()
        var live = true
        val reports = runBulk(
            BulkAction.Hide, bulkTargets(listOf(a, b, c)), lookup(a, b, c), rules, { live },
            { action, issue ->
                live = false
                asks.send(action, issue)
            },
        )
        assertEquals(listOf(a.id), asks.sent)
        assertEquals(BulkResult.Succeeded, reports[0].result)
        assertEquals(BulkResult.Skipped("the connection was lost"), reports[1].result)
        assertEquals(BulkResult.Skipped("the connection was lost"), reports[2].result)
    }

    @Test
    fun an_ask_that_was_not_sent_because_the_connection_closed_is_skipped_with_the_rest() {
        var live = true
        val reports = runBulk(
            BulkAction.Done, bulkTargets(listOf(a, b, c)), lookup(a, b, c), rules, { live },
            { _, issue ->
                if (issue.id == b.id) {
                    live = false
                    IssueOutcome.NotSaved("The connection closed before it was sent")
                } else IssueOutcome.Saved
            },
        )
        assertEquals(
            listOf(
                BulkResult.Succeeded,
                BulkResult.Skipped("the connection was lost"),
                BulkResult.Skipped("the connection was lost"),
            ),
            reports.map { it.result },
        )
    }

    @Test
    fun a_run_that_starts_without_a_connection_sends_nothing() {
        val asks = Asks()
        val reports = run(BulkAction.Hide, listOf(a, b), asks = asks, connected = { false })
        assertTrue(asks.sent.isEmpty())
        assertTrue(reports.all { it.result == BulkResult.Skipped("the connection was lost") })
    }

    @Test
    fun an_issue_skipped_by_the_rules_keeps_its_own_reason_after_the_connection_is_lost() {
        val running = entry(207uL, "running")
        val reports = run(BulkAction.Hide, listOf(running, a), connected = { false })
        assertEquals(BulkResult.Skipped("cannot be hidden while running"), reports[0].result)
        assertEquals(BulkResult.Skipped("the connection was lost"), reports[1].result)
    }

    @Test
    fun progress_counts_the_issues_dealt_with() {
        val seen = mutableListOf<Int>()
        runBulk(BulkAction.Hide, bulkTargets(listOf(a, b)), lookup(a, b), rules, { true }, { _, _ -> IssueOutcome.Saved }, seen::add)
        assertEquals(listOf(1, 2), seen)
    }

    @Test
    fun retry_offers_only_issues_definitely_not_changed() {
        val asks = Asks(mapOf(b.id to IssueOutcome.NotSaved("busy"), c.id to IssueOutcome.Unknown("lost")))
        val reports = run(BulkAction.Done, listOf(a, b, c, entry(300uL, id = "late")), asks = asks)
        assertEquals(listOf(b.id), reports.retryable().map { it.id })
        assertEquals(setOf(a.id), reports.succeeded())
    }

    @Test
    fun a_summary_counts_each_kind_of_result() {
        val asks = Asks(mapOf(b.id to IssueOutcome.NotSaved("busy"), c.id to IssueOutcome.Unknown("lost")))
        val reports = run(BulkAction.Done, listOf(a, b, c, entry(300uL, id = "late")), asks = asks)
        assertEquals("1 changed, 1 not changed, 1 may have been changed, 1 skipped", bulkSummary(reports))
        assertEquals("2 changed", bulkSummary(run(BulkAction.Done, listOf(a, b))))
    }

    @Test
    fun a_result_line_names_the_issue_and_what_happened() {
        assertEquals("#206: changed", bulkLine(BulkReport(BulkTarget("x", 206uL, "T"), BulkResult.Succeeded)))
        assertEquals("「T」: Not changed. busy", bulkLine(BulkReport(BulkTarget("x", 0uL, "T"), BulkResult.Failed("Not changed. busy"))))
        assertEquals("#7: skipped, running", bulkLine(BulkReport(BulkTarget("x", 7uL, "T"), BulkResult.Skipped("running"))))
    }

    @Test
    fun what_each_action_does_is_said_before_it_is_confirmed() {
        assertTrue(BulkAction.Hide.explanation().contains("window"))
        assertTrue(BulkAction.Done.explanation().contains("finished"))
        assertTrue(BulkAction.Close.explanation().contains("given up"))
        assertTrue(BulkAction.Done.explanation().contains("may proceed"))
        assertTrue(BulkAction.Close.explanation().contains("may proceed"))
        assertTrue(BulkAction.Priority(IssuePriority.HIGH).explanation().contains("waits for"))
        assertFalse(BulkAction.Hide.explanation().contains("may proceed"))
    }
}
