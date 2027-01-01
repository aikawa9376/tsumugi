package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.TerminalEntry
import io.github.aikawa9376.tsumugi.core.Standing

@Composable
internal fun MachineTerminalsButton(screen: Screen, modifier: Modifier) {
    var open by remember(screen.machine) { mutableStateOf(false) }
    val reason = terminalUnavailable(screen.standing == Standing.Live, screen.terminalSupported)
    FilledTonalButton(
        onClick = { open = true },
        modifier = modifier.semantics { if (reason != null) stateDescription = reason },
        enabled = reason == null,
        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 8.dp),
    ) {
        WorkspaceIcon(
            R.drawable.ic_terminal_2, Modifier.size(18.dp),
            tint = if (reason == null) LocalKindColors.current.port else LocalContentColor.current,
        )
        Text("Terminals", Modifier.padding(start = 4.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    if (open) TerminalSheet(screen.terminals, reason, true) { open = false }
}

@Composable
internal fun SessionTerminals(session: String) {
    val console = LocalSessionConsole.current ?: return
    val rows = console.terminals.filter { it.openerId == session }
    val running = rows.filter { it.running }
    var last by remember(console.machine, session) { mutableStateOf<List<TerminalEntry>>(emptyList()) }
    if (running.isNotEmpty()) SideEffect { last = running }
    val shown = running.ifEmpty { last.map { old -> rows.find { it.id == old.id } ?: old } }
    if (shown.isEmpty()) return
    val reason = terminalUnavailable(console.live, console.terminalSupported)
    var list by remember(console.machine, session) { mutableStateOf(false) }
    var selected by remember(console.machine, session) { mutableStateOf<TerminalEntry?>(null) }
    ConsoleLink(
        if (shown.size == 1) "Terminal" else "Terminals · ${running.size} running",
        shown.joinToString { if (it.running) it.name else "${it.name} · ${exitLabel(it.exit)}" },
        reason,
    ) {
        if (shown.size == 1) selected = shown.first() else list = true
    }
    if (list) TerminalSheet(rows, reason, false) { list = false }
    selected?.let { TerminalDialog(it) { selected = null } }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TerminalSheet(rows: List<TerminalEntry>, reason: String?, showOpener: Boolean, close: () -> Unit) {
    var selected by remember { mutableStateOf<TerminalEntry?>(null) }
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        LazyColumn(
            Modifier.fillMaxWidth().navigationBarsPadding(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            item { Text("Terminals", style = MaterialTheme.typography.titleLarge) }
            if (reason != null) item { Text(reason, style = MaterialTheme.typography.bodySmall) }
            if (rows.isEmpty()) item {
                WorkspaceEmpty(
                    R.drawable.ic_terminal_2, EmptyTerminals,
                    detail = "Shells and commands started on the work machine appear here.",
                )
            }
            terminalGroups(rows).forEach { (heading, entries) ->
                item { SectionHeading(heading) }
                items(entries, key = { it.id }) { row ->
                    TerminalRow(row, reason == null, showOpener = showOpener) { selected = row }
                }
            }
        }
    }
    selected?.let { TerminalDialog(it) { selected = null } }
}

@Composable
internal fun TerminalDialog(selected: TerminalEntry, close: () -> Unit) {
    val console = LocalSessionConsole.current ?: return
    val current = console.terminals.find { it.id == selected.id }
    ConsoleDialog((current ?: selected.copy(running = false)).target(), close)
}

private fun exitLabel(exit: Int?) = if (exit == null) "Exited" else "Exited ($exit)"

@Composable
internal fun TerminalStatus(running: Boolean, exit: Int?, modifier: Modifier = Modifier) {
    val tone = when {
        running -> StatusTone.Working
        exit == null || exit == 0 -> StatusTone.Idle
        else -> StatusTone.Error
    }
    StatusWords(if (running) "Running" else exitLabel(exit), tone, modifier, pulse = false)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TerminalRow(
    row: TerminalEntry,
    enabled: Boolean,
    showOpener: Boolean = true,
    showProject: Boolean = true,
    open: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val hue = LocalKindColors.current.port
    Surface(
        onClick = open, enabled = enabled, modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small, color = colors.surfaceContainer,
    ) {
        Row(Modifier.padding(12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            IconTile(
                R.drawable.ic_terminal_2, 32.dp,
                if (row.running) hue.copy(alpha = KIND_TINT) else colors.surfaceContainerHighest,
                if (row.running) hue else colors.onSurfaceVariant,
            )
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        row.name, style = MaterialTheme.typography.titleSmall, maxLines = 2,
                        color = if (row.running) colors.onSurface else colors.onSurfaceVariant,
                        overflow = TextOverflow.Ellipsis,
                    )
                    TerminalStatus(row.running, row.exit)
                }
                Row {
                    if (showProject) row.projectName?.let {
                        Text("$it · ", style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant,
                            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.fillMaxWidth(0.45f).wrapContentWidth(Alignment.Start))
                    }
                    Text(row.folder, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant,
                        maxLines = 1, overflow = TextOverflow.StartEllipsis)
                }
                if (showOpener && row.openedByAgent) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        KindIcon(Kind.Session, 14.dp)
                        Text(" Opened by ", style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant)
                        Text(row.openerName ?: "an agent", style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
        }
    }
}
