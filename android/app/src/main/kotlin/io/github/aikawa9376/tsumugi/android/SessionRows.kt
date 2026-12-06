package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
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
        val caption = tree.path(session).takeIf { it.isNotEmpty() }?.let(::lineage)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SessionCard(
                session, selectedId == session.session, caption,
                below = {
                    if (folded.isNotEmpty()) {
                        WorkerStrip(folded, open) { onToggle(session.session) }
                    }
                },
            ) { onOpen(session.session) }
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
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    for (worker in folded) Branch(worker, depth + 1)
                }
            }
        }
    }
}

/** What the workers of a row are, in a line of chips that opens them when tapped. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WorkerStrip(workers: List<SessionEntry>, open: Boolean, onToggle: () -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .heightIn(min = 32.dp)
            .clickable(role = Role.Button, onClickLabel = if (open) "Fold the workers" else "Show the workers", onClick = onToggle)
            .semantics { stateDescription = if (open) "Workers shown" else "Workers folded" },
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FlowRow(
            Modifier.weight(1f),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            for (worker in workers.take(MOST_CHIPS)) WorkerChip(worker, Modifier)
            if (workers.size > MOST_CHIPS) {
                Text(
                    "+${workers.size - MOST_CHIPS}", style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        WorkspaceIcon(
            R.drawable.ic_chevron_right,
            Modifier.size(17.dp).rotate(if (open) 90f else 0f),
        )
    }
}

/** A session's name with a dot in the colour of its status. */
@Composable
internal fun WorkerChip(worker: SessionEntry, modifier: Modifier, onClick: (() -> Unit)? = null) {
    val palette = LocalStatusColors.current.of(sessionStatus(worker).tone)
    Surface(
        modifier = if (onClick == null) modifier else modifier.clickable(role = Role.Button, onClick = onClick),
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Row(
            Modifier.padding(horizontal = 9.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(7.dp).background(palette.content, CircleShape))
            Text(
                worker.name, Modifier.widthIn(max = 140.dp),
                style = MaterialTheme.typography.labelMedium,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Above a conversation: the sessions that opened it, each a link, and the workers it opened. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SessionRelations(tree: SessionTree, session: SessionEntry, onOpen: (String) -> Unit) {
    val path = tree.path(session)
    val workers = tree.workers(session)
    if (path.isEmpty() && workers.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (path.isNotEmpty()) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                for (opener in path) {
                    Text(
                        opener.name,
                        Modifier.heightIn(min = 32.dp)
                            .clickable(role = Role.Button) { onOpen(opener.session) }
                            .padding(vertical = 6.dp),
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text("›", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(session.name, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (workers.isNotEmpty()) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Workers", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                for (worker in workers) WorkerChip(worker, Modifier) { onOpen(worker.session) }
            }
        }
    }
}
