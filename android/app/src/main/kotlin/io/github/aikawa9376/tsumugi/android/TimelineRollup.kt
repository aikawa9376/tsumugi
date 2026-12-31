package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.RollupCard
import io.github.aikawa9376.tsumugi.core.RollupStanding
import io.github.aikawa9376.tsumugi.core.RollupSummary
import io.github.aikawa9376.tsumugi.core.TimelineRollup
import io.github.aikawa9376.tsumugi.core.rollupCountRows

/** A row of the rollup as it is drawn: a card, or the count of finished nodes left out under one. */
internal sealed interface RollupItem {
    val key: String

    data class Card(val card: RollupCard, val unfolded: Boolean) : RollupItem {
        override val key get() = "rollup:${card.key}"
    }

    /** The finished children of the node at `depth - 1` that the host left out; the top level has depth 0. */
    data class More(val owner: String, val depth: Int, val count: UInt) : RollupItem {
        override val key get() = "rollup-more:$owner"
    }
}

/** Whether a card is unfolded: as the user left it, else as its standing starts it. */
internal fun isUnfolded(card: RollupCard, chosen: Map<String, Boolean>): Boolean = chosen[card.key] ?: card.open

internal fun standsOut(standing: RollupStanding): Boolean =
    standing == RollupStanding.AWAITING_USER || standing == RollupStanding.BLOCKED

internal fun needsClock(standing: RollupStanding): Boolean =
    standing == RollupStanding.RUNNING || standing == RollupStanding.AWAITING_USER || standing == RollupStanding.BLOCKED

/** The colour of a task's status as its agent recorded it: the timeline sends words, not a tone. */
internal fun timelineTaskTone(status: String): StatusTone = when (status) {
    "in progress" -> StatusTone.Working
    "completed" -> StatusTone.Done
    "blocked" -> StatusTone.Error
    else -> StatusTone.Idle
}

/** What a tap on the card's title opens: its session, or the summary of one that ended. A task not led yet has none. */
internal fun RollupCard.destination(): CatchUpDestination? =
    session?.let { CatchUpDestination.Session(it) } ?: code?.let { CatchUpDestination.Ended(it) }

/** The cards that are drawn, each followed, once unfolded, by the cards below it. */
internal fun rollupItems(rollup: TimelineRollup, chosen: Map<String, Boolean>): List<RollupItem> {
    val items = mutableListOf<RollupItem>()
    // The unfolded cards that the position is below, which say what was left out of them once left.
    val open = ArrayDeque<RollupCard>()
    var hiddenAt: UInt? = null
    fun leave(depth: UInt) {
        while (open.isNotEmpty() && open.last().depth >= depth) {
            val done = open.removeLast()
            if (done.cut > 0u) items += RollupItem.More(done.key, done.depth.toInt() + 1, done.cut)
        }
    }
    for (card in rollup.cards) {
        leave(card.depth)
        val hidden = hiddenAt
        if (hidden != null) {
            if (card.depth > hidden) continue
            hiddenAt = null
        }
        val unfolded = isUnfolded(card, chosen)
        items += RollupItem.Card(card, unfolded)
        if (unfolded) open.addLast(card) else hiddenAt = card.depth
    }
    leave(0u)
    if (rollup.cut > 0u) items += RollupItem.More("", 0, rollup.cut)
    return items
}

/** How long a card took until it ended, or has taken until now, in its largest two units. */
internal fun elapsedText(startedMs: ULong?, endedMs: ULong?, nowMs: Long): String? {
    val start = startedMs?.toLong() ?: return null
    val seconds = ((endedMs?.toLong() ?: nowMs) - start).coerceAtLeast(0) / 1000
    val minutes = seconds / 60
    return when {
        minutes < 1 -> "<1 min"
        minutes < 60 -> "$minutes min"
        minutes < 24 * 60 -> "${minutes / 60} h ${minutes % 60} min"
        else -> "${minutes / (24 * 60)} d ${minutes % (24 * 60) / 60} h"
    }
}

internal fun belowText(count: UInt): String? = if (count == 0u) null else "$count below"

/** How many finished ones were left out, as the row that says so reads. */
internal fun moreFinishedText(count: UInt): String = "$count more finished"

internal fun overallText(percent: UInt): String = "$percent%"

internal fun overallFraction(percent: UInt): Float = (percent.toFloat() / 100f).coerceIn(0f, 1f)

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun RollupSummaryBar(summary: RollupSummary, overall: UInt?, modifier: Modifier = Modifier) {
    val counts = rollupCountRows(summary)
    if (counts.isEmpty() && overall == null) return
    Column(
        modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
    ) {
        if (overall != null) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Progress", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(overallText(overall), style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold)
            }
            TimelineBar(overallFraction(overall), MaterialTheme.colorScheme.onSurfaceVariant)
        }
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
        ) {
            for (row in counts) StatusBadge("${row.label} ${row.count}", row.tone.toStatusTone())
        }
    }
}

@Composable
internal fun RollupMoreRow(more: RollupItem.More, modifier: Modifier = Modifier) {
    Text(
        moreFinishedText(more.count),
        modifier.padding(start = (more.depth.coerceAtMost(4) * 12 + 12).dp),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
internal fun RollupCardView(
    item: RollupItem.Card,
    nowMs: Long,
    onToggle: () -> Unit,
    onOpen: (CatchUpDestination) -> Unit,
) {
    val card = item.card
    val palette = LocalStatusColors.current.of(card.tone.toStatusTone())
    val prominent = standsOut(card.standing)
    val colors = MaterialTheme.colorScheme
    val target = card.destination()
    Surface(
        modifier = Modifier.padding(start = (card.depth.toInt().coerceAtMost(4) * 12).dp).fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        // What stands out does so by its edge: a fill of the state's colour would cover the page.
        color = colors.surfaceContainerLow,
        contentColor = colors.onSurface,
        border = when {
            prominent -> BorderStroke(1.5.dp, palette.content)
            card.standing == RollupStanding.FAILED -> BorderStroke(1.dp, palette.content.copy(alpha = 0.6f))
            else -> BorderStroke(1.dp, colors.outlineVariant)
        },
    ) {
        Column(Modifier.padding(start = TsumugiSpacing.lg, top = TsumugiSpacing.sm, end = TsumugiSpacing.xs, bottom = TsumugiSpacing.lg), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    card.title,
                    Modifier.weight(1f).heightIn(min = TsumugiSpacing.compactRow).let {
                        if (target == null) it else it.clickable(
                            role = Role.Button,
                            onClickLabel = if (target is CatchUpDestination.Ended) "Show what the session did" else "Open the session",
                        ) { onOpen(target) }
                    }.padding(vertical = TsumugiSpacing.md),
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                if (card.expandable) Box(
                    Modifier.size(TsumugiSpacing.touchTarget).clickable(
                        role = Role.Button,
                        onClickLabel = if (item.unfolded) "Fold" else "Unfold",
                        onClick = onToggle,
                    ).semantics { stateDescription = if (item.unfolded) "Unfolded" else "Folded" },
                    contentAlignment = Alignment.Center,
                ) {
                    WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(18.dp).rotate(if (item.unfolded) 180f else 0f))
                }
            }
            Row(
                Modifier.padding(end = TsumugiSpacing.md),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
            ) {
                Box(Modifier.weight(1f)) {
                    StatusBadge(
                        card.word, palette.container, palette.content,
                        pulse = card.tone.toStatusTone().pulses,
                    )
                }
                card.progressLabel?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
            card.percent?.let {
                TimelineBar(it.toFloat() / 100f, palette.content, modifier = Modifier.padding(end = TsumugiSpacing.md))
            }
            if (showCurrentStep(item.unfolded, card.steps.isNotEmpty())) {
                card.current?.let { CurrentStep(it, colors.surfaceContainerLow) }
            }
            val facts = listOfNotNull(
                if (card.task) "Task" else "Session",
                card.code,
                elapsedText(card.startedMs, card.endedMs, nowMs),
                belowText(card.below),
            )
            Text(
                facts.joinToString(" · "),
                Modifier.padding(end = TsumugiSpacing.md),
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
            )
            if (item.unfolded && card.steps.isNotEmpty()) {
                Column(Modifier.padding(end = TsumugiSpacing.md), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
                    TimelineSteps(card.steps, colors.surfaceContainerLow)
                }
            }
        }
    }
}
