package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ConsoleSendOutcome
import io.github.aikawa9376.tsumugi.core.TerminalEntry
import io.github.aikawa9376.tsumugi.core.TerminalKind
import org.junit.Assert.*
import org.junit.Test

internal fun testTerminal(id: String, agent: Boolean = false, running: Boolean = true) =
    TerminalEntry(id, id, TerminalKind.SHELL, "/", null, false, running, null, agent, null, null, emptyList())

class TerminalTest {
    @Test fun projectRowsKeepOrderAndOpenByIdOnlyWhenSupported() {
        val a = testTerminal("a").copy(projectIds = listOf("p", "q"))
        val b = testTerminal("b").copy(projectIds = listOf("q"))
        val rows = listOf(b, testTerminal("other"), a)
        assertEquals(listOf(b, a), projectTerminals(rows, "q", true))
        assertEquals("a", projectTerminals(rows, "p", true).single().target().id)
        assertTrue(projectTerminals(rows, "missing", true).isEmpty())
        assertTrue(projectTerminals(rows, "p", false).isEmpty())
    }

    @Test fun groupsKeepHostOrderAndEmptyListsHaveNoHeadings() {
        val rows = listOf(testTerminal("z", true), testTerminal("b"), testTerminal("a"), testTerminal("x", running = false))
        assertEquals(listOf("Opened by agents", "Other running", "Exited"), terminalGroups(rows).keys.toList())
        assertEquals(rows, terminalGroups(rows).values.flatten())
        assertTrue(terminalGroups(emptyList()).isEmpty())
        assertEquals("No terminals open", EmptyTerminals)
    }

    @Test fun exitedEvenWithoutCodeCannotSend() {
        assertFalse(testTerminal("x", running = false).target().acceptsInput(null))
        assertFalse(testTerminal("x").target().acceptsInput(0))
        assertTrue(testTerminal("x").target().warning(RescueKey.CtrlD).contains("running program"))
        assertTrue(ConsoleTarget("a", "Agent").warning(RescueKey.CtrlC).contains("agent"))
    }

    @Test fun offlineTakesPrecedenceOverUpgrade() {
        assertTrue(terminalUnavailable(false, false)!!.contains("Offline"))
        assertTrue(terminalUnavailable(true, false)!!.contains("update"))
        assertNull(terminalUnavailable(true, true))
    }

    @Test fun secretsDisappearOnLeavingOrPossibleDeliveryAndNeverPrint() {
        val input = ConsoleInput("secret", true)
        assertFalse(input.toString().contains("secret"))
        assertEquals("", input.leaving().text)
        assertSame(input, input.after(ConsoleSendOutcome.NotSent("offline")))
        assertSame(input, input.after(ConsoleSendOutcome.Refused("busy")))
        for (result in listOf(ConsoleSendOutcome.Sent, ConsoleSendOutcome.Unconfirmed("lost"))) {
            assertEquals("", input.after(result).text)
            assertFalse(input.after(result).hidden)
        }
    }
}
