package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Choice
import io.github.aikawa9376.tsumugi.core.ConversationQuestion
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.QuestionOption
import io.github.aikawa9376.tsumugi.core.ReplyOutcome

/** What became of an answer the user chose, as the panel shows it. */
data class ChoiceStatus(val wait: ULong, val sending: Boolean = false, val note: String? = null)

/** The number a dialog draws for an answer of the user's own: it follows the options. */
internal fun ownNumber(question: PendingQuestion): UByte = (question.options.size + 1).toUByte()

internal fun optionChoice(question: PendingQuestion, index: Int): Choice? =
    if (index in question.options.indices) Choice.Option((index + 1).toUByte()) else null

internal fun writeOwn(question: PendingQuestion, text: String): Choice? =
    text.trim().takeIf(String::isNotEmpty)?.let { Choice.Own(ownNumber(question), it) }

/** What to tell the user of an answer that did not go as chosen; none when it did. */
internal fun choiceNote(outcome: ReplyOutcome): String? = when (outcome) {
    ReplyOutcome.Sent -> null
    is ReplyOutcome.NotSent -> "Not sent. ${outcome.why}"
    is ReplyOutcome.Refused -> "Refused. ${outcome.why}"
    is ReplyOutcome.Unknown -> "Not confirmed. ${outcome.why}"
    is ReplyOutcome.Held -> outcome.why
}

/** Which of a question's options an answer picked: one label, or labels joined by commas. */
internal fun pickedOptions(question: ConversationQuestion): Set<String> {
    val answer = question.answer ?: return emptySet()
    val labels = question.options.map { it.label }
    return labels.filter { it == answer || answer.split(", ").contains(it) }.toSet()
}

/** The words the user wrote themselves, when the answer is none of the options. */
internal fun ownAnswer(question: ConversationQuestion): String? =
    question.answer?.takeIf { it.isNotEmpty() && pickedOptions(question).isEmpty() }

/** The question a session waits on, its options as buttons, and a field for an answer of one's own. */
@Composable
internal fun QuestionPanel(
    question: PendingQuestion,
    status: ChoiceStatus?,
    connected: Boolean,
    onChoose: (Choice) -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val enabled = connected && status?.sending != true
    var own by rememberSaveable(question.text) { mutableStateOf("") }
    Surface(color = colors.surface) {
        Column {
            Column(
                Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (question.header.isNotEmpty()) QuestionTag(question.header)
                Text(
                    question.text, Modifier.semantics { heading() },
                    style = MaterialTheme.typography.titleMedium,
                )
                question.options.forEachIndexed { index, option ->
                    OptionButton(index + 1, option, enabled) { optionChoice(question, index)?.let(onChoose) }
                }
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.Bottom,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = own,
                        onValueChange = { own = it },
                        label = { Text("Or write your own answer") },
                        enabled = enabled,
                        maxLines = 3,
                        shape = MaterialTheme.shapes.medium,
                        modifier = Modifier.weight(1f),
                    )
                    Button(
                        onClick = { writeOwn(question, own)?.let(onChoose) },
                        enabled = enabled && own.isNotBlank(),
                        modifier = Modifier.padding(bottom = 4.dp),
                    ) { Text(if (status?.sending == true) "Sending…" else "Send") }
                }
                status?.note?.let {
                    Surface(
                        modifier = Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.small,
                        color = colors.errorContainer,
                        contentColor = colors.onErrorContainer,
                    ) { Text(it, Modifier.padding(10.dp), style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
    }
}

@Composable
private fun QuestionTag(text: String) {
    Surface(shape = CircleShape, color = MaterialTheme.colorScheme.secondaryContainer) {
        Text(
            text, Modifier.padding(horizontal = 9.dp, vertical = 3.dp),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSecondaryContainer,
        )
    }
}

@Composable
private fun OptionButton(number: Int, option: QuestionOption, enabled: Boolean, onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        shape = MaterialTheme.shapes.medium,
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OptionNumber(number, picked = false)
            Column(Modifier.weight(1f)) {
                Text(option.label, style = MaterialTheme.typography.labelLarge)
                if (option.about.isNotEmpty()) {
                    Text(
                        option.about, style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun OptionNumber(number: Int, picked: Boolean) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = CircleShape,
        color = if (picked) colors.primary else colors.surfaceContainerHigh,
        contentColor = if (picked) colors.onPrimary else colors.onSurfaceVariant,
        modifier = Modifier.size(24.dp),
    ) {
        Row(Modifier.size(24.dp), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            Text(number.toString(), style = MaterialTheme.typography.labelMedium)
        }
    }
}

/** The questions the assistant asked, in the conversation: numbered options, and what was answered. */
@Composable
internal fun QuestionCard(questions: List<ConversationQuestion>) {
    val colors = MaterialTheme.colorScheme
    val dismissed = questions.any { it.dismissed }
    val answered = questions.all { it.answer != null }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        for (question in questions) {
            val picked = pickedOptions(question)
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (question.header.isNotEmpty()) QuestionTag(question.header)
                Text(question.text, style = MaterialTheme.typography.titleSmall)
                question.options.forEachIndexed { index, option ->
                    val isPicked = option.label in picked
                    Row(
                        Modifier.fillMaxWidth().semantics { selected = isPicked },
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalAlignment = Alignment.Top,
                    ) {
                        OptionNumber(index + 1, isPicked)
                        Column(Modifier.weight(1f)) {
                            Text(
                                option.label, style = MaterialTheme.typography.bodyMedium,
                                color = if (isPicked) colors.primary else colors.onSurface,
                            )
                            if (option.about.isNotEmpty()) {
                                Text(
                                    option.about, style = MaterialTheme.typography.bodySmall,
                                    color = colors.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
                ownAnswer(question)?.let {
                    Text("Answered: $it", style = MaterialTheme.typography.bodyMedium, color = colors.primary)
                }
            }
        }
        Text(
            when {
                dismissed -> "Not answered"
                answered -> "Answered"
                else -> "Waiting for your answer"
            },
            style = MaterialTheme.typography.labelMedium,
            color = colors.onSurfaceVariant,
        )
    }
}
