package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.aikawa9376.tsumugi.core.readinessLine
import kotlinx.coroutines.delay

private val SWIPE_BACK_DISTANCE = 96.dp
private const val CLOCK_TICK_MS = 30_000L

/** What a session's or a task's details need to offer readiness: where it was read last, and how to open it. */
internal class ReadinessEntries(
    val hub: ReadinessHub,
    val machine: String?,
    val live: String?,
    val open: (ReadinessPlace) -> Unit,
)

internal val LocalReadinessEntries = compositionLocalOf<ReadinessEntries?> { null }

@Composable
private fun ReadinessMark.palette(): StatusPalette {
    val colors = LocalStatusColors.current
    return when (this) {
        ReadinessMark.Blocker -> colors.error
        ReadinessMark.Warning -> colors.attention
        ReadinessMark.Pending -> colors.working
        ReadinessMark.Okay -> colors.done
        ReadinessMark.Muted -> colors.idle
    }
}

/**
 * The row of a session's or task's details that opens its merge readiness, with the counts once they are read.
 * It reads nothing itself: it shows what the readiness screen last read.
 */
@Composable
internal fun ReadinessEntryRow(place: ReadinessPlace?, beforeOpen: () -> Unit, modifier: Modifier = Modifier) {
    val entries = LocalReadinessEntries.current ?: return
    val machine = entries.machine ?: return
    if (place == null) return
    // Drawn again whenever a reading changes.
    entries.hub.revision
    val controller = entries.hub.controller(machine, place.path)
    val view = controller.view(entries.live)
    val note = readinessEntryNote(view, readinessLine(view))
    Surface(
        onClick = {
            beforeOpen()
            entries.open(place)
        },
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            WorkspaceIcon(R.drawable.ic_list_check, Modifier.size(20.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Merge readiness", style = MaterialTheme.typography.titleSmall)
                if (note != null) {
                    val palette = note.mark.palette()
                    Text(
                        note.text, style = MaterialTheme.typography.bodySmall,
                        color = if (note.mark == ReadinessMark.Muted) MaterialTheme.colorScheme.onSurfaceVariant else palette.content,
                    )
                }
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReadinessScreen(
    screen: Screen,
    hub: ReadinessHub,
    place: ReadinessPlace,
    onBack: () -> Unit,
    onOpenPlace: (ReadinessPlace) -> Unit,
    onOpenReview: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val machine = screen.machine ?: return
    val controller = remember(hub, machine, place.path) { hub.controller(machine, place.path) }
    val live = screen.liveGeneration()
    // Drawn again whenever a reading changes.
    hub.revision
    var resumed by remember { mutableStateOf(false) }
    // What was read here is old once the app or this screen is left, which the model must be told.
    LifecycleResumeEffect(controller) {
        resumed = true
        onPauseOrDispose {
            resumed = false
            controller.leftForeground()
        }
    }
    LaunchedEffect(controller, live, resumed) {
        controller.keepFresh(live, resumed, start = { hub.start(controller, it) })
    }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    ForegroundPolling(Unit) {
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(CLOCK_TICK_MS)
        }
    }
    val view = controller.view(live)
    val line = readinessLine(view)
    val header = readinessHeader(view, line, nowMs)
    val snapshot = view.snapshotShown()
    val rows = snapshot?.let { readinessRows(it, view.isCurrent(), screen.sessions, screen.reviewSupported) }.orEmpty()
    val worktrees = snapshot?.let(::readinessWorktrees).orEmpty()
    val uri = LocalUriHandler.current
    val density = LocalDensity.current
    val goBack by rememberUpdatedState(onBack)
    val swipe = remember(density) { SwipeBack(with(density) { SWIPE_BACK_DISTANCE.toPx() }) }
    Scaffold(
        modifier = modifier,
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text("Merge readiness", maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            place.title, style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onBack) { WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back") }
                },
                actions = {
                    TextButton(onClick = { live?.let { hub.start(controller, it) } }, enabled = live != null && !header.refreshing) {
                        Text("Refresh")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            HorizontalDivider()
            LazyColumn(
                Modifier.fillMaxSize().draggable(
                    orientation = Orientation.Horizontal,
                    state = rememberDraggableState { swipe.pull(it) },
                    onDragStopped = { if (swipe.release()) goBack() },
                ),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                item(key = "header") { ReadinessHeaderCard(header) }
                if (worktrees.isNotEmpty()) {
                    item(key = "worktrees-title") {
                        Text(
                            "Worktrees", Modifier.padding(top = 6.dp).semantics { heading() },
                            style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    items(worktrees, key = { "worktree/${it.path}" }) { worktree ->
                        Surface(
                            onClick = { onOpenPlace(ReadinessPlace(worktree.path, worktree.title)) },
                            shape = MaterialTheme.shapes.small,
                            color = MaterialTheme.colorScheme.surfaceContainer,
                        ) {
                            Row(
                                Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                WorkspaceIcon(R.drawable.ic_git_branch, Modifier.size(18.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(worktree.title, style = MaterialTheme.typography.titleSmall)
                                    Text(
                                        worktree.detail, style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
                            }
                        }
                    }
                }
                if (rows.isNotEmpty()) {
                    item(key = "checks-title") {
                        Text(
                            "Checks", Modifier.padding(top = 6.dp).semantics { heading() },
                            style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    items(rows, key = { it.key }) { row ->
                        ReadinessRowCard(row) { action ->
                            when (action) {
                                is ReadinessAction.OpenUrl -> runCatching { uri.openUri(action.url) }
                                is ReadinessAction.OpenReview -> onOpenReview(action.session)
                                is ReadinessAction.OpenWorktree -> onOpenPlace(
                                    ReadinessPlace(
                                        action.path,
                                        snapshot?.worktrees?.firstOrNull { it.path == action.path }?.let(::worktreeTitle)
                                            ?: action.path,
                                    ),
                                )
                                is ReadinessAction.AtDesktop -> Unit
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ReadinessHeaderCard(header: ReadinessHeader) {
    val palette = header.mark.palette()
    Surface(color = palette.container, contentColor = palette.content, shape = MaterialTheme.shapes.medium) {
        Column(
            Modifier.fillMaxWidth().padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(header.text, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            header.caption?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
            header.head?.let {
                Text("HEAD $it", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
            if (header.refreshing) LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReadinessRowCard(row: ReadinessRow, onAction: (ReadinessAction) -> Unit) {
    val palette = row.mark.palette()
    val muted = row.mark == ReadinessMark.Muted
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = MaterialTheme.shapes.small,
    ) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    row.label, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                    color = if (muted) MaterialTheme.colorScheme.onSurfaceVariant else Color.Unspecified,
                )
                StatusBadge(row.status, palette.container, palette.content, Modifier.widthIn(max = 160.dp), pulse = row.mark == ReadinessMark.Pending)
            }
            row.text?.let {
                Text(
                    it, style = MaterialTheme.typography.bodyMedium,
                    color = if (muted) MaterialTheme.colorScheme.onSurfaceVariant else Color.Unspecified,
                )
            }
            for (note in row.notes) {
                Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (row.actions.isNotEmpty()) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (action in row.actions) {
                        if (action is ReadinessAction.AtDesktop) {
                            Text(
                                action.label, Modifier.padding(vertical = 8.dp),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        } else {
                            TextButton(onClick = { onAction(action) }) { Text(action.label) }
                        }
                    }
                }
            }
        }
    }
}
