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
            listOf(
                DrawerDestination.Sessions,
                DrawerDestination.Overview,
                DrawerDestination.Projects,
                DrawerDestination.Issues,
                DrawerDestination.Bots,
                DrawerDestination.Settings,
            ),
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
    fun the_drawer_marks_the_screen_in_front_and_says_how_many_sessions_wait_on_the_user() {
        val items = { view: WorkView, waiting: Int ->
            drawerSections(machines, "a", true, "Connected", view, waiting)[0].items
        }
        assertEquals(
            listOf(true, false, false, false, false, false),
            items(WorkView.Sessions, 0).map { it.selected },
        )
        assertEquals(
            listOf(false, true, false, false, false, false),
            items(WorkView.Overview, 0).map { it.selected },
        )
        assertEquals(
            listOf(false, false, false, true, false, false),
            items(WorkView.Issues, 0).map { it.selected },
        )
        assertEquals(
            listOf(false, false, false, false, false, true),
            items(WorkView.Settings, 0).map { it.selected },
        )
        val projects = drawerSections(machines, "a", false, "Offline", WorkView.Projects)[0].items.single { it.selected }
        assertEquals(DrawerDestination.Projects, projects.destination)
        assertTrue(projects.enabled)
        assertNull(projects.detail)
        assertNull(items(WorkView.Sessions, 0).first { it.destination == DrawerDestination.Overview }.detail)
        assertEquals(
            "2 need you",
            items(WorkView.Sessions, 2).first { it.destination == DrawerDestination.Overview }.detail,
        )
        assertEquals(
            "1 needs you",
            items(WorkView.Sessions, 1).first { it.destination == DrawerDestination.Overview }.detail,
        )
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
    fun settings_is_always_available_below_bots_and_above_work_machines_even_offline() {
        val sections = drawerSections(machines, "a", connected = false, connectedDetail = "Offline")
        val firstSection = sections[0].items
        assertEquals(DrawerDestination.Bots, firstSection[firstSection.lastIndex - 1].destination)
        val settings = firstSection.last()
        assertEquals(DrawerDestination.Settings, settings.destination)
        assertEquals("Settings", settings.label)
        assertEquals(R.drawable.ic_settings, settings.icon)
        assertTrue(settings.enabled)
        assertEquals("Work machines", sections[1].title)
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
