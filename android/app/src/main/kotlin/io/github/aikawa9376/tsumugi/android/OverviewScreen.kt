package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.NeedsYou
import io.github.aikawa9376.tsumugi.core.ProjectStatus

/** How the machine stands: its sessions, what waits on the user, and its projects' tasks. */
@Composable
internal fun OverviewScreen(screen: Screen, onOpenSession: (String) -> Unit, modifier: Modifier = Modifier) {
    val overview = screen.board?.overview
    Column(modifier.fillMaxSize()) {
        Text(
            "Overview", Modifier.padding(start = 16.dp, end = 16.dp, top = 18.dp, bottom = 8.dp).semantics { heading() },
            style = MaterialTheme.typography.headlineMedium,
        )
        if (overview == null) {
            Box(Modifier.fillMaxSize().padding(top = 24.dp), contentAlignment = Alignment.TopCenter) {
                WorkspaceEmpty(
                    R.drawable.ic_layout_dashboard, "Nothing received yet",
                    detail = "It appears once the machine has told of its work.",
                )
            }
            return@Column
        }
        LazyColumn(
            Modifier.fillMaxWidth().weight(1f),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "sessions") {
                Panel("Sessions") {
                    val rows = sessionRows(overview.sessions)
                    if (rows.isEmpty()) Quiet("No sessions on this machine.") else CountChips(rows)
                }
            }
            if (overview.needsYou.isNotEmpty()) {
                item(key = "needs-you") {
                    Panel("Waiting on you · ${overview.needsYou.size}") {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (need in overview.needsYou) NeedsYouRow(need) { onOpenSession(need.session) }
                        }
                    }
                }
            }
            for (project in overview.projects) {
                item(key = "project/${project.id}") { ProjectPanel(project) }
            }
            val issues = issueRows(overview.issues)
            if (issues.isNotEmpty()) {
                item(key = "issues") { Panel("Repository issues") { CountChips(issues) } }
            }
            if (overview.projects.isEmpty() && issues.isEmpty()) {
                item(key = "no-issues") { Panel("Issues and tasks") { Quiet("None yet.") } }
            }
        }
    }
}

@Composable
private fun Panel(title: String, content: @Composable () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(
                title, Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleSmall, color = colors.onSurfaceVariant,
            )
            content()
        }
    }
}

@Composable
private fun Quiet(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CountChips(rows: List<CountRow>) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (row in rows) {
            val palette = LocalStatusColors.current.of(row.tone)
            StatusBadge("${row.label} ${row.count}", palette.container, palette.content)
        }
    }
}

@Composable
private fun NeedsYouRow(need: NeedsYou, onOpen: () -> Unit) {
    val palette = LocalStatusColors.current.of(StatusTone.Attention)
    Surface(onClick = onOpen, shape = MaterialTheme.shapes.small, color = palette.container, contentColor = palette.content) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(need.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    listOf(need.reason, need.workspace).filter(String::isNotBlank).joinToString(" · "),
                    style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(17.dp))
        }
    }
}

@Composable
private fun ProjectPanel(project: ProjectStatus) {
    Panel(if (project.archived) "${project.name} · archived" else project.name) {
        val rows = issueRows(project.tasks)
        if (rows.isEmpty()) Quiet("No tasks yet.") else CountChips(rows)
        if (project.active.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for (task in project.active) ActiveTask(task)
            }
        }
    }
}

@Composable
private fun ActiveTask(task: IssueEntry) {
    val palette = LocalStatusColors.current.of(issueTone(task.standing))
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            issueTag(task) ?: "–", style = MaterialTheme.typography.titleSmall, fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.primary,
        )
        Text(
            task.title, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium,
            maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
        StatusBadge(task.standing, palette.container, palette.content)
    }
}
