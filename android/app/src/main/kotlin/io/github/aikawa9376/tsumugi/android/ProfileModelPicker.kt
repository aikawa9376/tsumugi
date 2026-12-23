package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile

/** A choice that says nothing of itself beyond its name: a role, a fixed option, a profile. */
internal fun editorChoice(id: String, label: String): EditorChoice = EditorChoice(id, label, "", emptyList())

internal fun editorModels(profiles: List<EditorProfile>, defaultProfile: String?, profile: String?): List<EditorChoice> =
    editorProfile(profiles, defaultProfile, profile)?.models.orEmpty()

internal fun editorProfile(profiles: List<EditorProfile>, defaultProfile: String?, profile: String?): EditorProfile? =
    profiles.firstOrNull { it.id == (profile ?: defaultProfile) }

internal fun editorChoiceLabel(value: String?, choices: List<EditorChoice>, default: String): String =
    if (value == null) default else choices.firstOrNull { it.id == value }?.label ?: value

/**
 * The models whose id, label or description holds every word of [query], ignoring case; all of them for
 * a blank query.
 */
internal fun filterModels(query: String, choices: List<EditorChoice>): List<EditorChoice> {
    val words = query.lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
    if (words.isEmpty()) return choices
    return choices.filter { choice ->
        val text = "${choice.id}\n${choice.label}\n${choice.description}".lowercase()
        words.all { it in text }
    }
}

/** [choices], with the value held at the top when the catalog does not list it, so it stays shown and selectable. */
internal fun withHeldModel(choices: List<EditorChoice>, held: String?): List<EditorChoice> =
    if (held.isNullOrEmpty() || choices.any { it.id == held }) {
        choices
    } else {
        listOf(editorChoice(held, held)) + choices
    }

/** The id to offer as "Use …" for what was typed: none for nothing typed or an id the list already has. */
internal fun customModelId(query: String, choices: List<EditorChoice>): String? =
    query.trim().takeIf { typed -> typed.isNotEmpty() && choices.none { it.id == typed } }

internal fun EditorProfile?.fixesEffort(model: String?): Boolean =
    this != null && model != null && effortSuffixes.any { model.trim().endsWith(it) }

/** Listed models own their choices, including an empty list. A typed ID can already fix the effort. */
internal fun EditorProfile?.effortOptions(model: String?): List<String> {
    if (this == null || fixesEffort(model)) return emptyList()
    val id = model?.trim()
    return models.firstOrNull { it.id == id }?.efforts ?: agentEfforts
}

internal fun editorEfforts(profiles: List<EditorProfile>, defaultProfile: String?, profile: String?, model: String?): List<String> =
    editorProfile(profiles, defaultProfile, profile).effortOptions(model)

/**
 * The effort to go on with after the profile or model changed: the one held when the new options still
 * have it, else none, since the host refuses an effort a model does not take. A host that takes no effort
 * from the phone ([effortEditable] false) is left as it was.
 */
internal fun effortAfterChange(effortEditable: Boolean, effort: String?, options: List<String>): String? =
    if (!effortEditable) effort else effort?.takeIf { it.isNotEmpty() && it in options }

/** The effort of the profile and model a picker holds after one of them changed to [profile] and [model]. */
internal fun editorEffortAfterChange(
    effortEditable: Boolean,
    effort: String?,
    profiles: List<EditorProfile>,
    defaultProfile: String?,
    profile: String?,
    model: String?,
): String? = effortAfterChange(effortEditable, effort, editorEfforts(profiles, defaultProfile, profile, model))

/** What an effort is edited with: a dropdown of [EffortInput.Dropdown], the text it had before efforts, or nothing. */
internal enum class EffortInput { Dropdown, Typed, None }

/**
 * A host that takes efforts from the phone gets a dropdown when there is a list to choose from and nothing
 * otherwise; an older host gets only the typed field a profile had before ([typedBefore]), as it was.
 */
internal fun effortInput(effortEditable: Boolean, options: List<String>, typedBefore: Boolean): EffortInput = when {
    effortEditable -> if (options.isNotEmpty()) EffortInput.Dropdown else EffortInput.None
    typedBefore -> EffortInput.Typed
    else -> EffortInput.None
}

@Composable
internal fun ProfileModelPicker(
    profiles: List<EditorProfile>,
    defaultProfile: String?,
    profile: String?,
    model: String?,
    enabled: Boolean,
    onProfile: (String?) -> Unit,
    onModel: (String?) -> Unit,
    effort: String? = null,
    effortEditable: Boolean = false,
    onEffort: (String?) -> Unit = {},
) {
    EditorDropdown("Agent", "Default", profile, profiles.map { editorChoice(it.id, it.label) }, enabled, onProfile)
    ModelPicker("Model", "Default", model, editorModels(profiles, defaultProfile, profile), enabled, onModel)
    val options = editorEfforts(profiles, defaultProfile, profile, model)
    if (effortInput(effortEditable, options, typedBefore = false) == EffortInput.Dropdown) {
        EffortDropdown(effort, options, enabled, onEffort)
    }
}

/** The reasoning effort of [options], Default first; a held [effort] the options lack stays shown. */
@Composable
internal fun EffortDropdown(
    effort: String?,
    options: List<String>,
    enabled: Boolean,
    onChoice: (String?) -> Unit,
    label: String = "Effort",
    default: String = "Default",
) {
    EditorDropdown(
        label,
        default,
        effort?.takeIf { it.isNotEmpty() },
        options.map { editorChoice(it, it) },
        enabled,
        onChoice,
    )
}

/**
 * A model chosen by searching: a read-only field that opens a list with a search box, Default first, and
 * an entry for what was typed when the catalog does not have it or has not arrived. A held value outside
 * the catalog stays in the list.
 */
@Composable
internal fun ModelPicker(
    label: String,
    default: String,
    value: String?,
    choices: List<EditorChoice>,
    enabled: Boolean,
    onChoice: (String?) -> Unit,
    /** Whether only what is listed may be chosen, as for profiles, and not what is typed. */
    listedOnly: Boolean = false,
    search: String = "Search models",
) {
    var open by remember { mutableStateOf(false) }
    val held = value?.takeIf { it.isNotEmpty() }
    val listed = withHeldModel(choices, held)
    Box(Modifier.fillMaxWidth()) {
        OutlinedTextField(
            value = editorChoiceLabel(held, listed, default),
            onValueChange = {},
            label = { Text(label) },
            readOnly = true,
            enabled = enabled,
            singleLine = true,
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth(),
        )
        Box(Modifier.matchParentSize().clickable(enabled = enabled, role = Role.Button) { open = true })
    }
    if (open && enabled) {
        ModelSearchDialog(
            title = label,
            default = default,
            held = held,
            choices = listed,
            listedOnly = listedOnly,
            search = search,
            onDismiss = { open = false },
            onChoice = { open = false; onChoice(it) },
        )
    }
}

@Composable
private fun ModelSearchDialog(
    title: String,
    default: String,
    held: String?,
    choices: List<EditorChoice>,
    listedOnly: Boolean,
    search: String,
    onDismiss: () -> Unit,
    onChoice: (String?) -> Unit,
) {
    val typed = remember { TextFieldState() }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = MaterialTheme.shapes.extraLarge,
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 24.dp).heightIn(max = 560.dp),
        ) {
            Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp))
                OutlinedTextField(
                    state = typed,
                    label = { Text(search) },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).focusRequester(focus),
                )
                LazyColumn(Modifier.weight(1f, fill = false)) {
                    val query = typed.text.toString()
                    val shown = filterModels(query, choices)
                    val custom = if (listedOnly) null else customModelId(query, choices)
                    if (query.isBlank()) {
                        item(key = "default") {
                            ModelRow(default, "", selected = held == null) { onChoice(null) }
                        }
                    }
                    custom?.let { id ->
                        item(key = "custom") {
                            ModelRow("Use \"$id\"", "A model id outside this list.", selected = false) { onChoice(id) }
                        }
                    }
                    items(shown, key = { "model/${it.id}" }) { choice ->
                        ModelRow(
                            choice.label.ifEmpty { choice.id },
                            modelDetail(choice),
                            selected = choice.id == held,
                        ) { onChoice(choice.id) }
                    }
                    if (shown.isEmpty() && custom == null) {
                        item(key = "none") {
                            Text(
                                if (listedOnly) "Nothing matches." else "No model matches.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                            )
                        }
                    }
                }
                HorizontalDivider()
                Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), horizontalArrangement = Arrangement.End) {
                    TextButton(onClick = onDismiss) { Text("Cancel") }
                }
            }
        }
    }
}

/** What a row says under a model's name: its id when the name differs, then what the provider says of it. */
internal fun modelDetail(choice: EditorChoice): String =
    listOfNotNull(
        choice.id.takeIf { it != choice.label && choice.label.isNotEmpty() },
        choice.description.takeIf { it.isNotEmpty() },
    ).joinToString(" · ")

@Composable
private fun ModelRow(title: String, detail: String, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (detail.isNotEmpty()) {
                Text(
                    detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (selected) Text("✓", color = MaterialTheme.colorScheme.primary)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EditorDropdown(
    label: String,
    default: String,
    value: String?,
    choices: List<EditorChoice>,
    enabled: Boolean,
    onChoice: (String?) -> Unit,
) {
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = expanded && enabled, onExpandedChange = { expanded = it && enabled }) {
        OutlinedTextField(
            value = editorChoiceLabel(value, choices, default),
            onValueChange = {},
            label = { Text(label) },
            readOnly = true,
            enabled = enabled,
            singleLine = true,
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded && enabled) },
            modifier = Modifier.menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled).fillMaxWidth(),
        )
        DropdownMenu(expanded = expanded && enabled, onDismissRequest = { expanded = false }) {
            DropdownMenuItem(text = { Text(default) }, onClick = { expanded = false; onChoice(null) })
            choices.forEach { choice ->
                DropdownMenuItem(text = { Text(choice.label) }, onClick = { expanded = false; onChoice(choice.id) })
            }
        }
    }
}
