package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ProjectDetail
import io.github.aikawa9376.tsumugi.core.ProjectResource
import io.github.aikawa9376.tsumugi.core.ProjectSection
import io.github.aikawa9376.tsumugi.core.ProjectStatus
import io.github.aikawa9376.tsumugi.core.ReportEntry
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.TerminalEntry

internal fun projectTerminals(rows: List<TerminalEntry>, project: String, supported: Boolean) =
    if (supported) rows.filter { project in it.projectIds } else emptyList()

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ProjectDetailScreen(
    project: ProjectStatus,
    onSession: (String) -> Unit,
    onTask: (String) -> Unit,
    machine: String?,
    sessions: List<SessionEntry>,
    live: Boolean,
    onBot: (String) -> Unit,
    onReport: (ULong) -> Unit,
    canOpenBot: Boolean,
    secretSource: SecretSource?,
    secretActions: SecretActions,
    onEdit: (() -> Unit)?,
    onClose: () -> Unit,
) {
    val detail = project.detail
    val console = LocalSessionConsole.current
    val terminals = remember(console?.terminals, console?.terminalSupported, project.id) {
        projectTerminals(console?.terminals.orEmpty(), project.id, console?.terminalSupported == true)
    }
    var selected by remember(machine, project.id) { mutableStateOf<TerminalEntry?>(null) }
    var resource by remember(machine, project.id) { mutableStateOf<ProjectResource?>(null) }
    val byId = remember(sessions) { sessions.associateBy { it.session } }
    var expanded by rememberSaveable(project.id) { mutableStateOf(listOf("Sessions", "Tasks")) }
    val toggle: (String) -> Unit = { name ->
        expanded = if (name in expanded) expanded - name else expanded + name
    }
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            val secrets = secretSource?.let { rememberProjectSecrets(it, secretActions) }
            Column(Modifier.safeDrawingPadding()) {
                TopAppBar(
                    windowInsets = WindowInsets(0, 0, 0, 0),
                    navigationIcon = {
                        IconButton(onClick = onClose) { WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back") }
                    },
                    title = { Text(project.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    actions = { TextButton(enabled = onEdit != null, onClick = { onEdit?.invoke() }) { Text("Edit") } },
                )
                LazyColumn(
                    contentPadding = PaddingValues(horizontal = TsumugiSpacing.xl, vertical = TsumugiSpacing.lg),
                    verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
                ) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            StatusBadge(detail.status, if (project.archived) StatusTone.Idle else StatusTone.Done)
                            if (detail.description.isNotBlank()) Text(detail.description, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    section("Sessions", Kind.Session, detail.sessions, expanded, toggle, onSession) { id ->
                        SessionMark(machine, byId[id], BOT_ICON_LIST_DP)
                    }
                    section("Tasks", Kind.Issue, detail.tasks, expanded, toggle, onTask) { KindTile(Kind.Issue, BOT_ICON_LIST_DP.dp) }
                    if (terminals.isNotEmpty()) {
                        val name = "Terminals"
                        val summary = "${terminals.count { it.running }} running · ${terminals.size} total"
                        heading(name, summary.takeIf { name !in expanded }, name in expanded, toggle) {
                            WorkspaceIcon(R.drawable.ic_terminal_2, Modifier.size(18.dp), tint = LocalKindColors.current.port)
                        }
                        if (name in expanded) items(terminals, key = { "$name/${it.id}" }) { row ->
                            TerminalRow(row, enabled = console?.live == true, showProject = false) { selected = row }
                        }
                    }
                    reports(detail.reports, expanded, toggle, onReport) { report ->
                        ReportMark(machine, report.writer(listOf(project), null), BOT_ICON_LIST_DP)
                    }
                    if (showsRepositories(detail)) {
                        section("Repositories", Kind.Repo, detail.repositories, expanded, toggle) {
                            KindTile(Kind.Repo, BOT_ICON_LIST_DP.dp)
                        }
                    }
                    section("Bots", Kind.Bot, detail.bots, expanded, toggle, onBot.takeIf { canOpenBot }) { id ->
                        BotMark(machine, id, BOT_ICON_LIST_DP)
                    }
                    resources(detail.resources, expanded, toggle) { resource = it }
                    if (secrets != null) projectSecrets(secrets, expanded, toggle)
                }
            }
        }
    }
    selected?.let { TerminalDialog(it) { selected = null } }
    resource?.let { OpenResource(it, live) { resource = null } }
}

/** A project that has no repository, as a personal assistant's, has no section saying so. */
internal fun showsRepositories(detail: ProjectDetail): Boolean = detail.repositories.rows.isNotEmpty()

private fun LazyListScope.section(
    name: String,
    kind: Kind,
    section: ProjectSection,
    expanded: List<String>,
    toggle: (String) -> Unit,
    open: ((String) -> Unit)? = null,
    leading: @Composable (String) -> Unit,
) {
    heading(name, section.summary.takeIf { name !in expanded || section.rows.isEmpty() }, name in expanded, toggle) {
        KindIcon(kind, 18.dp)
    }
    if (name in expanded) items(section.rows, key = { "$name/${it.id}" }) { row ->
        val action = if (open == null) Modifier else Modifier.clickable { open(row.id) }
        Row(
            Modifier.fillMaxWidth().then(action).padding(vertical = TsumugiSpacing.md),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            leading(row.id)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(row.title, style = MaterialTheme.typography.titleSmall)
                if (name == "Sessions" || name == "Tasks") {
                    StatusBadge(row.detail, row.tone.toStatusTone())
                } else if (row.detail.isNotEmpty() && row.tone != MobileStatusTone.IDLE) {
                    // A bot that is merely in a chat is not at work, so its dot stays still.
                    StatusWords(row.detail, row.tone.toStatusTone(), maxLines = Int.MAX_VALUE, pulse = false)
                } else if (row.detail.isNotEmpty()) {
                    Text(row.detail, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

/** What the project's scheduled runs reported; nothing at all for a project without reports. */
private fun LazyListScope.reports(
    reports: List<ReportEntry>,
    expanded: List<String>,
    toggle: (String) -> Unit,
    open: (ULong) -> Unit,
    leading: @Composable (ReportEntry) -> Unit,
) {
    val name = "Reports"
    val summary = reportsSummary(reports, ::catchUpTime) ?: return
    heading(name, summary.takeIf { name !in expanded }, name in expanded, toggle) {
        WorkspaceIcon(R.drawable.ic_file, Modifier.size(18.dp), tint = LocalKindColors.current.bot)
    }
    if (name in expanded) items(reports, key = { "$name/${it.id}" }) { report ->
        Row(
            Modifier.fillMaxWidth().clickable { open(report.id) }.padding(vertical = TsumugiSpacing.md),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            leading(report)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(report.title, style = MaterialTheme.typography.titleSmall)
                ReportLine(report.unread, report.said(::catchUpTime))
            }
        }
    }
}

/** The row that folds and unfolds the section `name`, saying `summary` under it. */
internal fun LazyListScope.heading(
    name: String,
    summary: String?,
    shown: Boolean,
    toggle: (String) -> Unit,
    icon: @Composable () -> Unit,
) {
    item(key = name) {
        HorizontalDivider(Modifier.padding(top = 8.dp))
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { toggle(name) }
                .semantics { stateDescription = if (shown) "Expanded" else "Collapsed" }
                .padding(vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            icon()
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(name, style = MaterialTheme.typography.titleMedium)
                if (summary != null) {
                    Text(
                        summary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            WorkspaceIcon(
                R.drawable.ic_chevron_down, Modifier.size(18.dp).rotate(if (shown) 180f else 0f),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
