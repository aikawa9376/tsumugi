package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotEntry
import io.github.aikawa9376.tsumugi.core.BotFields
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueCounts
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueLink
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.PredecessorChanges
import io.github.aikawa9376.tsumugi.core.PredecessorDraft
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.SessionCounts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class IssuesModelTest {
    private fun entry(number: ULong, state: String = "open", priority: String = "normal", title: String = "Title $number") =
        IssueEntry(number, "id$number", title, "", state, state, priority, emptyList(), emptyList(), emptyList(), null, null, null, emptyList(), null)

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

/** The edit of what an issue follows. The core's draft functions are injected: no native library is loaded here. */
class PredecessorEditTest {
    private fun link(number: ULong, blocking: Boolean = true, state: String = "open") =
        IssueLink(number, "id$number", "Title $number", state, state, blocking)

    private fun entry(
        number: ULong,
        follows: List<ULong> = emptyList(),
        followedBy: List<ULong> = emptyList(),
    ) = IssueEntry(
        number, "id$number", "Title $number", "", "open", "open", "normal", emptyList(),
        follows.map { link(it) }, followedBy.map { link(it) }, null, null, null, emptyList(), null,
    )

    /** What the core's functions are said to do, in the smallest form the tests can state. */
    private val rules = PredecessorRules(
        draft = { PredecessorDraft(original = it, current = it) },
        add = { d, id -> if (id in d.current) d else d.copy(current = d.current + id) },
        remove = { d, id -> d.copy(current = d.current - id) },
        clear = { d -> d.copy(current = emptyList()) },
        revert = { d -> PredecessorDraft(d.original, d.original) },
        changes = { d ->
            val added = d.current.filter { it !in d.original }
            val removed = d.original.filter { it !in d.current }
            PredecessorChanges(added, removed, d.current.isEmpty() && d.original.isNotEmpty(), added.isNotEmpty() || removed.isNotEmpty())
        },
    )

    private val issue = entry(5uL, follows = listOf(1uL, 2uL))

    private fun begun() = PredecessorEdit.begin(issue, rules)

    @Test
    fun an_edit_begins_from_the_ids_the_issue_follows_in_the_order_chosen() {
        val edit = begun()
        assertEquals(listOf("id1", "id2"), edit.draft.original)
        assertEquals(listOf("id1", "id2"), edit.draft.current)
        assertFalse(edit.changes(rules).changed)
        assertFalse(edit.canSave(issue, true, rules))
        assertEquals(edit, edit.reviewed(rules))
    }

    @Test
    fun adding_and_removing_change_the_draft_through_the_core_and_review_lists_them() {
        val edit = begun().added("id9", rules).removed("id1", rules)
        assertEquals(listOf("id2", "id9"), edit.draft.current)
        assertEquals(listOf("id1", "id2"), edit.draft.original)
        assertTrue(edit.canSave(issue, true, rules))
        assertFalse("saving needs a live connection", edit.canSave(issue, false, rules))
        val review = edit.reviewed(rules)
        assertTrue(review.confirming)
        assertFalse(review.back().confirming)
        val names = mapOf("id9" to "#9 Nine", "id1" to "#1 One")
        assertEquals(
            listOf("Follow #9 Nine", "Stop following #1 One"),
            predecessorSummary(review.changes(rules)) { names.getValue(it) },
        )
    }

    @Test
    fun clearing_all_is_not_undoing_the_edits() {
        val edited = begun().added("id9", rules)
        val cleared = edited.cleared(rules)
        assertEquals(emptyList<String>(), cleared.draft.current)
        assertTrue(cleared.changes(rules).cleared)
        assertEquals(
            listOf("It will follow no issue.", "Stop following A", "Stop following A"),
            predecessorSummary(cleared.changes(rules)) { "A" },
        )
        val undone = cleared.reverted(rules)
        assertEquals(listOf("id1", "id2"), undone.draft.current)
        assertFalse(undone.changes(rules).changed)
    }

    @Test
    fun the_edit_stays_put_while_it_is_being_saved() {
        val sending = begun().added("id9", rules).sending()
        assertTrue(sending.saving)
        assertEquals(sending, sending.added("id8", rules))
        assertEquals(sending, sending.removed("id1", rules))
        assertEquals(sending, sending.cleared(rules))
        assertEquals(sending, sending.reverted(rules))
        assertEquals(sending, sending.reloaded(issue, rules))
        assertEquals(sending, sending.back())
        assertFalse("a second save cannot be asked", sending.canSave(issue, true, rules))
    }

    @Test
    fun a_list_changed_after_the_draft_began_is_stale_whatever_the_order_and_a_reload_begins_again() {
        val edit = begun().added("id9", rules)
        assertFalse(edit.stale(issue))
        assertFalse("the order is not a change", edit.stale(entry(5uL, follows = listOf(2uL, 1uL))))
        val changed = entry(5uL, follows = listOf(1uL, 3uL))
        assertTrue(edit.stale(changed))
        assertFalse("a stale draft is not saved", edit.canSave(changed, true, rules))
        val reloaded = edit.reloaded(changed, rules)
        assertEquals(listOf("id1", "id3"), reloaded.draft.current)
        assertEquals(listOf("id1", "id3"), reloaded.draft.original)
        assertFalse(reloaded.stale(changed))
    }

    @Test
    fun a_refusal_keeps_the_draft_and_says_why() {
        val edit = begun().added("id9", rules).reviewed(rules).sending()
        val refused = edit.settled(IssueOutcome.Refused("Issue #9 follows it already"))!!
        assertFalse(refused.saving)
        assertFalse(refused.confirming)
        assertEquals(listOf("id1", "id2", "id9"), refused.draft.current)
        assertEquals(PredecessorNote.Refused("Issue #9 follows it already", changedElsewhere = false), refused.note)
        assertFalse(refused.stale(issue))
        assertEquals("The work machine refused it. Issue #9 follows it already", predecessorNote(refused.note!!))
        assertTrue(refused.canSave(issue, true, rules))
    }

    @Test
    fun a_refusal_for_a_change_elsewhere_is_stale_until_the_latest_is_loaded() {
        val refused = begun().added("id9", rules).sending()
            .settled(IssueOutcome.Refused("Issue #5's predecessors were changed elsewhere; reload and try again"))!!
        assertTrue(refused.stale(issue))
        assertFalse(refused.canSave(issue, true, rules))
        val reloaded = refused.reloaded(issue, rules)
        assertNull(reloaded.note)
        assertFalse(reloaded.stale(issue))
        assertEquals(listOf("id1", "id2"), reloaded.draft.current)
    }

    @Test
    fun an_unconfirmed_save_is_never_a_saved_one() {
        val edit = begun().removed("id1", rules).sending()
        val unknown = edit.settled(IssueOutcome.Unknown("the connection dropped"))!!
        assertEquals(PredecessorNote.Unknown("the connection dropped"), unknown.note)
        assertEquals(listOf("id2"), unknown.draft.current)
        assertFalse(unknown.saving)
        val words = predecessorNote(unknown.note!!)
        assertTrue(words, words.contains("not confirmed"))
        assertTrue(words, words.contains("the connection dropped"))
        assertFalse(words.lowercase().startsWith("saved"))
    }

    @Test
    fun a_save_that_was_not_sent_shows_the_text_and_keeps_the_draft() {
        val text = "the work machine is too old to edit predecessors; update it"
        val notSent = begun().added("id9", rules).sending().settled(IssueOutcome.NotSaved(text))!!
        assertEquals(PredecessorNote.NotSaved(text), notSent.note)
        assertEquals("Not saved. $text", predecessorNote(notSent.note!!))
        assertEquals(listOf("id1", "id2", "id9"), notSent.draft.current)
    }

    @Test
    fun a_saved_list_ends_the_edit() {
        assertNull(begun().added("id9", rules).sending().settled(IssueOutcome.Saved))
    }

    @Test
    fun the_picker_leaves_out_what_the_draft_holds_and_counts_what_it_does_not_show() {
        val found = (1uL..7uL).map { link(it) }
        val shown = offered(found, listOf("id2", "id4"), limit = 3)
        assertEquals(listOf("id1", "id3", "id5"), shown.shown.map { it.id })
        assertEquals(2, shown.more)
        assertEquals(0, offered(found, emptyList(), limit = 10).more)
        assertEquals("#3 Title 3", link(3uL).named())
        assertEquals("Title", issueName(0uL, "Title"))
    }

    @Test
    fun the_tree_opens_one_level_at_a_time_and_does_not_open_an_issue_already_on_the_path() {
        // 1 <- 2 <- 3, and 4 follows 2 and 3; a cycle through the data 3 follows 1 is shown, not followed.
        val one = entry(1uL, followedBy = listOf(2uL), follows = listOf(3uL))
        val two = entry(2uL, follows = listOf(1uL), followedBy = listOf(3uL, 4uL))
        val three = entry(3uL, follows = listOf(2uL), followedBy = listOf(1uL, 4uL))
        val four = entry(4uL, follows = listOf(2uL, 3uL))
        val all = listOf(one, two, three, four).associateBy { it.id }
        val lookup: (String) -> IssueEntry? = all::get

        val after = dependencyRows(lookup, two, Side.After, listOf("id2"))
        assertEquals(listOf("id3", "id4"), after.map { it.link.id })
        assertEquals(listOf(2, 0), after.map { it.more })
        assertEquals(listOf(true, false), after.map { it.expandable })

        val deeper = dependencyRows(lookup, three, Side.After, listOf("id2", "id3"))
        assertEquals(listOf("id1", "id4"), deeper.map { it.link.id })
        assertEquals(listOf(false, false), deeper.map { it.repeated })

        val around = dependencyRows(lookup, one, Side.After, listOf("id3", "id1"))
        assertEquals(listOf("id2"), around.map { it.link.id })
        val back = dependencyRows(lookup, three, Side.After, listOf("id1", "id2", "id3"))
        assertEquals(listOf(true, false), back.map { it.repeated })
        assertFalse(back[0].expandable)
    }

    @Test
    fun the_same_issue_may_show_on_two_paths_and_a_missing_entry_has_nothing_below_it() {
        val root = entry(1uL, followedBy = listOf(2uL, 3uL))
        val two = entry(2uL, follows = listOf(1uL), followedBy = listOf(4uL))
        val three = entry(3uL, follows = listOf(1uL), followedBy = listOf(4uL))
        val all = listOf(root, two, three).associateBy { it.id }
        val first = dependencyRows(all::get, two, Side.After, listOf("id1", "id2"))
        val second = dependencyRows(all::get, three, Side.After, listOf("id1", "id3"))
        assertEquals(listOf("id4"), first.map { it.link.id })
        assertEquals(first.map { it.link.id }, second.map { it.link.id })
        assertEquals(listOf(0), first.map { it.more })
        assertEquals(listOf(false), first.map { it.repeated })
        assertEquals(2, dependencyCount(root, Side.After))
        assertEquals(0, dependencyCount(root, Side.Before))
    }

    @Test
    fun a_row_says_whether_it_holds_the_issue_back_in_the_words_of_its_side() {
        assertEquals("holds it back", blockingLabel(Side.Before))
        assertEquals("held back by it", blockingLabel(Side.After))
    }
}
