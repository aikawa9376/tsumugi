package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ProjectChange
import io.github.aikawa9376.tsumugi.core.ProjectOutcome
import kotlinx.coroutines.runBlocking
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
        val changes = ProjectChanges(this) { _, _ ->
            sent++
            ProjectOutcome.Refused("No")
        }
        val source = live.settingsSource("m")!!
        val change = ProjectChange.Archive("p", true)
        changes.submit(source, "p", change)
        changes.submit(source, "p", change)
        val pending = changes.pending("m", "p")!!
        assertEquals(ProjectOutcome.Refused("No"), pending.await())
        assertEquals(1, sent)
        assertNull(changes.pending("other", "p"))
        changes.consumed("m", "p")
        assertNull(changes.pending("m", "p"))
    }
}
