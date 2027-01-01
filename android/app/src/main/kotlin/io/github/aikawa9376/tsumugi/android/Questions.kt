package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ConversationQuestion
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.QuestionOption
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.secretAnswerReady

/** What became of an answer the user chose, as the panel shows it. */
data class ChoiceStatus(val wait: ULong, val sending: Boolean = false, val note: String? = null, val sent: Boolean = false)

internal fun ChoiceStatus?.sendingFor(wait: ULong): Boolean = this != null && this.wait == wait && sending

/** What is chosen or written so far for one question: the indexes of its options ticked, and words of one's own. */
data class QuestionDraft(val picked: Set<Int> = emptySet(), val own: String = "")

/**
 * The draft with option [index] ticked: one that takes one option keeps only that one and drops words of one's
 * own, one that takes several toggles it.
 */
internal fun ticked(question: PendingQuestion, draft: QuestionDraft, index: Int): QuestionDraft = when {
    index !in question.options.indices -> draft
    question.multiple -> draft.copy(picked = if (index in draft.picked) draft.picked - index else draft.picked + index)
    else -> QuestionDraft(setOf(index))
}

/** The draft with [text] written: for a question that takes one option it replaces the option chosen. */
internal fun worded(question: PendingQuestion, draft: QuestionDraft, text: String): QuestionDraft =
    when {
        !showsAnswerField(question) -> draft
        question.multiple -> draft.copy(own = text)
        else -> QuestionDraft(emptySet(), text)
    }

/** What the draft chooses, the options by the numbers the dialog draws for them; none while it chooses nothing. */
internal fun choiceOf(question: PendingQuestion, draft: QuestionDraft): QuestionChoice? {
    val picked = draft.picked.filter { it in question.options.indices }.sorted().map { (it + 1).toUInt() }
    val own = draft.own.trim().takeIf { showsAnswerField(question) && it.isNotEmpty() }
    return if (picked.isEmpty() && own == null) null else QuestionChoice(picked, own)
}

/** What every question of the call is answered with, or none while one of them is not. */
internal fun choicesOf(questions: List<PendingQuestion>, drafts: List<QuestionDraft>): List<QuestionChoice>? {
    if (drafts.size != questions.size) return null
    return questions.zip(drafts).map { (question, draft) -> choiceOf(question, draft) ?: return null }
}

/** Whether choosing an option is all the call is answered by: one question that takes one option. */
internal fun sentByChoosing(questions: List<PendingQuestion>): Boolean =
    questions.size == 1 && !questions[0].multiple

internal fun showsAnswerField(question: PendingQuestion): Boolean = question.allowsOwn

internal data class QuestionNotificationActions(val options: List<String>, val reply: Boolean)

private const val MAX_NOTIFICATION_ACTIONS = 3

internal fun questionNotificationActions(questions: List<PendingQuestion>): QuestionNotificationActions {
    val question = questions.singleOrNull() ?: return QuestionNotificationActions(emptyList(), reply = false)
    if (question.secrets.isNotEmpty()) return QuestionNotificationActions(emptyList(), reply = false)
    val options = question.options
        .takeIf { !question.multiple && it.size <= MAX_NOTIFICATION_ACTIONS }
        .orEmpty()
        .map { it.label }
    return QuestionNotificationActions(options, reply = question.allowsOwn && options.size < MAX_NOTIFICATION_ACTIONS)
}

internal fun showsContinueButton(question: PendingQuestion): Boolean =
    question.multiple || showsAnswerField(question)

internal class SecretAnswer(
    private val names: List<String>,
    private val rule: (List<String>, List<String>) -> Boolean,
) {
    var values by mutableStateOf(List(names.size) { "" })
        private set

    fun edit(index: Int, value: String) {
        values = values.toMutableList().apply { this[index] = value }
    }

    fun ready() = rule(names, values)

    fun finish(sent: Boolean) {
        if (sent) clear()
    }

    fun clear() {
        values = List(names.size) { "" }
    }
}

private class Answer(picked: Set<Int> = emptySet(), own: String = "") {
    var picked by mutableStateOf(picked)
    var field by mutableStateOf(TextFieldState(own))

    fun draft() = QuestionDraft(picked, field.text.toString())

    fun choose(question: PendingQuestion, index: Int) {
        picked = ticked(question, draft(), index).picked
        if (!question.multiple) field = TextFieldState()
    }
}

private val draftsSaver = listSaver<List<Answer>, String>(
    save = { drafts -> drafts.flatMap { listOf(it.picked.sorted().joinToString(","), it.field.text.toString()) } },
    restore = { saved ->
        saved.chunked(2).map { (picked, own) ->
            Answer(picked.split(",").mapNotNull(String::toIntOrNull).toSet(), own)
        }
    },
)

/** What to tell the user of an answer that did not go as chosen; none when it did. */
internal fun choiceNote(outcome: ReplyOutcome): String? = when (outcome) {
    ReplyOutcome.Sent -> null
    is ReplyOutcome.NotSent -> "Not sent. ${outcome.why}"
    is ReplyOutcome.Refused -> "Refused. ${outcome.why}"
    is ReplyOutcome.Unknown -> "Not confirmed. ${outcome.why}"
    is ReplyOutcome.Held -> outcome.why
}

/** What an answered question tells of the words the user wrote, alone or beside the options picked. */
internal fun ownAnswer(question: ConversationQuestion): String? = question.own?.let { "Answered: $it" }

/**
 * The questions a session waits on, one after another: a question that takes one option shows its options as
 * buttons, one that takes several shows checkboxes, and the field for words of one's own is shown where offered.
 * The answers are sent together once the last question is answered.
 */
@Composable
internal fun QuestionPanel(
    questions: List<PendingQuestion>,
    status: ChoiceStatus?,
    connected: Boolean,
    onChoose: (List<QuestionChoice>) -> Unit,
    onSecrets: (List<String>) -> Unit = {},
    maxHeight: Dp = 420.dp,
) {
    val colors = MaterialTheme.colorScheme
    val enabled = connected && status?.sending != true
    val key = questions.joinToString("\u0000") { it.text }
    val answers = rememberSaveable(key, saver = draftsSaver) { List(questions.size) { Answer() } }
    var step by rememberSaveable(key) { mutableStateOf(0) }
    val at = step.coerceIn(0, questions.lastIndex)
    val question = questions[at]
    val answer = answers[at]
    val last = at == questions.lastIndex
    fun goOn() {
        if (last) choicesOf(questions, answers.map { it.draft() })?.let(onChoose) else step = at + 1
    }
    Surface(color = colors.surface) {
        Column(
            Modifier.heightIn(max = maxHeight).verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (questions.size > 1) {
                Text(
                    "Question ${at + 1} of ${questions.size}", style = MaterialTheme.typography.labelMedium,
                    color = colors.onSurfaceVariant,
                )
            }
            if (question.header.isNotEmpty()) QuestionTag(question.header)
            Text(
                question.text, Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
            )
            if (question.secrets.isNotEmpty()) {
                val draft = remember(question) { SecretAnswer(question.secrets, ::secretAnswerReady) }
                DisposableEffect(draft) { onDispose { draft.clear() } }
                LaunchedEffect(status?.sent) { draft.finish(status?.sent == true) }
                question.secrets.forEachIndexed { index, name ->
                    ProjectValueField(name, draft.values[index], secret = true, enabled = enabled) {
                        draft.edit(index, it)
                    }
                }
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedButton(
                        onClick = { onChoose(listOf(QuestionChoice(listOf(1u), null))) },
                        enabled = enabled,
                    ) { Text("Deny") }
                    Button(onClick = { onSecrets(draft.values) }, enabled = enabled && draft.ready()) {
                        Text("Save and run")
                    }
                }
            } else {
                question.options.forEachIndexed { index, option ->
                    if (question.multiple) {
                        OptionCheckbox(index + 1, option, index in answer.picked, enabled) {
                            answer.choose(question, index)
                        }
                    } else {
                        OptionButton(index + 1, option, index in answer.picked, enabled) {
                            answer.choose(question, index)
                            goOn()
                        }
                    }
                }
                if (showsAnswerField(question)) {
                    OutlinedTextField(
                        state = answer.field,
                        inputTransformation = androidx.compose.foundation.text.input.InputTransformation {
                            if (!question.multiple) answer.picked = emptySet()
                        },
                        label = { Text(if (question.multiple) "Also write your own" else "Or write your own answer") },
                        enabled = enabled,
                        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 3),
                        shape = MaterialTheme.shapes.medium,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                if (at > 0 || showsContinueButton(question)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (at > 0) {
                            OutlinedButton(onClick = { step = at - 1 }, enabled = enabled) { Text("Back") }
                        }
                        if (showsContinueButton(question)) {
                            Button(
                                onClick = { goOn() },
                                enabled = enabled && remember(answer, question) {
                                    derivedStateOf { choiceOf(question, answer.draft()) != null }
                                }.value,
                            ) { Text(if (status?.sending == true) "Sending…" else if (last) "Send" else "Next") }
                        }
                    }
                }
            }
            status?.note?.let {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = colors.errorContainer,
                    contentColor = colors.onErrorContainer,
                ) { Text(it, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
}

@Composable
private fun QuestionTag(text: String) {
    Surface(shape = CircleShape, color = MaterialTheme.colorScheme.secondaryContainer) {
        Text(
            text, Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSecondaryContainer,
        )
    }
}

@Composable
private fun OptionButton(number: Int, option: QuestionOption, picked: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val content: @Composable () -> Unit = {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OptionNumber(number, picked = false)
            OptionText(option)
        }
    }
    val modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).semantics { selected = picked }
    if (picked) {
        FilledTonalButton(onClick, modifier, enabled, shape = MaterialTheme.shapes.medium) { content() }
    } else {
        OutlinedButton(onClick, modifier, enabled, shape = MaterialTheme.shapes.medium) { content() }
    }
}

@Composable
private fun OptionCheckbox(number: Int, option: QuestionOption, picked: Boolean, enabled: Boolean, onToggle: () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.medium,
        border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        color = if (picked) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface,
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(
            value = picked, enabled = enabled, role = Role.Checkbox, onValueChange = { onToggle() },
        ),
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checkbox(checked = picked, onCheckedChange = null, enabled = enabled)
            OptionNumber(number, picked = false)
            OptionText(option)
        }
    }
}

@Composable
private fun RowScope.OptionText(option: QuestionOption) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
        Text(option.label, style = MaterialTheme.typography.labelLarge)
        if (option.about.isNotEmpty()) {
            Text(
                option.about, style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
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
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (question.header.isNotEmpty()) QuestionTag(question.header)
                Text(question.text, style = MaterialTheme.typography.titleSmall)
                question.options.forEachIndexed { index, option ->
                    val isPicked = option.label in question.picked
                    Row(
                        Modifier.fillMaxWidth().semantics { selected = isPicked },
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.Top,
                    ) {
                        OptionNumber(index + 1, isPicked)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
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
                    Text(it, style = MaterialTheme.typography.bodyMedium, color = colors.primary)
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
