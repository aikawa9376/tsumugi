package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import org.junit.Assert.assertEquals
import org.junit.Test

class SessionSectionsTest {
    @Test
    fun numbered_waits_and_window_dialogs_are_grouped_ahead_of_other_sessions() {
        val running = session("running", Prompt.Message)
        val reply = session("reply", Prompt.Reply(8uL), 8uL)
        val dialog = session("dialog", Prompt.AtWindow("permission"))
        val updating = session("updating", Prompt.Unavailable, 3uL)
        val sleeping = session("sleeping", Prompt.Unavailable)

        val (waiting, other) = sessionSections(listOf(running, reply, dialog, updating, sleeping))

        assertEquals(listOf(reply, dialog), waiting)
        assertEquals(listOf(running, updating, sleeping), other)
    }

    @Test
    fun projects_include_waits_sort_work_first_and_reset_a_missing_filter() {
        val other = testSession("other")
        val a = testSession("a", state = "idle").copy(projectId = "a", projectName = "API")
        val b = testSession("b").copy(projectId = "b", projectName = "Web")
        val wait = a.copy(session = "ask", prompt = Prompt.AtWindow("permission"))
        val all = listOf(other, a, b, wait)
        val page = sessionPage(all, null)
        assertEquals(listOf("Web", "API", "Other"), page.groups.map { it.title })
        assertEquals(listOf(wait), page.waiting)
        val api = sessionPage(all, "a")
        assertEquals(listOf(a), api.groups.single().roots)
        assertEquals(listOf(wait), api.waiting)
        assertEquals(listOf(other), sessionPage(all, "").groups.single().roots)
        assertEquals(null, sessionPage(listOf(other, b), "a").selected)
        assertEquals(emptyMap<String, String>(), sessionPage(listOf(a, wait), "a").filters)
        assertEquals(2, sessionPage(listOf(wait, b), null).filters.size)
    }

    @Test
    fun filtering_keeps_workers_folded_and_promotes_tasks_whose_holder_is_hidden() {
        val home = testSession("home").copy(projectId = "a", projectName = "A")
        val leader = testSession("task", parent = home, requestedBy = "Planner")
            .copy(projectId = "b", projectName = "B")
        val worker = testSession("worker", parent = leader).copy(projectId = "b", projectName = "B")
        val sessions = listOf(home, leader, worker)
        assertEquals(listOf(home), sessionPage(sessions, null).groups.single().roots)
        val page = sessionPage(sessions, "b")
        assertEquals(listOf(leader), page.groups.single().roots)
        assertEquals(listOf(worker), page.tree.folded(leader))
    }

    private fun session(id: String, prompt: Prompt, wait: ULong? = null) =
        testSession(id, id, prompt, wait, agent = "Codex", agentKey = "codex")
}
