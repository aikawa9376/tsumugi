package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.SubagentEntry
import org.junit.Assert.assertEquals
import org.junit.Test

class SubagentsTest {
    private fun agent(id: String, standing: String) = SubagentEntry(
        id, id, null, null, "", standing, standing.replaceFirstChar(Char::uppercaseChar),
        if (standing == "running") MobileStatusTone.WORKING else MobileStatusTone.DONE,
        null, null, null, emptyList(),
    )

    @Test fun runningFirstInSourceOrder() {
        val agents = listOf(agent("a", "done"), agent("b", "running"), agent("c", "running"), agent("d", "done"))
        assertEquals(listOf("b", "c", "a", "d"), orderedSubagents(agents).map { it.call })
        assertEquals(2, runningSubagents(agents))
        assertEquals(0, runningSubagents(agents.take(1)))
        assertEquals(0, runningSubagents(emptyList()))
    }

    @Test fun labelAlwaysNamesTheSubagent() {
        assertEquals("Subagent", subagentLabel(null))
        assertEquals("Subagent · research", subagentLabel("research"))
    }
}
