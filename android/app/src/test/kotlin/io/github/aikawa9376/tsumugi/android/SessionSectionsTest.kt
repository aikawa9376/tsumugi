package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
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

    private fun session(id: String, prompt: Prompt, wait: ULong? = null) = SessionEntry(
        session = id,
        name = id,
        workspace = "test",
        agent = "Codex",
        agentKey = "codex",
        state = id,
        wait = wait,
        prompt = prompt,
        lastUser = null,
        lastAgent = null,
        parent = null,
        parentName = null,
        requestedBy = null,
        code = null,
        cwd = "",
        profile = "",
        model = null,
        bot = null,
        homeChat = null,
    )
}
