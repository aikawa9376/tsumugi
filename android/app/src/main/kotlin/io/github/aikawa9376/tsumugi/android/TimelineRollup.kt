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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.LinearProgressIndicator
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
import kotlin.math.roundToInt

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

/** Whether a card calls for a look: it runs, is blocked or awaits the user. */
internal fun standsOut(standing: RollupStanding): Boolean = when (standing) {
    RollupStanding.RUNNING, RollupStanding.AWAITING_USER, RollupStanding.BLOCKED -> true
    RollupStanding.WAITING, RollupStanding.DONE, RollupStanding.FAILED -> false
}

internal fun standingTone(standing: RollupStanding): StatusTone = when (standing) {
    RollupStanding.RUNNING -> StatusTone.Working
    RollupStanding.AWAITING_USER -> StatusTone.Attention
    RollupStanding.BLOCKED, RollupStanding.FAILED -> StatusTone.Error
    RollupStanding.WAITING -> StatusTone.Idle
    RollupStanding.DONE -> StatusTone.Done
}

internal fun standingWord(card: RollupCard): String = card.word.replaceFirstChar(Char::uppercaseChar)

/** Whether a tap on the card's title opens a session: a task not led yet has none. */
internal fun canOpen(card: RollupCard): Boolean = card.session != null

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

/** The counts the summary shows, in the order they read, with what is zero left out. */
internal fun summaryCounts(summary: RollupSummary): List<Pair<RollupStanding, UInt>> = listOf(
    RollupStanding.RUNNING to summary.running,
    RollupStanding.AWAITING_USER to summary.awaitingUser,
    RollupStanding.BLOCKED to summary.blocked,
    RollupStanding.WAITING to summary.waiting,
    RollupStanding.DONE to summary.done,
    RollupStanding.FAILED to summary.failed,
).filter { it.second > 0u }

internal fun summaryWord(standing: RollupStanding): String = when (standing) {
    RollupStanding.RUNNING -> "running"
    RollupStanding.AWAITING_USER -> "awaiting you"
    RollupStanding.BLOCKED -> "blocked"
    RollupStanding.WAITING -> "waiting"
    RollupStanding.DONE -> "done"
    RollupStanding.FAILED -> "failed"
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
    val counts = summaryCounts(summary)
    if (counts.isEmpty() && overall == null) return
    val colors = LocalStatusColors.current
    Column(
        modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (overall != null) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Completed", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(overallText(overall), style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold)
            }
            LinearProgressIndicator(progress = { overallFraction(overall) }, modifier = Modifier.fillMaxWidth())
        }
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            for ((standing, count) in counts) {
                val palette = colors.of(standingTone(standing))
                StatusBadge("$count ${summaryWord(standing)}", palette.container, palette.content)
            }
        }
    }
}

@Composable
internal fun RollupMoreRow(more: RollupItem.More, modifier: Modifier = Modifier) {
    Text(
        moreFinishedText(more.count),
        modifier.padding(start = (more.depth.coerceAtMost(4) * 12 + 14).dp),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
internal fun RollupCardView(
    item: RollupItem.Card,
    nowMs: Long,
    onToggle: () -> Unit,
    onOpen: (String) -> Unit,
) {
    val card = item.card
    val palette = LocalStatusColors.current.of(standingTone(card.standing))
    val prominent = standsOut(card.standing)
    val colors = MaterialTheme.colorScheme
    val session = card.session
    Surface(
        modifier = Modifier.padding(start = (card.depth.toInt().coerceAtMost(4) * 12).dp).fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = if (prominent) palette.container else colors.surface,
        contentColor = if (prominent) palette.content else colors.onSurface,
        border = BorderStroke(if (prominent) 1.5.dp else 1.dp, if (prominent) palette.content else colors.outlineVariant),
    ) {
        Column(Modifier.padding(start = 14.dp, top = 6.dp, end = 4.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    card.title,
                    Modifier.weight(1f).heightIn(min = 40.dp).let {
                        if (session == null) it else it.clickable(
                            role = Role.Button,
                            onClickLabel = "Open the session",
                        ) { onOpen(session) }
                    }.padding(vertical = 8.dp),
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                    color = when {
                        prominent -> palette.content
                        session != null -> colors.primary
                        else -> colors.onSurface
                    },
                )
                Box(
                    Modifier.size(48.dp).clickable(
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
                Modifier.padding(end = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Box(Modifier.weight(1f)) {
                    StatusBadge(standingWord(card), if (prominent) colors.surface else palette.container, palette.content)
                }
                card.percent?.let {
                    Text(
                        "${it.roundToInt()}%",
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
            card.percent?.let {
                LinearProgressIndicator(
                    progress = { (it / 100.0).toFloat().coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth().padding(end = 10.dp),
                    color = palette.content,
                    trackColor = if (prominent) colors.surface else colors.surfaceContainerHigh,
                )
            }
            val facts = listOfNotNull(
                if (card.task) "Task" else "Session",
                card.code,
                elapsedText(card.startedMs, card.endedMs, nowMs),
                belowText(card.below),
            )
            Text(
                facts.joinToString(" · "),
                Modifier.padding(end = 10.dp),
                style = MaterialTheme.typography.bodySmall,
                color = if (prominent) palette.content else colors.onSurfaceVariant,
            )
            if (item.unfolded && card.steps.isNotEmpty()) {
                Column(Modifier.padding(end = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (step in card.steps) {
                        Row(
                            Modifier.padding(start = (step.depth.toInt().coerceAtMost(4) * 12).dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.Top,
                        ) {
                            Text(
                                step.title,
                                Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                            Text(
                                "${step.status.replaceFirstChar(Char::uppercaseChar)} · ${step.percent.roundToInt()}%",
                                modifier = Modifier.widthIn(max = 140.dp),
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                    }
                }
            }
        }
    }
}
