package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class SessionIdentityTest {
    @Test
    fun effort_follows_model_and_only_appears_in_the_sheet_when_known() {
        val plain = testSession("a", model = "Opus")
        val started = plain.copy(effort = "low")
        val facts = sessionFacts(started, null, "high")
        assertEquals("Effort" to "high", facts[facts.indexOf("Model" to "Opus") + 1])
        assertEquals("low", sessionFacts(started, null, " ").toMap()["Effort"])
        assertNull(sessionFacts(plain, null).toMap()["Effort"])
        assertEquals(sessionLine(plain, null), sessionLine(started, null))
    }

    @Test
    fun a_hidden_workspace_still_leaves_the_project_in_the_header_and_sheet() {
        val home = testSession("home", workspace = "12345678-1234-1234-1234-123456789abc")
            .copy(projectId = "a", projectName = "API", projectArchived = true)
        assertEquals(null, sessionLine(home, null).workspace)
        assertEquals("API · archived", sessionLine(home, null).project)
        assertEquals("API · archived", sessionFacts(home, null).toMap()["Project"])
    }

    @Test
    fun a_session_is_called_by_its_code_and_one_without_a_code_by_the_start_of_its_id() {
        assertEquals("29cf", sessionCode(testSession("8d84a085ac79411eae69a3b0d2527500", code = "29cf")))
        assertEquals("8d84a085", sessionCode(testSession("8d84a085ac79411eae69a3b0d2527500")))
        assertEquals("abc", sessionCode(testSession("abc")))
    }

    @Test
    fun a_session_s_second_line_gives_its_model_and_code_and_a_workspace_only_when_it_is_a_name() {
        val named = testSession("a", code = "2e55", workspace = "tsumugi", model = "Opus 5.5")
        assertEquals(SessionLine("Opus 5.5", null, "2e55", "tsumugi"), sessionLine(named, null))
        val byId = testSession("a", code = "2e55", workspace = "74204f27-8f81-4c68-b1c8-3d7bf59e68b6")
        assertEquals(SessionLine(null, null, "2e55", null), sessionLine(byId, null))
        assertEquals(SessionLine(null, null, "2e55", null), sessionLine(testSession("a", code = "2e55", workspace = ""), null))
        assertEquals(
            SessionLine(null, null, "2e55", null),
            sessionLine(testSession("a", code = "2e55", workspace = "74204f27" + "0".repeat(24)), null),
        )
    }

    @Test
    fun a_session_s_second_line_says_the_bot_it_runs_as_unless_its_name_already_is_the_bot_s() {
        val led = testSession("a", name = "Fix the build", code = "2e55", bot = "Planner", workspace = "")
        assertEquals(SessionLine(null, "Planner", "2e55", null), sessionLine(led, null))
        val home = testSession("a", name = "planner", code = "2e55", bot = "Planner", workspace = "")
        assertEquals(SessionLine(null, null, "2e55", null), sessionLine(home, null))
        assertEquals("Planner", sessionFacts(home, null).toMap()["Bot"])
    }

    @Test
    fun the_model_its_conversation_reports_wins_over_the_one_the_session_was_listed_with() {
        val listed = testSession("a", model = "Opus 5.5")
        assertEquals("Sonnet 5.5", sessionLine(listed, "Sonnet 5.5").model)
        assertEquals("Opus 5.5", sessionLine(listed, null).model)
        assertEquals("Opus 5.5", sessionLine(listed, " ").model)
        assertNull(sessionLine(testSession("a"), null).model)
    }

    @Test
    fun an_agent_is_drawn_as_its_icon_where_it_has_one_and_as_its_initial_otherwise() {
        for (key in listOf("claude", "codex", "opencode", "pi")) assertNotNull(key, agentIcon(key))
        for (key in listOf("cursor", "antigravity", "generic", "", "another")) assertNull(key, agentIcon(key))
        assertEquals("C", agentInitial("Cursor CLI"))
        assertEquals("A", agentInitial("Antigravity"))
        assertEquals("?", agentInitial(""))
    }

    @Test
    fun the_details_sheet_lists_what_is_known_of_the_session_and_leaves_out_the_rest() {
        val full = testSession(
            "8d84a085ac79411e", code = "29cf", cwd = "/work/tsumugi", profile = "Claude Work", model = "Opus 5.5",
            bot = "Planner",
        )
        assertEquals(
            listOf(
                "Directory" to "/work/tsumugi",
                "Code" to "29cf",
                "ID" to "8d84a085ac79411e",
                "Agent" to "Claude Code",
                "Profile" to "Claude Work",
                "Model" to "Sonnet 5.5",
                "Bot" to "Planner",
            ),
            sessionFacts(full, "Sonnet 5.5"),
        )
        assertEquals(
            listOf("ID" to "a", "Agent" to "Claude Code"),
            sessionFacts(testSession("a"), null),
        )
    }
}
