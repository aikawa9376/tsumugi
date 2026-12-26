package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ProjectChange
import io.github.aikawa9376.tsumugi.core.ProjectOutcome
import io.github.aikawa9376.tsumugi.core.ProjectStatus
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

internal class ProjectChanges(
    private val scope: CoroutineScope,
    private val report: (String) -> Unit,
    private val send: suspend (SettingsSource, ProjectChange) -> ProjectOutcome,
) {
    private val requests = mutableStateMapOf<Pair<String, String>, Unit>()
    private val editors = mutableMapOf<Pair<String, String>, (String?) -> Unit>()

    fun submit(source: SettingsSource, id: String, change: ProjectChange) {
        val key = source.machine to id
        if (key in requests) return
        requests[key] = Unit
        scope.launch {
            val problem = try {
                when (val answer = send(source, change)) {
                    ProjectOutcome.Done -> null
                    is ProjectOutcome.Failed -> answer.why
                    is ProjectOutcome.Refused -> answer.why
                    is ProjectOutcome.Unconfirmed -> "Change unconfirmed. Check the project before retrying. ${answer.why}"
                }
            } finally {
                requests.remove(key)
            }
            val editor = editors[key]
            if (editor != null) editor(problem)
            else if (problem != null) report(problem)
        }
    }

    fun pending(machine: String?, id: String) = machine != null && (machine to id) in requests

    fun observe(machine: String, id: String, receive: (String?) -> Unit): () -> Unit {
        val key = machine to id
        editors[key] = receive
        return { editors.remove(key, receive) }
    }
}

private fun Screen.projectSource() = machine?.let { settingsSource(it) }

internal fun canSaveProject(screen: Screen, name: String, busy: Boolean) =
    !busy && name.isNotBlank() && screen.projectSource() != null

internal fun projectSave(id: String, creating: Boolean, name: String, description: String): ProjectChange =
    if (creating) ProjectChange.Create(id, name, description) else ProjectChange.Edit(id, name, description)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ProjectEditor(
    screen: Screen,
    id: String,
    project: ProjectStatus?,
    changes: ProjectChanges,
    onCancel: () -> Unit,
    onSaved: () -> Unit,
) {
    val name = rememberTextFieldState(project?.name.orEmpty())
    val description = rememberTextFieldState(project?.detail?.description.orEmpty())
    var confirming by rememberSaveable { mutableStateOf(false) }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    val source = screen.projectSource()
    val busy = changes.pending(screen.machine, id)

    fun send(action: ProjectChange) {
        if (busy || source == null) return
        problem = null
        changes.submit(source, id, action)
    }

    val saved by rememberUpdatedState(onSaved)
    screen.machine?.let { machine ->
        DisposableEffect(changes, machine, id) {
            onDispose(changes.observe(machine, id) { failure ->
                if (failure == null) saved() else problem = failure
            })
        }
    }

    val canDismiss by rememberUpdatedState(!busy)
    ModalBottomSheet(
        onDismissRequest = { if (!busy) onCancel() },
        sheetState = rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded),
            confirmValueChange = { it != SheetValue.Hidden || canDismiss },
        ),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState())
                .navigationBarsPadding().imePadding().padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            SectionHeading(if (project == null) "New project" else "Edit project")
            if (project == null) Text("Add repositories on the PC.", style = MaterialTheme.typography.bodyMedium)
            OutlinedTextField(
                state = name, label = { Text("Name") }, modifier = Modifier.fillMaxWidth(),
                enabled = !busy, lineLimits = TextFieldLineLimits.SingleLine,
            )
            OutlinedTextField(
                state = description, label = { Text("Description") }, modifier = Modifier.fillMaxWidth(),
                enabled = !busy, lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 2),
            )
            if (source == null) Text("Reconnect to the work machine to save changes.")
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { send(projectSave(id, project == null, name.text.toString(), description.text.toString())) },
                    enabled = canSaveProject(screen, name.text.toString(), busy),
                ) { Text("Save") }
                TextButton(onClick = onCancel, enabled = !busy) { Text("Cancel") }
            }
            problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (project != null) {
                HorizontalDivider()
                TextButton(
                    enabled = !busy && source != null,
                    onClick = {
                        if (project.archived) send(ProjectChange.Archive(id, false))
                        else confirming = true
                    },
                ) { Text(if (project.archived) "Unarchive" else "Archive") }
            }
        }
    }
    if (confirming && project != null && !project.archived) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text("Archive ${project.name}?") },
            text = { Text("Its sessions keep running. It leaves the project tree and takes no new tasks.") },
            confirmButton = {
                TextButton(enabled = source != null && !busy, onClick = {
                    confirming = false
                    send(ProjectChange.Archive(id, true))
                }) { Text("Archive") }
            },
            dismissButton = { TextButton(onClick = { confirming = false }) { Text("Cancel") } },
        )
    }
}
