package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.McpCandidateView
import io.github.aikawa9376.tsumugi.core.McpEntryHow
import io.github.aikawa9376.tsumugi.core.McpFoundServer
import io.github.aikawa9376.tsumugi.core.McpListPage
import io.github.aikawa9376.tsumugi.core.McpOptionView
import io.github.aikawa9376.tsumugi.core.McpReviewView
import io.github.aikawa9376.tsumugi.core.McpServerRow
import io.github.aikawa9376.tsumugi.core.McpStanding
import io.github.aikawa9376.tsumugi.core.McpTone
import io.github.aikawa9376.tsumugi.core.McpTransportView
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Every screen of the MCP servers page, one composition so that what was read lives while the page is in front
 * and Back steps between its screens. The page reads when it comes in front and when the connection it is in
 * front of changes, and stops when it goes. The form, with any secret typed into it, is the controller's and is
 * dropped as the screens that hold it are left; nothing here is saved state.
 */
@Composable
internal fun McpSettings(
    route: SettingsRoute,
    machine: MachineEntry,
    source: SettingsSource?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier = Modifier,
) {
    val state by controller.state.collectAsStateWithLifecycle()
    LaunchedEffect(source) { controller.opened(source) }
    DisposableEffect(controller) { onDispose { controller.left() } }
    LaunchedEffect(route) { controller.entered(route) }
    val unavailable = state.unavailable(machine.name, source)
    when (route) {
        SettingsRoute.Mcp -> McpListScreen(state, source, unavailable, controller, onNavigate, modifier)
        is SettingsRoute.McpForm -> McpFormScreen(route, state, source, unavailable, controller, onNavigate, modifier)
        is SettingsRoute.McpReview -> McpReviewScreen(route, state, source, unavailable, controller, onNavigate, modifier)
        SettingsRoute.McpSearch -> McpSearchScreen(state, source, unavailable, controller, onNavigate, modifier)
        SettingsRoute.McpFound -> McpFoundScreen(state, source, unavailable, controller, onNavigate, modifier)
        else -> Unit
    }
}

@Composable
private fun McpBanners(state: McpState, source: SettingsSource?, unavailable: String?, controller: McpController) {
    val reload = if (source != null) ({ controller.reload(source) }) else null
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ManageStatusBanners(
            unavailable = unavailable,
            loading = state.load == McpLoad.Loading,
            failed = (state.load as? McpLoad.Failed)?.why,
            onRetry = reload,
        )
        state.change?.let {
            Text(it + "…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        state.notice?.let { ManageNoticeCard(it, onDismiss = controller::dismissNotice, onReload = reload) }
    }
}

@Composable
private fun McpCard(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        modifier = modifier.fillMaxWidth(),
        content = content,
    )
}

@Composable
private fun Mono(text: String, modifier: Modifier = Modifier) {
    SelectionContainer {
        Text(text, modifier, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
    }
}

@Composable
private fun Muted(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

// ----------------------------------------------------------------- the list

@Composable
private fun McpListScreen(
    state: McpState,
    source: SettingsSource?,
    unavailable: String?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scope = rememberCoroutineScope()
    val page = state.page
    var deleting by remember { mutableStateOf<String?>(null) }
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { McpBanners(state, source, unavailable, controller) }
        item(key = "note") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Muted(page?.agentsNote?.takeIf { it.isNotBlank() } ?: MCP_AGENTS_NOTE)
                Muted(MCP_APPLIES_LATER)
                Muted(MCP_BOT_NOTE)
            }
        }
        if (page == null) return@LazyColumn
        item(key = "actions") {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { if (controller.openNew(source)) onNavigate(SettingsRoute.McpForm(McpFrom.List)) },
                        enabled = state.mayOpenForm(source),
                    ) { Text("Add custom server") }
                    OutlinedButton(
                        onClick = { controller.reload(source) },
                        enabled = source != null && state.load != McpLoad.Loading && state.change == null,
                    ) { Text("Reload") }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { onNavigate(SettingsRoute.McpSearch) }, enabled = state.available(source)) {
                        Text("Search registry")
                    }
                    OutlinedButton(onClick = { onNavigate(SettingsRoute.McpFound) }, enabled = state.available(source)) {
                        Text("Other tools")
                    }
                }
            }
        }
        if (page.servers.isEmpty()) {
            item(key = "nothing") { Muted("No MCP servers are kept on this machine.") }
        }
        for (row in page.servers) {
            item(key = "server-${row.id}") {
                McpRow(
                    row = row,
                    page = page,
                    probe = state.probes[row.id],
                    probing = state.probing == row.id,
                    canChange = state.mayChange(source),
                    canReview = state.mayReview(source, row),
                    canCheck = state.mayCheck(source, row),
                    onSwitch = { enabled ->
                        scope.launch { mcpDestination(controller.switch(source, row, enabled), SettingsRoute.Mcp)?.let(onNavigate) }
                    },
                    onReview = {
                        scope.launch { mcpDestination(controller.reviewWaiting(source, row), SettingsRoute.Mcp)?.let(onNavigate) }
                    },
                    onCheck = { controller.probe(source, row) },
                    onEdit = { if (controller.openEdit(source, row)) onNavigate(SettingsRoute.McpForm(McpFrom.List)) },
                    onDelete = { deleting = row.id },
                )
                if (source != null && row.transport is McpTransportView.Remote) {
                    RemoteAuth(controller, source, row.id, state.probes[row.id])
                }
            }
        }
    }
    val doomed = deleting?.let { state.row(it) }
    if (doomed != null) {
        ManageConfirmDialog(
            title = "Delete ${doomed.name}?",
            text = "It is removed from the servers this machine gives its agents. Sessions started afterwards do not get it.",
            confirmLabel = "Delete",
            onConfirm = {
                deleting = null
                scope.launch { mcpDestination(controller.delete(source, doomed), SettingsRoute.Mcp)?.let(onNavigate) }
            },
            onDismiss = { deleting = null },
        )
    }
}

@Composable
private fun McpRow(
    row: McpServerRow,
    page: McpListPage,
    probe: McpProbeResult?,
    probing: Boolean,
    canChange: Boolean,
    canReview: Boolean,
    canCheck: Boolean,
    onSwitch: (Boolean) -> Unit,
    onReview: () -> Unit,
    onCheck: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    McpCard {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(row.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        row.standingLabel,
                        style = MaterialTheme.typography.labelMedium,
                        color = if (row.standing == McpStanding.WAITING) colors.error else colors.onSurfaceVariant,
                    )
                }
                Switch(checked = row.enabled, onCheckedChange = onSwitch, enabled = canChange)
            }
            Mono(row.summary)
            Muted(row.originLabel)
            Muted("Given to: " + mcpAgentsLine(row, page))
            if (row.botsOnly) Muted("Selected bots only")
            for (entry in row.transport.entries()) Muted(mcpEntryLine(entry))
            if (row.secretsMissing.isNotEmpty()) {
                Text(
                    "Secrets not set: " + row.secretsMissing.joinToString(", "),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.error,
                )
            }
            if (probing) LinearProgressIndicator(Modifier.fillMaxWidth())
            probe?.let {
                Text(
                    it.text,
                    style = MaterialTheme.typography.bodySmall,
                    color = when (it.tone) {
                        McpTone.GOOD -> colors.primary
                        McpTone.WARN -> colors.tertiary
                        McpTone.BAD -> colors.error
                    },
                )
            }
            HorizontalDivider()
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                if (row.standing == McpStanding.WAITING) {
                    OutlinedButton(onClick = onReview, enabled = canReview) { Text("Review") }
                }
                if (row.canCheck) TextButton(onClick = onCheck, enabled = canCheck) { Text("Check") }
                TextButton(onClick = onEdit, enabled = canChange) { Text("Edit") }
                TextButton(onClick = onDelete, enabled = canChange) { Text("Delete") }
            }
        }
    }
}

private fun McpTransportView.entries() = when (this) {
    is McpTransportView.Remote -> headers
    is McpTransportView.Stdio -> env
}

// ------------------------------------------------------------------- the form

@Composable
private fun McpFormScreen(
    route: SettingsRoute.McpForm,
    state: McpState,
    source: SettingsSource?,
    unavailable: String?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scope = rememberCoroutineScope()
    val fields = checkNotNull(LocalTextFields.current)
    val draft = state.draft
    val page = state.page
    val editable = state.change == null
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { McpBanners(state, source, unavailable, controller) }
        if (draft == null) {
            item(key = "gone") {
                InfoCard(
                    "There is no form open. Go back to the list and open a server again.",
                    actionLabel = "Back",
                    onAction = { onNavigate(settingsBack(route) ?: SettingsRoute.Mcp) },
                )
            }
            return@LazyColumn
        }
        if (state.problems.isNotEmpty()) {
            item(key = "problems") {
                InfoCard(state.problems.flatMap { it.messages }.joinToString("\n"), isError = true)
            }
        }
        item(key = "name") {
            val nameField = rememberSyncedTextFieldState(
                key = "${draft.id}/name",
                text = draft.name,
                externalRevision = draft.externalRevision,
                onUserEdit = { text -> controller.editDraft { it.copy(name = text) } },
            )
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    state = nameField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Name") },
                    supportingText = { Text("Letters, digits, - and _") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    enabled = editable,
                )
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Switch(checked = draft.enabled, onCheckedChange = { on -> controller.editDraft { it.copy(enabled = on) } }, enabled = editable)
                    Text(if (draft.enabled) "On" else "Off", style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        item(key = "kind") {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(
                    selected = draft.kind == McpKind.Remote,
                    onClick = { fields.flush(); controller.editDraft { it.copy(kind = McpKind.Remote) } },
                    label = { Text("Remote address") },
                    enabled = editable,
                )
                FilterChip(
                    selected = draft.kind == McpKind.Stdio,
                    onClick = { fields.flush(); controller.editDraft { it.copy(kind = McpKind.Stdio) } },
                    label = { Text("Command") },
                    enabled = editable,
                )
            }
        }
        item(key = "target") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (draft.kind == McpKind.Remote) {
                    if (source != null && state.row(draft.id) != null) {
                        RemoteAuth(controller, source, draft.id, null)
                    } else Muted("Save the remote server to configure OAuth.")
                    val urlField = rememberSyncedTextFieldState(
                        key = "${draft.id}/url",
                        text = draft.url,
                        externalRevision = draft.externalRevision,
                        onUserEdit = { text -> controller.editDraft { it.copy(url = text) } },
                    )
                    OutlinedTextField(
                        state = urlField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Address (https://…)") },
                        lineLimits = TextFieldLineLimits.SingleLine,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                        enabled = editable,
                    )
                } else {
                    val commandField = rememberSyncedTextFieldState(
                        key = "${draft.id}/command",
                        text = draft.command,
                        externalRevision = draft.externalRevision,
                        onUserEdit = { text -> controller.editDraft { it.copy(command = text) } },
                    )
                    val argsField = rememberSyncedTextFieldState(
                        key = "${draft.id}/args",
                        text = draft.args,
                        externalRevision = draft.externalRevision,
                        onUserEdit = { text -> controller.editDraft { it.copy(args = text) } },
                    )
                    OutlinedTextField(
                        state = commandField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Command") },
                        lineLimits = TextFieldLineLimits.SingleLine,
                        enabled = editable,
                    )
                    OutlinedTextField(
                        state = argsField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Arguments, one to a line") },
                        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 2),
                        enabled = editable,
                    )
                }
            }
        }
        item(key = "entries-heading") {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                SectionHeading(if (draft.kind == McpKind.Remote) "Headers" else "Environment variables")
                Muted("A secret is typed here, kept only by the work machine, and never shown again. Leave it empty to keep the one it holds.")
            }
        }
        draft.entries.forEachIndexed { index, entry ->
            item(key = "entry-${draft.kind}-$index") {
                McpEntryEditor(
                    fieldScope = "${draft.id}/${draft.kind}/$index",
                    entry = entry,
                    externalRevision = draft.externalRevision,
                    enabled = editable,
                    onEdit = { edit -> controller.editDraft { it.editEntry(index, edit) } },
                    onRemove = { fields.flush(); controller.editDraft { it.removeEntry(index) } },
                )
            }
        }
        item(key = "add-entry") {
            OutlinedButton(onClick = { controller.editDraft { it.addEntry() } }, enabled = editable) {
                Text(if (draft.kind == McpKind.Remote) "Add a header" else "Add a variable")
            }
        }
        if (page?.scopesSupported == true) {
            item(key = "scope") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading("Scope")
                    Muted("Selected bots only keeps it from every other session; turn it on in a bot's editor.")
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((only, label) in listOf(false to "All sessions", true to "Selected bots only")) {
                            FilterChip(
                                selected = (draft.botsOnly == true) == only,
                                onClick = { controller.editDraft { it.copy(botsOnly = only) } },
                                label = { Text(label) },
                                enabled = editable,
                            )
                        }
                    }
                }
            }
        }
        if (page != null && page.agents.isNotEmpty()) {
            item(key = "agents") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading("Give it to")
                    Muted("Check none for every agent that takes servers.")
                    for (agent in page.agents) {
                        val given = agent.key in draft.agents
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(
                                value = given,
                                enabled = editable,
                                role = Role.Checkbox,
                                onValueChange = { on -> controller.editDraft { it.toggleAgent(agent.key, on) } },
                            ),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Checkbox(checked = given, onCheckedChange = null, enabled = editable)
                            Text(agent.label, Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
        }
        item(key = "save") {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Button(
                    onClick = {
                        fields.flush()
                        scope.launch { mcpDestination(controller.save(source), route)?.let(onNavigate) }
                    },
                    enabled = state.maySave(source),
                ) { Text(if (state.change != null) "Saving…" else "Save") }
                Muted("Before a new or changed server is turned on, the work machine asks you to confirm what it runs. $MCP_APPLIES_LATER")
            }
        }
    }
}

@Composable
private fun McpEntryEditor(
    fieldScope: String,
    entry: McpEntryDraft,
    externalRevision: Long,
    enabled: Boolean,
    onEdit: ((McpEntryDraft) -> McpEntryDraft) -> Unit,
    onRemove: () -> Unit,
) {
    val fields = checkNotNull(LocalTextFields.current)
    val nameField = rememberSyncedTextFieldState(
        key = "$fieldScope/name",
        text = entry.name,
        externalRevision = externalRevision,
        onUserEdit = { text -> onEdit { it.copy(name = text) } },
    )
    McpCard {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            OutlinedTextField(
                state = nameField.state,
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Name") },
                lineLimits = TextFieldLineLimits.SingleLine,
                enabled = enabled,
            )
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((how, label) in listOf(McpEntryHow.PLAIN to "Plain", McpEntryHow.SECRET to "Secret", McpEntryHow.INHERIT to "From environment")) {
                    FilterChip(
                        selected = entry.how == how,
                        onClick = { fields.flush(); onEdit { it.withHow(how) } },
                        label = { Text(label) },
                        enabled = enabled,
                    )
                }
            }
            when (entry.how) {
                McpEntryHow.PLAIN -> {
                    val valueField = rememberSyncedTextFieldState(
                        key = "$fieldScope/plain",
                        text = entry.value,
                        externalRevision = externalRevision,
                        onUserEdit = { text -> onEdit { it.copy(value = text) } },
                    )
                    OutlinedTextField(
                        state = valueField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Value") },
                        lineLimits = TextFieldLineLimits.SingleLine,
                        enabled = enabled,
                    )
                }
                McpEntryHow.SECRET -> {
                    val secretField = rememberSyncedTextFieldState(
                        key = "$fieldScope/secret",
                        text = entry.value,
                        externalRevision = externalRevision,
                        onUserEdit = { text -> onEdit { it.copy(value = text) } },
                    )
                    OutlinedSecureTextField(
                        state = secretField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Secret") },
                        supportingText = { Text(if (entry.secretSet) "Set · leave empty to keep it" else "Not set") },
                        textObfuscationMode = TextObfuscationMode.Hidden,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                        enabled = enabled,
                    )
                }
                McpEntryHow.INHERIT -> Muted("The value is taken from the work machine's environment by this name.")
            }
            TextButton(onClick = onRemove, enabled = enabled) { Text("Remove") }
        }
    }
}

// ----------------------------------------------------------------- the review

@Composable
private fun McpReviewScreen(
    route: SettingsRoute.McpReview,
    state: McpState,
    source: SettingsSource?,
    unavailable: String?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scope = rememberCoroutineScope()
    val review = state.review
    Column(modifier) {
        LazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "banners") { McpBanners(state, source, unavailable, controller) }
            if (review == null) {
                item(key = "gone") {
                    InfoCard(
                        "Nothing is waiting for your confirmation: the list was read again, the form was changed or the connection changed.",
                        actionLabel = "Back",
                        onAction = { onNavigate(settingsBack(route) ?: SettingsRoute.Mcp) },
                    )
                }
                return@LazyColumn
            }
            item(key = "question") { Text(review.confirmation.question, style = MaterialTheme.typography.titleMedium) }
            item(key = "intro") {
                Muted("This is what the work machine will start for your agents. Check it before you confirm.")
            }
            review.confirmation.reviews.forEach { shown ->
                item(key = "review-${shown.id}") { McpReviewCard(shown) }
            }
        }
        HorizontalDivider()
        Surface(color = MaterialTheme.colorScheme.surface, modifier = Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(
                    onClick = {
                        controller.cancelReview()
                        onNavigate(settingsBack(route) ?: SettingsRoute.Mcp)
                    },
                ) { Text("Cancel") }
                // The only call to confirm: it sends again what this screen shows, confirmed by this tap.
                Button(
                    onClick = { scope.launch { mcpDestination(controller.confirm(source), route)?.let(onNavigate) } },
                    enabled = state.mayConfirm(source),
                ) { Text(if (state.change != null) "Saving…" else "Confirm") }
            }
        }
    }
}

@Composable
private fun McpReviewCard(review: McpReviewView) {
    McpCard {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(review.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
            Muted(if (review.isNew) "New server" else "Changed server")
            Column {
                Text("Provided by", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(review.provider, style = MaterialTheme.typography.bodySmall)
            }
            Column {
                Text(review.targetLabel, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Mono(review.target)
            }
            if (review.entries.isNotEmpty()) {
                Text("Given to it", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                review.entries.forEach { Mono(it.line) }
            }
            review.secretsKept?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        }
    }
}

// ---------------------------------------------------------------- the registry

@Composable
private fun McpSearchScreen(
    state: McpState,
    source: SettingsSource?,
    unavailable: String?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val queryField = rememberSyncedTextFieldState(
        key = source,
        text = state.search.query,
        onUserEdit = controller::query,
    )
    val changed by remember(queryField, state.search.query) {
        derivedStateOf { queryField.text != state.search.query }
    }
    val search = if (changed) McpSearchState() else state.search
    val available = state.available(source)
    // Typing that stops at three or more characters asks; the explicit submit asks at once.
    LaunchedEffect(queryField, available) {
        if (!available) return@LaunchedEffect
        snapshotFlow { if (queryField.state.composition == null) queryField.text else null }.collectLatest { query ->
            if (query == null) return@collectLatest
            delay(600)
            if (queryField.state.composition == null && queryField.text == query) {
                queryField.flush(controller::query)
                controller.searchIfDue(source)
            }
        }
    }
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { McpBanners(state, source, unavailable, controller) }
        item(key = "search") {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(
                    state = queryField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Search the official registry") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    enabled = available,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    onKeyboardAction = {
                        queryField.flush(controller::query)
                        controller.search(source)
                    },
                )
                val short by remember(queryField) { derivedStateOf { queryField.text.trim().length < MCP_SEARCH_MIN } }
                if (short) Muted(search.hint ?: MCP_SEARCH_HINT)
                if (search.running) LinearProgressIndicator(Modifier.fillMaxWidth())
                search.error?.let { InfoCard(it, isError = true) }
                val found = search.candidates
                if (found != null && found.isEmpty() && !search.running) {
                    Muted("Nothing found for “${search.asked.orEmpty()}”.")
                }
            }
        }
        search.candidates.orEmpty().forEach { candidate ->
            item(key = "candidate-${candidate.name}-${candidate.version}") {
                McpCandidateCard(
                    candidate = candidate,
                    enabled = state.mayOpenForm(source),
                    onUse = { option ->
                        val template = option.template
                        if (template != null && controller.openTemplate(source, template)) {
                            onNavigate(SettingsRoute.McpForm(McpFrom.Search))
                        }
                    },
                )
            }
        }
        if (search.next != null) {
            item(key = "more") {
                OutlinedButton(onClick = { controller.more(source) }, enabled = state.mayMore(source)) {
                    Text(if (search.more) "Loading…" else "More")
                }
            }
        }
    }
}

@Composable
private fun McpCandidateCard(candidate: McpCandidateView, enabled: Boolean, onUse: (McpOptionView) -> Unit) {
    McpCard {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(candidate.title.ifBlank { candidate.name }, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
            Muted(candidate.name + if (candidate.version.isNotBlank()) " · ${candidate.version}" else "")
            if (candidate.description.isNotBlank()) Text(candidate.description, style = MaterialTheme.typography.bodySmall)
            candidate.repository?.let { Mono(it) }
            for (option in candidate.options) {
                HorizontalDivider()
                val usable = option.template != null
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            option.label,
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (usable) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Mono(option.target)
                        option.fieldsLine?.let { Muted(it) }
                        option.unsupported?.let { Muted(it) }
                    }
                    if (usable) OutlinedButton(onClick = { onUse(option) }, enabled = enabled) { Text("Add") }
                }
            }
        }
    }
}

// ----------------------------------------------------------------- other tools

@Composable
private fun McpFoundScreen(
    state: McpState,
    source: SettingsSource?,
    unavailable: String?,
    controller: McpController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scan = state.scan
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { McpBanners(state, source, unavailable, controller) }
        item(key = "scan") {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Muted("Looks in the other tools' files on the work machine for the servers they have. Nothing is read until you scan, and nothing in those files is written.")
                Button(onClick = { controller.scan(source) }, enabled = state.mayScan(source)) {
                    Text(if (scan.running) "Scanning…" else "Scan")
                }
                if (scan.running) LinearProgressIndicator(Modifier.fillMaxWidth())
                scan.error?.let { InfoCard(it, isError = true) }
                scan.truncatedNote?.let { InfoCard(it) }
            }
        }
        val groups = scan.groups
        if (groups != null && groups.isEmpty()) {
            item(key = "none") { Muted("No other tool's servers were found.") }
        }
        groups.orEmpty().forEachIndexed { index, group ->
            item(key = "group-$index") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading(group.label)
                    Muted(group.path)
                    group.problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
                }
            }
            group.servers.forEachIndexed { at, server ->
                item(key = "found-$index-$at") {
                    McpFoundCard(server, enabled = state.mayOpenForm(source)) {
                        if (controller.openTemplate(source, server.template)) onNavigate(SettingsRoute.McpForm(McpFrom.Found))
                    }
                }
            }
        }
    }
}

@Composable
private fun McpFoundCard(server: McpFoundServer, enabled: Boolean, onUse: () -> Unit) {
    McpCard {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(server.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                Mono(server.target)
                if (server.entryNames.isNotEmpty()) Muted("Has: " + server.entryNames.joinToString(", "))
                server.enabledNote?.let { Muted(it) }
                if (server.kept) Muted("A server of this name is kept here already.")
            }
            OutlinedButton(onClick = onUse, enabled = enabled) { Text("Use") }
        }
    }
}
