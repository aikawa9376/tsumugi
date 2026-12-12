package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotEditOutcome
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BotEditingTest {
    @Test
    fun modelChoicesFollowTheProfileAndKeepAnUnlistedModel() {
        val claude = EditorChoice("sonnet", "Sonnet")
        val codex = EditorChoice("codex-model", "Codex Model")
        val profiles = listOf(EditorProfile("claude", "Claude", listOf(claude)), EditorProfile("codex", "Codex", listOf(codex)))

        assertEquals(listOf(claude), editorModels(profiles, "claude", null))
        assertEquals(listOf(codex), editorModels(profiles, "claude", "codex"))
        assertEquals(emptyList<EditorChoice>(), editorModels(profiles, "claude", "offline"))
        assertEquals("retained", editorChoiceLabel("retained", emptyList(), "Default"))
        assertEquals("Default", editorChoiceLabel(null, listOf(claude), "Default"))
    }

    @Test
    fun onlyAKnownFailureCanBeRetriedAndOnlyAWaitingChatCanBeForced() {
        assertTrue(BotSwitch().maySend(force = false))
        assertFalse(BotSwitch(sending = true).maySend(force = false))
        assertTrue(BotSwitch(outcome = BotEditOutcome.Failed("failed")).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Unknown("lost"), exists = true).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Unknown("lost"), exists = false).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Reserved).maySend(force = false))
        assertFalse(BotSwitch(outcome = BotEditOutcome.Done).maySend(force = false))
        assertFalse(BotSwitch().maySend(force = true))
        assertTrue(BotSwitch(outcome = BotEditOutcome.Waits("your reply")).maySend(force = true))
    }
}
