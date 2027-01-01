package io.github.aikawa9376.tsumugi.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssuePriority

/** What the issues list asks of the selection: to change it, and what to do with the issues it holds. */
internal class IssueBulk(
    val selection: IssueSelection,
    /** The selection after `update`, applied to the latest one. */
    val change: ((IssueSelection) -> IssueSelection) -> Unit,
    val askBot: (BotRequest) -> Unit,
    val copy: (List<IssueEntry>) -> Unit,
    val confirm: (BulkAction, List<IssueEntry>) -> Unit,
    /** What was said of the last copy; gone with the next change of the selection. */
    val notice: String?,
)

internal val SelectionSaver = Saver<IssueSelection, ArrayList<String>>(
    save = { ArrayList(it.toSaved()) },
    restore = { IssueSelection.fromSaved(it) },
)

internal fun copyToClipboard(context: Context, text: String, label: String = "Issue numbers") {
    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    clipboard.setPrimaryClip(ClipData.newPlainText(label, text))
}

/** The top of the list while selecting. */
@Composable
internal fun SelectionBar(selection: IssueSelection, groups: List<IssueGroup>, bulk: IssueBulk) {
    val total = groups.firstOrNull { it.ref() == selection.group }?.issues?.size ?: 0
    Row(
        Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 8.dp, bottom = 4.dp)
            .heightIn(min = TsumugiSpacing.touchTarget),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { bulk.change { it.cancelled() } }) {
            WorkspaceIcon(R.drawable.ic_x, description = "Stop selecting")
        }
        Text(
            "${selection.count} selected", Modifier.weight(1f).semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
        )
        TextButton(
            onClick = { bulk.change { it.selectAll(groups) } },
            enabled = selection.group != null && selection.count < total,
        ) { Text("Select all") }
    }
}

internal fun actionWidths(natural: List<Int>, available: Int): List<Int> {
    val extra = (available - natural.sum()).coerceAtLeast(0)
    return natural.mapIndexed { index, width ->
        width + extra / natural.size + if (index < extra % natural.size) 1 else 0
    }
}

@Composable
private fun ActionStrip(content: @Composable () -> Unit) {
    val scroll = rememberScrollState()
    val surface = MaterialTheme.colorScheme.surface
    Layout(
        content = content,
        modifier = Modifier.fillMaxWidth().drawWithContent {
            drawContent()
            val fade = 16.dp.toPx()
            val rtl = layoutDirection == LayoutDirection.Rtl
            val clear = surface.copy(alpha = 0f)
            if (if (rtl) scroll.canScrollForward else scroll.canScrollBackward) {
                drawRect(Brush.horizontalGradient(listOf(surface, clear), 0f, fade), size = Size(fade, size.height))
            }
            if (if (rtl) scroll.canScrollBackward else scroll.canScrollForward) {
                val start = size.width - fade
                drawRect(
                    Brush.horizontalGradient(listOf(clear, surface), start, size.width),
                    topLeft = Offset(start, 0f), size = Size(fade, size.height),
                )
            }
        }.horizontalScroll(scroll),
    ) { buttons, constraints ->
        val gap = TsumugiSpacing.md.roundToPx()
        val target = TsumugiSpacing.touchTarget.roundToPx()
        val natural = buttons.map { maxOf(target, it.maxIntrinsicWidth(Constraints.Infinity)) }
        val gaps = gap * (buttons.size - 1)
        val widths = actionWidths(natural, constraints.minWidth - gaps)
        val places = buttons.mapIndexed { index, button ->
            button.measure(Constraints.fixedWidth(widths[index]))
        }
        val height = places.maxOf { it.height }
        layout(widths.sum() + gaps, height) {
            var x = 0
            for (place in places) {
                place.placeRelative(x, (height - place.height) / 2)
                x += place.width + gap
            }
        }
    }
}

/** What can be done to the selected issues, at the foot of the list. */
@Composable
internal fun SelectionActions(selection: IssueSelection, groups: List<IssueGroup>, live: Boolean, bulk: IssueBulk) {
    val issues = selection.issues(groups)
    val group = groups.firstOrNull { it.ref() == selection.group }
    var more by remember { mutableStateOf(false) }
    var priorities by remember { mutableStateOf(false) }
    Surface(tonalElevation = 3.dp) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 12.dp, vertical = 4.dp)) {
            val note = bulk.notice ?: "Reconnect to ask a bot or change issues.".takeUnless { live }
            note?.let {
                Text(
                    it, Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            ActionStrip {
                Button(
                    onClick = {
                        if (group != null) {
                            bulk.askBot(
                                BotRequest(
                                    group, askBotAboutText(issues), several = true,
                                    opened = { bulk.change { it.cancelled() } },
                                ),
                            )
                        }
                    },
                    enabled = live && group != null && issues.isNotEmpty(),
                    modifier = Modifier.heightIn(min = TsumugiSpacing.touchTarget),
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                ) { Text("Ask a bot", maxLines = 1, softWrap = false) }
                OutlinedButton(
                    onClick = { bulk.copy(issues) },
                    enabled = issues.isNotEmpty(),
                    modifier = Modifier.heightIn(min = TsumugiSpacing.touchTarget),
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                ) { Text("Copy numbers", maxLines = 1, softWrap = false) }
                Box {
                    OutlinedButton(
                        onClick = {
                            priorities = false
                            more = true
                        },
                        enabled = live && issues.isNotEmpty(),
                        modifier = Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.touchTarget),
                        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                    ) { Text("More", maxLines = 1) }
                    DropdownMenu(expanded = more, onDismissRequest = { more = false }) {
                        if (!priorities) {
                            DropdownMenuItem(text = { Text("Hide") }, onClick = {
                                more = false
                                bulk.confirm(BulkAction.Hide, issues)
                            })
                            DropdownMenuItem(text = { Text("Change priority…") }, onClick = { priorities = true })
                            DropdownMenuItem(text = { Text("Mark done") }, onClick = {
                                more = false
                                bulk.confirm(BulkAction.Done, issues)
                            })
                            DropdownMenuItem(text = { Text("Close") }, onClick = {
                                more = false
                                bulk.confirm(BulkAction.Close, issues)
                            })
                        } else {
                            for (priority in listOf(IssuePriority.HIGH, IssuePriority.NORMAL, IssuePriority.LOW)) {
                                DropdownMenuItem(
                                    text = { Text(priority.word().replaceFirstChar { it.uppercase() }) },
                                    onClick = {
                                        more = false
                                        bulk.confirm(BulkAction.Priority(priority), issues)
                                    },
                                )
                            }
                            HorizontalDivider()
                            DropdownMenuItem(text = { Text("Back") }, onClick = { priorities = false })
                        }
                    }
                }
            }
        }
    }
}

/** Where a batch of changes stands for the user: to confirm, at work, or reported. */
internal sealed interface BulkDialog {
    data class Confirm(val action: BulkAction, val targets: List<BulkTarget>) : BulkDialog
    data class Running(val action: BulkAction, val targets: List<BulkTarget>, val done: Int) : BulkDialog
    data class Results(val action: BulkAction, val reports: List<BulkReport>) : BulkDialog
}

private fun issueCount(count: Int): String = if (count == 1) "1 issue" else "$count issues"

private fun BulkAction.question(count: Int): String = when (this) {
    BulkAction.Hide -> "Hide ${issueCount(count)}?"
    is BulkAction.Priority -> "Set ${issueCount(count)} to ${priority.word()} priority?"
    BulkAction.Done -> "Mark ${issueCount(count)} done?"
    BulkAction.Close -> "Close ${issueCount(count)}?"
}

@Composable
internal fun BulkDialogs(
    dialog: BulkDialog,
    board: Board?,
    live: Boolean,
    rules: IssueRules,
    onConfirm: (BulkAction, List<BulkTarget>) -> Unit,
    onRetry: (BulkAction, List<BulkTarget>) -> Unit,
    onDismiss: () -> Unit,
) {
    when (dialog) {
        is BulkDialog.Confirm -> {
            // Read from the live board each time, so what changed since the choice shows here.
            val byId = remember(board) { board?.groups.orEmpty().flatMap { it.issues }.associateBy { it.id } }
            val plan = bulkPlan(dialog.action, dialog.targets, byId::get, rules)
            val eligible = plan.filter { it.skip == null }
            val skipped = plan.filter { it.skip != null }
            AlertDialog(
                onDismissRequest = onDismiss,
                title = { Text(dialog.action.question(dialog.targets.size), Modifier.semantics { heading() }) },
                text = {
                    Column(
                        Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState()),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(dialog.action.explanation(), style = MaterialTheme.typography.bodyMedium)
                        if (eligible.isNotEmpty()) {
                            Text("Will change ${eligible.size}:", style = MaterialTheme.typography.titleSmall)
                            for (row in eligible) Text("${row.target.label}  ${row.target.title}", maxLines = 2, overflow = TextOverflow.Ellipsis)
                        } else {
                            Text("None of them can be changed this way.", style = MaterialTheme.typography.titleSmall)
                        }
                        if (skipped.isNotEmpty()) {
                            Text("Skipped ${skipped.size}:", style = MaterialTheme.typography.titleSmall)
                            for (row in skipped) {
                                Text(
                                    "${row.target.label}: ${row.skip}",
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        if (!live) {
                            Text("Reconnect to do this.", color = MaterialTheme.colorScheme.error)
                        }
                    }
                },
                confirmButton = {
                    TextButton(
                        onClick = { onConfirm(dialog.action, dialog.targets) },
                        enabled = live && eligible.isNotEmpty(),
                    ) { Text("${dialog.action.title()} ${eligible.size}") }
                },
                dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
            )
        }
        is BulkDialog.Running -> AlertDialog(
            onDismissRequest = {},
            title = { Text(dialog.action.title(), Modifier.semantics { heading() }) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("${dialog.done} of ${dialog.targets.size} dealt with. Keep the app open.")
                    LinearProgressIndicator(
                        progress = { if (dialog.targets.isEmpty()) 1f else dialog.done.toFloat() / dialog.targets.size },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            },
            confirmButton = {},
        )
        is BulkDialog.Results -> {
            val retry = dialog.reports.retryable()
            AlertDialog(
                onDismissRequest = onDismiss,
                title = { Text(bulkSummary(dialog.reports).ifEmpty { "Nothing to do" }, Modifier.semantics { heading() }) },
                text = {
                    Column(
                        Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState()),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        for (report in dialog.reports) {
                            val color = when (report.result) {
                                BulkResult.Succeeded -> MaterialTheme.colorScheme.onSurface
                                is BulkResult.Failed -> MaterialTheme.colorScheme.error
                                is BulkResult.Unknown -> MaterialTheme.colorScheme.tertiary
                                is BulkResult.Skipped -> MaterialTheme.colorScheme.onSurfaceVariant
                            }
                            Text(bulkLine(report), color = color)
                        }
                        if (dialog.reports.any { it.result is BulkResult.Unknown }) {
                            Text(
                                "An issue that may have been changed is not asked again. Check it on the list.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        if (dialog.reports.any { it.result == BulkResult.Succeeded }) {
                            Text(
                                "Changed issues are no longer selected.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                },
                confirmButton = { TextButton(onClick = onDismiss) { Text("Close") } },
                dismissButton = if (retry.isEmpty()) null else {
                    { TextButton(onClick = { onRetry(dialog.action, retry) }) { Text("Retry failed (${retry.size})") } }
                },
            )
        }
    }
}
