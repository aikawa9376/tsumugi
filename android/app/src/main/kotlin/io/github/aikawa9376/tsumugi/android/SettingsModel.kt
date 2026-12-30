package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MachineAgentProfile
import io.github.aikawa9376.tsumugi.core.MachineAgentUsageGuard
import io.github.aikawa9376.tsumugi.core.MachineDiscretion
import io.github.aikawa9376.tsumugi.core.MachineGuardAction
import io.github.aikawa9376.tsumugi.core.MachineModelTarget
import io.github.aikawa9376.tsumugi.core.MachineSettings
import io.github.aikawa9376.tsumugi.core.MachineSettingsOutcome
import io.github.aikawa9376.tsumugi.core.MachineSettingsSnapshot
import io.github.aikawa9376.tsumugi.core.MachineUsageGuard
import io.github.aikawa9376.tsumugi.core.Standing

internal sealed interface SettingsRoute {
    data object Home : SettingsRoute
    data object Suggestions : SettingsRoute
    data object Agents : SettingsRoute
    data class AgentProfile(val id: String) : SettingsRoute
    data object Leader : SettingsRoute
    data object General : SettingsRoute
    data object Programs : SettingsRoute
    data object Skills : SettingsRoute
    /** One skill's `SKILL.md`, by the place and name the list gives it. */
    data class SkillText(val place: String, val name: String) : SettingsRoute
    /** Search for, name and check a skill other people published. */
    data object SkillAdd : SettingsRoute
    /** What installing the checked skill would write, to confirm. */
    data object SkillConfirm : SettingsRoute
    data class SkillUpdate(val from: SkillText) : SettingsRoute
    /** The MCP servers the work machine keeps. */
    data object Mcp : SettingsRoute
    /** The form of one MCP server, new or changed; Back goes to where it was opened from. */
    data class McpForm(val from: McpFrom) : SettingsRoute
    /** What the work host asks to be confirmed of an MCP server; [form] is where the save came from, none for the list. */
    data class McpReview(val form: McpFrom?) : SettingsRoute
    /** Search the official MCP registry. */
    data object McpSearch : SettingsRoute
    /** The MCP servers other tools have, listed when asked. */
    data object McpFound : SettingsRoute
    data object Notifications : SettingsRoute
    data object Machines : SettingsRoute
}

/** The screen a form of an MCP server was opened from. */
internal enum class McpFrom { List, Search, Found }

internal fun McpFrom.route(): SettingsRoute = when (this) {
    McpFrom.List -> SettingsRoute.Mcp
    McpFrom.Search -> SettingsRoute.McpSearch
    McpFrom.Found -> SettingsRoute.McpFound
}

internal fun settingsBack(route: SettingsRoute): SettingsRoute? = when (route) {
    SettingsRoute.Home -> null
    is SettingsRoute.AgentProfile -> SettingsRoute.Agents
    is SettingsRoute.SkillText, SettingsRoute.SkillAdd -> SettingsRoute.Skills
    SettingsRoute.SkillConfirm -> SettingsRoute.SkillAdd
    is SettingsRoute.SkillUpdate -> route.from
    is SettingsRoute.McpForm -> route.from.route()
    is SettingsRoute.McpReview -> route.form?.let { SettingsRoute.McpForm(it) } ?: SettingsRoute.Mcp
    SettingsRoute.McpSearch, SettingsRoute.McpFound -> SettingsRoute.Mcp
    SettingsRoute.Suggestions,
    SettingsRoute.Agents,
    SettingsRoute.Leader,
    SettingsRoute.General,
    SettingsRoute.Programs,
    SettingsRoute.Skills,
    SettingsRoute.Mcp,
    SettingsRoute.Notifications,
    SettingsRoute.Machines,
    -> SettingsRoute.Home
}

internal fun isWorkMachineRoute(route: SettingsRoute): Boolean = when (route) {
    SettingsRoute.Suggestions,
    SettingsRoute.Agents,
    is SettingsRoute.AgentProfile,
    SettingsRoute.Leader,
    SettingsRoute.General,
    SettingsRoute.Programs,
    SettingsRoute.Skills,
    is SettingsRoute.SkillText,
    SettingsRoute.SkillAdd,
    SettingsRoute.SkillConfirm,
    is SettingsRoute.SkillUpdate,
    SettingsRoute.Mcp,
    is SettingsRoute.McpForm,
    is SettingsRoute.McpReview,
    SettingsRoute.McpSearch,
    SettingsRoute.McpFound,
    -> true
    SettingsRoute.Home,
    SettingsRoute.Notifications,
    SettingsRoute.Machines,
    -> false
}

/**
 * The pages that manage what the work machine gives its agents rather than edit its settings file: they
 * read and change through their own asks, so the strip of the settings draft (save, discard, conflict) is
 * not theirs.
 */
internal fun isManagePage(route: SettingsRoute): Boolean = when (route) {
    SettingsRoute.Skills,
    is SettingsRoute.SkillText,
    SettingsRoute.SkillAdd,
    SettingsRoute.SkillConfirm,
    is SettingsRoute.SkillUpdate,
    SettingsRoute.Mcp,
    is SettingsRoute.McpForm,
    is SettingsRoute.McpReview,
    SettingsRoute.McpSearch,
    SettingsRoute.McpFound,
    -> true
    else -> false
}

/** The routes that hold a draft of an MCP server: leaving them all drops it. */
internal fun holdsMcpDraft(route: SettingsRoute): Boolean =
    route is SettingsRoute.McpForm || route is SettingsRoute.McpReview

internal fun MachineGuardAction.words(): String = when (this) {
    MachineGuardAction.ASK -> "Ask me"
    MachineGuardAction.FALLBACK -> "Use the fallback profile"
    MachineGuardAction.PAUSE -> "Wait for the reset"
}

internal fun <T> List<T>.reordered(index: Int, to: Int?): List<T> = toMutableList().apply {
    val item = removeAt(index)
    if (to != null) add(to, item)
}

internal fun MachineSettings.usageReportingAgents() =
    profiles.filter { it.reportsUsage }.distinctBy { it.agentKey }

internal fun MachineUsageGuard.withAgentThreshold(agentKey: String, session: UByte?, week: UByte?): MachineUsageGuard {
    val rows = agents?.toMutableList() ?: return this
    val index = rows.indexOfFirst { it.agentKey == agentKey }
    if (session == null && week == null) {
        if (index >= 0) rows.removeAt(index)
    } else {
        val row = MachineAgentUsageGuard(agentKey, session, week)
        if (index < 0) rows.add(row) else rows[index] = row
    }
    return copy(agents = rows)
}

internal fun MachineUsageGuard.withFallbacks(ids: List<String>) =
    copy(fallbackProfile = ids.firstOrNull(), fallbackProfiles = ids.drop(1))

/** The settings with their usage guard changed; as they were where the work host has none. */
internal fun MachineSettings.guarded(change: MachineUsageGuard.() -> MachineUsageGuard): MachineSettings =
    copy(usageGuard = usageGuard?.change())

/** The settings with [target] correcting dictation; as they were where the work host corrects none. */
internal fun MachineSettings.refining(target: MachineModelTarget?): MachineSettings =
    copy(voiceInput = voiceInput?.copy(refiner = target))

internal fun settingsTitle(route: SettingsRoute, profiles: List<MachineAgentProfile>): String = when (route) {
    SettingsRoute.Home -> "Settings"
    SettingsRoute.Suggestions -> "Prompt suggestions"
    SettingsRoute.Agents -> "Agents"
    is SettingsRoute.AgentProfile -> profiles.firstOrNull { it.id == route.id }?.let {
        it.name.trim().ifEmpty { it.id }
    } ?: "Agent profile"
    SettingsRoute.Leader -> "Leader"
    SettingsRoute.General -> "General"
    SettingsRoute.Programs -> "Programs"
    SettingsRoute.Skills -> "Skills"
    is SettingsRoute.SkillText -> route.name
    SettingsRoute.SkillAdd -> "Get a skill"
    SettingsRoute.SkillConfirm -> "Install this skill?"
    is SettingsRoute.SkillUpdate -> "Check for updates"
    SettingsRoute.Mcp -> "MCP servers"
    is SettingsRoute.McpForm -> "MCP server"
    is SettingsRoute.McpReview -> "Confirm this server?"
    SettingsRoute.McpSearch -> "Registry"
    SettingsRoute.McpFound -> "Other tools"
    SettingsRoute.Notifications -> "Notifications"
    SettingsRoute.Machines -> "Saved work machines"
}

data class SettingsSource(val machine: String, val watchId: Long, val generation: String)

internal fun Screen.settingsSource(machine: String): SettingsSource? =
    generation?.takeIf { this.machine == machine && standing == Standing.Live }?.let {
        SettingsSource(machine, watchId, it)
    }

sealed interface MachineSettingsStatus {
    data object Initial : MachineSettingsStatus
    data object Loading : MachineSettingsStatus
    data object Ready : MachineSettingsStatus
    data object Unsupported : MachineSettingsStatus
    data object Saving : MachineSettingsStatus
    data object Saved : MachineSettingsStatus
    data class Conflict(val why: String, val latest: MachineSettingsSnapshot) : MachineSettingsStatus
    data class Unknown(val why: String) : MachineSettingsStatus
    data class Failed(val why: String) : MachineSettingsStatus
}

data class MachineSettingsState(
    val snapshot: MachineSettingsSnapshot? = null,
    val draft: MachineSettings? = null,
    val status: MachineSettingsStatus = MachineSettingsStatus.Initial,
    val source: SettingsSource? = null,
    val configRevision: ULong = 0uL,
    val hostUpdatedWhileEditing: Boolean = false,
    /** Incremented only when [draft] is replaced externally, never on user edits. */
    val externalRevision: Long = 0L,
) {
    val hasChanges: Boolean
        get() = snapshot != null && draft != null && draft != snapshot.settings

    val editable: Boolean
        get() = source != null &&
            snapshot != null &&
            snapshot.settingsError == null &&
            status != MachineSettingsStatus.Loading &&
            status != MachineSettingsStatus.Saving &&
            status != MachineSettingsStatus.Unsupported

    fun connection(current: SettingsSource?): MachineSettingsState {
        if (source == current) return this
        val nextStatus = when {
            status == MachineSettingsStatus.Saving -> MachineSettingsStatus.Unknown(
                "The connection changed before the save was confirmed. Reload once reconnected to check.",
            )
            status == MachineSettingsStatus.Loading -> if (snapshot != null) MachineSettingsStatus.Ready else MachineSettingsStatus.Initial
            else -> status
        }
        return copy(source = current, status = nextStatus)
    }

    fun beginRead(current: SettingsSource, configRev: ULong): MachineSettingsState =
        copy(source = current, status = MachineSettingsStatus.Loading, configRevision = configRev)

    fun loaded(
        loaded: MachineSettingsSnapshot?,
        current: SettingsSource,
        configRev: ULong,
        replaceDraft: Boolean = false,
    ): MachineSettingsState {
        if (source != current) return this
        if (loaded == null) {
            return copy(
                snapshot = null,
                draft = null,
                status = MachineSettingsStatus.Unsupported,
                configRevision = configRev,
                hostUpdatedWhileEditing = false,
                externalRevision = externalRevision + 1,
            )
        }
        val keepDraft = !replaceDraft && hasChanges && draft != null
        return copy(
            snapshot = loaded,
            draft = if (keepDraft) draft else loaded.settings,
            status = MachineSettingsStatus.Ready,
            configRevision = configRev,
            hostUpdatedWhileEditing = keepDraft && loaded.revision != snapshot?.revision,
            externalRevision = if (keepDraft) externalRevision else externalRevision + 1,
        )
    }

    fun readFailed(why: String, current: SettingsSource): MachineSettingsState =
        if (source != current) this else copy(status = MachineSettingsStatus.Failed(why))

    fun edit(transform: (MachineSettings) -> MachineSettings): MachineSettingsState {
        val current = draft ?: return this
        val next = transform(current)
        if (next == current) return this
        val nextStatus = if (status == MachineSettingsStatus.Saved) MachineSettingsStatus.Ready else status
        return copy(draft = next, status = nextStatus)
    }

    fun beginSave(current: SettingsSource): MachineSettingsState =
        if (source != current || snapshot == null || draft == null) this
        else copy(status = MachineSettingsStatus.Saving)

    fun saveResult(outcome: MachineSettingsOutcome, current: SettingsSource): MachineSettingsState {
        if (source != current) return this
        return when (outcome) {
            is MachineSettingsOutcome.Saved -> copy(
                snapshot = outcome.snapshot,
                draft = outcome.snapshot.settings,
                status = MachineSettingsStatus.Saved,
                hostUpdatedWhileEditing = false,
                externalRevision = externalRevision + 1,
            )
            is MachineSettingsOutcome.Conflict -> copy(
                status = MachineSettingsStatus.Conflict(outcome.why, outcome.current),
            )
            MachineSettingsOutcome.Unsupported -> copy(
                status = MachineSettingsStatus.Unsupported,
            )
            is MachineSettingsOutcome.Failed -> copy(
                status = MachineSettingsStatus.Failed(outcome.why),
            )
            is MachineSettingsOutcome.Unknown -> copy(
                status = MachineSettingsStatus.Unknown(outcome.why),
            )
        }
    }

    fun applyLatestFromConflict(): MachineSettingsState {
        val conflict = status as? MachineSettingsStatus.Conflict ?: return this
        return copy(
            snapshot = conflict.latest,
            draft = conflict.latest.settings,
            status = MachineSettingsStatus.Ready,
            hostUpdatedWhileEditing = false,
            externalRevision = externalRevision + 1,
        )
    }

    fun discardChanges(): MachineSettingsState = copy(
        draft = snapshot?.settings,
        status = if (snapshot != null) MachineSettingsStatus.Ready else status,
        hostUpdatedWhileEditing = false,
        externalRevision = externalRevision + 1,
    )

    fun noteHostConfigRevision(nextConfigRev: ULong, pendingEdits: Boolean = false): Pair<MachineSettingsState, Boolean> {
        if (nextConfigRev == 0uL || nextConfigRev == configRevision) return this to false
        if (status == MachineSettingsStatus.Loading || status == MachineSettingsStatus.Saving || status == MachineSettingsStatus.Unsupported) {
            return this to false
        }
        return if (hasChanges || pendingEdits) {
            copy(configRevision = nextConfigRev, hostUpdatedWhileEditing = true) to false
        } else {
            this to true
        }
    }
}

internal class MachineSettingsActions(
    val refresh: (String, Boolean) -> Unit,
    val edit: (String, (MachineSettings) -> MachineSettings) -> Unit,
    val save: (String) -> Unit,
    val applyConflictLatest: (String) -> Unit,
    val discard: (String) -> Unit,
) {
    private val forms = mutableMapOf<String, TextFieldGroup>()
    fun fields(machine: String) = forms.getOrPut(machine) { TextFieldGroup() }
}

/** Matches desktop SuggestionsPane `cheap`: first Claude profile + `haiku`, else default profile & model. */
internal fun cheapSuggestionGenerator(profiles: List<MachineAgentProfile>): MachineModelTarget {
    val claude = profiles.firstOrNull { it.agentKey == "claude" }
    return if (claude != null) MachineModelTarget(claude.id, "haiku", "") else MachineModelTarget(null, "", "")
}

/** Matches desktop LeaderPane `edited_tier`: a tier with no profile, model or effort is undefined. */
internal fun normalizeWorkerTier(profile: String?, model: String, effort: String = ""): MachineModelTarget? {
    val cleanProfile = profile?.trim()?.takeIf { it.isNotEmpty() }
    val cleanModel = model.trim()
    val cleanEffort = effort.trim()
    return if (cleanProfile == null && cleanModel.isEmpty() && cleanEffort.isEmpty()) {
        null
    } else {
        MachineModelTarget(cleanProfile, cleanModel, cleanEffort)
    }
}

internal fun parseCommaList(text: String): List<String> =
    text.split(',').map { it.trim() }.filter { it.isNotEmpty() }

internal fun formatCommaList(items: List<String>): String = items.joinToString(", ")

internal fun parseLines(text: String): List<String> =
    text.lines().map { it.trim() }.filter { it.isNotEmpty() }

internal fun formatLines(items: List<String>): String = items.joinToString("\n")

internal fun validateIntRange(text: String, min: Int, max: Int): UInt? {
    val parsed = text.trim().toIntOrNull() ?: return null
    return if (parsed in min..max) parsed.toUInt() else null
}

internal fun validateDraft(draft: MachineSettings): String? {
    if (draft.profiles.any { it.name.trim().isEmpty() }) {
        return "A profile needs a name."
    }
    if (draft.leader.maxWorkers < 1u || draft.leader.maxWorkers > 32u) {
        return "Workers at once must be between 1 and 32."
    }
    if (draft.general.logCommits < 1u || draft.general.logCommits > 1000u) {
        return "Changes in Log must be between 1 and 1000."
    }
    if (draft.general.diffLines < 1u || draft.general.diffLines > 100_000u) {
        return "Lines of a diff must be between 1 and 100000."
    }
    if (draft.general.linksShown < 1u || draft.general.linksShown > 1000u) {
        return "Links shown must be between 1 and 1000."
    }
    if (draft.general.linksKept < 1u || draft.general.linksKept > 1000u) {
        return "Links kept must be between 1 and 1000."
    }
    return null
}

internal data class DiscretionEntry(
    val key: String,
    val label: String,
    val what: String,
    val read: (MachineDiscretion) -> Boolean,
    val write: (MachineDiscretion, Boolean) -> MachineDiscretion,
)

internal val discretionEntries: List<DiscretionEntry> = listOf(
    DiscretionEntry(
        key = "manage_sessions",
        label = "Run worker sessions",
        what = "Start, resume, and once their work is done, close the worker sessions it supervises.",
        read = { it.manageSessions },
        write = { d, on -> d.copy(manageSessions = on) },
    ),
    DiscretionEntry(
        key = "merge_to_main",
        label = "Merge into main",
        what = "Merge a finished branch into main while the main checkout is clean.",
        read = { it.mergeToMain },
        write = { d, on -> d.copy(mergeToMain = on) },
    ),
    DiscretionEntry(
        key = "merge_over_changes",
        label = "Merge over uncommitted changes in main",
        what = "Merge into main even while its checkout has uncommitted changes.",
        read = { it.mergeOverChanges },
        write = { d, on -> d.copy(mergeOverChanges = on) },
    ),
    DiscretionEntry(
        key = "remove_worktrees",
        label = "Delete finished worktrees",
        what = "Delete the worktree of a finished branch.",
        read = { it.removeWorktrees },
        write = { d, on -> d.copy(removeWorktrees = on) },
    ),
    DiscretionEntry(
        key = "close_issues",
        label = "Close finished issues",
        what = "Close an issue whose work is merged.",
        read = { it.closeIssues },
        write = { d, on -> d.copy(closeIssues = on) },
    ),
    DiscretionEntry(
        key = "push",
        label = "Push",
        what = "Push branches and commits to a remote repository without asking first.",
        read = { it.push },
        write = { d, on -> d.copy(push = on) },
    ),
    DiscretionEntry(
        key = "force",
        label = "Force operations",
        what = "Run destructive operations: forced pushes, hard resets, discarding changes, or ending a session by force.",
        read = { it.force },
        write = { d, on -> d.copy(force = on) },
    ),
    DiscretionEntry(
        key = "delete_unmerged_branches",
        label = "Delete unmerged branches",
        what = "Delete a Git branch whose commits have not been merged.",
        read = { it.deleteUnmergedBranches },
        write = { d, on -> d.copy(deleteUnmergedBranches = on) },
    ),
    DiscretionEntry(
        key = "research_issues",
        label = "Start research-only issues",
        what = "Start an issue that is only to be researched.",
        read = { it.researchIssues },
        write = { d, on -> d.copy(researchIssues = on) },
    ),
    DiscretionEntry(
        key = "design_choices",
        label = "Settle design questions Orca does not",
        what = "Decide open design questions that Orca does not already settle without asking you.",
        read = { it.designChoices },
        write = { d, on -> d.copy(designChoices = on) },
    ),
)
