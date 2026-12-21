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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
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
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(project.name, Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall)
                    TextButton(onClick = onClose) { Text("Back") }
                }
                LazyColumn(contentPadding = PaddingValues(vertical = 12.dp)) {
                    item {
                        Text(detail.status, style = MaterialTheme.typography.labelLarge)
                        if (detail.description.isNotBlank()) Text(detail.description)
                    }
                    section("Sessions", detail.sessions, expanded, toggle, onSession)
                    section("Tasks", detail.tasks, expanded, toggle, onTask)
                    section("Repositories", detail.repositories, expanded, toggle)
                    section("Bots", detail.bots, expanded, toggle, onBot.takeIf { canOpenBot })
                    section("Pinned resources", detail.resources, expanded, toggle)
                }
            }
        }
    }
}

private fun LazyListScope.section(
    name: String,
    section: ProjectSection,
    expanded: List<String>,
    toggle: (String) -> Unit,
    open: ((String) -> Unit)? = null,
) {
    val shown = name in expanded
    item(key = name) {
        HorizontalDivider(Modifier.padding(top = 12.dp))
        Column(Modifier.fillMaxWidth().clickable { toggle(name) }.padding(vertical = 12.dp)) {
            Text((if (shown) "− " else "+ ") + name, style = MaterialTheme.typography.titleMedium)
            if (!shown || section.rows.isEmpty()) {
                Text(section.summary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    if (shown) items(section.rows, key = { "$name/${it.id}" }) { row ->
        val action = if (open == null) Modifier else Modifier.clickable { open(row.id) }
        Column(Modifier.fillMaxWidth().then(action).padding(vertical = 8.dp)) {
            Text(row.title, style = MaterialTheme.typography.titleSmall)
            if (name == "Sessions" || name == "Tasks") {
                StatusBadge(row.detail, row.tone.toStatusTone())
            } else if (row.detail.isNotEmpty()) {
                Text(row.detail, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}
