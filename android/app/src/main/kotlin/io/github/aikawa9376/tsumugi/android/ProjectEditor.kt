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
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async

/** The work model owns a pending save so a rotated sheet can still receive its answer. */
internal class ProjectChanges(
    private val scope: CoroutineScope,
    private val send: suspend (SettingsSource, ProjectChange) -> ProjectOutcome,
) {
    private val requests = mutableStateMapOf<Pair<String, String>, Deferred<ProjectOutcome>>()

    fun submit(source: SettingsSource, id: String, change: ProjectChange) {
        val key = source.machine to id
        if (key in requests) return
        requests[key] = scope.async { send(source, change) }
    }

    fun pending(machine: String?, id: String) = machine?.let { requests[it to id] }

    fun consumed(machine: String?, id: String) {
        if (machine != null) requests.remove(machine to id)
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
    val pending = changes.pending(screen.machine, id)
    val busy = pending != null

    fun send(action: ProjectChange) {
        if (busy || source == null) return
        problem = null
        changes.submit(source, id, action)
    }

    LaunchedEffect(pending) {
        if (pending == null) return@LaunchedEffect
        val answer = pending.await()
        changes.consumed(screen.machine, id)
        when (answer) {
            ProjectOutcome.Done -> onSaved()
            is ProjectOutcome.Failed -> problem = answer.why
            is ProjectOutcome.Refused -> problem = answer.why
            is ProjectOutcome.Unconfirmed -> problem = "Change unconfirmed. Check the project before retrying. ${answer.why}"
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
