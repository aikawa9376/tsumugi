package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import io.github.aikawa9376.tsumugi.core.MachineEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DrawerTest {
    private val machines = listOf(MachineEntry("a", "Desk", "10.0.0.1"), MachineEntry("b", "Laptop", "10.0.0.2"))

    @Test
    fun the_drawer_lists_the_screens_then_the_machines_with_the_selected_one_marked() {
        val sections = drawerSections(machines, "b", connected = true, connectedDetail = "Connected")

        assertEquals(listOf(null, "Work machines"), sections.map { it.title })
        assertEquals(
            listOf(DrawerDestination.Sessions, DrawerDestination.Bots),
            sections[0].items.map { it.destination },
        )
        val rows = sections[1].items
        assertEquals(
            listOf(DrawerDestination.Machine("a"), DrawerDestination.Machine("b"), DrawerDestination.PairMachine),
            rows.map { it.destination },
        )
        assertEquals(listOf(false, true, false), rows.map { it.selected })
        assertEquals("Connected", rows[1].detail)
        assertNull(rows[0].detail)
    }

    @Test
    fun bots_cannot_be_opened_while_the_machine_is_not_connected() {
        val bots = { connected: Boolean ->
            drawerSections(machines, "a", connected, "Offline")[0].items.first { it.destination == DrawerDestination.Bots }
        }
        assertTrue(bots(true).enabled)
        assertEquals(false, bots(false).enabled)
    }

    @Test
    fun the_sign_in_row_says_how_many_profiles_are_signed_out_or_that_one_is_under_way() {
        fun profile(id: String, out: Boolean) = AgentLoginProfile(id, id, "claude", out)
        assertNull(agentLoginMenu(null, null))
        assertEquals("Agent sign-in" to null, agentLoginMenu(listOf(profile("a", false)), null))
        assertEquals(
            "Agent sign-in" to "1 profile signed out",
            agentLoginMenu(listOf(profile("a", true), profile("b", false)), null),
        )
        assertEquals(
            "Agent sign-in" to "2 profiles signed out",
            agentLoginMenu(listOf(profile("a", true), profile("b", true)), null),
        )
    }
}
