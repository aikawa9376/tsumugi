package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.EntryKind
import io.github.aikawa9376.tsumugi.core.ProjectSecretDraft
import io.github.aikawa9376.tsumugi.core.ProjectSecretRules
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class ProjectSecretsTest {
    private val draft = ProjectSecretDraft("KEY", EntryKind.SECRET, EntryKind.SECRET, "", "")

    @Test
    fun oldHostsHaveNoSection() {
        val screen = Screen(machine = "m", generation = "g", standing = Standing.Live)
        assertNull(screen.secretSource("p") { false })
        val source = screen.secretSource("p") { true }!!
        assertFalse(source.matches(screen.copy(machine = "other")))
        assertFalse(source.matches(screen.copy(watchId = 2)))
        assertNotEquals(source, screen.secretSource("other") { true })
    }

    @Test
    fun emptyValueKeepsTheSecretWhenTheFormSaysSo() {
        val editor = SecretEditor(draft, "") { form, present ->
            assertEquals(draft, form)
            assertFalse(present)
            ProjectSecretRules(ready = true, keepsValue = true)
        }
        assertTrue(editor.rules.ready)
        assertTrue(editor.rules.keepsValue)
    }

    @Test
    fun saveUsesTheReplyWithoutASecondReadAndOnlyClearsOnSuccess() = runBlocking {
        val source = SecretSource("machine", 1, "generation", "project")
        var reads = 0
        var attempts = 0
        val actions = SecretActions(
            supported = { true },
            list = { reads++; Result.success(emptyList()) },
            save = { target, form, value ->
                assertEquals(source, target)
                assertEquals(draft, form)
                assertEquals("typed", value)
                if (++attempts == 1) Result.failure(IllegalStateException("Try again"))
                else Result.success(emptyList())
            },
            delete = { _, _ -> error("Unexpected deletion") },
        )
        val section = ProjectSecrets(source, actions)
        section.load()
        val editor = SecretEditor(draft, "") { _, _ -> ProjectSecretRules(true, true) }
        section.editor = editor
        editor.value = "typed"
        section.save(editor)
        assertSame(editor, section.editor)
        assertEquals("Try again", editor.problem)
        assertEquals("typed", editor.value)
        section.save(editor)
        assertNull(section.editor)
        assertEquals("", editor.value)
        assertEquals(1, reads)
    }

    @Test
    fun leavingOrSwitchingKindsClearsTheValue() {
        val editor = SecretEditor(draft, "") { _, _ -> ProjectSecretRules(true, true) }
        editor.value = "typed"
        editor.clear()
        assertEquals("", editor.value)
        editor.value = "private"
        editor.choose(EntryKind.VARIABLE)
        assertEquals("", editor.value)
    }

    @Test
    fun deletingNeedsConfirmation() {
        val deletion = SecretDeletion()
        val removed = mutableListOf<String>()
        deletion.request("KEY")
        assertTrue(removed.isEmpty())
        deletion.cancel()
        deletion.confirm { removed.add(it) }
        assertTrue(removed.isEmpty())
        deletion.request("KEY")
        deletion.confirm { removed.add(it) }
        assertEquals(listOf("KEY"), removed)
    }
}
