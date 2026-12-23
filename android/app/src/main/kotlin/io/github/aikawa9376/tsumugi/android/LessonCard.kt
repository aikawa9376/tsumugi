package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.LessonEdit
import io.github.aikawa9376.tsumugi.core.LessonEntry
import io.github.aikawa9376.tsumugi.core.LessonOutcome
import kotlinx.coroutines.launch

/**
 * A lesson candidate in Catch Up: saved where it was recommended, edited
 * first, or dismissed. [settle] is null while offline, when it cannot be
 * settled; once it is, the review lets the card go.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LessonCard(lesson: LessonEntry, settle: (suspend (LessonEdit?) -> LessonOutcome)?) {
    val scope = rememberCoroutineScope()
    var busy by remember(lesson.id) { mutableStateOf(false) }
    var problem by remember(lesson.id) { mutableStateOf<String?>(null) }
    var editing by remember(lesson.id) { mutableStateOf(false) }
    val run: (LessonEdit?) -> Unit = { edit ->
        if (settle != null && !busy) {
            busy = true
            problem = null
            scope.launch {
                val outcome = settle(edit)
                problem = outcome.problem()
                busy = false
                if (outcome == LessonOutcome.Settled) editing = false
            }
        }
    }
    val place = lesson.places.firstOrNull { it.place == lesson.place }?.label.orEmpty()
    ListItem(
        overlineContent = { Text("Lesson · ${lesson.source}") },
        supportingContent = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(lesson.lesson, style = MaterialTheme.typography.bodyMedium)
                Quiet("To $place · ${catchUpTime(lesson.atMs.toLong())}")
                problem?.let { StatusWords(it, StatusTone.Error, maxLines = Int.MAX_VALUE) }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilledTonalButton(enabled = settle != null && !busy, onClick = { run(lesson.asRecommended()) }) {
                        Text("Save")
                    }
                    TextButton(enabled = settle != null && !busy, onClick = { editing = true }) { Text("Edit") }
                    TextButton(enabled = settle != null && !busy, onClick = { run(null) }) { Text("Dismiss") }
                }
            }
        },
    ) { Text(lesson.title, style = MaterialTheme.typography.titleSmall) }
    if (editing) {
        LessonEditor(lesson, busy, problem, onSave = run, onDismiss = { editing = false })
    }
}

@Composable
private fun LessonEditor(
    lesson: LessonEntry,
    busy: Boolean,
    problem: String?,
    onSave: (LessonEdit) -> Unit,
    onDismiss: () -> Unit,
) {
    var title by remember(lesson.id) { mutableStateOf(lesson.title) }
    var words by remember(lesson.id) { mutableStateOf(lesson.lesson) }
    var place by remember(lesson.id) { mutableStateOf(lesson.place) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Edit lesson") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(title, { title = it }, label = { Text("Title") }, singleLine = true, enabled = !busy)
                OutlinedTextField(words, { words = it }, label = { Text("Lesson") }, minLines = 3, maxLines = 6, enabled = !busy)
                Text("Save to", style = MaterialTheme.typography.labelLarge)
                Column(Modifier.selectableGroup()) {
                    for (choice in lesson.places) {
                        Row(
                            Modifier.fillMaxWidth().selectable(
                                selected = place == choice.place,
                                enabled = !busy,
                                role = Role.RadioButton,
                                onClick = { place = choice.place },
                            ),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(selected = place == choice.place, onClick = null, enabled = !busy)
                            Text(choice.label)
                        }
                    }
                }
                problem?.let { StatusWords(it, StatusTone.Error, maxLines = Int.MAX_VALUE) }
            }
        },
        confirmButton = {
            TextButton(
                enabled = !busy && title.isNotBlank() && words.isNotBlank(),
                onClick = { onSave(LessonEdit(title, words, place)) },
            ) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
