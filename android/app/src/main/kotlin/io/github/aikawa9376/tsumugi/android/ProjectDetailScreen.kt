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
import io.github.aikawa9376.tsumugi.core.ProjectDetail
import io.github.aikawa9376.tsumugi.core.ProjectSection
import io.github.aikawa9376.tsumugi.core.ProjectStatus

@Composable
internal fun ProjectDetailScreen(
    project: ProjectStatus,
    onSession: (String) -> Unit,
    onTask: (String) -> Unit,
    onBot: (String) -> Unit,
    canOpenBot: Boolean,
    onClose: () -> Unit,
) {
    val detail = project.detail
    var expanded by rememberSaveable(project.id) { mutableStateOf(listOf("Sessions", "Tasks")) }
    val toggle: (String) -> Unit = { name ->
        expanded = if (name in expanded) expanded - name else expanded + name
    }
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding().padding(horizontal = 16.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    KindIcon(Kind.Project, 20.dp)
                    Text(project.name, Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall)
                    TextButton(onClick = onClose) { Text("Back") }
                }
                LazyColumn(contentPadding = PaddingValues(vertical = 12.dp)) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(detail.status, style = MaterialTheme.typography.labelLarge)
                            if (detail.description.isNotBlank()) Text(detail.description, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    section("Sessions", Kind.Session, detail.sessions, expanded, toggle, onSession)
                    section("Tasks", Kind.Issue, detail.tasks, expanded, toggle, onTask)
                    if (showsRepositories(detail)) {
                        section("Repositories", Kind.Repo, detail.repositories, expanded, toggle)
                    }
                    section("Bots", Kind.Bot, detail.bots, expanded, toggle, onBot.takeIf { canOpenBot })
                    section("Pinned resources", null, detail.resources, expanded, toggle)
                }
            }
        }
    }
}

/** A project that has no repository, as a personal assistant's, has no section saying so. */
internal fun showsRepositories(detail: ProjectDetail): Boolean = detail.repositories.rows.isNotEmpty()

private fun LazyListScope.section(
    name: String,
    kind: Kind?,
    section: ProjectSection,
    expanded: List<String>,
    toggle: (String) -> Unit,
    open: ((String) -> Unit)? = null,
) {
    val shown = name in expanded
    item(key = name) {
        HorizontalDivider(Modifier.padding(top = 8.dp))
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { toggle(name) }
                .semantics { stateDescription = if (shown) "Expanded" else "Collapsed" }
                .padding(vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (kind == null) WorkspaceIcon(R.drawable.ic_paperclip, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            else KindIcon(kind, 18.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(name, style = MaterialTheme.typography.titleMedium)
                if (!shown || section.rows.isEmpty()) {
                    Text(
                        section.summary, maxLines = 1, overflow = TextOverflow.Ellipsis,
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
    if (shown) items(section.rows, key = { "$name/${it.id}" }) { row ->
        val action = if (open == null) Modifier else Modifier.clickable { open(row.id) }
        Column(
            Modifier.fillMaxWidth().then(action).padding(start = IconIndent, top = 8.dp, bottom = 8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(row.title, style = MaterialTheme.typography.titleSmall)
            if (name == "Sessions" || name == "Tasks") {
                StatusBadge(row.detail, row.tone.toStatusTone())
            } else if (row.detail.isNotEmpty()) {
                Text(row.detail, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}
