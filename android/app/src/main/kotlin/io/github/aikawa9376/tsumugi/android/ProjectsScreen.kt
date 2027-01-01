package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ProjectStatus
import io.github.aikawa9376.tsumugi.core.Standing

internal val ProjectStatus.hasActivity get() = waitingSessions > 0u || tasks.running > 0u

internal fun projectRows(projects: List<ProjectStatus>) = projects
    .filter { !it.archived || it.hasActivity }
    .sortedWith(compareByDescending<ProjectStatus> { it.waitingSessions }.thenByDescending { it.tasks.running })

internal enum class ProjectListState { Missing, Empty, ArchivedOnly, Populated }

internal fun projectListState(rows: Int?, archived: Int) = when {
    rows == null -> ProjectListState.Missing
    rows > 0 -> ProjectListState.Populated
    archived > 0 -> ProjectListState.ArchivedOnly
    else -> ProjectListState.Empty
}

@Composable
internal fun ProjectsScreen(screen: Screen, onProject: (String) -> Unit, onCreate: () -> Unit) {
    val overview = screen.board?.overview
    val rows = overview?.let { projectRows(it.projects) }
    val archived = overview?.archivedProjects.orEmpty()
    val state = projectListState(rows?.size, archived.size)
    val live = screen.standing == Standing.Live
    var expanded by rememberSaveable(screen.machine) { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        PageHeading("Projects") {
            if (state != ProjectListState.Empty) NewProjectButton(live, onCreate)
        }
        if (state == ProjectListState.Missing || state == ProjectListState.Empty) {
            Column(
                Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                if (state == ProjectListState.Missing) {
                    WorkspaceEmpty(
                        R.drawable.ic_briefcase, "No projects received yet",
                        detail = "They appear once the machine has told of its work.", kind = Kind.Project,
                    )
                } else {
                    WorkspaceEmpty(
                        R.drawable.ic_briefcase, "No projects yet",
                        detail = "Group repositories, tasks, and bots under a project.", kind = Kind.Project,
                    )
                    NewProjectButton(live, onCreate)
                }
            }
            return@Column
        }
        LazyColumn(
            Modifier.fillMaxWidth().weight(1f),
            contentPadding = PaddingValues(
                start = TsumugiSpacing.xl, end = TsumugiSpacing.xl, top = TsumugiSpacing.xs, bottom = TsumugiSpacing.xl,
            ),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
        ) {
            if (state == ProjectListState.ArchivedOnly) {
                item { Box(Modifier.padding(vertical = TsumugiSpacing.md)) { Quiet("No active projects.") } }
            }
            items(rows.orEmpty(), key = { "project/${it.id}" }) { project ->
                ProjectCard(project, muted = false) { onProject(project.id) }
            }
            if (archived.isNotEmpty()) {
                heading("Archived projects · ${archived.size}", null, expanded, { expanded = !expanded }) {
                    WorkspaceIcon(kindIcon(Kind.Project), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (expanded) {
                    items(archived, key = { "archived/${it.id}" }) { project ->
                        ProjectCard(project, muted = true) { onProject(project.id) }
                    }
                }
            }
        }
    }
}

@Composable
private fun NewProjectButton(live: Boolean, onCreate: () -> Unit) {
    FilledTonalButton(
        onClick = onCreate, enabled = live,
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
    ) {
        WorkspaceIcon(R.drawable.ic_plus, Modifier.size(18.dp))
        Text("New project", Modifier.padding(start = TsumugiSpacing.xs))
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ProjectCard(project: ProjectStatus, muted: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val height = when {
        muted -> 52.dp
        project.hasActivity -> 64.dp
        else -> 56.dp
    }
    Surface(
        onClick = onClick, shape = MaterialTheme.shapes.medium,
        color = if (muted) colors.surfaceContainerLow else colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = height)
                .padding(horizontal = TsumugiSpacing.cardInset, vertical = if (muted) TsumugiSpacing.md else TsumugiSpacing.lg),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (muted) WorkspaceIcon(kindIcon(Kind.Project), Modifier.size(20.dp), tint = colors.onSurfaceVariant)
            else KindIcon(Kind.Project, 20.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
                Text(
                    buildAnnotatedString {
                        append(project.name)
                        if (!muted && project.archived) withStyle(SpanStyle(color = colors.onSurfaceVariant)) {
                            append(" · archived")
                        }
                    },
                    style = if (muted) MaterialTheme.typography.titleSmall else MaterialTheme.typography.titleMedium,
                    color = if (muted) colors.onSurfaceVariant else colors.onSurface,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (project.hasActivity) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
                        verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs),
                    ) {
                        val waiting = project.waitingSessions
                        val running = project.tasks.running
                        if (waiting > 0u) StatusWords(if (waiting == 1u) "1 needs you" else "$waiting need you", StatusTone.Attention)
                        if (running > 0u) StatusWords(if (running == 1u) "1 task running" else "$running tasks running", StatusTone.Working)
                    }
                }
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp), tint = colors.onSurfaceVariant)
        }
    }
}
