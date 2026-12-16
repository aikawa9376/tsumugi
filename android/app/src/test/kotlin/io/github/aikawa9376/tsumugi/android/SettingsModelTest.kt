package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile
import io.github.aikawa9376.tsumugi.core.MachineAgentOptions
import io.github.aikawa9376.tsumugi.core.MachineAgentProfile
import io.github.aikawa9376.tsumugi.core.MachineDiscretion
import io.github.aikawa9376.tsumugi.core.MachineGeneral
import io.github.aikawa9376.tsumugi.core.MachineLeader
import io.github.aikawa9376.tsumugi.core.MachineModelTarget
import io.github.aikawa9376.tsumugi.core.MachinePrograms
import io.github.aikawa9376.tsumugi.core.MachineSettings
import io.github.aikawa9376.tsumugi.core.MachineSettingsOutcome
import io.github.aikawa9376.tsumugi.core.MachineSettingsSnapshot
import io.github.aikawa9376.tsumugi.core.MachineSuggestions
import io.github.aikawa9376.tsumugi.core.MachineUsageLimits
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsModelTest {
    private val sourceA = SettingsSource("machine-a", 1L, "gen-1")
    private val sourceB = SettingsSource("machine-b", 2L, "gen-2")

    private fun sampleSettings(maxWorkers: UInt = 2u): MachineSettings = MachineSettings(
        suggestions = MachineSuggestions(enabled = true, generator = null),
        defaultProfile = "claude",
        profiles = listOf(
            MachineAgentProfile(
                id = "claude",
                name = "Claude",
                agentKey = "claude",
                agentLabel = "Claude Code",
                ownLogin = false,
                pollUsage = true,
                reportsUsage = true,
                usageLimits = MachineUsageLimits(session = true, week = true, models = true),
                options = MachineAgentOptions.Claude(
                    model = "",
                    permissionMode = "",
                    disallowedTools = emptyList(),
                    confirmChannelWarning = true,
                ),
            ),
            MachineAgentProfile(
                id = "codex",
                name = "Codex",
                agentKey = "codex",
                agentLabel = "Codex",
                ownLogin = true,
                pollUsage = true,
                reportsUsage = true,
                usageLimits = MachineUsageLimits(session = true, week = true, models = true),
                options = MachineAgentOptions.Codex(
                    model = "",
                    reasoningEffort = "",
                    approvalPolicy = "",
                    sandboxMode = "",
                ),
            ),
        ),
        leader = MachineLeader(
            language = "",
            profile = null,
            model = "",
            maxWorkers = maxWorkers,
            askOpener = true,
            lightTier = null,
            standardTier = null,
            heavyTier = null,
            discretion = MachineDiscretion(
                manageSessions = true,
                mergeToMain = true,
                mergeOverChanges = false,
                removeWorktrees = true,
                closeIssues = true,
                push = false,
                force = false,
                deleteUnmergedBranches = false,
                researchIssues = false,
                designChoices = false,
            ),
        ),
        general = MachineGeneral(
            keepAwake = true,
            closeSuccessfulCommands = true,
            scratchDir = "",
            renameSessions = true,
            pickerGhq = true,
            pickerRoots = emptyList(),
            logCommits = 50u,
            diffLines = 2000u,
            linksShown = 5u,
            linksKept = 100u,
        ),
        programs = MachinePrograms(
            shellCustomCommand = false,
            shellEnvCount = 0u,
            neovimCustomCommand = false,
            neovimViaShell = false,
            neovimEnvCount = 0u,
        ),
    )

    private fun sampleSnapshot(rev: String = "sha256:1", maxWorkers: UInt = 2u, error: String? = null) =
        MachineSettingsSnapshot(
            revision = rev,
            settingsError = error,
            settings = sampleSettings(maxWorkers),
            profileChoices = listOf(
                EditorProfile("claude", "Claude Code", listOf(EditorChoice("haiku", "Claude Haiku"))),
                EditorProfile("codex", "Codex · own login", listOf(EditorChoice("gpt-5", "GPT-5"))),
            ),
        )

    @Test
    fun settings_navigation_separates_work_machine_and_phone_routes_and_steps_back() {
        assertNull(settingsBack(SettingsRoute.Home))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Suggestions))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Agents))
        assertEquals(SettingsRoute.Agents, settingsBack(SettingsRoute.AgentProfile("claude")))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Leader))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.General))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Programs))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Notifications))
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Machines))

        assertTrue(isWorkMachineRoute(SettingsRoute.Suggestions))
        assertTrue(isWorkMachineRoute(SettingsRoute.Agents))
        assertTrue(isWorkMachineRoute(SettingsRoute.AgentProfile("claude")))
        assertTrue(isWorkMachineRoute(SettingsRoute.Leader))
        assertTrue(isWorkMachineRoute(SettingsRoute.General))
        assertTrue(isWorkMachineRoute(SettingsRoute.Programs))
        assertFalse(isWorkMachineRoute(SettingsRoute.Home))
        assertFalse(isWorkMachineRoute(SettingsRoute.Notifications))
        assertFalse(isWorkMachineRoute(SettingsRoute.Machines))
    }

    @Test
    fun conflict_preserves_user_draft_and_allows_reloading_host_latest() {
        val initial = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot("sha256:1", maxWorkers = 2u), sourceA, 1uL)

        val edited = initial.edit { it.copy(leader = it.leader.copy(maxWorkers = 4u)) }
        assertTrue(edited.hasChanges)

        val saving = edited.beginSave(sourceA)
        val pcSnapshot = sampleSnapshot("sha256:pc", maxWorkers = 7u)
        val conflicted = saving.saveResult(
            MachineSettingsOutcome.Conflict("Settings changed elsewhere", pcSnapshot),
            sourceA,
        )

        assertTrue(conflicted.status is MachineSettingsStatus.Conflict)
        // User's draft is preserved on conflict
        assertEquals(4u, conflicted.draft?.leader?.maxWorkers)

        val reloaded = conflicted.applyLatestFromConflict()
        assertEquals(MachineSettingsStatus.Ready, reloaded.status)
        assertEquals(7u, reloaded.draft?.leader?.maxWorkers)
        assertEquals("sha256:pc", reloaded.snapshot?.revision)
        assertFalse(reloaded.hasChanges)
    }

    @Test
    fun lost_response_and_disconnect_while_saving_never_falsely_report_saved() {
        val loaded = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot(), sourceA, 1uL)
        val saving = loaded.edit { it.copy(general = it.general.copy(renameSessions = false)) }.beginSave(sourceA)

        // Disconnect mid-save -> Unknown, draft preserved
        val disconnected = saving.connection(null)
        assertTrue(disconnected.status is MachineSettingsStatus.Unknown)
        assertFalse(disconnected.editable)
        assertEquals(false, disconnected.draft?.general?.renameSessions)

        // Lost response -> Unknown, draft preserved
        val lost = saving.saveResult(MachineSettingsOutcome.Unknown("Timed out"), sourceA)
        assertTrue(lost.status is MachineSettingsStatus.Unknown)
        assertEquals(false, lost.draft?.general?.renameSessions)
    }

    @Test
    fun older_host_marks_unsupported_and_never_allows_saving() {
        val unsupported = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(null, sourceA, 1uL)
        assertEquals(MachineSettingsStatus.Unsupported, unsupported.status)
        assertFalse(unsupported.editable)
        assertNull(unsupported.draft)
    }

    @Test
    fun invalid_host_settings_file_disables_editing() {
        val broken = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot(error = "Cannot load settings.toml: unknown field"), sourceA, 1uL)
        assertFalse(broken.editable)
    }

    @Test
    fun stale_response_from_another_machine_or_connection_is_ignored() {
        val loaded = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot("sha256:a"), sourceA, 1uL)
        val afterWrongSource = loaded.saveResult(
            MachineSettingsOutcome.Saved(sampleSnapshot("sha256:b", maxWorkers = 9u)),
            sourceB,
        )
        assertEquals("sha256:a", afterWrongSource.snapshot?.revision)
        assertEquals(2u, afterWrongSource.draft?.leader?.maxWorkers)
    }

    @Test
    fun host_config_revision_auto_refreshes_only_when_no_local_edits_exist() {
        val clean = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot("sha256:1"), sourceA, 1uL)
        val (_, shouldRefresh) = clean.noteHostConfigRevision(2uL)
        assertTrue(shouldRefresh)

        val dirty = clean.edit { it.copy(suggestions = it.suggestions.copy(enabled = false)) }
        val (flagged, shouldRefreshDirty) = dirty.noteHostConfigRevision(2uL)
        assertFalse(shouldRefreshDirty)
        assertTrue(flagged.hostUpdatedWhileEditing)
        assertEquals(false, flagged.draft?.suggestions?.enabled)
    }

    @Test
    fun validation_and_helpers_match_desktop_rules() {
        val valid = sampleSettings()
        assertNull(validateDraft(valid))
        assertNotNull(validateDraft(valid.copy(leader = valid.leader.copy(maxWorkers = 0u))))
        assertNotNull(validateDraft(valid.copy(leader = valid.leader.copy(maxWorkers = 33u))))
        assertNotNull(validateDraft(valid.copy(general = valid.general.copy(logCommits = 0u))))
        assertNotNull(validateDraft(valid.copy(general = valid.general.copy(diffLines = 100_001u))))
        assertNotNull(validateDraft(valid.copy(profiles = listOf(valid.profiles[0].copy(name = "  ")))))

        assertEquals(MachineModelTarget("claude", "haiku"), cheapSuggestionGenerator(valid.profiles))
        assertEquals(MachineModelTarget(null, ""), cheapSuggestionGenerator(listOf(valid.profiles[1])))

        assertNull(normalizeWorkerTier(null, "   "))
        assertEquals(MachineModelTarget("claude", ""), normalizeWorkerTier("claude", "  "))
        assertEquals(MachineModelTarget(null, "opus"), normalizeWorkerTier(null, " opus "))

        assertEquals(10, discretionEntries.size)
        assertEquals(10, discretionEntries.map { it.key }.toSet().size)
        var discretion = valid.leader.discretion
        for (entry in discretionEntries) {
            val before = entry.read(discretion)
            discretion = entry.write(discretion, !before)
            assertEquals(!before, entry.read(discretion))
        }
    }

    @Test
    fun skills_routes_step_back_one_screen_at_a_time_and_belong_to_the_work_machine() {
        val text = SettingsRoute.SkillText("claude", "review")
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Skills))
        assertEquals(SettingsRoute.Skills, settingsBack(text))
        assertEquals(SettingsRoute.Skills, settingsBack(SettingsRoute.SkillAdd))
        assertEquals(SettingsRoute.SkillAdd, settingsBack(SettingsRoute.SkillConfirm))

        for (route in listOf(SettingsRoute.Skills, text, SettingsRoute.SkillAdd, SettingsRoute.SkillConfirm)) {
            assertTrue(isWorkMachineRoute(route))
            assertTrue(isManagePage(route))
        }
        assertFalse(isManagePage(SettingsRoute.Programs))
        assertFalse(isManagePage(SettingsRoute.Home))

        assertEquals("Skills", settingsTitle(SettingsRoute.Skills, emptyList()))
        assertEquals("review", settingsTitle(text, emptyList()))
        assertEquals("Get a skill", settingsTitle(SettingsRoute.SkillAdd, emptyList()))
        assertEquals("Install this skill?", settingsTitle(SettingsRoute.SkillConfirm, emptyList()))
    }

    @Test
    fun external_revision_tracks_only_external_draft_replacements() {
        val loaded = MachineSettingsState()
            .beginRead(sourceA, 1uL)
            .loaded(sampleSnapshot(rev = "r1", maxWorkers = 2u), sourceA, 1uL)
        val afterLoadRev = loaded.externalRevision
        assertTrue(afterLoadRev > 0L)

        // User edits must not advance externalRevision.
        val edited = loaded.edit { it.copy(leader = it.leader.copy(language = "ja")) }
        assertEquals(afterLoadRev, edited.externalRevision)

        // Refresh without replaceDraft preserves user edits and keeps externalRevision.
        val refreshedKeep = edited.beginRead(sourceA, 2uL)
            .loaded(sampleSnapshot(rev = "r2", maxWorkers = 4u), sourceA, 2uL, replaceDraft = false)
        assertEquals(afterLoadRev, refreshedKeep.externalRevision)
        assertEquals("ja", refreshedKeep.draft?.leader?.language)

        // Discard replaces draft with snapshot and advances externalRevision.
        val discarded = edited.discardChanges()
        assertEquals(afterLoadRev + 1, discarded.externalRevision)
        assertEquals("", discarded.draft?.leader?.language)

        // Save result replaces draft and advances externalRevision.
        val saved = edited.beginSave(sourceA)
            .saveResult(MachineSettingsOutcome.Saved(sampleSnapshot(rev = "r3", maxWorkers = 3u)), sourceA)
        assertEquals(afterLoadRev + 1, saved.externalRevision)

        // Conflict resolution replaces draft and advances externalRevision.
        val conflict = edited.beginSave(sourceA)
            .saveResult(MachineSettingsOutcome.Conflict("changed", sampleSnapshot(rev = "r4", maxWorkers = 5u)), sourceA)
        assertEquals(afterLoadRev, conflict.externalRevision)
        val resolved = conflict.applyLatestFromConflict()
        assertEquals(afterLoadRev + 1, resolved.externalRevision)
        assertEquals(5u, resolved.draft?.leader?.maxWorkers)
    }
}
