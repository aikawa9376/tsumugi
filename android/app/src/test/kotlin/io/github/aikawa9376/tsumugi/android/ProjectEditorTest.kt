package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ProjectChange
import io.github.aikawa9376.tsumugi.core.ProjectOutcome
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import io.github.aikawa9376.tsumugi.core.Standing
import org.junit.Assert.*
import org.junit.Test

class ProjectEditorTest {
    private val live = Screen(machine = "m", generation = "g", standing = Standing.Live)

    @Test
    fun projectSavesRequireALiveConnectionANameAndAnIdleEditor() {
        assertTrue(canSaveProject(live, "Desk", busy = false))
        assertFalse(canSaveProject(live, "   ", busy = false))
        assertFalse(canSaveProject(live, "Desk", busy = true))
        assertFalse(canSaveProject(live.copy(standing = null), "Desk", busy = false))
        assertFalse(canSaveProject(live.copy(generation = null), "Desk", busy = false))
    }

    @Test
    fun retriesKeepTheIdAndEditingCanClearTheDescription() {
        val create = projectSave("p", true, "Desk", "Notes")
        assertEquals(ProjectChange.Create("p", "Desk", "Notes"), create)
        assertEquals(create, projectSave("p", true, "Desk", "Notes"))
        assertEquals(ProjectChange.Edit("p", "Desk", ""), projectSave("p", false, "Desk", ""))
    }

    @Test
    fun aRecreatedEditorCanWaitForTheSameSaveWithoutSendingTwice() = runBlocking {
        var sent = 0
        val changes = ProjectChanges(this, { fail(it) }) { _, _ ->
            sent++
            ProjectOutcome.Refused("No")
        }
        val source = live.settingsSource("m")!!
        val change = ProjectChange.Archive("p", true)
        val leave = changes.observe("m", "p") { fail("Closed editor received a result") }
        changes.submit(source, "p", change)
        leave()
        var problem: String? = null
        changes.observe("m", "p") { problem = it }
        assertTrue(changes.pending("m", "p"))
        assertFalse(changes.pending("other", "p"))
        changes.submit(source, "p", change)
        yield()
        assertEquals("No", problem)
        assertEquals(1, sent)
        assertFalse(changes.pending("m", "p"))
    }

    @Test
    fun aCreationCompletedAwayLeavesTheProjectSelectableAndReadyForAnotherSave() = runBlocking {
        var sent = 0
        val changes = ProjectChanges(this, { fail(it) }) { _, _ ->
            sent++
            ProjectOutcome.Done
        }
        val source = live.settingsSource("m")!!
        changes.submit(source, "p", projectSave("p", true, "Desk", ""))
        yield()
        assertFalse(changes.pending("m", "p"))
        var closed = 0
        changes.observe("m", "p") { assertNull(it); closed++ }
        assertEquals(0, closed)
        changes.submit(source, "p", projectSave("p", false, "New desk", ""))
        yield()
        assertEquals(2, sent)
        assertEquals(1, closed)
    }

    @Test
    fun aFailureWhileAwayIsReportedOnceOutsideTheNextEditor() = runBlocking {
        val problems = mutableListOf<String>()
        val changes = ProjectChanges(this, { problems.add(it) }) { _, _ -> ProjectOutcome.Failed("Offline") }
        changes.observe("other", "p") { fail("Wrong machine") }
        changes.submit(live.settingsSource("m")!!, "p", ProjectChange.Archive("p", true))
        yield()
        assertFalse(changes.pending("m", "p"))
        changes.observe("m", "p") { fail("Stale result") }
        assertEquals(listOf("Offline"), problems)
    }
}
