package io.github.aikawa9376.tsumugi.android

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ScheduleIcon
import io.github.aikawa9376.tsumugi.core.SessionSchedule

/** Removes the one-time schedule of this id; none while the work machine is not live. */
internal val LocalCancelWake = compositionLocalOf<((String) -> Unit)?> { null }

/** How many schedules show before the row that shows the rest. */
internal const val SCHEDULES_SHOWN = 3

internal fun shownSchedules(schedules: List<SessionSchedule>, all: Boolean): List<SessionSchedule> =
    if (all) schedules else schedules.take(SCHEDULES_SHOWN)

/** Only a one-time wake is cancelled from here; the others are edited with their bot. */
internal fun offersCancel(schedule: SessionSchedule): Boolean = schedule.once

/** When it next runs, or why it does not. */
internal fun scheduleTag(schedule: SessionSchedule, nowMs: Long): String {
    if (!schedule.enabled) return "Paused"
    if (schedule.heldMs != null) return "Waiting"
    val next = schedule.nextMs ?: return "Enabled"
    val ahead = until((next.toLong() - nowMs).coerceAtLeast(0))
    return if (schedule.once) ahead else "next $ahead"
}

/** What went wrong or what it waits for; null when nothing does. */
internal fun scheduleTrouble(schedule: SessionSchedule, nowMs: Long): String? {
    schedule.failedMs?.let { return "Last run failed · ${age(nowMs, it.toLong())}" }
    return schedule.heldMs?.let { "Waiting for input · ${age(nowMs, it.toLong())}" }
}

@DrawableRes
private fun scheduleIcon(icon: ScheduleIcon): Int = when (icon) {
    ScheduleIcon.CLOCK -> R.drawable.ic_clock
    ScheduleIcon.REFRESH -> R.drawable.ic_refresh
    ScheduleIcon.BELL_UP -> R.drawable.ic_bell_up
}

/** The session's schedules in its details; nothing for a session with none. */
@Composable
internal fun SessionSchedules(session: String, schedules: List<SessionSchedule>, onManage: (() -> Unit)?) {
    if (schedules.isEmpty()) return
    val colors = MaterialTheme.colorScheme
    val cancel = LocalCancelWake.current
    var all by rememberSaveable(session) { mutableStateOf(false) }
    var cancelling by remember(session) { mutableStateOf<SessionSchedule?>(null) }
    val nowMs = System.currentTimeMillis()
    Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Schedules", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleSmall)
            onManage?.let {
                TextButton(onClick = it, modifier = Modifier.heightIn(min = TsumugiSpacing.touchTarget)) {
                    Text("Manage", style = MaterialTheme.typography.labelLarge, color = colors.onSurfaceVariant)
                }
            }
        }
        Surface(
            shape = MaterialTheme.shapes.small,
            color = colors.surfaceContainerLow,
            border = BorderStroke(1.dp, colors.outlineVariant),
        ) {
            Column(Modifier.fillMaxWidth()) {
                shownSchedules(schedules, all).forEachIndexed { index, schedule ->
                    if (index > 0) HorizontalDivider(color = colors.outlineVariant)
                    ScheduleLine(schedule, nowMs, cancel?.takeIf { offersCancel(schedule) }?.let { { cancelling = schedule } })
                }
                if (!all && schedules.size > SCHEDULES_SHOWN) {
                    HorizontalDivider(color = colors.outlineVariant)
                    Box(
                        Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.touchTarget).clickable { all = true }
                            .padding(horizontal = TsumugiSpacing.lg),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        Text(
                            "Show all (${schedules.size})",
                            style = MaterialTheme.typography.labelLarge,
                            color = colors.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
    cancelling?.let { schedule ->
        AlertDialog(
            onDismissRequest = { cancelling = null },
            title = { Text("Cancel scheduled wake?") },
            text = { Text("${schedule.name} will not fire.") },
            confirmButton = {
                TextButton(onClick = { cancelling = null; cancel?.invoke(schedule.id) }, enabled = cancel != null) {
                    Text("Remove", color = colors.error)
                }
            },
            dismissButton = { TextButton(onClick = { cancelling = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ScheduleLine(schedule: SessionSchedule, nowMs: Long, onCancel: (() -> Unit)?) {
    val colors = MaterialTheme.colorScheme
    val status = LocalStatusColors.current
    var open by rememberSaveable(schedule.id) { mutableStateOf(false) }
    val tint = when {
        schedule.failedMs != null -> status.error.content
        schedule.heldMs != null -> status.attention.content
        !schedule.enabled -> colors.onSurfaceVariant.copy(alpha = 0.6f)
        else -> colors.onSurfaceVariant
    }
    Row(
        Modifier.fillMaxWidth().clickable { open = !open }.heightIn(min = TsumugiSpacing.touchTarget)
            .padding(horizontal = TsumugiSpacing.lg, vertical = TsumugiSpacing.blockGap),
        horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.blockGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        WorkspaceIcon(scheduleIcon(schedule.icon), Modifier.size(18.dp), tint = tint)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.tight)) {
            Text(
                schedule.name,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                color = if (schedule.enabled) colors.onSurface else colors.onSurfaceVariant,
            )
            Text("${schedule.kind} · ${schedule.cadence}", style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
            scheduleTrouble(schedule, nowMs)?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (schedule.failedMs != null) status.error.content else status.attention.content,
                )
            }
            if (open) {
                for (detail in listOfNotNull(schedule.prompt.ifBlank { null }, schedule.timezone, schedule.note)) {
                    Text(detail, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                }
            }
        }
        Text(
            scheduleTag(schedule, nowMs),
            style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"),
            color = colors.onSurfaceVariant,
        )
        onCancel?.let {
            IconButton(onClick = it, modifier = Modifier.size(TsumugiSpacing.touchTarget)) {
                WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Cancel wake")
            }
        }
    }
}
