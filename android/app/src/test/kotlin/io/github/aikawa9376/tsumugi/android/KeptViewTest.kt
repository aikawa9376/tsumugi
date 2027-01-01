package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueCounts
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.Overview
import io.github.aikawa9376.tsumugi.core.SessionCounts
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.WorkView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

class KeptViewTest {
    @Test
    fun a_skipped_update_keeps_terminals_only_for_the_same_connection() {
        val kept = KeptView()
        val tick = view(emptyList()).copy(terminalConsoleSupported = true)
        val rows = listOf(testTerminal("shell"))
        kept.next(tick.copy(terminals = rows))
        assertSame(rows, kept.next(tick).terminals)
        assertNull(kept.next(tick.copy(generation = "new")).terminals)
        kept.next(tick.copy(terminals = rows))
        assertEquals(0, kept.next(tick.copy(terminals = emptyList())).terminals?.size)
    }

    // Built anew on each call, as each view the core tells is.
    private fun said(index: Int, text: String) = ConversationPart.Said(index.toUInt(), false, text, null, emptyList(), emptyMap())

    private fun detail(session: String, vararg texts: String) = SessionDetail(
        ports = emptyList(), session = session,
        conversation = Conversation("c-$session", texts.mapIndexed(::said)),
        timeline = null, rollup = null, queued = emptyList(), editableIds = emptyList(), queuedIds = emptyList(), offersSideChat = false, model = null, effort = null, consumption = null,
        suggestions = emptyList(), commands = emptyList(),
    )

    private fun view(names: List<String>, detail: SessionDetail? = null) = WorkView(
        revision = 0uL, generation = "g", workGeneration = "w",
        sessions = names.map { testSession(it.lowercase(), name = it) },
        projects = emptyList(), detail = detail, systemResources = null, configRevision = 0uL, board = null,
        machinePorts = emptyList(), usage = emptyList(), heldStarts = emptyList(), sessionAccount = null,
        reviewSupported = false, consoleSupported = false, consoleInputSupported = false,
        terminalConsoleSupported = false, terminals = null,
    )

    @Test
    fun a_side_chat_requires_the_current_offer_and_rejects_duplicate_taps_and_stale_items() {
        val key = SessionKey("machine", "a")
        val offered = detail("a").copy(offersSideChat = true, queued = listOf("one", "two"), editableIds = emptyList(), queuedIds = listOf(null, 9uL))
        val screen = Screen(machine = key.machine, session = "a", standing = Standing.Live, detail = offered)
        assertEquals(true, screen.canStartSideChat(key, null))
        assertEquals(true, screen.canStartSideChat(key, 9uL))
        assertEquals(false, screen.canStartSideChat(key, 8uL))
        assertEquals(false, screen.copy(sideChatsStarting = setOf(key)).canStartSideChat(key, 9uL))
        assertEquals(false, screen.copy(detail = detail("a")).canStartSideChat(key, null))
    }

    @Test
    fun a_view_that_changes_nothing_hands_back_the_very_lists_shown() {
        val kept = KeptView()
        val first = kept.next(view(listOf("a", "b"), detail("a", "one", "two")))
        val second = kept.next(view(listOf("a", "b"), detail("a", "one", "two")))
        assertSame(first.sessions, second.sessions)
        assertSame(first.detail, second.detail)
        assertEquals(first, second)
    }

    @Test
    fun only_the_session_that_changed_is_a_new_object_wherever_it_moved() {
        val kept = KeptView()
        val first = kept.next(view(listOf("a", "b", "c")))
        val second = kept.next(view(listOf("c", "B", "a")))
        assertEquals(listOf("c", "B", "a"), second.sessions.map { it.name })
        assertSame(first.sessions[2], second.sessions[0])
        assertSame(first.sessions[0], second.sessions[2])
    }

    @Test
    fun a_conversation_that_grows_keeps_the_parts_before_even_past_a_view_without_a_detail() {
        val kept = KeptView()
        val first = kept.next(view(listOf("a"), detail("a", "one", "tw")))
        assertNull(kept.next(view(listOf("a"))).detail)
        val grown = kept.next(view(listOf("a"), detail("a", "one", "two", "three")))
        val parts = grown.detail!!.conversation!!.parts
        assertSame(first.detail!!.conversation!!.parts[0], parts[0])
        assertEquals(listOf("one", "two", "three"), parts.map { (it as ConversationPart.Said).text })
    }

    private fun issue(title: String) = IssueEntry(
        1uL, title.lowercase(), title, "", "open", "open", "open", MobileStatusTone.IDLE, "normal",
        emptyList(), emptyList(), emptyList(), null, null, null, emptyList(), null, emptyList(), false, null,
    )

    private fun board(vararg groups: List<String>) = Board(
        groups = groups.mapIndexed { index, titles ->
            IssueGroup(GroupKind.PROJECT, "p$index", "p$index", "p$index", null, false, true, titles.map(::issue))
        },
        hiddenGroups = emptyList(),
        overview = Overview(
            SessionCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u), emptyList(), emptyList(), emptyList(),
            IssueCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u), null,
        ),
        pullFeedback = null,
        canEditPredecessors = true,
    )

    @Test
    fun one_issue_that_changed_leaves_every_other_issue_and_group_the_same_object() {
        val kept = KeptView()
        fun told(board: Board) = kept.next(view(emptyList()).copy(board = board)).board!!
        val first = told(board(listOf("a", "b"), listOf("c")))
        assertSame(first, told(board(listOf("a", "b"), listOf("c"))))
        val second = told(board(listOf("a", "B"), listOf("c")))
        assertEquals(board(listOf("a", "B"), listOf("c")), second)
        assertSame(first.groups[0].issues[0], second.groups[0].issues[0])
        assertSame(first.groups[1], second.groups[1])
        assertSame(first.overview, second.overview)
    }

    @Test
    fun omitted_boards_preserve_rows_only_within_one_connection() {
        val kept = KeptView()
        val tick = view(emptyList())
        val first = board(listOf("a", "b"), listOf("c"))
        kept.next(tick.copy(board = first))
        assertSame(first, kept.next(tick).board)
        val next = kept.next(tick.copy(board = board(listOf("a", "B"), listOf("c")))).board!!
        assertSame(first.groups[0].issues[0], next.groups[0].issues[0])
        assertSame(first.groups[1], next.groups[1])
        val fresh = board(listOf("a", "B"), listOf("c"))
        assertSame(fresh, kept.next(tick.copy(generation = "new", board = fresh)).board)
        val restart = board(listOf("a", "B"), listOf("c"))
        assertSame(restart, kept.next(tick.copy(generation = "new", workGeneration = "new", board = restart)).board)
    }

    @Test
    fun another_sessions_detail_shares_nothing() {
        val kept = KeptView()
        kept.next(view(listOf("a", "b"), detail("a", "one")))
        assertEquals(detail("b", "one"), kept.next(view(listOf("a", "b"), detail("b", "one"))).detail)
    }
}
