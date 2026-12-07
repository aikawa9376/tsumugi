package io.github.aikawa9376.tsumugi.android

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
            SessionStatusInfo("Waiting for your answer", StatusTone.Attention),
            sessionStatus(testSession("w", "waiting", Prompt.Question(1uL, emptyList()), 1uL, lead)),
        )
        assertEquals(
            SessionStatusInfo("Reporting to Leader", StatusTone.Idle),
            sessionStatus(testSession("w", "done", Prompt.Message, parent = lead)),
        )
    }
}
