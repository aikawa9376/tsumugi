package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.collectLatest
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueLink
import io.github.aikawa9376.tsumugi.core.predecessorCandidates
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** The Board crosses the FFI with every search, so typing waits this long before it asks. */
private const val SEARCH_DEBOUNCE_MS = 200L

/** What the details of one issue need to show its tree and to edit what it follows. */
internal class DependencyView(
    val board: Board?,
    val lookup: (String) -> IssueEntry?,
    val connected: Boolean,
    /** The edit begun for this issue, kept while the sheet is closed or another issue is looked at. */
    val edit: PredecessorEdit?,
    val onEdit: (((PredecessorEdit?) -> PredecessorEdit?)) -> Unit,
    val onSave: () -> Unit,
    val onOpen: (String) -> Unit,
)

/** The tree of the issues an issue follows and the issues that follow it, and the way into editing what it follows. */
@Composable
internal fun Dependencies(issue: IssueEntry, view: DependencyView, rules: PredecessorRules = PredecessorRules.native) {
    val canEdit = view.board?.canEditPredecessors == true
    val edit = view.edit?.takeIf { canEdit }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        HorizontalDivider()
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Dependencies", Modifier.weight(1f).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
            )
            if (canEdit && edit == null) {
                OutlinedButton(
                    onClick = { view.onEdit { PredecessorEdit.begin(issue, rules) } },
                    enabled = view.connected,
                ) { Text("Edit") }
            }
        }
        if (!canEdit) {
            Text(
                "The work machine needs an update to edit what an issue follows.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (edit != null) PredecessorEditor(issue, view, edit, rules)
        for (side in Side.entries) DependencyTree(issue, side, view, navigate = edit == null)
    }
}

@Composable
private fun DependencyTree(issue: IssueEntry, side: Side, view: DependencyView, navigate: Boolean) {
    val rows = dependencyRows(view.lookup, issue, side, listOf(issue.id))
    val (title, none) = when (side) {
        Side.Before -> "Follows" to "It follows no issue."
        Side.After -> "Followed by" to "No issue follows it."
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            if (rows.isEmpty()) title else "$title (${rows.size})",
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (rows.isEmpty()) {
            Text(none, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        for (row in rows) {
            key(row.link.id) { DependencyLine(row, side, listOf(issue.id), view, navigate) }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DependencyLine(row: DependencyRow, side: Side, path: List<String>, view: DependencyView, navigate: Boolean) {
    var open by remember { mutableStateOf(false) }
    val link = row.link
    val reachable = navigate && view.lookup(link.id) != null
    Column {
        Row(verticalAlignment = Alignment.Top) {
            if (row.expandable) {
                IconButton(onClick = { open = !open }, modifier = Modifier.size(40.dp)) {
                    WorkspaceIcon(
                        if (open) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right,
                        Modifier.size(20.dp),
                        description = if (open) "Hide what hangs from it" else "Show what hangs from it",
                    )
                }
            } else {
                Box(Modifier.size(40.dp))
            }
            Column(
                Modifier.weight(1f).then(
                    if (reachable) {
                        Modifier.clickable(onClickLabel = "Open the details of this issue", role = Role.Button) {
                            view.onOpen(link.id)
                        }
                    } else Modifier,
                ).padding(vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                    Text(
                        if (link.number > 0uL) "#${link.number}" else "–",
                        style = MaterialTheme.typography.titleSmall, fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        link.title, Modifier.weight(1f),
                        style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                }
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    val (badge, tone) = linkBadge(link, view.lookup)
                    StatusBadge(badge, tone)
                    if (link.blocking) {
                        Text(
                            blockingLabel(side),
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.tertiary,
                        )
                    }
                    if (row.repeated) {
                        Text(
                            "shown above",
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
        if (open && row.expandable) {
            val below = path + link.id
            Column(Modifier.padding(start = 16.dp)) {
                val next = view.lookup(link.id)
                if (next != null) {
                    for (child in dependencyRows(view.lookup, next, side, below)) {
                        key(child.link.id) { DependencyLine(child, side, below, view, navigate) }
                    }
                }
            }
        }
    }
}

/** The edit of the issues `issue` directly follows: the draft as a list, a picker for more, and what saving changes before it is asked. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PredecessorEditor(issue: IssueEntry, view: DependencyView, edit: PredecessorEdit, rules: PredecessorRules) {
    val search = remember { TextFieldState() }
    var settled by remember { mutableStateOf("") }
    var found by remember { mutableStateOf(emptyList<IssueLink>()) }
    val board = view.board
    LaunchedEffect(search) {
        snapshotFlow { search.text.toString() }.collectLatest { query ->
            if (query.isNotBlank()) delay(SEARCH_DEBOUNCE_MS)
            settled = query
        }
    }
    LaunchedEffect(board, settled, issue.id) {
        found = if (board == null) emptyList() else withContext(Dispatchers.Default) {
            predecessorCandidates(board, issue.id, settled)
        }
    }
    val changes = edit.changes(rules)
    val stale = edit.stale(issue)
    val busy = edit.saving
    val name = { id: String ->
        view.lookup(id)?.let { issueName(it.number, it.title) }
            ?: found.firstOrNull { it.id == id }?.named()
            ?: "an issue that is gone"
    }
    Surface(
        shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "Saving does not start work. A queued issue may start once what it waits for is done or closed.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (stale) {
                Text(
                    "What this issue follows has changed since you began editing.",
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error,
                )
                OutlinedButton(
                    onClick = { view.onEdit { it?.reloaded(issue, rules) } },
                    enabled = !busy,
                ) { Text("Load the latest") }
            }
            edit.note?.let {
                Text(
                    predecessorNote(it), style = MaterialTheme.typography.bodySmall,
                    color = if (it is PredecessorNote.Unknown) MaterialTheme.colorScheme.tertiary
                    else MaterialTheme.colorScheme.error,
                )
            }
            if (!view.connected) {
                Text(
                    "Reconnect to save it.", style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (edit.confirming) {
                Text("Saving will:", style = MaterialTheme.typography.labelLarge)
                for (line in predecessorSummary(changes, name)) {
                    Text(line, style = MaterialTheme.typography.bodyMedium)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = { view.onEdit { it?.back() } }, enabled = !busy) { Text("Back") }
                    Box(Modifier.weight(1f))
                    Button(
                        onClick = view.onSave,
                        enabled = edit.canSave(issue, view.connected, rules),
                    ) { Text(if (busy) "Saving…" else "Save") }
                }
            } else {
                Text("Follows", style = MaterialTheme.typography.labelLarge)
                if (edit.draft.current.isEmpty()) {
                    Text(
                        "It follows no issue.", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                for (id in edit.draft.current) {
                    key(id) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                name(id), Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                            )
                            IconButton(
                                onClick = { view.onEdit { it?.removed(id, rules) } },
                                enabled = !busy, modifier = Modifier.size(40.dp),
                            ) {
                                WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Stop following ${name(id)}")
                            }
                        }
                    }
                }
                OutlinedTextField(
                    state = search,
                    label = { Text("Add an issue by number or title") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                )
                val offer = offered(found, edit.draft.current)
                if (offer.shown.isEmpty()) {
                    Text(
                        "No issue to add.", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                for (link in offer.shown) {
                    key(link.id) {
                        Row(
                            Modifier.fillMaxWidth().clickable(
                                enabled = !busy, onClickLabel = "Follow this issue", role = Role.Button,
                            ) { view.onEdit { it?.added(link.id, rules) } }.padding(vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                if (link.number > 0uL) "#${link.number}" else "–",
                                style = MaterialTheme.typography.titleSmall, fontFamily = FontFamily.Monospace,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Text(
                                link.title, Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                            )
                            val (badge, tone) = linkBadge(link, view.lookup)
                            StatusBadge(badge, tone)
                        }
                    }
                }
                if (offer.more > 0) {
                    Text(
                        "${offer.more} more; search to narrow them.", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    // "Clear all" empties the list, which frees the issue; "Undo edits" gives the edits up.
                    OutlinedButton(
                        onClick = { view.onEdit { it?.cleared(rules) } },
                        enabled = !busy && edit.draft.current.isNotEmpty(),
                    ) { Text("Clear all") }
                    OutlinedButton(
                        onClick = { view.onEdit { it?.reverted(rules) } },
                        enabled = !busy && (changes.changed || edit.note != null),
                    ) { Text("Undo edits") }
                    TextButton(onClick = { view.onEdit { null } }, enabled = !busy) { Text("Cancel") }
                    Button(
                        onClick = { view.onEdit { it?.reviewed(rules) } },
                        enabled = !busy && !stale && changes.changed,
                    ) { Text("Review") }
                }
            }
        }
    }
}
