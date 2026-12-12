package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.EditorProfile

internal fun editorModels(profiles: List<EditorProfile>, defaultProfile: String?, profile: String?): List<EditorChoice> =
    profiles.firstOrNull { it.id == (profile ?: defaultProfile) }?.models.orEmpty()

internal fun editorChoiceLabel(value: String?, choices: List<EditorChoice>, default: String): String =
    if (value == null) default else choices.firstOrNull { it.id == value }?.label ?: value

@Composable
internal fun ProfileModelPicker(
    profiles: List<EditorProfile>,
    defaultProfile: String?,
    profile: String?,
    model: String?,
    enabled: Boolean,
    onProfile: (String?) -> Unit,
    onModel: (String?) -> Unit,
) {
    EditorDropdown("Agent", "Default", profile, profiles.map { EditorChoice(it.id, it.label) }, enabled, onProfile)
    EditorDropdown("Model", "Default", model, editorModels(profiles, defaultProfile, profile), enabled, onModel)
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
