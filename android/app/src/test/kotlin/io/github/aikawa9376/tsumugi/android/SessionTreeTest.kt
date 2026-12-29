package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.Prompt
import org.junit.Assert.assertEquals
import org.junit.Test

class SessionTreeTest {
    private val lead = testSession("lead", name = "Leader")
    private val worker = testSession("worker", parent = lead, name = "Worker")
    private val helper = testSession("helper", parent = worker, name = "Helper")

    @Test
    fun a_worker_is_folded_into_the_row_of_the_session_that_opened_it() {
        val (waiting, other) = sessionSections(listOf(lead, worker, helper))
        assertEquals(emptyList<String>(), waiting.map { it.session })
        assertEquals(listOf("lead"), other.map { it.session })
        val tree = SessionTree(listOf(lead, worker, helper))
        assertEquals(listOf("worker"), tree.folded(lead).map { it.session })
        assertEquals(listOf("helper"), tree.folded(worker).map { it.session })
    }

    @Test
    fun a_home_chat_folds_only_during_a_consultation() {
        val chat = testSession("chat", parent = lead, name = "Planner").copy(homeChat = BotAddress("p", "b"))
        assertEquals(true, needsUser(chat.copy(prompt = Prompt.Reply(1uL))))
        val asks = chat.copy(prompt = Prompt.AtWindow("permission prompt"))
        assertEquals(listOf(asks), sessionSections(listOf(lead, asks)).first)
        val cycle = lead.copy(parent = chat.session, homeChat = BotAddress("p", "a"), state = "working")
        assertEquals(2, SessionTree(listOf(cycle, chat.copy(state = "working"))).roots().size)
        for (state in listOf("starting", "working", "background")) {
            val works = listOf(lead, chat.copy(state = state))
            assertEquals(listOf("lead"), sessionSections(works).second.map { it.session })
            assertEquals(listOf("chat"), SessionTree(works).folded(lead).map { it.session })
        }
        for (state in listOf("done", "idle", "failed", "exited")) {
            val rests = chat.copy(state = state)
            val tree = SessionTree(listOf(lead, rests))
            assertEquals(listOf("lead", "chat"), tree.roots().map { it.session })
            assertEquals(emptyList<String>(), tree.folded(lead).map { it.session })
            assertEquals(null, tree.backTarget(rests))
        }
        assertEquals(SessionStatusInfo("Idle", StatusTone.Idle), sessionStatus(chat.copy(state = "done")))
        // A worker stays with who opened it.
        val done = worker.copy(state = "done")
        assertEquals(listOf("worker"), SessionTree(listOf(lead, done)).folded(lead).map { it.session })
    }

    @Test
    fun working_chips_come_before_idle_workers() {
        val idle = worker.copy(state = "idle")
        val busy = helper.copy(state = "working")
        assertEquals(listOf(busy, idle), chipOrder(listOf(idle, busy)))
    }

    @Test
    fun a_worker_that_asks_has_a_row_of_its_own_among_those_waiting_on_the_user() {
        val asks = testSession("asks", "waiting", Prompt.AtWindow("permission prompt"), 4uL, lead, "Asks")
        val sessions = listOf(lead, worker, asks)
        val (waiting, other) = sessionSections(sessions)
        assertEquals(listOf("asks"), waiting.map { it.session })
        assertEquals(listOf("lead"), other.map { it.session })
        assertEquals(listOf("worker"), SessionTree(sessions).folded(lead).map { it.session })
    }

    @Test
    fun a_worker_that_reports_does_not_wait_on_the_user_and_the_session_the_user_started_does() {
        val reports = testSession("reports", "done", Prompt.Reply(5uL), 5uL, lead)
        val userStarted = testSession("mine", "done", Prompt.Reply(6uL), 6uL)
        val unavailable = testSession("updating", "done", Prompt.Unavailable, 7uL, lead)
        val reported = testSession("reported", "done", Prompt.Message)
        assertEquals(false, needsUser(reports))
        assertEquals(false, needsUser(unavailable))
        assertEquals(false, needsUser(reported))
        assertEquals(true, needsUser(userStarted))
        assertEquals(true, needsUser(testSession("q", "waiting", Prompt.Question(1uL, emptyList()), 1uL, lead)))
        val (waiting, _) = sessionSections(listOf(lead, reports, userStarted))
        assertEquals(listOf("mine"), waiting.map { it.session })
    }

    @Test
    fun a_session_whose_opener_is_not_listed_is_a_row_of_its_own() {
        val stray = testSession("stray", parent = lead)
        val (_, other) = sessionSections(listOf(stray))
        assertEquals(listOf("stray"), other.map { it.session })
    }

    @Test
    fun openers_run_from_the_first_to_the_last_and_are_named_without_looping() {
        val tree = SessionTree(listOf(lead, worker, helper))
        assertEquals(listOf("lead", "worker"), tree.path(helper).map { it.session })
        assertEquals("Leader › Worker", lineage(tree.path(helper)))
        assertEquals("… › B › C", lineage(listOf("A", "B", "C").map { testSession(it.lowercase(), name = it) }))
        val a = testSession("a", name = "A").copy(parent = "b", parentName = "B")
        val b = testSession("b", name = "B").copy(parent = "a", parentName = "A")
        val loop = SessionTree(listOf(a, b))
        assertEquals(emptyList<String>(), loop.path(a).map { it.session })
        assertEquals(listOf("a", "b"), sessionSections(listOf(a, b)).second.map { it.session })
    }

    @Test
    fun back_from_a_worker_goes_to_the_session_that_opened_it_and_from_any_other_to_the_list() {
        val tree = SessionTree(listOf(lead, worker, helper))
        assertEquals("worker", tree.backTarget(helper))
        assertEquals("lead", tree.backTarget(worker))
        assertEquals(null, tree.backTarget(lead))
    }

    @Test
    fun back_goes_to_the_list_when_the_opener_is_not_listed_or_would_loop() {
        assertEquals(null, SessionTree(listOf(worker)).backTarget(worker))
        val a = testSession("a", name = "A").copy(parent = "b", parentName = "B")
        val b = testSession("b", name = "B").copy(parent = "a", parentName = "A")
        assertEquals(null, SessionTree(listOf(a, b)).backTarget(a))
    }

    @Test
    fun a_worker_is_badged_by_whom_it_reports_to_in_the_idle_tone() {
        assertEquals(
            SessionStatusInfo("Reporting to Leader", StatusTone.Idle),
            sessionStatus(testSession("w", "done", Prompt.Reply(1uL), 1uL, lead)),
        )
        assertEquals(
            SessionStatusInfo("Waiting on Leader", StatusTone.Idle),
            sessionStatus(testSession("w", "awaiting", parent = lead)),
        )
        assertEquals(
            SessionStatusInfo("Choice needed", StatusTone.Attention),
            sessionStatus(testSession("w", "waiting", Prompt.Question(1uL, emptyList()), 1uL, lead)),
        )
        assertEquals(
            SessionStatusInfo("Reporting to Leader", StatusTone.Idle),
            sessionStatus(testSession("w", "done", Prompt.Message, parent = lead)),
        )
    }

    private val home = testSession("home", "idle", name = "Reviewer")

    @Test
    fun a_leader_is_folded_into_the_row_of_its_requester_and_its_workers_open_under_it() {
        val leader = testSession("leader", parent = home, name = "Task", requestedBy = "Reviewer")
        val task = testSession("task-worker", parent = leader, name = "Task worker")
        val sessions = listOf(home, leader, task)
        assertEquals(listOf("home"), sessionSections(sessions).second.map { it.session })
        val tree = SessionTree(sessions)
        assertEquals(listOf("leader"), tree.folded(home).map { it.session })
        assertEquals(listOf("task-worker"), tree.folded(leader).map { it.session })
    }

    @Test
    fun a_leader_whose_requester_ended_and_was_no_bots_is_a_row_of_its_own() {
        val leader = testSession("leader", name = "Task", requestedBy = "Planner")
        val (waiting, other) = sessionSections(listOf(home, leader))
        assertEquals(emptyList<String>(), waiting.map { it.session })
        assertEquals(listOf("home", "leader"), other.map { it.session })
    }

    @Test
    fun a_leader_is_badged_as_requested_by_its_requester_and_never_as_reporting_to_it() {
        val reported = testSession("leader", "done", Prompt.Message, parent = home, requestedBy = "Reviewer")
        assertEquals(SessionStatusInfo("Requested by Reviewer", StatusTone.Idle), sessionStatus(reported))
        val orphan = testSession("leader", "done", Prompt.Message, requestedBy = "Planner")
        assertEquals(SessionStatusInfo("Requested by Planner", StatusTone.Idle), sessionStatus(orphan))
    }

    @Test
    fun a_leader_whose_turn_only_reported_waits_on_no_one_and_is_folded_into_its_requester_s_row() {
        val reported = testSession("leader", "done", Prompt.Message, parent = home, name = "Task", requestedBy = "Reviewer")
        assertEquals(false, needsUser(reported))
        val (waiting, other) = sessionSections(listOf(home, reported))
        assertEquals(emptyList<String>(), waiting.map { it.session })
        assertEquals(listOf("home"), other.map { it.session })
        assertEquals(listOf("leader"), SessionTree(listOf(home, reported)).folded(home).map { it.session })
    }

    @Test
    fun a_leader_whose_turn_waits_for_a_reply_stays_among_those_waiting_on_the_user_and_names_whose_task_it_is() {
        val asks = testSession("leader", "done", Prompt.Reply(2uL), 2uL, home, "Task", "Reviewer")
        assertEquals(true, needsUser(asks))
        val sessions = listOf(home, asks)
        val (waiting, other) = sessionSections(sessions)
        assertEquals(listOf("leader"), waiting.map { it.session })
        assertEquals(listOf("home"), other.map { it.session })
        assertEquals(SessionStatusInfo("Waiting for your reply", StatusTone.Attention), sessionStatus(asks))
        assertEquals("Requested by Reviewer", caption(SessionTree(sessions), asks))
        val dialog = testSession("leader", "waiting", Prompt.AtWindow("permission prompt"), 3uL, home, "Task", "Reviewer")
        assertEquals(SessionStatusInfo("Waiting for permission", StatusTone.Attention), sessionStatus(dialog))
    }

    @Test
    fun a_row_names_the_sessions_that_opened_it_and_a_leader_its_requester_instead() {
        val sessions = listOf(lead, worker, helper)
        assertEquals("Leader › Worker", caption(SessionTree(sessions), helper))
        assertEquals(null, caption(SessionTree(sessions), lead))
    }
}
