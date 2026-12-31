package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.SubagentEntry
import io.github.aikawa9376.tsumugi.core.SubagentStep

internal val SubagentEntry.running get() = standing == "running"

internal fun runningSubagents(agents: List<SubagentEntry>) = agents.count { it.running }

internal fun orderedSubagents(agents: List<SubagentEntry>) = agents.sortedByDescending { it.running }

internal fun subagentLabel(kind: String?) = if (kind.isNullOrBlank()) "Subagent" else "Subagent · $kind"

private fun SubagentStep.line() = listOfNotNull(tool, text.takeIf { it.isNotEmpty() }).joinToString(" ")

internal fun subagentPreview(agent: SubagentEntry): String? =
    agent.report?.takeIf(String::isNotBlank) ?: agent.steps.firstOrNull()?.line()?.takeIf(String::isNotBlank)

@Composable
private fun SubagentHeader(agent: SubagentEntry, now: Long) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(subagentLabel(agent.kind), Modifier.weight(1f), style = MaterialTheme.typography.labelMedium)
        elapsedText(agent.startedMs, agent.endedMs, now)?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
        StatusBadge(agent.word, agent.tone.toStatusTone())
    }
    Text(agent.title, style = MaterialTheme.typography.titleMedium)
}

@Composable
internal fun SubagentCard(agent: SubagentEntry, now: Long, onOpen: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val palette = LocalStatusColors.current.of(agent.tone.toStatusTone())
    Surface(
        onClick = onOpen,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.surfaceContainerLow,
        border = BorderStroke(1.dp, if (agent.tone.toStatusTone() == StatusTone.Error) {
            palette.content.copy(alpha = 0.6f)
        } else colors.outlineVariant),
    ) {
        Column(Modifier.padding(TsumugiSpacing.lg), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
            SubagentHeader(agent, now)
            subagentPreview(agent)?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SubagentSheet(agent: SubagentEntry, now: Long, onClose: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        SelectionContainer {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SubagentHeader(agent, now)
                agent.startedAs?.let { SubagentSection("Started as", it) }
                SubagentSection("Prompt", agent.prompt)
                agent.report?.let { SubagentSection("Report", it) }
                if (agent.steps.isNotEmpty()) {
                    Text("Steps", style = MaterialTheme.typography.titleSmall)
                    agent.steps.forEach { Text(it.line(), style = MaterialTheme.typography.bodyMedium) }
                }
            }
        }
    }
}

@Composable
private fun SubagentSection(label: String, body: String) {
    Text(label, style = MaterialTheme.typography.titleSmall)
    Text(body, style = MaterialTheme.typography.bodyMedium)
}
