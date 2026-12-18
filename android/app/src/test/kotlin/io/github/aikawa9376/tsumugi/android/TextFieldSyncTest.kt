package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.text.TextRange
import io.github.aikawa9376.tsumugi.core.MachineAgentOptions
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewTarget
import io.github.aikawa9376.tsumugi.core.SkillHitView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TextFieldSyncTest {
    private val session = SessionKey("machine", "a")
    private val target = PromptTarget(session, "gen-1")

    @Test
    fun stale_stateflow_echoes_during_rapid_japanese_input_never_touch_textfield_state() {
        val state = TextFieldState(initialText = "")
        val sync = TextFieldSync(initialText = "", initialExternalRevision = 0L)
        var drafts = Drafts()
        val reported = mutableListOf<String>()

        // Simulate rapid dakuten/handakuten sequence: は -> ば -> ぱ
        state.edit { replace(0, length, "は") }
        assertTrue(sync.reportIfChanged(state.text.toString()) {
            reported += it
            drafts = drafts.edit(session, it)
        })
        val staleAfterHa = drafts[session]
        assertEquals("は", staleAfterHa.text)
        assertEquals(0L, staleAfterHa.externalRevision)

        // User advances to ば before StateFlow echo for は arrives.
        state.edit { replace(0, length, "ば") }
        val writesOnStaleHa = countSnapshotWrites {
            assertFalse(sync.syncExternal(state, staleAfterHa.text, staleAfterHa.externalRevision))
        }
        assertEquals(0, writesOnStaleHa)
        assertEquals("ば", state.text.toString())

        // User advances to ぱ while stale ば echo arrives.
        assertTrue(sync.reportIfChanged(state.text.toString()) {
            reported += it
            drafts = drafts.edit(session, it)
        })
        val staleAfterBa = drafts[session]
        state.edit { replace(0, length, "ぱ") }
        val writesOnStaleBa = countSnapshotWrites {
            assertFalse(sync.syncExternal(state, staleAfterBa.text, staleAfterBa.externalRevision))
        }
        assertEquals(0, writesOnStaleBa)
        assertEquals("ぱ", state.text.toString())

        // Simulate rapid sokuon sequence: た -> たつ -> たっ -> たって with mid-text cursor preserved.
        state.edit {
            replace(0, length, "たっ")
            selection = TextRange(1)
        }
        val writesOnStaleMiddle = countSnapshotWrites {
            assertFalse(sync.syncExternal(state, "たつ", drafts[session].externalRevision))
        }
        assertEquals(0, writesOnStaleMiddle)
        assertEquals("たっ", state.text.toString())
        assertEquals(TextRange(1), state.selection)

        state.edit { replace(0, length, "たって") }
        assertTrue(sync.reportIfChanged(state.text.toString()) {
            reported += it
            drafts = drafts.edit(session, it)
        })
        assertEquals("たって", drafts[session].text)
        assertEquals(listOf("は", "ば", "たって"), reported)
    }

    @Test
    fun external_draft_updates_replace_state_place_cursor_at_end_and_do_not_echo() {
        val state = TextFieldState(initialText = "")
        val sync = TextFieldSync(initialText = "", initialExternalRevision = 0L)
        val echoed = mutableListOf<String>()

        // Command/history picker fills an empty draft.
        var drafts = Drafts().insertPicked(session, "/plan ")
        assertTrue(sync.syncExternal(state, drafts[session].text, drafts[session].externalRevision))
        assertEquals("/plan ", state.text.toString())
        assertEquals(TextRange(6), state.selection)
        assertFalse(sync.reportIfChanged(state.text.toString()) { echoed += it })

        // User types more text; externalRevision stays the same.
        state.edit { append("タスク") }
        assertTrue(sync.reportIfChanged(state.text.toString()) { drafts = drafts.edit(session, it) })
        assertEquals("/plan タスク", drafts[session].text)

        // Bulk issue request appends below existing words and bumps externalRevision.
        drafts = drafts.requested(session, "#235 を進めてください。")
        assertTrue(sync.syncExternal(state, drafts[session].text, drafts[session].externalRevision))
        assertEquals("/plan タスク\n\n#235 を進めてください。", state.text.toString())
        assertEquals(TextRange(state.text.length), state.selection)
        assertFalse(sync.reportIfChanged(state.text.toString()) { echoed += it })

        // Delivery.Sent clears the draft and bumps externalRevision.
        drafts = drafts.sending(target).settled(target, Delivery.Sent)
        assertTrue(sync.syncExternal(state, drafts[session].text, drafts[session].externalRevision))
        assertEquals("", state.text.toString())
        assertEquals(TextRange(0), state.selection)
        assertFalse(sync.reportIfChanged(state.text.toString()) { echoed += it })
        assertTrue(echoed.isEmpty())
    }

    @Test
    fun failed_delivery_only_bumps_external_revision_when_following_text_is_joined() {
        val sentWithoutFollowing = Drafts().edit(session, "入力中").sending(target)
            .settled(target, Delivery.NotSent("offline"))
        assertEquals(0L, sentWithoutFollowing[session].externalRevision)
        assertEquals("入力中", sentWithoutFollowing[session].text)

        val sentWithFollowing = Drafts().edit(session, "入力中").sending(target)
            .requested(session, "#10 を進めてください。")
            .settled(target, Delivery.NotSent("offline"))
        assertEquals(1L, sentWithFollowing[session].externalRevision)
        assertEquals("入力中\n\n#10 を進めてください。", sentWithFollowing[session].text)
    }

    @Test
    fun a_pending_number_is_validated_without_publishing_it() {
        val group = TextFieldGroup()
        val number = SyncedTextField(TextFieldState("1"), TextFieldSync("1")) {
            validateIntRange(it, 1, 32) != null
        }
        var saved = "1"
        group.register(number) { saved = it }
        number.state.edit { append("00") }
        assertFalse(group.valid)
        number.state.edit { replace(0, length, "32") }
        assertTrue(group.valid)
        assertEquals("1", saved)
        group.flush()
        assertEquals("32", saved)
    }

    @Test
    fun review_drafts_bump_external_revision_on_save_clear_but_not_on_user_edit() {
        val line = ReviewDraftLine("m", ReviewTarget("/repo", "main"), "a.kt", ReviewSide.NEW, 10u, "line")
        val typed = ReviewDrafts().edited(line, "は").edited(line, "ぱ")
        assertEquals(0L, typed.externalRevision)

        val cleared = typed.saved(line, "ぱ")
        assertEquals(1L, cleared.externalRevision)
        assertEquals("", cleared[line])
    }

    @Test
    fun skills_mcp_and_connector_models_separate_user_edits_from_external_updates() {
        val skills = SkillsState().editForm { it.copy(source = "user/repo") }
        assertEquals(0L, skills.form.externalRevision)
        val picked = skills.pickHit(SkillHitView(name = "my-skill", source = "org/repo", installs = 10uL, fetchable = true, unfetchable = null))
        assertEquals(1L, picked.form.externalRevision)
        assertEquals("org/repo", picked.form.source)

        val mcp = McpDraft.blank("id-1").addEntry().addEntry()
            .editEntry(0) { it.copy(name = "A") }
            .editEntry(1) { it.copy(name = "B") }
        assertEquals(0L, mcp.externalRevision)
        val removed = mcp.removeEntry(0)
        assertEquals(1L, removed.externalRevision)
        assertEquals("B", removed.entries.single().name)

        val signIn = SignInState(clientId = "abc", clientSecret = "secret")
        assertEquals(0L, signIn.externalRevision)
        val started = signIn.starting()
        assertEquals(1L, started.externalRevision)
        assertEquals("", started.clientSecret)
    }

    @Test
    fun leaving_or_backgrounding_flushes_the_live_field_once() {
        val edits = mutableListOf<String>()
        val group = TextFieldGroup()
        val field = SyncedTextField(TextFieldState(), TextFieldSync(""))
        val leave = group.register(field) { edits += it }
        field.state.edit { append("先") }
        group.flush()
        field.state.edit { append("へ") }
        leave()
        field.state.edit { append("別") }
        group.flush()
        assertEquals(listOf("先", "先へ"), edits)
    }

    @Test
    fun a_review_save_does_not_clear_words_typed_since_submission() {
        val field = TextFieldState("comment")
        val sync = TextFieldSync("comment")
        field.edit { append(" revised") }
        sync.syncExternal(field, "", 1, keepPending = true)
        assertEquals("comment revised", field.text.toString())
    }

    @Test
    fun active_composition_defers_replacement_without_consuming_the_revision() {
        val state = TextFieldState("かな")
        val sync = TextFieldSync("かな")
        assertFalse(sync.syncExternal(state, "next", 1, composing = true))
        assertEquals("かな", state.text.toString())
        assertTrue(sync.syncExternal(state, "next", 1))
    }

    @Test
    fun saving_two_pending_settings_keeps_both_changes_and_the_latest_toggle() {
        var options: MachineAgentOptions = MachineAgentOptions.OpenCode("", "", "", false)
        val update = optionEditor<MachineAgentOptions.OpenCode> { change -> options = change(options) }
        val fields = TextFieldGroup()
        val agent = SyncedTextField(TextFieldState(), TextFieldSync(""))
        val rules = SyncedTextField(TextFieldState(), TextFieldSync(""))
        fields.register(agent) { value -> update { it.copy(agent = value) } }
        fields.register(rules) { value -> update { it.copy(permissionRules = value) } }
        agent.state.edit { append("plan") }
        rules.state.edit { append("ask") }
        update { it.copy(auto = true) }
        assertTrue(fields.pending)
        fields.flush()
        assertFalse(fields.pending)
        assertEquals(MachineAgentOptions.OpenCode("", "plan", "ask", true), options)
    }

    private fun countSnapshotWrites(block: () -> Unit): Int {
        var writes = 0
        val handle = Snapshot.registerApplyObserver { changed, _ ->
            writes += changed.size
        }
        return try {
            Snapshot.withMutableSnapshot {
                block()
            }
            writes
        } finally {
            handle.dispose()
        }
    }
}
