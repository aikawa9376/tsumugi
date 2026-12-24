package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.EntryKind
import io.github.aikawa9376.tsumugi.core.ProjectSecretDraft
import io.github.aikawa9376.tsumugi.core.ProjectSecretEntry
import io.github.aikawa9376.tsumugi.core.ProjectSecretRules
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.entryKindLabel
import io.github.aikawa9376.tsumugi.core.projectSecretKinds
import io.github.aikawa9376.tsumugi.core.projectSecretRules
import kotlinx.coroutines.launch

internal data class SecretSource(val machine: String, val watchId: Long, val generation: String, val project: String) {
    fun matches(screen: Screen) = screen.machine == machine && screen.watchId == watchId &&
        screen.generation == generation && screen.standing == Standing.Live
}

internal fun Screen.secretSource(project: String, supported: (SecretSource) -> Boolean): SecretSource? {
    if (standing != Standing.Live) return null
    return SecretSource(machine ?: return null, watchId, generation ?: return null, project).takeIf(supported)
}

internal class SecretActions(
    val supported: (SecretSource) -> Boolean,
    val list: suspend (SecretSource) -> Result<List<ProjectSecretEntry>>,
    val save: suspend (SecretSource, ProjectSecretDraft, String) -> Result<List<ProjectSecretEntry>>,
    val delete: suspend (SecretSource, String) -> Result<List<ProjectSecretEntry>>,
)

internal class SecretEditor(
    initial: ProjectSecretDraft,
    variable: String,
    private val check: (ProjectSecretDraft, Boolean) -> ProjectSecretRules = ::projectSecretRules,
) {
    var form by mutableStateOf(initial)
    var value by mutableStateOf(variable)
    var problem by mutableStateOf<String?>(null)
    val rules get() = check(form, value.isNotEmpty())

    fun choose(kind: EntryKind) {
        if (kind == form.kind) return
        clear()
        form = form.copy(kind = kind)
    }

    fun finish(error: String?) {
        problem = error
        if (error == null) clear()
    }

    fun clear() {
        value = ""
    }
}

internal class SecretDeletion {
    var name by mutableStateOf<String?>(null)
        private set

    fun request(entry: String) { name = entry }
    fun cancel() { name = null }
    fun confirm(delete: (String) -> Unit) {
        name?.let(delete)
        cancel()
    }
}

internal class ProjectSecrets(private val source: SecretSource, private val actions: SecretActions) {
    var entries by mutableStateOf<List<ProjectSecretEntry>?>(null)
        private set
    var editor by mutableStateOf<SecretEditor?>(null)
    val deletion = SecretDeletion()
    var busy by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    suspend fun load() = update { actions.list(source) }
    suspend fun delete(name: String) = update { actions.delete(source, name) }
    suspend fun save(open: SecretEditor) = update { actions.save(source, open.form, open.value) }

    private suspend fun update(request: suspend () -> Result<List<ProjectSecretEntry>>) {
        if (busy) return
        busy = true
        problem = null
        try {
            request().fold(
                onSuccess = {
                    entries = it
                    editor?.finish(null)
                    editor = null
                },
                onFailure = {
                    val error = it.message ?: "The work machine did not confirm the request."
                    editor?.finish(error) ?: run { problem = error }
                },
            )
        } finally {
            busy = false
        }
    }
}

@Composable
internal fun rememberProjectSecrets(source: SecretSource, actions: SecretActions): ProjectSecrets = key(source) {
    val section = remember { ProjectSecrets(source, actions) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { section.load() }
    section.editor?.let { open ->
        DisposableEffect(open) { onDispose { open.clear() } }
        SecretDialog(open, section.busy, save = { scope.launch { section.save(open) } }) {
            open.clear()
            section.editor = null
        }
    }
    val deletion = section.deletion
    deletion.name?.let { name ->
        AlertDialog(
            onDismissRequest = deletion::cancel,
            title = { Text("Delete $name?") },
            text = { Text("This removes $name from the project.") },
            confirmButton = {
                TextButton(onClick = { deletion.confirm { scope.launch { section.delete(it) } } }, enabled = !section.busy) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = deletion::cancel) { Text("Cancel") } },
        )
    }
    section
}

internal fun LazyListScope.projectSecrets(section: ProjectSecrets, expanded: List<String>, toggle: (String) -> Unit) {
    val name = "Secrets & Variables"
    val entries = section.entries
    val shown = name in expanded
    heading(name, if (shown) null else entries?.size?.toString(), shown, toggle) {
        WorkspaceIcon(R.drawable.ic_terminal_2, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (!shown) return
    item {
        val scope = rememberCoroutineScope()
        Column(Modifier.padding(start = IconIndent), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            section.problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (entries == null) {
                if (section.busy) Text("Loading…", style = MaterialTheme.typography.bodySmall)
                else TextButton(onClick = { scope.launch { section.load() } }) { Text("Retry") }
            } else {
                TextButton(onClick = {
                    section.editor = SecretEditor(ProjectSecretDraft("", projectSecretKinds().first(), null, "", ""), "")
                }, enabled = !section.busy) { Text("Add Secret or Variable") }
            }
        }
    }
    items(entries.orEmpty(), key = { "$name/${it.name}" }) { entry ->
        Row(
            Modifier.fillMaxWidth().padding(start = IconIndent, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("${entry.name} · ${entry.label}", style = MaterialTheme.typography.titleSmall)
                if (entry.description.isNotBlank()) Text(entry.description, style = MaterialTheme.typography.bodyMedium)
                entry.variable?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                Text("${entry.summary} · Updated ${catchUpTime(entry.updatedMs.toLong())}", style = MaterialTheme.typography.bodySmall)
            }
            IconButton(onClick = {
                val form = ProjectSecretDraft(entry.name, entry.kind, entry.kind, entry.description, entry.commands)
                section.editor = SecretEditor(form, entry.variable.orEmpty())
            }, enabled = !section.busy) {
                WorkspaceIcon(R.drawable.ic_pencil, Modifier.size(18.dp), description = "Edit ${entry.name}")
            }
            IconButton(onClick = { section.deletion.request(entry.name) }, enabled = !section.busy) {
                WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Delete ${entry.name}")
            }
        }
    }
}

@Composable
private fun SecretDialog(editor: SecretEditor, busy: Boolean, save: () -> Unit, cancel: () -> Unit) {
    val form = editor.form
    val rules = editor.rules
    val secret = form.kind == EntryKind.SECRET
    AlertDialog(
        onDismissRequest = { if (!busy) cancel() },
        title = { Text(if (form.kept == null) "Add Secret or Variable" else "Edit ${form.name}") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    projectSecretKinds().forEach { kind ->
                        FilterChip(
                            selected = form.kind == kind, onClick = { editor.choose(kind) }, enabled = !busy,
                            label = { Text(entryKindLabel(kind)) },
                        )
                    }
                }
                OutlinedTextField(
                    form.name, { editor.form = form.copy(name = it) }, Modifier.fillMaxWidth(),
                    label = { Text("Name") }, singleLine = true, enabled = !busy && form.kept == null,
                )
                key(form.kind) {
                    ProjectValueField("Value", editor.value, secret, !busy) { editor.value = it }
                }
                if (secret) Text("A Secret is one line and is never shown again.", style = MaterialTheme.typography.bodySmall)
                if (rules.keepsValue) Text("Leave empty to keep the current value.", style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(
                    form.description, { editor.form = form.copy(description = it) }, Modifier.fillMaxWidth(),
                    label = { Text("Description") }, enabled = !busy,
                )
                OutlinedTextField(
                    form.commands, { editor.form = form.copy(commands = it) }, Modifier.fillMaxWidth(),
                    label = { Text("Allowed commands") }, minLines = 3, enabled = !busy,
                )
                Text(
                    "Enter one command per line. The whole command must match. You’ll be asked the first time " +
                        "and again if the folder or a file named in the command changes.",
                    style = MaterialTheme.typography.bodySmall,
                )
                editor.problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = { TextButton(onClick = save, enabled = !busy && rules.ready) { Text("Save") } },
        dismissButton = { TextButton(onClick = cancel, enabled = !busy) { Text("Cancel") } },
    )
}


@Composable
internal fun ProjectValueField(label: String, value: String, secret: Boolean, enabled: Boolean, edit: (String) -> Unit) {
    OutlinedTextField(
        value, edit, Modifier.fillMaxWidth(),
        label = { Text(label) }, enabled = enabled, singleLine = secret,
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = if (secret) KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false)
            else KeyboardOptions.Default,
    )
}
