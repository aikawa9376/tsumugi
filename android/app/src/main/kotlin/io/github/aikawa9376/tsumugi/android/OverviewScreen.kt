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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.LimitTone
import io.github.aikawa9376.tsumugi.core.NeedsYou
import io.github.aikawa9376.tsumugi.core.ProfileUsage
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.StatusCount
import io.github.aikawa9376.tsumugi.core.issueCountRows
import io.github.aikawa9376.tsumugi.core.sessionCountRows
import io.github.aikawa9376.tsumugi.core.SystemResource
import io.github.aikawa9376.tsumugi.core.UsageLimit
import io.github.aikawa9376.tsumugi.core.ProjectStatus

/** How the machine stands: its sessions, what waits on the user, and its projects' tasks. */
@Composable
internal fun OverviewScreen(
    screen: Screen,
    usage: UsageActions,
    refreshCatchUp: (String) -> Unit,
    onOpenSession: (String) -> Unit,
    onCatchUp: () -> Unit,
    onBots: () -> Unit,
    onOpenProjects: () -> Unit,
    onProject: (String) -> Unit,
    onOpenSessions: () -> Unit,
    onOpenIssues: (IssueFilter) -> Unit,
    onOpenIssue: (String) -> Unit,
    onAgentLogin: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val overview = screen.board?.overview
    // Showing Overview also asks the host to refresh linked pull requests.
    DisposableEffect(Unit) {
        usage.show(true)
        onDispose { usage.show(false) }
    }
    val live = screen.standing == Standing.Live
    val machine = screen.machine
    val source = machine?.let(screen::catchUpSource)
    val review = (screen.catchUp[machine] ?: CatchUpState()).connection(source)
    val latestReview by rememberUpdatedState(review)
    ForegroundPolling(source, screen.workGeneration) {
        if (source != null && latestReview.shouldRead(source, System.currentTimeMillis(), overview = true)) {
            refreshCatchUp(source.machine)
        }
    }
    val badge = review.items(source, screen, LocalPullFeedbackLinks.current?.inbox.orEmpty()).badge
    ForegroundPolling(live, screen.workGeneration) {
        while (live) {
            usage.refresh()
            delay(PROFILES_REFRESH_MS)
        }
    }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    ForegroundPolling(Unit) {
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(CLOCK_MS)
        }
    }
    Column(modifier.fillMaxSize()) {
        PageHeading("Overview")
        val canOpenBot = screen.standing == Standing.Live && !screen.openingBot
        androidx.compose.foundation.layout.BoxWithConstraints(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp),
        ) {
            @OptIn(ExperimentalLayoutApi::class)
            FlowRow(
                Modifier.fillMaxWidth(),
                maxItemsInEachRow = if (maxWidth >= 480.dp * androidx.compose.ui.platform.LocalDensity.current.fontScale) 4 else 2,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                BadgedBox(
                    modifier = Modifier.weight(1f),
                    badge = {
                        if (badge != null) {
                            val colors = MaterialTheme.colorScheme
                            Box(Modifier.offset(x = (-16).dp, y = 6.dp).clearAndSetSemantics {}) {
                                CountBadge(badge.label, if (badge.urgent) colors.error else colors.primary)
                            }
                        }
                    },
                ) {
                    FilledTonalButton(
                        onClick = onCatchUp,
                        modifier = Modifier.fillMaxWidth().semantics {
                            if (badge != null) contentDescription = "Catch Up, ${badge.count} to catch up on"
                        },
                        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 8.dp),
                    ) {
                        WorkspaceIcon(R.drawable.ic_timeline_event, Modifier.size(18.dp))
                        Text("Catch Up", Modifier.padding(start = 4.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                FilledTonalButton(
                    onClick = onBots, Modifier.weight(1f),
                    enabled = canOpenBot,
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 8.dp),
                ) {
                    KindIcon(Kind.Bot, 18.dp, enabled = canOpenBot)
                    Text("Bots", Modifier.padding(start = 4.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                MachineTerminalsButton(screen, Modifier.weight(1f))
                MachinePortsButton(screen, Modifier.weight(1f))
            }
        }
        if (screen.standing == Standing.Live && !screen.terminalSupported) {
            Text(
                terminalUnavailable(true, false).orEmpty(),
                Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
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
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "sessions") {
                Panel("Sessions", Kind.Session, onOpenSessions) {
                    val rows = sessionCountRows(overview.sessions)
                    if (rows.isEmpty()) Quiet("No sessions on this machine.") else CountChips(rows, onOpenSessions)
                }
            }
            if (overview.needsYou.isNotEmpty()) {
                item(key = "needs-you") {
                    Panel("Waiting on you · ${overview.needsYou.size}") {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (need in overview.needsYou) {
                                ReplySwipe(need.session) { NeedsYouRow(need) { onOpenSession(need.session) } }
                            }
                        }
                    }
                }
            }
            val projects = overviewProjects(overview.projects)
            val total = overview.projects.count { !it.archived }
            item(key = "projects") {
                if (projects.isEmpty()) {
                    Panel("Projects", Kind.Project, onOpenProjects) {
                        Quiet(when (total) {
                            0 -> "No projects yet."
                            1 -> "1 project · no active tasks."
                            else -> "$total projects · no active tasks."
                        })
                    }
                } else {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            "Active projects", Modifier.weight(1f).semantics { heading() },
                            style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        TextButton(onClick = onOpenProjects, modifier = Modifier.heightIn(min = TsumugiSpacing.touchTarget)) {
                            Text(if (total > 0) "All projects · $total" else "All projects")
                            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
                        }
                    }
                }
            }
            for (project in projects) {
                item(key = "project/${project.id}") {
                    ProjectPanel(project, onOpenIssues, onOpenIssue) { onProject(project.id) }
                }
            }
            val issues = issueCountRows(overview.issues)
            if (issues.isNotEmpty()) {
                item(key = "issues") {
                    val open = { onOpenIssues(issueFilterOf(GroupKind.DIRECTORY)) }
                    Panel("Repository issues", Kind.Issue, open) { CountChips(issues, open) }
                }
            }
            overview.awaitingReview?.let { pulls ->
                item(key = "awaiting-review") {
                    Panel("Pull requests awaiting review", Kind.Repo) {
                        if (pulls.isEmpty()) Quiet("No linked pull requests awaiting review.")
                        for (pull in pulls) PullRequestRow(pull)
                    }
                }
            }
            val feedback = extraFeedbackPulls(overview.awaitingReview.orEmpty(), screen.board?.pullFeedback)
            if (feedback.isNotEmpty()) {
                item(key = "pull-feedback") {
                    Panel("Pull requests with review comments", Kind.Repo) {
                        for (pull in feedback) PullRequestRow(pull)
                    }
                }
            }
            item(key = "usage") {
                Panel("AI usage") { UsageRows(usageView(screen.usageProfiles, screen.usage, nowMs), nowMs, onAgentLogin) }
            }
            item(key = "system-usage") {
                Panel("System usage") {
                    val resources = screen.systemResources
                    if (resources == null) Quiet("No system readings received.")
                    else for (resource in resources) SystemResourceRow(resource)
                }
            }
        }
    }
}

@Composable
internal fun PullRequestRow(pull: PullRequest, showTitle: Boolean = true, beforeReview: () -> Unit = {}) {
    val uri = LocalUriHandler.current
    val address = "${pull.repository}#${pull.number}"
    Column(Modifier.fillMaxWidth()) {
        Surface(
            onClick = { runCatching { uri.openUri(pull.url) } },
            enabled = pull.url.startsWith("https://") || pull.url.startsWith("http://"),
            modifier = Modifier.fillMaxWidth(),
            shape = MaterialTheme.shapes.small,
        ) {
            Column(Modifier.padding(horizontal = 8.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        address, Modifier.weight(1f),
                        style = MaterialTheme.typography.labelMedium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    StatusWords(pull.stage, pull.tone.toStatusTone())
                }
                if (showTitle) Text(pull.title, style = MaterialTheme.typography.bodyMedium)
            }
        }
        LocalPullFeedbackLinks.current?.let { feedback ->
            TextButton(onClick = {
                beforeReview()
                feedback.open(pull)
            }) { Text(feedback.label(pull)) }
        }
    }
}

@Composable
private fun Panel(title: String, kind: Kind? = null, onOpen: (() -> Unit)? = null, content: @Composable () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            // A panel that leads somewhere says so by its heading, with a chevron.
            val heading = Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.compactRow).semantics { heading() }
            Row(
                if (onOpen == null) heading else heading.clip(MaterialTheme.shapes.small).clickable(onClick = onOpen),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (kind != null) KindIcon(kind, 18.dp)
                Text(
                    title, Modifier.weight(1f),
                    style = MaterialTheme.typography.titleSmall, color = colors.onSurfaceVariant,
                )
                if (onOpen != null) {
                    WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp), tint = colors.onSurfaceVariant)
                }
            }
            content()
        }
    }
}

@Composable
internal fun Quiet(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CountChips(rows: List<StatusCount>, onOpen: () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (row in rows) {
            StatusBadge(
                "${row.label} ${row.count}", row.tone.toStatusTone(),
                Modifier.clip(CircleShape).clickable(onClick = onOpen),
            )
        }
    }
}

@Composable
private fun NeedsYouRow(need: NeedsYou, onOpen: () -> Unit) {
    val palette = LocalStatusColors.current.of(need.tone.toStatusTone())
    Surface(onClick = onOpen, shape = MaterialTheme.shapes.small, color = palette.container, contentColor = palette.content) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
                Text(need.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    listOf(need.reason, need.workspace).filter(String::isNotBlank).joinToString(" · "),
                    style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
        }
    }
}

internal fun overviewProjects(projects: List<ProjectStatus>) = projects
    .filter { it.active.isNotEmpty() || it.tasks.queued > 0u }
    .sortedBy {
        when {
            it.tasks.waiting > 0u -> 0
            it.tasks.running > 0u -> 1
            it.tasks.queued > 0u -> 2
            else -> 3
        }
    }

internal fun <T> taskPreview(tasks: List<T>, tone: (T) -> StatusTone): List<T> =
    tasks.sortedBy {
        when (tone(it)) {
            StatusTone.Attention -> 0
            StatusTone.Working -> 1
            else -> 2
        }
    }.take(if (tasks.size > 4) 3 else tasks.size)

@Composable
private fun ProjectPanel(project: ProjectStatus, onOpenIssues: (IssueFilter) -> Unit, onOpenIssue: (String) -> Unit, onProject: () -> Unit) {
    val open = { onOpenIssues(issueFilterOf(GroupKind.PROJECT)) }
    Panel(if (project.archived) "${project.name} · archived" else project.name, Kind.Project, onProject) {
        val rows = issueCountRows(project.tasks)
        if (rows.isEmpty()) Quiet("No tasks yet.") else CountChips(rows, open)
        if (project.active.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val preview = taskPreview(project.active) { it.tone.toStatusTone() }
                for (task in preview) ActiveTask(task) { onOpenIssue(task.id) }
                val more = project.active.size - preview.size
                if (more > 0) {
                    Row(
                        Modifier.fillMaxWidth().clickable(onClick = onProject).heightIn(min = TsumugiSpacing.compactRow),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("+$more more active", Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                        WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun ActiveTask(task: IssueEntry, onOpen: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).clickable(onClick = onOpen)
            .heightIn(min = TsumugiSpacing.compactRow).padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            issueTag(task) ?: "–", style = MaterialTheme.typography.titleSmall, fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            task.title, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        StatusWords(task.label, task.tone.toStatusTone(), Modifier.widthIn(max = 120.dp))
        WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
    }
}

/** How often the profiles and how each login stands are asked again while the Overview is shown. */
internal const val PROFILES_REFRESH_MS = 5 * 60_000L

/** How often what resets when is worked out again. */
internal const val CLOCK_MS = 30_000L

@Composable
private fun UsageRows(view: UsageView, nowMs: Long, onSignIn: () -> Unit) {
    when (view) {
        is UsageView.Say -> Quiet(view.text)
        is UsageView.Rows -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            for (row in view.rows) {
                ProfileUsageRow(
                    row, nowMs,
                    if (row.signsIn()) Modifier.clip(MaterialTheme.shapes.small).clickable(onClick = onSignIn) else Modifier,
                )
            }
        }
    }
}

@Composable
internal fun ProfileUsageRow(row: ProfileUsage, nowMs: Long, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.blockGap)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            AgentGlyph(row.agentKey, row.agent, size = 16.dp)
            Text(
                row.name, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.titleSmall,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            usageAgentNote(row)?.let {
                Text(
                    it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
        val word = usageWord(row.state) ?: return@Column
        if (word.isNotEmpty()) Quiet(word)
        else if (row.limits.isEmpty()) Quiet("The agent reports no limits.")
        else for (limit in row.limits) LimitBar(limit, nowMs)
        row.runEstimate()?.let { Text(it, maxLines = 1, style = MaterialTheme.typography.bodySmall) }
    }
}

@Composable
private fun LimitBar(limit: UsageLimit, nowMs: Long) {
    val colors = LocalStatusColors.current
    val fill = colors.of(limitTone(limit.tone)).content
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(limit.label, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                "${limit.used}%",
                style = MaterialTheme.typography.labelLarge,
                color = if (limit.tone == LimitTone.NORMAL) MaterialTheme.colorScheme.onSurface else fill,
            )
        }
        UsageMeter(
            limit.used.toInt() / 100f, fill,
            Modifier.semantics { contentDescription = "${limit.label} ${limitNote(limit, nowMs)}" },
        )
        Text(
            limitNote(limit, nowMs), style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun SystemResourceRow(resource: SystemResource) {
    val used = resource.used
    val colors = LocalStatusColors.current
    val tone = used?.let(::resourceTone) ?: StatusTone.Working
    val fill = colors.of(tone).content
    val textColor = when {
        used == null -> MaterialTheme.colorScheme.onSurfaceVariant
        tone == StatusTone.Working -> MaterialTheme.colorScheme.onSurface
        else -> fill
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(resource.label, style = MaterialTheme.typography.labelLarge)
            Text(resourceValue(used), style = MaterialTheme.typography.labelLarge, color = textColor)
        }
        if (used != null) UsageMeter(used / 100f, fill)
        if (resource.note.isNotEmpty()) {
            Text(
                resource.note, style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun UsageMeter(fraction: Float, fill: Color, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(4.dp)
    Box(
        modifier.fillMaxWidth().height(8.dp).clip(shape).background(LocalStatusColors.current.idle.container),
    ) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).fillMaxHeight().clip(shape).background(fill))
    }
}
