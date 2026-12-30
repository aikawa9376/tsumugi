package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.height
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.VerticalDivider
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.SessionEntry

/** The most workers a row's strip names before it counts the rest. */
internal const val MOST_CHIPS = 4

/**
 * The rows of the session list. A worker folds into the row of the session that
 * opened it and opens under it at the full width of the list: a rail down the
 * left edge and the words of its caption, never an indent, tell how deep it is.
 */
internal class SessionRows(
    private val machine: String,
    private val tree: SessionTree,
    private val selectedId: String?,
    private val opened: List<String>,
    private val onToggle: (String) -> Unit,
    private val onOpen: (String) -> Unit,
) {
    @Composable
    fun Branch(session: SessionEntry, depth: Int) {
        val folded = tree.folded(session)
        val open = session.session in opened
        val caption = caption(tree, session)
        Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.blockGap)) {
            ReplySwipe(session.session) {
                SessionCard(
                    machine, session, selectedId == session.session, caption,
                    below = {
                        if (folded.isNotEmpty()) {
                            WorkerStrip(folded, open) { onToggle(session.session) }
                        }
                    },
                ) { onOpen(session.session) }
            }
            if (open && folded.isNotEmpty()) {
                val rail = MaterialTheme.colorScheme.outline.copy(alpha = 0.55f)
                // Each level's rail sits a little nearer the cards, in the gutter beside them.
                val inset = (14 - 4 * (depth + 1)).coerceAtLeast(3).dp
                Column(
                    Modifier.drawBehind {
                        val x = -inset.toPx()
                        drawLine(
                            rail, Offset(x, 0f), Offset(x, size.height),
                            strokeWidth = 2.5.dp.toPx(), cap = StrokeCap.Round,
                        )
                    },
                    verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.blockGap),
                ) {
                    for (worker in folded) Branch(worker, depth + 1)
                }
            }
        }
    }
}

internal fun chipOrder(workers: List<SessionEntry>): List<SessionEntry> =
    workers.sortedByDescending { sessionStatus(it).tone == StatusTone.Working }

/** What the workers of a row are, in a line of chips that opens them when tapped. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WorkerStrip(workers: List<SessionEntry>, open: Boolean, onToggle: () -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .heightIn(min = TsumugiSpacing.compactRow)
            .clickable(role = Role.Button, onClickLabel = if (open) "Fold the workers" else "Show the workers", onClick = onToggle)
            .semantics { stateDescription = if (open) "Workers shown" else "Workers folded" },
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FlowRow(
            Modifier.weight(1f),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            for (worker in chipOrder(workers).take(MOST_CHIPS)) WorkerChip(worker, Modifier)
            if (workers.size > MOST_CHIPS) {
                Text(
                    "+${workers.size - MOST_CHIPS}", style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        WorkspaceIcon(
            R.drawable.ic_chevron_right,
            Modifier.size(18.dp).rotate(if (open) 90f else 0f),
        )
    }
}

/** A session's name with a dot in the colour of its status. */
@Composable
internal fun WorkerChip(worker: SessionEntry, modifier: Modifier, onClick: (() -> Unit)? = null) {
    val tone = sessionStatus(worker).tone
    val palette = LocalStatusColors.current.of(tone)
    Surface(
        modifier = if (onClick == null) modifier else modifier.clickable(role = Role.Button, onClick = onClick),
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Row(
            Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StatusDot(palette.content, tone.pulses, diameter = 7.dp)
            Text(
                worker.name, Modifier.widthIn(max = 140.dp),
                style = MaterialTheme.typography.labelMedium,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/**
 * One row under a session's title: at the left end, pinned, the button of its ports, if it has
 * any; then the sessions that opened it, each a link, and the workers it opened as chips, all
 * scrolling sideways together; and at the right end, pinned, the icons that choose between the
 * conversation and the timeline.
 */
@Composable
internal fun WorkersRow(
    path: List<SessionEntry>,
    current: SessionEntry,
    workers: List<SessionEntry>,
    page: DetailPage,
    reviewFiles: UInt?,
    runningCount: Int,
    onPage: (DetailPage) -> Unit,
    onOpen: (String) -> Unit,
    ports: @Composable () -> Unit,
) {
    Row(Modifier.fillMaxWidth().height(TsumugiSpacing.sessionBarHeight), verticalAlignment = Alignment.CenterVertically) {
        ports()
        Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (path.isNotEmpty()) {
                for (opener in path) {
                    Text(
                        opener.name,
                        Modifier.heightIn(min = 32.dp)
                            .clickable(role = Role.Button) { onOpen(opener.session) }
                            .padding(vertical = TsumugiSpacing.md),
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                        maxLines = 1,
                    )
                    Text("›", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(current.name, style = MaterialTheme.typography.labelLarge, maxLines = 1)
                if (workers.isNotEmpty()) {
                    VerticalDivider(Modifier.padding(horizontal = 4.dp).height(18.dp))
                }
            }
            if (workers.isNotEmpty()) {
                Text("Workers", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                for (worker in workers) WorkerChip(worker, Modifier) { onOpen(worker.session) }
            }
        }
        if (path.isNotEmpty() || workers.isNotEmpty()) {
            VerticalDivider(Modifier.padding(horizontal = 8.dp).height(20.dp))
        }
        PageToggle(page, reviewFiles, runningCount, onPage)
    }
}

/** The review page's badge: nothing for no changed files, "99+" past 99. */
internal fun reviewBadge(files: UInt?): String? = when {
    files == null || files == 0u -> null
    files > 99u -> "99+"
    else -> files.toString()
}

@Composable
private fun PageToggle(page: DetailPage, reviewFiles: UInt?, runningCount: Int, onPage: (DetailPage) -> Unit) {
    // The badge sticks out past the last button's circle: room for it at the end.
    Row(
        Modifier.selectableGroup().padding(end = 8.dp),
    ) {
        for (entry in DetailPage.pages(reviewFiles != null)) {
            val selected = entry == page
            val colors = MaterialTheme.colorScheme
            val badge = when (entry) {
                DetailPage.Review -> reviewBadge(reviewFiles)
                DetailPage.Timeline -> reviewBadge(runningCount.toUInt())
                DetailPage.Conversation -> null
            }
            Box(
                Modifier.size(width = TsumugiSpacing.touchTarget, height = TsumugiSpacing.sessionBarHeight),
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    Modifier.matchParentSize()
                        .selectable(selected = selected, role = Role.Tab, onClick = { onPage(entry) })
                        .semantics {
                            contentDescription = when {
                                badge == null -> entry.label
                                entry == DetailPage.Timeline -> "${entry.label}, $badge running subagents"
                                else -> "${entry.label}, $badge changed files"
                            }
                        },
                )
                Box(
                    Modifier.size(TsumugiSpacing.pageSelectionSize).clip(CircleShape)
                        .background(if (selected) colors.primaryContainer else Color.Transparent),
                )
                BadgedBox(
                    badge = { if (badge != null) CountBadge(badge, colors.primary) },
                    modifier = Modifier.clearAndSetSemantics {},
                ) {
                    WorkspaceIcon(
                        when (entry) {
                            DetailPage.Conversation -> R.drawable.ic_message
                            DetailPage.Timeline -> R.drawable.ic_timeline_event
                            DetailPage.Review -> R.drawable.ic_file_pencil
                        },
                        Modifier.size(20.dp),
                        tint = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
                    )
                }
            }
        }
    }
}
