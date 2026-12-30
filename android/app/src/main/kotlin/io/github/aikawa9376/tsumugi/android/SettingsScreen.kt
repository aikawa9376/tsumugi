package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile
import io.github.aikawa9376.tsumugi.core.MachineAgentOptions
import io.github.aikawa9376.tsumugi.core.MachineAgentProfile
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.MachineGuardAction
import io.github.aikawa9376.tsumugi.core.MachineModelTarget
import io.github.aikawa9376.tsumugi.core.MachineSettings
import io.github.aikawa9376.tsumugi.core.Standing

/** How many settings screens are shown: two while one gives way to another. */
internal val LocalSettingsOpen = staticCompositionLocalOf<MutableIntState?> { null }

@Composable
internal fun SettingsScreen(
    screen: Screen,
    machine: MachineEntry,
    route: SettingsRoute,
    onNavigate: (SettingsRoute) -> Unit,
    settingsActions: MachineSettingsActions,
    manageActions: ManageActions,
    notifications: NotificationMenu,
    onAgentLogin: () -> Unit,
    onEditMachine: (MachineEntry) -> Unit,
    onAddMachine: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val settingsOpen = LocalSettingsOpen.current
    DisposableEffect(settingsOpen) {
        settingsOpen?.let { it.intValue++ }
        onDispose { settingsOpen?.let { it.intValue-- } }
    }
    val source = screen.settingsSource(machine.key)
    val state = (screen.machineSettings[machine.key] ?: MachineSettingsState()).connection(source)

    LaunchedEffect(source) {
        if (source != null && state.snapshot == null && state.status != MachineSettingsStatus.Loading &&
            state.status != MachineSettingsStatus.Unsupported
        ) {
            settingsActions.refresh(machine.key, false)
        }
    }

    val draft = state.draft
    val catalog = state.snapshot?.profileChoices.orEmpty()
    val effortEditable = state.snapshot?.effortEditable == true
    val editable = state.editable

    Column(modifier.fillMaxSize()) {
        if (isWorkMachineRoute(route) && !isManagePage(route)) {
            WorkMachineStatusStrip(
                machine = machine,
                connected = source != null,
                state = state,
                onRefresh = { settingsActions.refresh(machine.key, true) },
                onSave = { settingsActions.save(machine.key) },
                onApplyConflictLatest = { settingsActions.applyConflictLatest(machine.key) },
                onDiscard = { settingsActions.discard(machine.key) },
            )
        }
        when (route) {
            SettingsRoute.Home -> SettingsHome(
                screen = screen,
                machine = machine,
                source = source,
                state = state,
                notifications = notifications,
                onNavigate = onNavigate,
                onRefresh = { settingsActions.refresh(machine.key, false) },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Suggestions -> SuggestionsSettingsPage(
                draft = draft,
                catalog = catalog,
                editable = editable,
                onEdit = { settingsActions.edit(machine.key, it) },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Agents -> AgentsSettingsPage(
                draft = draft,
                loginProfiles = screen.agentLoginProfiles,
                connected = source != null,
                onOpenProfile = { onNavigate(SettingsRoute.AgentProfile(it)) },
                onAgentLogin = onAgentLogin,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            is SettingsRoute.AgentProfile -> AgentProfileSettingsPage(
                machineKey = machine.key,
                profileId = route.id,
                draft = draft,
                externalRevision = state.externalRevision,
                catalog = catalog,
                effortEditable = effortEditable,
                loginProfiles = screen.agentLoginProfiles,
                connected = source != null,
                editable = editable,
                onEdit = { settingsActions.edit(machine.key, it) },
                onAgentLogin = onAgentLogin,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Leader -> LeaderSettingsPage(
                machineKey = machine.key,
                draft = draft,
                externalRevision = state.externalRevision,
                catalog = catalog,
                effortEditable = effortEditable,
                editable = editable,
                onEdit = { settingsActions.edit(machine.key, it) },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.General -> GeneralSettingsPage(
                machineKey = machine.key,
                draft = draft,
                catalog = catalog,
                externalRevision = state.externalRevision,
                editable = editable,
                onEdit = { settingsActions.edit(machine.key, it) },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Programs -> ProgramsSettingsPage(
                draft = draft,
                editable = editable,
                onEdit = { settingsActions.edit(machine.key, it) },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Skills,
            is SettingsRoute.SkillText,
            SettingsRoute.SkillAdd,
            SettingsRoute.SkillConfirm,
            is SettingsRoute.SkillUpdate,
            -> SkillsSettings(
                route = route,
                machine = machine,
                source = source,
                controller = manageActions.skills,
                onNavigate = onNavigate,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Mcp,
            is SettingsRoute.McpForm,
            is SettingsRoute.McpReview,
            SettingsRoute.McpSearch,
            SettingsRoute.McpFound,
            -> McpSettings(
                route = route,
                machine = machine,
                source = source,
                controller = manageActions.mcp,
                onNavigate = onNavigate,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Notifications -> PhoneNotificationsPage(
                notifications = notifications,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
            SettingsRoute.Machines -> PhoneMachinesPage(
                machines = screen.machines,
                currentKey = machine.key,
                phoneKey = screen.phoneKey,
                onEdit = onEditMachine,
                onAdd = onAddMachine,
                modifier = Modifier.weight(1f).fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun WorkMachineStatusStrip(
    machine: MachineEntry,
    connected: Boolean,
    state: MachineSettingsState,
    onRefresh: () -> Unit,
    onSave: () -> Unit,
    onApplyConflictLatest: () -> Unit,
    onDiscard: () -> Unit,
) {
    val fields = checkNotNull(LocalTextFields.current)
    val validationError = state.draft?.let(::validateDraft)
    if (state.status == MachineSettingsStatus.Loading || state.status == MachineSettingsStatus.Saving) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
    }
    if (!connected) {
        SettingsNoticeBanner(
            text = "Offline — reconnect to ${machine.name} to edit its settings.",
            isError = false,
        )
    }
    state.snapshot?.settingsError?.let { error ->
        SettingsNoticeBanner(
            text = "Work machine settings file has an error: $error. Fix it on ${machine.name} before saving.",
            isError = true,
        )
    }
    when (val status = state.status) {
        MachineSettingsStatus.Unsupported -> SettingsNoticeBanner(
            text = "Update Tsumugi on ${machine.name} to edit work machine settings from Android.",
            isError = false,
        )
        is MachineSettingsStatus.Conflict -> SettingsNoticeBanner(
            text = "${status.why} Your edits are preserved below.",
            isError = true,
            actionLabel = "Reload latest",
            onAction = onApplyConflictLatest,
        )
        is MachineSettingsStatus.Unknown -> SettingsNoticeBanner(
            text = "${status.why} Your edits are preserved below.",
            isError = true,
            actionLabel = "Reload to check",
            onAction = onRefresh,
            actionEnabled = connected,
        )
        is MachineSettingsStatus.Failed -> SettingsNoticeBanner(
            text = status.why,
            isError = true,
            actionLabel = if (state.snapshot == null && connected) "Retry" else null,
            onAction = onRefresh,
        )
        MachineSettingsStatus.Saved -> SettingsNoticeBanner(
            text = "Saved to ${machine.name}. Changes apply to PC and other connected devices.",
            isError = false,
        )
        else -> Unit
    }
    if (state.hostUpdatedWhileEditing && state.status !is MachineSettingsStatus.Conflict) {
        SettingsNoticeBanner(
            text = "Settings changed on ${machine.name} while you were editing.",
            isError = false,
            actionLabel = "Reload",
            onAction = onRefresh,
            actionEnabled = connected,
        )
    }
    validationError?.let {
        SettingsNoticeBanner(text = it, isError = true)
    }
    if (state.hasChanges || fields.pending) {
        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Unsaved changes for ${machine.name}",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                TextButton(
                    onClick = { fields.flush(); onDiscard() },
                    enabled = state.status != MachineSettingsStatus.Saving,
                ) { Text("Discard") }
                Button(
                    onClick = { fields.flush(); onSave() },
                    enabled = state.editable && fields.valid && (validationError == null || fields.pending),
                ) { Text(if (state.status == MachineSettingsStatus.Saving) "Saving…" else "Save") }
            }
        }
        HorizontalDivider()
    }
}

@Composable
private fun SettingsNoticeBanner(
    text: String,
    isError: Boolean,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
    actionEnabled: Boolean = true,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        color = if (isError) colors.errorContainer else colors.surfaceContainerLow,
        contentColor = if (isError) colors.onErrorContainer else colors.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
            if (actionLabel != null && onAction != null) {
                TextButton(onClick = onAction, enabled = actionEnabled) { Text(actionLabel) }
            }
        }
    }
    HorizontalDivider()
}

@Composable
private fun SettingsHome(
    screen: Screen,
    machine: MachineEntry,
    source: SettingsSource?,
    state: MachineSettingsState,
    notifications: NotificationMenu,
    onNavigate: (SettingsRoute) -> Unit,
    onRefresh: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val connected = source != null
    val settings = state.draft ?: state.snapshot?.settings
    val workMachineAccessible = settings != null && state.status != MachineSettingsStatus.Unsupported
    val signedOutCount = screen.agentLoginProfiles.orEmpty().count { it.loggedOut }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "work-machine-heading") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                SectionHeading("Work machine (${machine.name})")
                Text(
                    "Changes apply to ${machine.name}, including PC and other connected devices.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (state.status == MachineSettingsStatus.Loading) {
            item(key = "work-machine-loading") {
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        }
        if (!connected) {
            item(key = "work-machine-offline") {
                InfoCard(
                    "Offline — reconnect to ${machine.name} to view or edit its work machine settings. " +
                        "This phone's settings below stay available.",
                )
            }
        } else if (state.status == MachineSettingsStatus.Unsupported) {
            item(key = "work-machine-unsupported") {
                InfoCard("Update Tsumugi on ${machine.name} to view and edit work machine settings from Android.")
            }
        } else if (state.status is MachineSettingsStatus.Failed && settings == null) {
            item(key = "work-machine-failed") {
                InfoCard(
                    text = state.status.why,
                    isError = true,
                    actionLabel = "Retry",
                    onAction = onRefresh,
                )
            }
        }
        if (state.hasChanges) {
            item(key = "work-machine-unsaved") {
                InfoCard("You have unsaved work machine changes. Open a category to review and save them.")
            }
        }
        state.snapshot?.settingsError?.let { error ->
            item(key = "work-machine-invalid") {
                InfoCard("Work machine settings.toml is invalid: $error", isError = true)
            }
        }

        item(key = "cat-suggestions") {
            val generator = settings?.suggestions?.generator
            val summary = when {
                settings == null -> if (connected) "Loading…" else "Unavailable offline"
                !settings.suggestions.enabled -> "Off"
                generator == null -> "On · Agent's own suggestion only"
                else -> {
                    val model = generator.model.ifBlank { "default model" }
                    "On · AI generation ($model)"
                }
            }
            SettingsCategoryCard(
                icon = R.drawable.ic_message_question,
                title = "Prompt suggestions",
                summary = summary,
                enabled = workMachineAccessible,
                onClick = { onNavigate(SettingsRoute.Suggestions) },
            )
        }
        item(key = "cat-agents") {
            val summary = when {
                settings == null -> if (connected) "Loading…" else "Unavailable offline"
                else -> {
                    val defaultLabel = settings.profiles.firstOrNull { it.id == settings.defaultProfile }?.name
                        ?.ifBlank { settings.defaultProfile } ?: settings.defaultProfile
                    buildList {
                        add("Default: $defaultLabel")
                        add("${settings.profiles.size} profiles")
                        if (signedOutCount == 1) add("1 signed out")
                        else if (signedOutCount > 1) add("$signedOutCount signed out")
                    }.joinToString(" · ")
                }
            }
            SettingsCategoryCard(
                icon = R.drawable.ic_message,
                title = "Agents",
                summary = summary,
                enabled = workMachineAccessible,
                onClick = { onNavigate(SettingsRoute.Agents) },
            )
        }
        item(key = "cat-leader") {
            val summary = when {
                settings == null -> if (connected) "Loading…" else "Unavailable offline"
                else -> {
                    val lang = settings.leader.language.ifBlank { "locale" }
                    "${settings.leader.maxWorkers} workers · Language: $lang"
                }
            }
            SettingsCategoryCard(
                icon = R.drawable.ic_users_group,
                title = "Leader",
                summary = summary,
                enabled = workMachineAccessible,
                onClick = { onNavigate(SettingsRoute.Leader) },
            )
        }
        item(key = "cat-general") {
            val summary = when {
                settings == null -> if (connected) "Loading…" else "Unavailable offline"
                else -> buildList {
                    add(if (settings.general.renameSessions) "Auto-name sessions" else "Manual session names")
                    if (settings.general.keepAwake) add("Keep awake")
                }.joinToString(" · ")
            }
            SettingsCategoryCard(
                icon = R.drawable.ic_list_check,
                title = "General",
                summary = summary,
                enabled = workMachineAccessible,
                onClick = { onNavigate(SettingsRoute.General) },
            )
        }
        item(key = "cat-programs") {
            val summary = when {
                settings == null -> if (connected) "Loading…" else "Unavailable offline"
                else -> if (settings.programs.neovimViaShell) {
                    "Advanced · Neovim through shell"
                } else {
                    "Advanced · Shell & Neovim launch"
                }
            }
            SettingsCategoryCard(
                icon = R.drawable.ic_terminal_2,
                title = "Programs",
                summary = summary,
                enabled = workMachineAccessible,
                onClick = { onNavigate(SettingsRoute.Programs) },
            )
        }
        item(key = "cat-skills") {
            SettingsCategoryCard(
                icon = R.drawable.ic_file,
                title = "Skills",
                summary = if (connected) "What your agents can use · Get a skill" else "Unavailable offline",
                enabled = connected,
                onClick = { onNavigate(SettingsRoute.Skills) },
            )
        }
        item(key = "cat-mcp") {
            SettingsCategoryCard(
                icon = R.drawable.ic_world,
                title = "MCP servers",
                summary = if (connected) "Tools your agents can call · Registry" else "Unavailable offline",
                enabled = connected,
                onClick = { onNavigate(SettingsRoute.Mcp) },
            )
        }
        item(key = "pc-only-note") {
            Text(
                "Desktop-only settings (appearance, themes, key bindings, window layout, and kitty/VTE rendering) " +
                    "stay on PC.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 2.dp),
            )
        }

        item(key = "phone-divider") { HorizontalDivider(Modifier.padding(vertical = 6.dp)) }

        item(key = "phone-heading") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                SectionHeading("This phone")
                Text(
                    "Saved on this phone only. Available even while disconnected.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item(key = "cat-notifications") {
            val enabledKinds = listOfNotNull(
                "Questions".takeIf { notifications.kinds.asks },
                "Turns".takeIf { notifications.kinds.turn },
                "Failures".takeIf { notifications.kinds.failed },
                "Workers".takeIf { notifications.kinds.workers },
            )
            val summary = buildList {
                add(if (notifications.enabled) "Background on" else "Background off")
                add(if (enabledKinds.isEmpty()) "All types off" else enabledKinds.joinToString(", "))
            }.joinToString(" · ")
            SettingsCategoryCard(
                icon = R.drawable.ic_alert_triangle,
                title = "Notifications",
                summary = summary,
                enabled = true,
                onClick = { onNavigate(SettingsRoute.Notifications) },
            )
        }
        item(key = "cat-machines") {
            val count = screen.machines.size
            val label = if (count == 1) "1 machine" else "$count machines"
            SettingsCategoryCard(
                icon = R.drawable.ic_device_desktop,
                title = "Saved work machines",
                summary = "$label · Selected: ${machine.name}",
                enabled = true,
                onClick = { onNavigate(SettingsRoute.Machines) },
            )
        }
    }
}

@Composable
private fun SuggestionsSettingsPage(
    draft: MachineSettings?,
    catalog: List<EditorProfile>,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val suggestions = current.suggestions
    val generator = suggestions.generator

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            SettingsToggleRow(
                title = "Suggest prompts",
                detail = "Show prompt suggestions above the Android input field. Off disables both agent and AI suggestions.",
                checked = suggestions.enabled,
                enabled = editable,
                onCheckedChange = { on ->
                    onEdit { it.copy(suggestions = it.suggestions.copy(enabled = on)) }
                },
            )
        }
        item { HorizontalDivider() }
        item {
            SettingsToggleRow(
                title = "Ask a model for more",
                detail = "After a turn ends in a session shown on Android or waiting on you, run a model once for follow-up prompts. " +
                    "Uses extra model quota/cost. Off offers only the agent's own suggestion at no cost.",
                checked = generator != null,
                enabled = editable,
                onCheckedChange = { on ->
                    onEdit { s ->
                        s.copy(
                            suggestions = s.suggestions.copy(
                                generator = if (on) cheapSuggestionGenerator(s.profiles) else null,
                            ),
                        )
                    }
                },
            )
        }
        if (generator != null) {
            item {
                InfoCard(
                    "Extra usage: the selected model runs once after each finished turn to generate follow-up prompts. " +
                        "Pick a small, inexpensive model such as Haiku.",
                )
            }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    ProfileModelPicker(
                        profiles = catalog,
                        defaultProfile = current.defaultProfile,
                        profile = generator.profile,
                        model = generator.model.takeIf { it.isNotEmpty() },
                        enabled = editable,
                        onProfile = { profile ->
                            onEdit { s ->
                                val g = s.suggestions.generator ?: return@onEdit s
                                s.copy(
                                    suggestions = s.suggestions.copy(
                                        generator = g.copy(profile = profile, model = ""),
                                    ),
                                )
                            }
                        },
                        onModel = { model ->
                            onEdit { s ->
                                val g = s.suggestions.generator ?: return@onEdit s
                                s.copy(
                                    suggestions = s.suggestions.copy(
                                        generator = g.copy(model = model.orEmpty()),
                                    ),
                                )
                            }
                        },
                    )
                }
            }
        }
        current.voiceInput?.let { voiceInput ->
            item { HorizontalDivider() }
            item {
                SettingsToggleRow(
                    title = "Choose the voice input model",
                    detail = "A model corrects what you dictate, once each time you finish. Off, it is the one chosen above, " +
                        "else the default profile's, on Haiku for Claude.",
                    checked = voiceInput.refiner != null,
                    enabled = editable,
                    onCheckedChange = { on ->
                        onEdit { it.refining(if (on) cheapSuggestionGenerator(it.profiles) else null) }
                    },
                )
            }
            voiceInput.refiner?.let { refiner ->
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        ProfileModelPicker(
                            profiles = catalog,
                            defaultProfile = current.defaultProfile,
                            profile = refiner.profile,
                            model = refiner.model.takeIf { it.isNotEmpty() },
                            enabled = editable,
                            onProfile = { profile ->
                                onEdit { it.refining(it.voiceInput?.refiner?.copy(profile = profile, model = "")) }
                            },
                            onModel = { model ->
                                onEdit { it.refining(it.voiceInput?.refiner?.copy(model = model.orEmpty())) }
                            },
                        )
                    }
                }
            }
        }
        current.lessons?.let { lessons ->
            item { HorizontalDivider() }
            item {
                SettingsToggleRow(
                    title = "Look for lessons",
                    detail = "When a task reports its end or a commit passes the gate after a failure, the model " +
                        "that corrects dictation looks once for a lesson. It waits in Catch Up and is written only where you save it.",
                    checked = lessons.enabled,
                    enabled = editable,
                    onCheckedChange = { on -> onEdit { it.copy(lessons = it.lessons?.copy(enabled = on)) } },
                )
            }
        }
    }
}

@Composable
private fun AgentsSettingsPage(
    draft: MachineSettings?,
    loginProfiles: List<AgentLoginProfile>?,
    connected: Boolean,
    onOpenProfile: (String) -> Unit,
    onAgentLogin: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val signedOutIds = loginProfiles.orEmpty().filter { it.loggedOut }.map { it.id }.toSet()

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "agents-note") {
            InfoCard("Changes apply to new sessions only. Running sessions keep the settings they started with.")
        }
        item(key = "agent-login-card") {
            Surface(
                shape = MaterialTheme.shapes.medium,
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    Modifier.fillMaxWidth().padding(12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("Agent sign-in", style = MaterialTheme.typography.titleSmall)
                        val detail = when {
                            !connected -> "Reconnect to check or sign in to agent profiles."
                            loginProfiles == null -> "Checking profile sign-in status…"
                            signedOutIds.isEmpty() -> "No Claude Code or Codex profiles reported signed out."
                            signedOutIds.size == 1 -> "1 profile reported signed out."
                            else -> "${signedOutIds.size} profiles reported signed out."
                        }
                        Text(
                            detail,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    FilledTonalButton(onClick = onAgentLogin, enabled = connected) {
                        Text("Sign in")
                    }
                }
            }
        }
        item(key = "profiles-heading") {
            SectionHeading("Profiles", Modifier.padding(top = 6.dp))
        }
        items(current.profiles, key = { "profile/${it.id}" }) { profile ->
            val isDefault = profile.id == current.defaultProfile
            val isSignedOut = profile.id in signedOutIds
            val details = buildList {
                add(profile.agentLabel)
                if (isDefault) add("Default")
                add(if (profile.ownLogin) "Own login" else "Terminal login")
                if (isSignedOut) add("Signed out")
            }.joinToString(" · ")
            SettingsCategoryCard(
                icon = R.drawable.ic_message,
                title = profile.name.ifBlank { profile.id },
                summary = details,
                enabled = true,
                onClick = { onOpenProfile(profile.id) },
            )
        }
        item(key = "agents-unsupported") {
            Text(
                "Creating, duplicating, or deleting profiles, changing a profile's agent or login folder, " +
                    "and editing launch commands or environment variables stay on the work machine.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}

@Composable
private fun AgentProfileSettingsPage(
    machineKey: String,
    profileId: String,
    draft: MachineSettings?,
    externalRevision: Long,
    catalog: List<EditorProfile>,
    effortEditable: Boolean,
    loginProfiles: List<AgentLoginProfile>?,
    connected: Boolean,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
    onAgentLogin: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val profile = current.profiles.firstOrNull { it.id == profileId }
    if (profile == null) {
        Column(modifier.padding(16.dp)) {
            InfoCard("This profile is no longer present on the work machine.")
        }
        return
    }
    val isDefault = current.defaultProfile == profile.id
    val profileChoices = catalog.firstOrNull { it.id == profile.id }
    val signedOut = loginProfiles.orEmpty().any { it.id == profile.id && it.loggedOut }
    val supportsPhoneLogin = profile.agentKey == "claude" || profile.agentKey == "codex"

    fun updateProfile(transform: (MachineAgentProfile) -> MachineAgentProfile) {
        onEdit { s ->
            s.copy(profiles = s.profiles.map { if (it.id == profile.id) transform(it) else it })
        }
    }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            InfoCard("Starts ${profile.agentLabel}. Changes apply to new sessions only; running sessions keep theirs.")
        }
        item {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (isDefault) {
                    Text(
                        "Used for new sessions",
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                    )
                } else {
                    FilledTonalButton(
                        onClick = { onEdit { it.copy(defaultProfile = profile.id) } },
                        enabled = editable,
                    ) { Text("Use for new sessions") }
                }
            }
        }
        item {
            val nameField = rememberSyncedTextFieldState(
                key = "$machineKey/profile/${profile.id}/name",
                text = profile.name,
                externalRevision = externalRevision,
                onUserEdit = { value -> updateProfile { it.copy(name = value) } },
            )
            val emptyName by remember(nameField) { derivedStateOf { nameField.state.text.isBlank() } }
            OutlinedTextField(
                state = nameField.state,
                label = { Text("Name") },
                isError = emptyName,
                supportingText = if (emptyName) {
                    { Text("Profile name cannot be empty") }
                } else null,
                enabled = editable,
                lineLimits = TextFieldLineLimits.SingleLine,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item {
            Surface(
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    Modifier.fillMaxWidth().padding(12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("Login", style = MaterialTheme.typography.titleSmall)
                        Text(
                            buildList {
                                add(if (profile.ownLogin) "This profile's own login" else "Terminal's login")
                                if (signedOut) add("Signed out")
                            }.joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (supportsPhoneLogin) {
                        OutlinedButton(onClick = onAgentLogin, enabled = connected) {
                            Text("Agent sign-in")
                        }
                    }
                }
            }
        }
        item {
            SettingsToggleRow(
                title = "Poll usage",
                detail = "Ask the agent for this login's usage limits periodically; off skips usage queries.",
                checked = profile.pollUsage,
                enabled = editable,
                onCheckedChange = { on -> updateProfile { it.copy(pollUsage = on) } },
            )
        }
        if (profile.reportsUsage && profile.pollUsage) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("Usage limits shown", style = MaterialTheme.typography.titleSmall)
                    SettingsCheckboxRow(
                        label = "Session",
                        checked = profile.usageLimits.session,
                        enabled = editable,
                        onCheckedChange = { on ->
                            updateProfile { it.copy(usageLimits = it.usageLimits.copy(session = on)) }
                        },
                    )
                    SettingsCheckboxRow(
                        label = "Weekly",
                        checked = profile.usageLimits.week,
                        enabled = editable,
                        onCheckedChange = { on ->
                            updateProfile { it.copy(usageLimits = it.usageLimits.copy(week = on)) }
                        },
                    )
                    SettingsCheckboxRow(
                        label = "Per-model & other",
                        checked = profile.usageLimits.models,
                        enabled = editable,
                        onCheckedChange = { on ->
                            updateProfile { it.copy(usageLimits = it.usageLimits.copy(models = on)) }
                        },
                    )
                }
            }
        }
        item { HorizontalDivider() }
        item { SectionHeading("New sessions") }
        item {
            AgentOptionsEditor(
                fieldScope = "$machineKey/profile/${profile.id}",
                options = profile.options,
                externalRevision = externalRevision,
                profileChoices = profileChoices,
                effortEditable = effortEditable,
                editable = editable,
                onChange = { change -> updateProfile { it.copy(options = change(it.options)) } },
            )
        }
        item {
            Text(
                "Launch command, shell startup, environment variables, and login folder allocation are managed on the work machine.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

// Several fields can flush together. Apply each change to the latest options in the model.
internal inline fun <reified T : MachineAgentOptions> optionEditor(
    noinline onChange: ((MachineAgentOptions) -> MachineAgentOptions) -> Unit,
): ((T) -> T) -> Unit = { change ->
    onChange { if (it is T) change(it) else it }
}

@Composable
private fun AgentOptionsEditor(
    fieldScope: String,
    options: MachineAgentOptions,
    externalRevision: Long,
    profileChoices: EditorProfile?,
    effortEditable: Boolean,
    editable: Boolean,
    onChange: ((MachineAgentOptions) -> MachineAgentOptions) -> Unit,
) {
    val modelChoices = profileChoices?.models.orEmpty()

    /** The effort held after the model became [model]: kept when that model still takes it, else cleared. */
    fun effortFor(model: String, held: String): String =
        if (profileChoices.fixesEffort(model)) ""
        else effortAfterChange(effortEditable, held, profileChoices.effortOptions(model.ifEmpty { null })).orEmpty()

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        when (options) {
            is MachineAgentOptions.Claude -> {
                val update = optionEditor<MachineAgentOptions.Claude>(onChange)

                val choices = modelChoices.ifEmpty {
                    listOf("opus", "sonnet", "haiku").map { editorChoice(it, it) }
                }
                ModelPicker(
                    label = "Model",
                    default = "Claude Code's own",
                    value = options.model,
                    choices = choices,
                    enabled = editable,
                    onChoice = { model ->
                        update { current -> current.copy(model = model.orEmpty(), effort = effortFor(model.orEmpty(), current.effort)) }
                    },
                )
                AgentEffortField(
                    fieldKey = "$fieldScope/claude/effort",
                    label = "Effort",
                    legacyPlaceholder = null,
                    value = options.effort,
                    externalRevision = externalRevision,
                    options = profileChoices.effortOptions(options.model.ifEmpty { null }),
                    effortEditable = effortEditable,
                    enabled = editable,
                    onValueChange = { update { current -> current.copy(effort = it) } },
                )
                EditorDropdown(
                    label = "Permission mode",
                    default = "Claude Code's own",
                    value = options.permissionMode.takeIf { it.isNotEmpty() },
                    choices = listOf(
                        editorChoice("default", "Ask before acting"),
                        editorChoice("acceptEdits", "Accept edits"),
                        editorChoice("plan", "Plan only"),
                        editorChoice("bypassPermissions", "Bypass permissions"),
                    ),
                    enabled = editable,
                    onChoice = { update { current -> current.copy(permissionMode = it.orEmpty()) } },
                )
                val toolsField = rememberSyncedTextFieldState(
                    key = "$fieldScope/claude/disallowedTools",
                    text = formatCommaList(options.disallowedTools),
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(disallowedTools = parseCommaList(it)) } },
                )
                OutlinedTextField(
                    state = toolsField.state,
                    label = { Text("Tools denied") },
                    placeholder = { Text("Edit, Write") },
                    supportingText = { Text("Separated by commas.") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth(),
                )
                SettingsToggleRow(
                    title = "Confirm Tsumugi's channel warning",
                    detail = "Confirm Claude Code's development channel warning once per launch when it names Tsumugi's channel alone.",
                    checked = options.confirmChannelWarning,
                    enabled = editable,
                    onCheckedChange = { update { current -> current.copy(confirmChannelWarning = it) } },
                )
            }
            is MachineAgentOptions.Codex -> {
                val update = optionEditor<MachineAgentOptions.Codex>(onChange)

                ModelPicker(
                    label = "Model",
                    default = "Codex's own",
                    value = options.model,
                    choices = modelChoices,
                    enabled = editable,
                    onChoice = { model ->
                        update { current ->
                            current.copy(
                                model = model.orEmpty(),
                                reasoningEffort = effortFor(model.orEmpty(), current.reasoningEffort),
                            )
                        }
                    },
                )
                AgentEffortField(
                    fieldKey = "$fieldScope/codex/reasoningEffort",
                    label = "Reasoning effort",
                    legacyPlaceholder = "low, medium, high, xhigh, max",
                    legacySupporting = "Empty for Codex's own.",
                    value = options.reasoningEffort,
                    externalRevision = externalRevision,
                    options = profileChoices.effortOptions(options.model.ifEmpty { null }),
                    effortEditable = effortEditable,
                    enabled = editable,
                    onValueChange = { update { current -> current.copy(reasoningEffort = it) } },
                )
                EditorDropdown(
                    label = "Approval policy",
                    default = "Codex's own",
                    value = options.approvalPolicy.takeIf { it.isNotEmpty() },
                    choices = listOf(
                        editorChoice("on-request", "Ask when needed"),
                        editorChoice("never", "Never ask"),
                    ),
                    enabled = editable,
                    onChoice = { update { current -> current.copy(approvalPolicy = it.orEmpty()) } },
                )
                EditorDropdown(
                    label = "Sandbox",
                    default = "Codex's own",
                    value = options.sandboxMode.takeIf { it.isNotEmpty() },
                    choices = listOf(
                        editorChoice("read-only", "Read only"),
                        editorChoice("workspace-write", "Workspace write"),
                        editorChoice("danger-full-access", "Full access"),
                    ),
                    enabled = editable,
                    onChoice = { update { current -> current.copy(sandboxMode = it.orEmpty()) } },
                )
            }
            is MachineAgentOptions.Pi -> {
                val update = optionEditor<MachineAgentOptions.Pi>(onChange)

                ModelPicker(
                    label = "Model",
                    default = "provider/id",
                    value = options.model,
                    choices = modelChoices,
                    enabled = editable,
                    onChoice = { model ->
                        update { current -> current.copy(model = model.orEmpty(), thinking = effortFor(model.orEmpty(), current.thinking)) }
                    },
                )
                AgentEffortField(
                    fieldKey = "$fieldScope/pi/thinking",
                    label = "Thinking",
                    legacyPlaceholder = "off, minimal, low, medium, high, xhigh, max",
                    value = options.thinking,
                    externalRevision = externalRevision,
                    options = profileChoices.effortOptions(options.model.ifEmpty { null }),
                    effortEditable = effortEditable,
                    enabled = editable,
                    onValueChange = { update { current -> current.copy(thinking = it) } },
                )
                val toolsField = rememberSyncedTextFieldState(
                    key = "$fieldScope/pi/tools",
                    text = formatCommaList(options.tools),
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(tools = parseCommaList(it)) } },
                )
                OutlinedTextField(
                    state = toolsField.state,
                    label = { Text("Tools") },
                    placeholder = { Text("read, bash, edit, write") },
                    supportingText = { Text("Separated by commas; empty for Pi's own set.") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            is MachineAgentOptions.OpenCode -> {
                val update = optionEditor<MachineAgentOptions.OpenCode>(onChange)

                ModelPicker(
                    label = "Model",
                    default = "provider/model",
                    value = options.model,
                    choices = modelChoices,
                    enabled = editable,
                    onChoice = { update { current -> current.copy(model = it.orEmpty()) } },
                )
                val agentField = rememberSyncedTextFieldState(
                    key = "$fieldScope/opencode/agent",
                    text = options.agent,
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(agent = it) } },
                )
                OutlinedTextField(
                    state = agentField.state,
                    label = { Text("Agent") },
                    placeholder = { Text("build") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth(),
                )
                val rulesField = rememberSyncedTextFieldState(
                    key = "$fieldScope/opencode/permissionRules",
                    text = options.permissionRules,
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(permissionRules = it) } },
                )
                OutlinedTextField(
                    state = rulesField.state,
                    label = { Text("Permission rules") },
                    placeholder = { Text("ask shell *") },
                    supportingText = { Text("One per line: allow/ask/deny <action> <resource>.") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3),
                    modifier = Modifier.fillMaxWidth(),
                )
                SettingsToggleRow(
                    title = "Approve on their own",
                    detail = "Allow every tool call not denied by a rule without asking.",
                    checked = options.auto,
                    enabled = editable,
                    onCheckedChange = { update { current -> current.copy(auto = it) } },
                )
            }
            is MachineAgentOptions.Cursor -> {
                val update = optionEditor<MachineAgentOptions.Cursor>(onChange)

                ModelPicker(
                    label = "Model",
                    default = "Cursor's own",
                    value = options.model,
                    choices = modelChoices,
                    enabled = editable,
                    onChoice = { update { current -> current.copy(model = it.orEmpty()) } },
                )
                val modeField = rememberSyncedTextFieldState(
                    key = "$fieldScope/cursor/mode",
                    text = options.mode,
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(mode = it) } },
                )
                OutlinedTextField(
                    state = modeField.state,
                    label = { Text("Mode") },
                    placeholder = { Text("agent, plan, ask") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth(),
                )
                EditorDropdown(
                    label = "Sandbox",
                    default = "Cursor's own",
                    value = options.sandbox.takeIf { it.isNotEmpty() },
                    choices = listOf(
                        editorChoice("enabled", "Enabled"),
                        editorChoice("disabled", "Disabled"),
                    ),
                    enabled = editable,
                    onChoice = { update { current -> current.copy(sandbox = it.orEmpty()) } },
                )
            }
            is MachineAgentOptions.Antigravity -> {
                val update = optionEditor<MachineAgentOptions.Antigravity>(onChange)

                ModelPicker(
                    label = "Model",
                    default = "Antigravity's own",
                    value = options.model,
                    choices = modelChoices,
                    enabled = editable,
                    onChoice = { model ->
                        update { current -> current.copy(model = model.orEmpty(), effort = effortFor(model.orEmpty(), current.effort)) }
                    },
                )
                AgentEffortField(
                    fieldKey = "$fieldScope/antigravity/effort",
                    label = "Reasoning effort",
                    legacyPlaceholder = if (profileChoices.fixesEffort(options.model)) null else "low, medium, high, xhigh, max",
                    value = options.effort,
                    externalRevision = externalRevision,
                    options = profileChoices.effortOptions(options.model.ifEmpty { null }),
                    effortEditable = effortEditable,
                    enabled = editable,
                    onValueChange = { update { current -> current.copy(effort = it) } },
                )
                val modeField = rememberSyncedTextFieldState(
                    key = "$fieldScope/antigravity/mode",
                    text = options.mode,
                    externalRevision = externalRevision,
                    onUserEdit = { update { current -> current.copy(mode = it) } },
                )
                OutlinedTextField(
                    state = modeField.state,
                    label = { Text("Mode") },
                    placeholder = { Text("accept-edits, auto, plan") },
                    enabled = editable,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth(),
                )
                SettingsToggleRow(
                    title = "Sandbox",
                    detail = "Run with terminal restrictions enabled (--sandbox).",
                    checked = options.sandbox,
                    enabled = editable,
                    onCheckedChange = { update { current -> current.copy(sandbox = it) } },
                )
            }
            is MachineAgentOptions.Generic -> {
                val update = optionEditor<MachineAgentOptions.Generic>(onChange)

                EditorDropdown(
                    label = "First prompt",
                    default = "Last argument",
                    value = options.promptDelivery.takeIf { it != "argv" },
                    choices = listOf(
                        editorChoice("separated", "After --"),
                        editorChoice("flag", "After a flag"),
                        editorChoice("typed", "Not sent"),
                    ),
                    enabled = editable,
                    onChoice = { update { current -> current.copy(promptDelivery = it ?: "argv") } },
                )
                if (options.promptDelivery == "flag") {
                    val flagField = rememberSyncedTextFieldState(
                        key = "$fieldScope/generic/promptFlag",
                        text = options.promptFlag,
                        externalRevision = externalRevision,
                        onUserEdit = { update { current -> current.copy(promptFlag = it) } },
                    )
                    OutlinedTextField(
                        state = flagField.state,
                        label = { Text("Prompt flag") },
                        placeholder = { Text("-i") },
                        enabled = editable,
                        lineLimits = TextFieldLineLimits.SingleLine,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
    }
}

/**
 * An agent's effort: a dropdown of what the model takes when the work host takes efforts from the phone,
 * nothing when it lists none, and for a host that does not, the typed field this page always had
 * ([legacyPlaceholder]; a Claude profile never had one).
 */
@Composable
private fun AgentEffortField(
    fieldKey: String,
    label: String,
    legacyPlaceholder: String?,
    value: String,
    externalRevision: Long,
    options: List<String>,
    effortEditable: Boolean,
    enabled: Boolean,
    onValueChange: (String) -> Unit,
    legacySupporting: String? = null,
) {
    val input = effortInput(effortEditable, options, typedBefore = legacyPlaceholder != null)
    if (input == EffortInput.Dropdown) {
        EffortDropdown(value, options, enabled, { onValueChange(it.orEmpty()) }, label = label)
    } else if (input == EffortInput.Typed && legacyPlaceholder != null) {
        val field = rememberSyncedTextFieldState(
            key = fieldKey,
            text = value,
            externalRevision = externalRevision,
            onUserEdit = onValueChange,
        )
        OutlinedTextField(
            state = field.state,
            label = { Text(label) },
            placeholder = { Text(legacyPlaceholder) },
            supportingText = legacySupporting?.let { { Text(it) } },
            enabled = enabled,
            lineLimits = TextFieldLineLimits.SingleLine,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
private fun LeaderSettingsPage(
    machineKey: String,
    draft: MachineSettings?,
    externalRevision: Long,
    catalog: List<EditorProfile>,
    effortEditable: Boolean,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val leader = current.leader
    val workersField = rememberSyncedTextFieldState(
        key = "$machineKey/leader/maxWorkers",
        text = leader.maxWorkers.toString(),
        externalRevision = externalRevision,
        validate = { validateIntRange(it, 1, 32) != null },
        onUserEdit = { text ->
            validateIntRange(text, 1, 32)?.let { parsed ->
                onEdit { it.copy(leader = it.leader.copy(maxWorkers = parsed)) }
            }
        },
    )
    var pendingRelax by remember { mutableStateOf<DiscretionEntry?>(null) }

    pendingRelax?.let { entry ->
        AlertDialog(
            onDismissRequest = { pendingRelax = null },
            title = { Text("Allow leader to decide without asking?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(entry.label, style = MaterialTheme.typography.titleSmall)
                    Text(entry.what, style = MaterialTheme.typography.bodyMedium)
                    Text(
                        "When enabled, leaders will perform this action on their own without waiting for your confirmation.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        onEdit { s ->
                            s.copy(leader = s.leader.copy(discretion = entry.write(s.leader.discretion, true)))
                        }
                        pendingRelax = null
                    },
                ) { Text("Allow") }
            },
            dismissButton = {
                TextButton(onClick = { pendingRelax = null }) { Text("Keep asking") }
            },
        )
    }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item { SectionHeading("Language") }
        item {
            val languageField = rememberSyncedTextFieldState(
                key = "$machineKey/leader/language",
                text = leader.language,
                externalRevision = externalRevision,
                onUserEdit = { value -> onEdit { it.copy(leader = it.leader.copy(language = value)) } },
            )
            OutlinedTextField(
                state = languageField.state,
                label = { Text("Language") },
                placeholder = { Text("environment's locale (e.g. ja, en)") },
                supportingText = { Text("What a leader says to you; code and prompts to sessions stay English.") },
                enabled = editable,
                lineLimits = TextFieldLineLimits.SingleLine,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item { HorizontalDivider() }
        item { SectionHeading("Leader session") }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                ProfileModelPicker(
                    profiles = catalog,
                    defaultProfile = current.defaultProfile,
                    profile = leader.profile,
                    model = leader.model.takeIf { it.isNotEmpty() },
                    enabled = editable,
                    onProfile = { profile ->
                        onEdit { it.copy(leader = it.leader.copy(profile = profile, model = "")) }
                    },
                    onModel = { model ->
                        onEdit { it.copy(leader = it.leader.copy(model = model.orEmpty())) }
                    },
                )
            }
        }
        item {
            OutlinedTextField(
                state = workersField.state,
                label = { Text("Workers at once") },
                isError = !workersField.valid,
                supportingText = { Text(if (workersField.valid) "The most workers a leader keeps running at once (1–32)." else "Enter a number between 1 and 32") },
                enabled = editable,
                lineLimits = TextFieldLineLimits.SingleLine,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item {
            SettingsToggleRow(
                title = "Consult opener first",
                detail = "Supervised workers and task leaders with a requester ask their opener before asking you.",
                checked = leader.askOpener,
                enabled = editable,
                onCheckedChange = { on -> onEdit { it.copy(leader = it.leader.copy(askOpener = on)) } },
            )
        }
        item { HorizontalDivider() }
        item { SectionHeading("Worker tiers") }
        item {
            WorkerTierEditor(
                title = "Light",
                hint = "Small tasks.",
                tier = leader.lightTier,
                fallbacks = leader.lightFallbacks,
                onFallbacks = { list -> onEdit { it.copy(leader = it.leader.copy(lightFallbacks = list)) } },
                catalog = catalog,
                defaultProfile = current.defaultProfile,
                effortEditable = effortEditable,
                editable = editable,
                onChange = { next -> onEdit { it.copy(leader = it.leader.copy(lightTier = next)) } },
            )
        }
        item {
            WorkerTierEditor(
                title = "Standard",
                hint = "Tasks of ordinary size.",
                tier = leader.standardTier,
                fallbacks = leader.standardFallbacks,
                onFallbacks = { list -> onEdit { it.copy(leader = it.leader.copy(standardFallbacks = list)) } },
                catalog = catalog,
                defaultProfile = current.defaultProfile,
                effortEditable = effortEditable,
                editable = editable,
                onChange = { next -> onEdit { it.copy(leader = it.leader.copy(standardTier = next)) } },
            )
        }
        item {
            WorkerTierEditor(
                title = "Heavy",
                hint = "Large or hard tasks.",
                tier = leader.heavyTier,
                fallbacks = leader.heavyFallbacks,
                onFallbacks = { list -> onEdit { it.copy(leader = it.leader.copy(heavyFallbacks = list)) } },
                catalog = catalog,
                defaultProfile = current.defaultProfile,
                effortEditable = effortEditable,
                editable = editable,
                onChange = { next -> onEdit { it.copy(leader = it.leader.copy(heavyTier = next)) } },
            )
        }
        item { HorizontalDivider() }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                SectionHeading("Discretion: what the leader decides itself")
                Text(
                    "Turn on to let a leader decide without asking you first. Off means it asks before acting.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(discretionEntries, key = { "discretion/${it.key}" }) { entry ->
            val decides = entry.read(leader.discretion)
            val stateWord = if (decides) "Decides without asking" else "Asks you first"
            SettingsToggleRow(
                title = entry.label,
                detail = "$stateWord · ${entry.what}",
                checked = decides,
                enabled = editable,
                onCheckedChange = { on ->
                    if (on && !decides) {
                        pendingRelax = entry
                    } else {
                        onEdit { s ->
                            s.copy(leader = s.leader.copy(discretion = entry.write(s.leader.discretion, on)))
                        }
                    }
                },
            )
        }
    }
}

@Composable
private fun SettingsCard(content: @Composable () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            content()
        }
    }
}

@Composable
private fun WorkerTierEditor(
    title: String,
    hint: String,
    tier: MachineModelTarget?,
    fallbacks: List<MachineModelTarget>?,
    onFallbacks: (List<MachineModelTarget>) -> Unit,
    catalog: List<EditorProfile>,
    defaultProfile: String,
    effortEditable: Boolean,
    editable: Boolean,
    onChange: (MachineModelTarget?) -> Unit,
) {
    SettingsCard {
        Text(title, style = MaterialTheme.typography.titleSmall)
        Text(hint, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        TierTarget(tier, catalog, defaultProfile, effortEditable, editable) { next ->
            onChange(if (next == null && !fallbacks.isNullOrEmpty()) MachineModelTarget(null, "", "") else next)
        }
        if (fallbacks != null) {
            fallbacks.forEachIndexed { index, target ->
                val id = target.profile ?: defaultProfile
                val name = catalog.find { it.id == id }?.label ?: id
                OrderButtons("Fallback ${index + 1}", name, index, fallbacks.size, editable) { to ->
                    onFallbacks(fallbacks.reordered(index, to))
                }
                TierTarget(target, catalog, defaultProfile, effortEditable, editable) { next ->
                    if (next?.profile != null) {
                        onFallbacks(fallbacks.toMutableList().apply { set(index, next) })
                    }
                }
            }
            AddFallback(catalog.filter { p -> fallbacks.none { it.profile == p.id } }, editable) { id ->
                onFallbacks(fallbacks + MachineModelTarget(id, "", ""))
            }
        }
    }
}

@Composable
private fun TierTarget(
    tier: MachineModelTarget?,
    catalog: List<EditorProfile>,
    defaultProfile: String,
    effortEditable: Boolean,
    editable: Boolean,
    onChange: (MachineModelTarget?) -> Unit,
) {
    ProfileModelPicker(
        profiles = catalog,
        defaultProfile = defaultProfile,
        profile = tier?.profile,
        model = tier?.model?.takeIf { it.isNotEmpty() },
        enabled = editable,
        // A new profile starts from its own model and effort, as on the desktop.
        onProfile = { profile -> onChange(normalizeWorkerTier(profile, "")) },
        onModel = { model ->
            val effort = editorEffortAfterChange(
                effortEditable, tier?.effort, catalog, defaultProfile, tier?.profile, model,
            )
            onChange(normalizeWorkerTier(tier?.profile, model.orEmpty(), effort.orEmpty()))
        },
        effort = tier?.effort?.takeIf { it.isNotEmpty() },
        effortEditable = effortEditable,
        onEffort = { effort -> onChange(normalizeWorkerTier(tier?.profile, tier?.model.orEmpty(), effort.orEmpty())) },
    )
}

@Composable
private fun OrderButtons(
    title: String,
    name: String,
    index: Int,
    size: Int,
    editable: Boolean,
    edit: (Int?) -> Unit,
) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            title,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.titleSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        IconButton(enabled = editable && index > 0, onClick = { edit(index - 1) }) {
            WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(18.dp).rotate(180f), description = "Move $name up")
        }
        IconButton(enabled = editable && index + 1 < size, onClick = { edit(index + 1) }) {
            WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(18.dp), description = "Move $name down")
        }
        IconButton(enabled = editable, onClick = { edit(null) }) {
            WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Remove $name")
        }
    }
}

@Composable
private fun AddFallback(catalog: List<EditorProfile>, editable: Boolean, add: (String) -> Unit) {
    ModelPicker(
        label = "Add fallback",
        default = "Choose profile",
        value = null,
        choices = catalog.map { editorChoice(it.id, it.label) },
        enabled = editable,
        onChoice = { it?.let(add) },
        listedOnly = true,
        search = "Search profiles",
    )
}

@Composable
private fun GeneralSettingsPage(
    machineKey: String,
    draft: MachineSettings?,
    catalog: List<EditorProfile>,
    externalRevision: Long,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val general = current.general
    val rootsField = rememberSyncedTextFieldState(
        key = "$machineKey/general/pickerRoots",
        text = formatLines(general.pickerRoots),
        externalRevision = externalRevision,
        onUserEdit = { value -> onEdit { it.copy(general = it.general.copy(pickerRoots = parseLines(value))) } },
    )

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            SettingsToggleRow(
                title = "Keep the work machine awake",
                detail = "Prevent idle sleep while a session or shell runs on the work machine.",
                checked = general.keepAwake,
                enabled = editable,
                onCheckedChange = { on -> onEdit { it.copy(general = it.general.copy(keepAwake = on)) } },
            )
        }
        item {
            SettingsToggleRow(
                title = "Close successful commands",
                detail = "Close tabs and splits when a command finishes successfully; output stays in the tree.",
                checked = general.closeSuccessfulCommands,
                enabled = editable,
                onCheckedChange = { on ->
                    onEdit { it.copy(general = it.general.copy(closeSuccessfulCommands = on)) }
                },
            )
        }
        item { HorizontalDivider() }
        item { SectionHeading("Starting sessions") }
        item {
            val scratchField = rememberSyncedTextFieldState(
                key = "$machineKey/general/scratchDir",
                text = general.scratchDir,
                externalRevision = externalRevision,
                onUserEdit = { value -> onEdit { it.copy(general = it.general.copy(scratchDir = value)) } },
            )
            OutlinedTextField(
                state = scratchField.state,
                label = { Text("Scratch folder") },
                placeholder = { Text("~/.local/share/tsumugi/scratch") },
                supportingText = { Text("Where scratch sessions run; empty for Tsumugi's own.") },
                enabled = editable,
                lineLimits = TextFieldLineLimits.SingleLine,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item {
            SettingsToggleRow(
                title = "Let agents name their sessions",
                detail = "Rename sessions after the first reply and when work shifts; names you set are kept.",
                checked = general.renameSessions,
                enabled = editable,
                onCheckedChange = { on -> onEdit { it.copy(general = it.general.copy(renameSessions = on)) } },
            )
        }
        item {
            SettingsToggleRow(
                title = "Offer ghq's repositories",
                detail = "List repositories ghq keeps in the picker and its file tree.",
                checked = general.pickerGhq,
                enabled = editable,
                onCheckedChange = { on -> onEdit { it.copy(general = it.general.copy(pickerGhq = on)) } },
            )
        }
        item {
            OutlinedTextField(
                state = rootsField.state,
                label = { Text("Folders to offer") },
                placeholder = { Text("~/src") },
                supportingText = { Text("One folder per line for the session picker and file tree.") },
                enabled = editable,
                lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        usageGuardSettings(machineKey, current, catalog, externalRevision, editable, onEdit)
        item { HorizontalDivider() }
        item { SectionHeading("Details panel (desktop)") }
        item {
            RangeNumberField(
                fieldKey = "$machineKey/general/logCommits",
                label = "Changes in Log",
                hint = "How many commits the log lists (1–1000).",
                value = general.logCommits,
                externalRevision = externalRevision,
                min = 1,
                max = 1000,
                enabled = editable,
                onValid = { n -> onEdit { it.copy(general = it.general.copy(logCommits = n)) } },
            )
        }
        item {
            RangeNumberField(
                fieldKey = "$machineKey/general/diffLines",
                label = "Lines of a diff",
                hint = "How many diff lines are shown before truncation (1–100000).",
                value = general.diffLines,
                externalRevision = externalRevision,
                min = 1,
                max = 100_000,
                enabled = editable,
                onValid = { n -> onEdit { it.copy(general = it.general.copy(diffLines = n)) } },
            )
        }
        item {
            RangeNumberField(
                fieldKey = "$machineKey/general/linksShown",
                label = "Links shown",
                hint = "Rows shown per link list before expanding (1–1000).",
                value = general.linksShown,
                externalRevision = externalRevision,
                min = 1,
                max = 1000,
                enabled = editable,
                onValid = { n -> onEdit { it.copy(general = it.general.copy(linksShown = n)) } },
            )
        }
        item {
            RangeNumberField(
                fieldKey = "$machineKey/general/linksKept",
                label = "Links kept",
                hint = "Newest links kept per kind (1–1000).",
                value = general.linksKept,
                externalRevision = externalRevision,
                min = 1,
                max = 1000,
                enabled = editable,
                onValid = { n -> onEdit { it.copy(general = it.general.copy(linksKept = n)) } },
            )
        }
        item {
            Text(
                "Obsidian Vault folder selection and custom picker scopes are configured on the work machine.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** What the usage guard keeps of each account; nothing from a work host that has no guard. */
private fun LazyListScope.usageGuardSettings(
    machineKey: String,
    current: MachineSettings,
    catalog: List<EditorProfile>,
    externalRevision: Long,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
) {
    val guard = current.usageGuard ?: return
    item { HorizontalDivider() }
    item { SectionHeading("Usage guard") }
    item {
        SettingsToggleRow(
            title = "Hold starts when usage is low",
            detail = "Hold what the queue starts, and what a session opens, while its account has less left than below. " +
                "Sessions you start yourself are never held.",
            checked = guard.enabled,
            enabled = editable,
            onCheckedChange = { on -> onEdit { it.guarded { copy(enabled = on) } } },
        )
    }
    if (!guard.enabled) return
    item {
        RangeNumberField(
            fieldKey = "$machineKey/usageGuard/session",
            label = "Keep of the Session limit (%)",
            hint = "A start is held while less is left; 0 leaves this limit out.",
            value = guard.sessionMinLeftPct.toUInt(),
            externalRevision = externalRevision,
            min = 0,
            max = 100,
            enabled = editable,
            onValid = { n -> onEdit { it.guarded { copy(sessionMinLeftPct = n.toUByte()) } } },
        )
    }
    item {
        RangeNumberField(
            fieldKey = "$machineKey/usageGuard/week",
            label = "Keep of the Week limit (%)",
            hint = "A start is held while less is left; 0 leaves this limit out.",
            value = guard.weekMinLeftPct.toUInt(),
            externalRevision = externalRevision,
            min = 0,
            max = 100,
            enabled = editable,
            onValid = { n -> onEdit { it.guarded { copy(weekMinLeftPct = n.toUByte()) } } },
        )
    }
    if (guard.agents != null) {
        current.usageReportingAgents().forEach { profile ->
            val key = profile.agentKey
            val row = guard.agents?.firstOrNull { it.agentKey == key }
            listOf("Session", "Week").forEach { limit ->
                val session = limit == "Session"
                val value = if (session) row?.sessionMinLeftPct else row?.weekMinLeftPct
                val default = if (session) guard.sessionMinLeftPct else guard.weekMinLeftPct
                fun update(percent: UByte?) {
                    onEdit { settings ->
                        settings.guarded {
                            val latest = agents?.firstOrNull { it.agentKey == key }
                            if (session) withAgentThreshold(key, percent, latest?.weekMinLeftPct)
                            else withAgentThreshold(key, latest?.sessionMinLeftPct, percent)
                        }
                    }
                }
                item {
                    RangeNumberField(
                        fieldKey = "$machineKey/usageGuard/$key/$limit",
                        label = "${profile.agentLabel} · $limit reserve (%)",
                        hint = "Leave blank to use the global value. 0 ignores this limit.",
                        value = value?.toUInt(),
                        placeholder = default.toString(),
                        externalRevision = externalRevision,
                        min = 0,
                        max = 100,
                        enabled = editable,
                        onClear = { update(null) },
                        onValid = { update(it.toUByte()) },
                    )
                }
            }
        }
    }
    item {
        EditorDropdown(
            label = "When less is left",
            default = MachineGuardAction.ASK.words(),
            value = guard.action.takeIf { it != MachineGuardAction.ASK }?.name,
            choices = MachineGuardAction.entries.filter { it != MachineGuardAction.ASK }
                .map { editorChoice(it.name, it.words()) },
            enabled = editable,
            onChoice = { name ->
                val action = name?.let(MachineGuardAction::valueOf) ?: MachineGuardAction.ASK
                onEdit { it.guarded { copy(action = action) } }
            },
        )
    }
    val more = guard.fallbackProfiles
    if (more != null) {
        val ids = listOfNotNull(guard.fallbackProfile) + more
        ids.forEachIndexed { index, id ->
            item {
                val name = catalog.find { it.id == id }?.label ?: id
                SettingsCard {
                    OrderButtons(name, name, index, ids.size, editable) { to ->
                        onEdit { it.guarded { withFallbacks(ids.reordered(index, to)) } }
                    }
                }
            }
        }
        item {
            AddFallback(catalog.filter { it.id !in ids }, editable) { id ->
                onEdit { it.guarded { withFallbacks(ids + id) } }
            }
        }
    } else item {
        ModelPicker(
            label = "Fallback profile",
            default = "None",
            value = guard.fallbackProfile,
            choices = catalog.map { editorChoice(it.id, it.label) },
            enabled = editable,
            onChoice = { profile -> onEdit { it.guarded { copy(fallbackProfile = profile) } } },
            listedOnly = true,
            search = "Search profiles",
        )
    }
}

@Composable
private fun RangeNumberField(
    fieldKey: String,
    label: String,
    hint: String,
    value: UInt?,
    placeholder: String? = null,
    onClear: (() -> Unit)? = null,
    externalRevision: Long,
    min: Int,
    max: Int,
    enabled: Boolean,
    onValid: (UInt) -> Unit,
) {
    val field = rememberSyncedTextFieldState(
        key = fieldKey,
        text = value?.toString().orEmpty(),
        externalRevision = externalRevision,
        validate = { (onClear != null && it.isBlank()) || validateIntRange(it, min, max) != null },
        onUserEdit = { next ->
            if (onClear != null && next.isBlank()) onClear()
            else validateIntRange(next, min, max)?.let(onValid)
        },
    )
    OutlinedTextField(
        state = field.state,
        label = { Text(label) },
        placeholder = { if (placeholder != null) Text(placeholder) },
        isError = !field.valid,
        supportingText = { Text(if (field.valid) hint else "Enter a number between $min and $max") },
        enabled = enabled,
        lineLimits = TextFieldLineLimits.SingleLine,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = Modifier.fillMaxWidth(),
    )
}

@Composable
private fun ProgramsSettingsPage(
    draft: MachineSettings?,
    editable: Boolean,
    onEdit: ((MachineSettings) -> MachineSettings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = draft ?: return
    val programs = current.programs

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            InfoCard(
                "Advanced launch settings. Raw shell/Neovim execution commands and environment variables " +
                    "are not sent to Android and stay preserved on the work machine.",
            )
        }
        item { SectionHeading("Shell") }
        item {
            Surface(
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        if (programs.shellCustomCommand) "Custom shell command configured" else "Default login shell",
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    Text(
                        if (programs.shellEnvCount == 0u) {
                            "No custom environment variables configured."
                        } else {
                            "${programs.shellEnvCount} custom environment variable(s) kept on the work machine."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        "Edit shell command and environment variables in PC Settings.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        item { HorizontalDivider() }
        item { SectionHeading("Neovim") }
        item {
            SettingsToggleRow(
                title = "Start Neovim through the shell",
                detail = "Run Neovim via your interactive login shell so shell startup files take effect.",
                checked = programs.neovimViaShell,
                enabled = editable,
                onCheckedChange = { on ->
                    onEdit { it.copy(programs = it.programs.copy(neovimViaShell = on)) }
                },
            )
        }
        item {
            Surface(
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        if (programs.neovimCustomCommand) "Custom Neovim command configured" else "Default nvim command",
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    Text(
                        if (programs.neovimEnvCount == 0u) {
                            "No custom environment variables configured."
                        } else {
                            "${programs.neovimEnvCount} custom environment variable(s) kept on the work machine."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        "Edit Neovim command and environment variables in PC Settings.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun PhoneNotificationsPage(
    notifications: NotificationMenu,
    modifier: Modifier = Modifier,
) {
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            InfoCard("Kept on this phone for all work machines. Changes do not affect PC or other devices.")
        }
        item {
            SettingsToggleRow(
                title = "Background notifications",
                detail = "Keep listening to paired work machines while Tsumugi is closed and show an ongoing notification.",
                checked = notifications.enabled,
                enabled = true,
                onCheckedChange = { notifications.toggle() },
            )
        }
        item { HorizontalDivider() }
        item { SectionHeading("Notification types") }
        item {
            NotificationKindsContent(
                kinds = notifications.kinds,
                onChoose = notifications.choose,
            )
        }
    }
}

@Composable
private fun PhoneMachinesPage(
    machines: List<MachineEntry>,
    currentKey: String,
    phoneKey: String,
    onEdit: (MachineEntry) -> Unit,
    onAdd: () -> Unit,
    modifier: Modifier = Modifier,
) {
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            InfoCard("Saved on this phone. Tap a machine to rename it, update its address or Tailcat route, or forget it.")
        }
        items(machines, key = { "machine/${it.key}" }) { entry ->
            val selected = entry.key == currentKey
            SettingsCategoryCard(
                icon = R.drawable.ic_device_desktop,
                title = entry.name,
                summary = buildList {
                    if (selected) add("Selected")
                    add(entry.address)
                }.joinToString(" · "),
                enabled = true,
                onClick = { onEdit(entry) },
            )
        }
        item {
            FilledTonalButton(onClick = onAdd, modifier = Modifier.fillMaxWidth()) {
                Text("Pair another machine…")
            }
        }
        item { HorizontalDivider(Modifier.padding(top = 6.dp)) }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("This phone's key", style = MaterialTheme.typography.labelMedium)
                SelectionContainer {
                    Text(phoneKey, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun SettingsCategoryCard(
    icon: Int,
    title: String,
    summary: String,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
        modifier = Modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = onClick),
    ) {
        ListItem(
            leadingContent = {
                WorkspaceIcon(
                    icon,
                    Modifier.size(20.dp),
                    tint = if (enabled) colors.onSurface else colors.onSurfaceVariant.copy(alpha = 0.5f),
                )
            },
            supportingContent = {
                Text(
                    summary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    color = colors.onSurfaceVariant,
                )
            },
            trailingContent = {
                if (enabled) {
                    WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
                }
            },
            colors = ListItemDefaults.colors(containerColor = colors.surface),
        ) {
            Text(
                title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = if (enabled) colors.onSurface else colors.onSurfaceVariant.copy(alpha = 0.6f),
            )
        }
    }
}

@Composable
private fun SettingsToggleRow(
    title: String,
    detail: String,
    checked: Boolean,
    enabled: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth()
            .heightIn(min = 56.dp)
            .toggleable(value = checked, enabled = enabled, role = Role.Switch, onValueChange = onCheckedChange),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

@Composable
private fun SettingsCheckboxRow(
    label: String,
    checked: Boolean,
    enabled: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth()
            .heightIn(min = 48.dp)
            .toggleable(value = checked, enabled = enabled, role = Role.Checkbox, onValueChange = onCheckedChange),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked = checked, onCheckedChange = null, enabled = enabled)
        Text(label, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
internal fun InfoCard(
    text: String,
    isError: Boolean = false,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.small,
        color = if (isError) colors.errorContainer else colors.surfaceContainerLow,
        contentColor = if (isError) colors.onErrorContainer else colors.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
            if (actionLabel != null && onAction != null) {
                TextButton(onClick = onAction) { Text(actionLabel) }
            }
        }
    }
}
