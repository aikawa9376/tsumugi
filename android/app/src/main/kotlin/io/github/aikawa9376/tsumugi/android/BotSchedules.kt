package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.BotAction
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotChoices
import io.github.aikawa9376.tsumugi.core.BotEditOutcome
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.BotSchedule
import io.github.aikawa9376.tsumugi.core.BotScheduleDraft
import io.github.aikawa9376.tsumugi.core.BotScheduleRun
import io.github.aikawa9376.tsumugi.core.newBotSchedule
import kotlinx.coroutines.launch

/** The bot's schedules; null where the work machine offers none or the bot is gone. */
internal fun botSchedules(choices: BotChoices?, projects: List<BotProject>, address: BotAddress): List<BotSchedule>? {
    if (choices == null || choices.scheduleModes.isEmpty() || choices.scheduleTriggers.isEmpty()) return null
    return projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.schedules
}

private val weekdays = listOf("mon", "tue", "wed", "thu", "fri", "sat", "sun")

/** `days`, such as `mon,thu`, with `day` put in or taken out, in the order of the week. */
internal fun toggledDay(days: String, day: String): String {
    val chosen = days.split(',').toSet()
    return weekdays.filter { (it in chosen) != (it == day) }.joinToString(",")
}

internal fun BotScheduleDraft.ready(): Boolean =
    name.isNotBlank() && prompt.isNotBlank() && (trigger != "weekly" || days.isNotEmpty()) &&
        (trigger != "every" || every.isNotBlank())

internal fun nextRunText(schedule: BotSchedule, nowMs: Long): String? =
    schedule.nextMs?.let { "Next ${until((it.toLong() - nowMs).coerceAtLeast(0))}" }

internal fun lastRunText(run: BotScheduleRun, nowMs: Long): String =
    listOfNotNull("Last ${age(nowMs, run.dueMs.toLong())}", run.outcome, run.note).joinToString(" · ")

/** What a change that did not go through says; null once it did. */
internal fun scheduleProblem(action: BotAction, outcome: BotEditOutcome): String? = when (outcome) {
    BotEditOutcome.Done -> null
    is BotEditOutcome.Failed -> outcome.why
    else -> {
        val why = (outcome as? BotEditOutcome.Unknown)?.why ?: "The work machine did not confirm the change."
        // The draft keeps its identity, so the host takes a repeated save as the same schedule.
        if (action is BotAction.CreateSchedule) "$why It may have been saved; saving again does not make a second one."
        else "$why Check the schedule before trying again."
    }
}

@Composable
internal fun BotSchedules(
    source: BotEditorSource?,
    schedules: List<BotSchedule>,
    choices: BotChoices,
    actions: BotEditorActions,
    editable: Boolean,
    onBusyChange: (Boolean) -> Unit,
) {
    val scope = key(source) { rememberCoroutineScope() }
    var changing by remember(source) { mutableStateOf(false) }
    ReportBotChange(source, changing, onBusyChange)
    var problem by remember { mutableStateOf<String?>(null) }
    var draft by remember { mutableStateOf<BotScheduleDraft?>(null) }
    var deleting by remember { mutableStateOf<BotSchedule?>(null) }
    val enabled = editable && source != null && !changing

    fun change(action: BotAction) {
        if (!enabled) return
        changing = true
        problem = null
        scope.launch {
            try {
                val outcome = actions.change(source, action)
                problem = scheduleProblem(action, outcome)
                if (action is BotAction.CreateSchedule && outcome == BotEditOutcome.Done) draft = null
            } finally {
                changing = false
            }
        }
    }
    // A save whose answer was lost shows by its schedule arriving.
    val arrived = draft?.let { open -> schedules.any { it.id == open.id } } == true
    LaunchedEffect(arrived, changing) {
        if (arrived && !changing) {
            draft = null
            problem = null
        }
    }

    HorizontalDivider()
    SectionHeading("Schedules")
    Text("Ask the bot for recurring work, in its Home Chat or as a project task it leads. Schedules are saved paused.")
    if (schedules.isEmpty()) Text("No schedules yet.", style = MaterialTheme.typography.bodySmall)
    val now = System.currentTimeMillis()
    schedules.forEach { schedule ->
        key(schedule.id) {
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                BotToggle(schedule.name, schedule.enabled, enabled, schedule.about) {
                    change(BotAction.EnableSchedule(schedule.id, it))
                }
                nextRunText(schedule, now)?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                schedule.last?.let {
                    Text(
                        lastRunText(it, now),
                        style = MaterialTheme.typography.bodySmall,
                        color = LocalStatusColors.current.of(it.tone.toStatusTone()).content,
                    )
                }
                schedule.heldMs?.let {
                    Text("Waiting for the bot since ${age(now, it.toLong())}", style = MaterialTheme.typography.bodySmall)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { change(BotAction.RunSchedule(schedule.id)) }, enabled = enabled) { Text("Run now") }
                    TextButton(onClick = { deleting = schedule }, enabled = enabled) { Text("Delete") }
                }
            }
        }
    }
    val open = draft
    if (open == null) {
        problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        TextButton(onClick = { problem = null; draft = newBotSchedule() }, enabled = enabled) { Text("New schedule") }
    } else {
        key(open.id) {
            ScheduleForm(
                draft = open,
                choices = choices,
                enabled = enabled,
                changing = changing,
                problem = problem,
                onDraft = { draft = it },
                onSave = { change(BotAction.CreateSchedule(it)) },
                onCancel = { problem = null; draft = null },
            )
        }
    }
    deleting?.let { schedule ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Delete schedule?") },
            text = { Text("${schedule.name} no longer runs. Work it already started stays.") },
            confirmButton = {
                TextButton(onClick = { deleting = null; change(BotAction.DeleteSchedule(schedule.id)) }, enabled = enabled) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ScheduleForm(
    draft: BotScheduleDraft,
    choices: BotChoices,
    enabled: Boolean,
    changing: Boolean,
    problem: String?,
    onDraft: (BotScheduleDraft) -> Unit,
    onSave: (BotScheduleDraft) -> Unit,
    onCancel: () -> Unit,
) {
    val name = remember { TextFieldState(draft.name) }
    val prompt = remember { TextFieldState(draft.prompt) }
    val every = remember { TextFieldState(draft.every) }
    val at = remember { TextFieldState(draft.at) }
    val zone = remember { TextFieldState(draft.zone) }
    val typed = draft.copy(
        name = name.text.toString().trim(),
        prompt = prompt.text.toString(),
        every = every.text.toString(),
        at = at.text.toString(),
        zone = zone.text.toString(),
    )
    OutlinedTextField(
        state = name,
        label = { Text("Schedule name") },
        modifier = Modifier.fillMaxWidth(),
        enabled = enabled,
        lineLimits = TextFieldLineLimits.SingleLine,
    )
    OutlinedTextField(
        state = prompt,
        label = { Text("Prompt") },
        modifier = Modifier.fillMaxWidth(),
        enabled = enabled,
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3),
    )
    EditorChoiceField("Runs as", draft.mode, choices.scheduleModes, enabled) { onDraft(draft.copy(mode = it)) }
    EditorChoiceField("Repeats", draft.trigger, choices.scheduleTriggers, enabled) { onDraft(draft.copy(trigger = it)) }
    if (draft.trigger == "weekly") {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (day in weekdays) {
                FilterChip(
                    selected = day in draft.days.split(','),
                    onClick = { onDraft(draft.copy(days = toggledDay(draft.days, day))) },
                    enabled = enabled,
                    label = { Text(day.replaceFirstChar(Char::uppercase)) },
                )
            }
        }
    }
    if (draft.trigger == "every") {
        OutlinedTextField(
            state = every,
            label = { Text("Interval") },
            supportingText = { Text("5 minutes to 24 hours, e.g. 30, 30m or 2h") },
            modifier = Modifier.fillMaxWidth(),
            enabled = enabled,
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    } else {
        OutlinedTextField(
            state = at,
            label = { Text("Time (HH:MM)") },
            supportingText = if (draft.trigger == "hourly") {
                { Text("Runs every hour at these minutes.") }
            } else null,
            modifier = Modifier.fillMaxWidth(),
            enabled = enabled,
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        OutlinedTextField(
            state = zone,
            label = { Text("Time zone") },
            placeholder = { Text("The work machine's zone") },
            modifier = Modifier.fillMaxWidth(),
            enabled = enabled,
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
    problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = { onSave(typed) }, enabled = enabled && typed.ready()) {
            Text(if (changing) "Saving…" else "Save schedule")
        }
        TextButton(onClick = onCancel, enabled = !changing) { Text("Cancel") }
    }
}
