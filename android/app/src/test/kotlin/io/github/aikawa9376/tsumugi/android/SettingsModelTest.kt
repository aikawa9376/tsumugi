package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile
import io.github.aikawa9376.tsumugi.core.MachineAgentOptions
import io.github.aikawa9376.tsumugi.core.MachineAgentProfile
import io.github.aikawa9376.tsumugi.core.MachineDiscretion
import io.github.aikawa9376.tsumugi.core.MachineGeneral
import io.github.aikawa9376.tsumugi.core.MachineGuardAction
import io.github.aikawa9376.tsumugi.core.MachineLeader
import io.github.aikawa9376.tsumugi.core.MachineModelTarget
import io.github.aikawa9376.tsumugi.core.MachinePrograms
import io.github.aikawa9376.tsumugi.core.MachineSettings
import io.github.aikawa9376.tsumugi.core.MachineSettingsOutcome
import io.github.aikawa9376.tsumugi.core.MachineSettingsSnapshot
import io.github.aikawa9376.tsumugi.core.MachineSuggestions
import io.github.aikawa9376.tsumugi.core.MachineUsageGuard
import io.github.aikawa9376.tsumugi.core.MachineUsageLimits
import io.github.aikawa9376.tsumugi.core.MachineVoiceInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsModelTest {
    @Test
    fun moving_and_removing_fallbacks_keeps_the_first_profile_in_the_legacy_field() {
        val guard = sampleSettings().usageGuard!!
        val changed = guard.withFallbacks(listOf("one", "two", "three").reordered(1, 0).reordered(1, null))
        assertEquals("two", changed.fallbackProfile)
        assertEquals(listOf("three"), changed.fallbackProfiles)
    }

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
                    effort = "",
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
            lightTier = null, lightFallbacks = emptyList(),
            standardTier = null, standardFallbacks = emptyList(),
            heavyTier = null, heavyFallbacks = emptyList(),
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
        usageGuard = MachineUsageGuard(
            enabled = true, sessionMinLeftPct = 20u, weekMinLeftPct = 10u,
            action = MachineGuardAction.ASK, fallbackProfile = null, fallbackProfiles = emptyList(),
        ),
        voiceInput = MachineVoiceInput(refiner = null),
    )

    @Test
    fun the_voice_input_model_is_edited_where_the_host_has_one_and_left_alone_where_it_has_none() {
        val settings = sampleSettings()
        val target = MachineModelTarget("claude", "haiku", "")
        val chosen = settings.refining(target)
        assertEquals(target, chosen.voiceInput?.refiner)
        assertNull(chosen.refining(null).voiceInput?.refiner)
        val old = settings.copy(voiceInput = null)
        assertEquals(old, old.refining(target))
    }

    @Test
    fun agent_reserves_inherit_each_limit_independently() {
        val old = requireNotNull(sampleSettings().usageGuard)
        assertEquals(old, old.withAgentThreshold("codex", 0u, null))
        val guard = old.copy(agents = emptyList())
        val both = guard.withAgentThreshold("codex", 0u, 100u)
        assertEquals(100u.toUByte(), both.agents?.single()?.weekMinLeftPct)
        val session = both.withAgentThreshold("codex", 0u, null)
        assertEquals(0u.toUByte(), session.agents?.single()?.sessionMinLeftPct)
        assertNull(session.agents?.single()?.weekMinLeftPct)
        assertEquals(guard, session.withAgentThreshold("codex", null, null))
    }

    @Test
    fun the_usage_guard_is_edited_where_the_host_has_one_and_left_alone_where_it_has_none() {
        val settings = sampleSettings()
        val changed = settings.guarded { copy(action = MachineGuardAction.FALLBACK, fallbackProfile = "codex") }
        assertEquals("codex", changed.usageGuard?.fallbackProfile)
        assertEquals(20u.toUByte(), changed.usageGuard?.sessionMinLeftPct)
        val old = settings.copy(usageGuard = null)
        assertEquals(old, old.guarded { copy(enabled = false) })
        assertEquals(3, MachineGuardAction.entries.map { it.words() }.toSet().size)
    }

    private fun sampleSnapshot(rev: String = "sha256:1", maxWorkers: UInt = 2u, error: String? = null) =
        MachineSettingsSnapshot(
            revision = rev,
            settingsError = error,
            settings = sampleSettings(maxWorkers),
            profileChoices = listOf(
                EditorProfile("claude", "Claude Code", listOf(EditorChoice("haiku", "Claude Haiku", "", emptyList())), emptyList()),
                EditorProfile("codex", "Codex · own login", listOf(EditorChoice("gpt-5", "GPT-5", "", emptyList())), emptyList()),
            ),
            effortEditable = true,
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
        val (pending, refreshPending) = clean.noteHostConfigRevision(2uL, pendingEdits = true)
        assertFalse(refreshPending)
        assertTrue(pending.hostUpdatedWhileEditing)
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

        assertEquals(MachineModelTarget("claude", "haiku", ""), cheapSuggestionGenerator(valid.profiles))
        assertEquals(MachineModelTarget(null, "", ""), cheapSuggestionGenerator(listOf(valid.profiles[1])))

        assertNull(normalizeWorkerTier(null, "   "))
        assertEquals(MachineModelTarget("claude", "", ""), normalizeWorkerTier("claude", "  "))
        assertEquals(MachineModelTarget(null, "opus", ""), normalizeWorkerTier(null, " opus "))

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
        assertEquals(text, settingsBack(SettingsRoute.SkillUpdate(text)))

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

    private val opus = EditorChoice("opus", "Claude Opus", "Strongest, slowest", listOf("low", "high", "max"))
    private val haiku = EditorChoice("haiku", "Claude Haiku", "Small and quick", emptyList())
    private val catalog = listOf(opus, haiku)

    @Test
    fun the_model_search_matches_id_label_and_description_ignoring_case_and_word_order() {
        assertEquals(catalog, filterModels("", catalog))
        assertEquals(catalog, filterModels("   ", catalog))
        assertEquals(listOf(opus), filterModels("OPUS", catalog))
        assertEquals(listOf(haiku), filterModels("claude haiku", catalog))
        assertEquals(listOf(haiku), filterModels("quick small", catalog))
        assertEquals(listOf(opus), filterModels("slowest", catalog))
        assertEquals(emptyList<EditorChoice>(), filterModels("gpt", catalog))
    }

    @Test
    fun a_model_outside_the_catalog_stays_listed_and_what_is_typed_is_offered_as_custom() {
        assertEquals(catalog, withHeldModel(catalog, "opus"))
        assertEquals(catalog, withHeldModel(catalog, null))
        assertEquals(catalog, withHeldModel(catalog, ""))
        val held = withHeldModel(catalog, "my/model")
        assertEquals("my/model", held.first().id)
        assertEquals(catalog, held.drop(1))
        assertEquals("my/model", withHeldModel(emptyList(), "my/model").single().id)

        assertEquals("my/other", customModelId(" my/other ", held))
        assertNull(customModelId("", held))
        assertNull(customModelId("  ", held))
        assertNull(customModelId("opus", held))
        assertNull(customModelId("my/model", held))
        assertEquals("opus", customModelId("opus", emptyList()))
    }

    @Test
    fun the_efforts_offered_are_the_models_own_else_the_agents() {
        val agent = listOf("low", "medium", "high")
        val profile = EditorProfile("work", "Work", catalog, agent)
        assertEquals(listOf("low", "high", "max"), profile.effortOptions("opus"))
        assertEquals(emptyList<String>(), profile.effortOptions("haiku"))
        assertEquals(agent, profile.effortOptions("not-listed"))
        assertEquals(agent, profile.effortOptions(null))
        assertEquals(agent, profile.copy(models = emptyList()).effortOptions("opus"))
        assertEquals(emptyList<String>(), profile.copy(agentEfforts = emptyList()).effortOptions("haiku"))
    }

    @Test
    fun a_typed_model_can_fix_the_effort_before_the_catalog_arrives() {
        val efforts = listOf("high", "xhigh")
        val agy = EditorProfile("work", "Work", emptyList(), efforts, listOf("-high", "-xhigh"))
        val profiles = listOf(agy)
        assertTrue(agy.fixesEffort("gemini-4-neon-high"))
        assertFalse(agy.fixesEffort("gemini-4-neon"))
        assertEquals(efforts, editorEfforts(profiles, "work", null, "gemini-4-neon"))
        assertEquals(emptyList<String>(), editorEfforts(profiles, "work", null, "gemini-4-neon-high"))
        assertNull(editorEffortAfterChange(true, "xhigh", profiles, "work", null, "gemini-4-neon-high"))
    }

    @Test
    fun an_effort_the_new_model_lacks_is_dropped_and_one_it_has_is_kept() {
        val options = listOf("low", "high")
        assertEquals("high", effortAfterChange(true, "high", options))
        assertNull(effortAfterChange(true, "max", options))
        assertNull(effortAfterChange(true, "", options))
        assertNull(effortAfterChange(true, null, options))
        assertNull(effortAfterChange(true, "high", emptyList()))
        // A work machine that takes no effort from the phone is left as it was.
        assertEquals("max", effortAfterChange(false, "max", options))
        assertEquals("max", effortAfterChange(false, "max", emptyList()))
    }

    @Test
    fun a_picker_settles_the_effort_against_the_profile_and_model_it_ends_on() {
        val profiles = listOf(
            EditorProfile("claude", "Claude", catalog, listOf("low", "medium", "high")),
            EditorProfile("cursor", "Cursor", listOf(EditorChoice("auto", "Auto", "", emptyList())), emptyList()),
        )
        assertEquals("max", editorEffortAfterChange(true, "max", profiles, "claude", null, "opus"))
        assertNull(editorEffortAfterChange(true, "max", profiles, "claude", null, "haiku"))
        assertEquals("medium", editorEffortAfterChange(true, "medium", profiles, "claude", "claude", null))
        assertNull(editorEffortAfterChange(true, "medium", profiles, "claude", "cursor", null))
        assertEquals(listOf("low", "high", "max"), editorEfforts(profiles, "claude", null, "opus"))
        assertEquals(emptyList<String>(), editorEfforts(profiles, "claude", "cursor", "auto"))
        assertEquals(emptyList<String>(), editorEfforts(emptyList(), "claude", null, null))
        assertEquals("medium", editorEffortAfterChange(false, "medium", profiles, "claude", "cursor", null))
    }

    @Test
    fun a_worker_tier_keeps_its_effort_and_is_undefined_only_without_profile_model_and_effort() {
        assertNull(normalizeWorkerTier(null, "  ", " "))
        assertEquals(MachineModelTarget(null, "", "high"), normalizeWorkerTier(null, "", " high "))
        assertEquals(MachineModelTarget("claude", "opus", "max"), normalizeWorkerTier("claude", "opus", "max"))
        assertEquals(MachineModelTarget("claude", "opus", ""), normalizeWorkerTier("claude", "opus"))
    }

    @Test
    fun an_effort_is_a_dropdown_only_for_a_host_that_takes_efforts_and_a_list_to_choose_from() {
        val options = listOf("low", "high")
        assertEquals(EffortInput.Dropdown, effortInput(true, options, typedBefore = true))
        assertEquals(EffortInput.Dropdown, effortInput(true, options, typedBefore = false))
        assertEquals(EffortInput.None, effortInput(true, emptyList(), typedBefore = true))
        // An old host keeps the typed field a profile had before efforts, and shows nothing new.
        assertEquals(EffortInput.Typed, effortInput(false, options, typedBefore = true))
        assertEquals(EffortInput.None, effortInput(false, options, typedBefore = false))
        assertFalse(sampleSnapshot().copy(effortEditable = false).effortEditable)
    }
}
