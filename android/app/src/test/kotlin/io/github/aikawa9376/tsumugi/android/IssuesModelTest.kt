package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotEntry
import io.github.aikawa9376.tsumugi.core.BotFields
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueCounts
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.SessionCounts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class IssuesModelTest {
    private fun entry(number: ULong, state: String = "open", priority: String = "normal", title: String = "Title $number") =
        IssueEntry(number, "id$number", title, "", state, state, priority, emptyList(), null, null, null, emptyList())

    private fun group(kind: GroupKind, key: String, canAdd: Boolean = true) = IssueGroup(
        kind = kind,
        key = key,
        name = key,
        project = key.takeIf { kind == GroupKind.PROJECT },
        directory = key.takeIf { kind == GroupKind.DIRECTORY },
        archived = false,
        canAdd = canAdd,
        issues = emptyList(),
    )

    @Test
    fun the_issues_screen_shows_all_groups_only_project_tasks_or_only_directory_issues() {
        val groups = listOf(group(GroupKind.PROJECT, "api"), group(GroupKind.DIRECTORY, "/code/tsumugi"))
        assertEquals(listOf("api", "/code/tsumugi"), visibleGroups(groups, IssueFilter.All).map { it.key })
        assertEquals(listOf("api"), visibleGroups(groups, IssueFilter.Tasks).map { it.key })
        assertEquals(listOf("/code/tsumugi"), visibleGroups(groups, IssueFilter.Issues).map { it.key })
    }

    @Test
    fun only_visible_issue_rows_with_links_request_refreshes() {
        val linked = entry(7uL).copy(pullRequests = listOf(
            PullRequest("org/repo", 11uL, "Handoff", "https://github.com/org/repo/pull/11", "Draft"),
        ))
        val unlinked = entry(8uL)
        val other = linked.copy(id = "other")
        val project = group(GroupKind.PROJECT, "api").copy(issues = listOf(linked, unlinked, other))
        val repository = group(GroupKind.DIRECTORY, "/repo").copy(issues = listOf(linked))
        val visible = setOf(issueRowKey(project, linked), issueRowKey(project, unlinked))
        assertEquals(listOf(linked.id), visibleIssuePullRows(listOf(project, repository), visible))
        assertEquals(emptyList<String>(), visibleIssuePullRows(listOf(repository), visible))
    }

    @Test
    fun an_issue_s_state_is_toned_like_a_session_s_status_and_an_unmerged_ending_keeps_its_tone() {
        assertEquals(StatusTone.Idle, issueTone("open"))
        assertEquals(StatusTone.Working, issueTone("queued"))
        assertEquals(StatusTone.Working, issueTone("running"))
        assertEquals(StatusTone.Attention, issueTone("waiting"))
        assertEquals(StatusTone.Done, issueTone("done"))
        assertEquals(StatusTone.Error, issueTone("failed"))
        assertEquals(StatusTone.Idle, issueTone("cancelled"))
        assertEquals(StatusTone.Done, issueTone("done · unmerged"))
        assertEquals(StatusTone.Idle, issueTone("something new"))
    }

    @Test
    fun a_priority_other_than_normal_is_worded_and_normal_is_left_out() {
        assertEquals("High priority", priorityLabel("high"))
        assertEquals("Low priority", priorityLabel("low"))
        assertNull(priorityLabel("normal"))
    }

    @Test
    fun a_number_is_written_with_a_hash_and_an_unnumbered_issue_has_none() {
        assertEquals("#12", issueTag(entry(12uL)))
        assertNull(issueTag(entry(0uL)))
    }

    @Test
    fun a_group_says_whether_it_is_a_project_or_a_repository_and_only_one_that_takes_an_issue_has_a_plus() {
        assertEquals("Project", groupKindLabel(GroupKind.PROJECT))
        assertEquals("Repo", groupKindLabel(GroupKind.DIRECTORY))
        assertTrue(group(GroupKind.PROJECT, "api").showsAdd())
        assertFalse(group(GroupKind.PROJECT, "old", canAdd = false).showsAdd())
    }

    @Test
    fun an_issue_is_offered_to_a_bot_by_its_number_and_a_task_only_to_its_project_s_bots() {
        assertEquals("issue #12 を進めて", askBotText(entry(12uL)))
        assertEquals("「Fix it」を進めて", askBotText(entry(0uL, title = "Fix it")))
        val projects = listOf(
            BotProject("api", "API", listOf(BotEntry("b1", "Bot", null, BotFields("Bot", "", null, null, null)))),
            BotProject("web", "Web", listOf(BotEntry("b2", "Bot", null, BotFields("Bot", "", null, null, null)))),
        )
        assertEquals(listOf("api"), botsFor(group(GroupKind.PROJECT, "api"), projects).map { it.id })
        assertEquals(listOf("api", "web"), botsFor(group(GroupKind.DIRECTORY, "/code"), projects).map { it.id })
    }

    @Test
    fun the_overview_rows_leave_out_what_is_zero_and_put_what_waits_on_the_user_first() {
        val sessions = SessionCounts(
            starting = 1u, working = 2u, background = 0u, waiting = 3u, idle = 0u, done = 4u, failed = 0u, resting = 5u,
        )
        assertEquals(
            listOf(
                CountRow("Waiting on you", 3, StatusTone.Attention),
                CountRow("Working", 3, StatusTone.Working),
                CountRow("Done", 4, StatusTone.Done),
                CountRow("Asleep", 5, StatusTone.Idle),
            ),
            sessionRows(sessions),
        )
        assertEquals(emptyList<CountRow>(), issueRows(IssueCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u)))
        assertEquals(
            listOf(CountRow("Queued", 2, StatusTone.Working), CountRow("Failed", 1, StatusTone.Error)),
            issueRows(IssueCounts(open = 0u, queued = 2u, running = 0u, waiting = 0u, done = 0u, failed = 1u, closed = 0u)),
        )
    }

    @Test
    fun only_an_open_issue_can_be_edited() {
        assertTrue(entry(1u, "open").editable())
        for (state in listOf("queued", "running", "waiting", "done", "failed", "closed", "cancelled")) {
            assertFalse(state, entry(2u, state).editable())
        }
    }

    @Test
    fun an_edit_and_a_new_issue_of_one_group_are_written_apart_and_an_edit_of_another_machine_is_another_edit() {
        val api = group(GroupKind.PROJECT, "api")
        val issue = entry(3u)
        val keys = listOf(
            IssueSlot(api).key("m"),
            IssueSlot(api, issue).key("m"),
            IssueSlot(api, entry(4u)).key("m"),
            IssueSlot(api, issue).key("other"),
        )
        assertEquals(keys.size, keys.toSet().size)
        assertEquals(issueDraftKey("m", GroupKind.PROJECT, "api"), IssueSlot(api).key("m"))
    }

    @Test
    fun only_an_issue_at_work_cannot_be_taken_off_the_list() {
        for (state in listOf("open", "queued", "done", "closed", "failed", "cancelled")) {
            assertTrue(state, entry(1u, state).hideable())
        }
        for (state in listOf("starting", "running", "waiting")) {
            assertFalse(state, entry(2u, state).hideable())
        }
    }

    @Test
    fun an_issue_not_taken_off_says_why_and_one_taken_off_says_nothing() {
        assertNull(hideNote(IssueOutcome.Saved))
        assertEquals("Not taken off the list. gone", hideNote(IssueOutcome.NotSaved("gone")))
        assertEquals("The work machine refused it. busy", hideNote(IssueOutcome.Refused("busy")))
        assertEquals(
            "It may have been taken off, but the answer was lost. cut",
            hideNote(IssueOutcome.Unknown("cut")),
        )
    }

    @Test
    fun the_menu_names_the_states_the_moves_lead_to() {
        assertEquals(
            listOf("Done", "Closed", "Open", "Cancelled"),
            listOf(IssueMove.DONE, IssueMove.CLOSE, IssueMove.REOPEN, IssueMove.CANCEL).map { it.label() },
        )
        assertEquals("Waiting", stateLabel("waiting"))
    }

    @Test
    fun an_issue_not_moved_says_why_and_one_moved_says_nothing() {
        assertNull(moveNote(IssueOutcome.Saved))
        assertEquals("Not changed. gone", moveNote(IssueOutcome.NotSaved("gone")))
        assertEquals("The work machine refused it. busy", moveNote(IssueOutcome.Refused("busy")))
        assertEquals(
            "It may have been changed, but the answer was lost. cut",
            moveNote(IssueOutcome.Unknown("cut")),
        )
    }
}

class IssueDetailPathTest {
    @Test
    fun following_references_keeps_the_previous_details_for_back() {
        val first = issuePathAfterOpening(arrayListOf(), "first")
        val second = issuePathAfterOpening(first, "second")
        assertEquals(listOf("first", "second"), second)
        assertEquals(second, issuePathAfterOpening(second, "second"))
        assertEquals(first, issuePathAfterBack(second))
        assertEquals(emptyList<String>(), issuePathAfterBack(first))
    }
}
