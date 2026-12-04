package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.LimitTone
import io.github.aikawa9376.tsumugi.core.NeedsYou
import io.github.aikawa9376.tsumugi.core.ProfileUsage
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.UsageLimit
import io.github.aikawa9376.tsumugi.core.ProjectStatus

/** How the machine stands: its sessions, what waits on the user, and its projects' tasks. */
@Composable
internal fun OverviewScreen(
    screen: Screen,
    usage: UsageActions,
    onOpenSession: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val overview = screen.board?.overview
    // The work machine asks the agents for their limits only while this is shown.
    DisposableEffect(Unit) {
        usage.show(true)
        onDispose { usage.show(false) }
    }
    val live = screen.standing == Standing.Live
    LaunchedEffect(live, screen.workGeneration) {
        while (live) {
            usage.refresh()
            delay(PROFILES_REFRESH_MS)
        }
    }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(CLOCK_MS)
            nowMs = System.currentTimeMillis()
        }
    }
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
            item(key = "usage") {
                Panel("AI usage") { UsageRows(usageView(screen.usageProfiles, screen.usage, nowMs), nowMs) }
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

/** How often the profiles and how each login stands are asked again while the Overview is shown. */
private const val PROFILES_REFRESH_MS = 5 * 60_000L

/** How often what resets when is worked out again. */
private const val CLOCK_MS = 30_000L

@Composable
private fun UsageRows(view: UsageView, nowMs: Long) {
    when (view) {
        is UsageView.Say -> Quiet(view.text)
        is UsageView.Rows -> Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
            for (row in view.rows) ProfileUsageRow(row, nowMs)
        }
    }
}

@Composable
private fun ProfileUsageRow(row: ProfileUsage, nowMs: Long) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                row.name, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.titleSmall,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(
                if (row.default) "${row.agent} · default" else row.agent,
                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
        val word = usageWord(row.state)
        if (word.isNotEmpty()) Quiet(word)
        else if (row.limits.isEmpty()) Quiet("The agent reports no limits.")
        else for (limit in row.limits) LimitBar(limit, nowMs)
    }
}

@Composable
private fun LimitBar(limit: UsageLimit, nowMs: Long) {
    val colors = LocalStatusColors.current
    val fill = colors.of(limitTone(limit.tone)).content
    val track = colors.idle.container
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(limit.label, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                "${limit.used}%",
                style = MaterialTheme.typography.labelLarge,
                color = if (limit.tone == LimitTone.NORMAL) MaterialTheme.colorScheme.onSurface else fill,
            )
        }
        Box(
            Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp)).background(track)
                .semantics { contentDescription = "${limit.label} ${limitNote(limit, nowMs)}" },
        ) {
            Box(
                Modifier.fillMaxWidth((limit.used.toInt() / 100f).coerceIn(0f, 1f)).fillMaxHeight()
                    .clip(RoundedCornerShape(4.dp)).background(fill),
            )
        }
        Text(
            limitNote(limit, nowMs), style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}
