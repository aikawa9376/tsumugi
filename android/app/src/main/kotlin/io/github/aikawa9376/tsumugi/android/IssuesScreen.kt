package io.github.aikawa9376.tsumugi.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.issueMoves
import io.github.aikawa9376.tsumugi.core.PredecessorDraft
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.maxTaskTitleChars
import kotlinx.coroutines.flow.collect

/** What the issues screen asks of the model, for the group an issue is written in. */
internal class IssueActions(
    val open: (IssueSlot) -> Unit,
    val edit: (IssueSlot, String?, String?) -> Unit,
    val save: (IssueSlot) -> Unit,
    val saveAsNew: (IssueSlot) -> Unit,
    val discard: (IssueSlot) -> Unit,
    val hide: (IssueEntry, (IssueOutcome) -> Unit) -> Unit,
    val move: (IssueEntry, IssueMove, (IssueOutcome) -> Unit) -> Unit,
    val setPredecessors: (IssueEntry, PredecessorDraft, (IssueOutcome) -> Unit) -> Unit,
    val pickImage: (IssueSlot, ImageSource) -> Unit,
    val removeImage: (IssueSlot, DraftAttachment) -> Unit,
    val replaceImage: (IssueSlot, DraftImage, DraftImage) -> Unit,
    val showTaskUsage: (String?) -> Unit,
    val showIssuePulls: (List<String>) -> Unit,
    val bulk: (BulkAction, List<BulkTarget>, (Int) -> Unit, (List<BulkReport>) -> Unit) -> Unit,
)

internal class IssueNavigator(
    val compose: (IssueSlot) -> Unit,
    val show: (String) -> Unit,
    val hide: (IssueEntry) -> Unit,
    val hideFailure: String?,
    val visiblePullRows: (List<String>) -> Unit,
    val bulk: IssueBulk,
    /** Closes what is open over the screen; what was written stays. */
    val dismiss: () -> Unit,
)

internal fun issuePathAfterOpening(path: ArrayList<String>, id: String): ArrayList<String> =
    if (path.lastOrNull() == id) path else ArrayList(path + id)

internal fun issuePathAfterBack(path: ArrayList<String>): ArrayList<String> = ArrayList(path.dropLast(1))

/**
 * An issue and the group it is in. Compared by what it is, never by what it holds: each holds its whole group, so
 * comparing two boards' worth by value reads every issue once for every issue, which held the main thread for
 * over half a second at each update.
 */
private class IssueDetails(val group: IssueGroup, val issue: IssueEntry, val hidden: Boolean)

@Composable
internal fun WithIssueSheets(
    screen: Screen,
    actions: IssueActions,
    onAskBot: (BotRequest) -> Unit,
    content: @Composable (IssueNavigator) -> Unit,
) {
    val machine = screen.machine ?: return
    val board = screen.board
    val live = screen.standing == Standing.Live
    var composing by rememberSaveable(machine) { mutableStateOf<String?>(null) }
    var viewing by rememberSaveable(machine) { mutableStateOf(arrayListOf<String>()) }
    var hideFailure by remember(machine) { mutableStateOf<String?>(null) }
    var selection by rememberSaveable(machine, stateSaver = SelectionSaver) { mutableStateOf(IssueSelection()) }
    var notice by remember(machine) { mutableStateOf<String?>(null) }
    var bulkDialog by remember(machine) { mutableStateOf<BulkDialog?>(null) }
    val context = LocalContext.current
    val details = remember(board) {
        buildMap {
            for (group in board?.groups.orEmpty()) {
                for (issue in group.issues) put(issue.id, IssueDetails(group, issue, hidden = false))
            }
            for (group in board?.hiddenGroups.orEmpty()) {
                for (issue in group.issues) put(issue.id, IssueDetails(group, issue, hidden = true))
            }
        }
    }
    // What is being changed about what an issue follows stays while its details are closed or another issue is opened.
    var edits by remember(machine) { mutableStateOf(emptyMap<String, PredecessorEdit>()) }
    val rules = PredecessorRules.native
    val editsOf: (String, (PredecessorEdit?) -> PredecessorEdit?) -> Unit = { id, change ->
        val next = change(edits[id])
        edits = if (next == null) edits - id else edits + (id to next)
    }
    val savePredecessors: (IssueEntry) -> Unit = { issue ->
        val current = edits[issue.id]
        if (current != null && live && current.canSave(issue, live, rules)) {
            val sent = current.sending()
            edits = edits + (issue.id to sent)
            actions.setPredecessors(issue, sent.draft) { outcome ->
                // The answer settles the edit as it is now; none when it was saved.
                editsOf(issue.id) { it?.settled(outcome) }
            }
        }
    }
    val numbers = remember(board) {
        details.values.filter { it.issue.number != 0uL }.associate { it.issue.number to it.issue.id }
    }
    val path = viewing.filter(details::containsKey)
    val show: (String) -> Unit = {
        hideFailure = null
        viewing = issuePathAfterOpening(ArrayList(viewing.filter(details::containsKey)), it)
    }
    val close = {
        hideFailure = null
        viewing = issuePathAfterBack(ArrayList(viewing.filter(details::containsKey)))
    }
    val dismiss = {
        hideFailure = null
        viewing = arrayListOf()
        composing = null
    }
    val compose: (IssueSlot) -> Unit = { slot ->
        actions.open(slot)
        composing = slot.key(machine)
    }
    val hide: (IssueEntry) -> Unit = { issue ->
        hideFailure = null
        actions.hide(issue) { outcome ->
            hideFailure = hideNote(outcome)
            if (hideFailure == null && viewing.lastOrNull() == issue.id) close()
        }
    }
    // One object while the numbers stay: every paragraph drawn reads it.
    val showNow by rememberUpdatedState(show)
    val links = remember(numbers) { IssueLinks(numbers.keys) { number -> numbers[number]?.let(showNow) } }
    // Whatever left the board, or was taken off the lists elsewhere, is no longer chosen.
    LaunchedEffect(board) { selection = selection.kept(board?.groups.orEmpty()) }
    val bulk = IssueBulk(
        selection = selection,
        change = { update ->
            notice = null
            selection = update(selection)
        },
        askBot = onAskBot,
        copy = { issues ->
            val copy = copyNumbers(issues)
            notice = if (copy.text.isEmpty()) "None of the selected issues has a number to copy." else {
                copyToClipboard(context, copy.text)
                "Copied ${copy.text}." + if (copy.withoutNumber > 0) {
                    " ${copy.withoutNumber} without a number left out."
                } else ""
            }
        },
        confirm = { action, issues -> bulkDialog = BulkDialog.Confirm(action, bulkTargets(issues)) },
        notice = notice,
    )
    val runBulk = { action: BulkAction, targets: List<BulkTarget> ->
        bulkDialog = BulkDialog.Running(action, targets, 0)
        actions.bulk(
            action, targets,
            { count -> (bulkDialog as? BulkDialog.Running)?.let { bulkDialog = it.copy(done = count) } },
            { reports ->
                // What was changed leaves the selection; the rest stays to be tried again.
                selection = selection.without(reports.succeeded())
                bulkDialog = BulkDialog.Results(action, reports)
            },
        )
    }
    var visiblePullRows by remember(machine) { mutableStateOf(emptyList<String>()) }
    val written = board?.let { slotWritten(machine, it, composing) }
    val shown = path.lastOrNull()?.let(details::get)
    val detailPullRow = shown?.issue?.takeIf { written == null && it.pullRequests.isNotEmpty() }?.id
    LaunchedEffect(machine, visiblePullRows, detailPullRow) {
        actions.showIssuePulls((visiblePullRows + listOfNotNull(detailPullRow)).distinct())
    }
    DisposableEffect(machine) {
        onDispose { actions.showIssuePulls(emptyList()) }
    }
    CompositionLocalProvider(LocalIssueLinks provides links) {
        content(IssueNavigator(compose, show, hide, hideFailure, { visiblePullRows = it }, bulk, dismiss))
        bulkDialog?.let { dialog ->
            BulkDialogs(
                dialog, board, live, IssueRules.native,
                onConfirm = runBulk,
                onRetry = { action, targets -> bulkDialog = BulkDialog.Confirm(action, targets) },
                onDismiss = { bulkDialog = null },
            )
        }
        if (written != null) {
            ComposeSheet(
                slot = written,
                draft = composing?.let { screen.issueDrafts[it] },
                connected = live,
                actions = actions,
                onClose = { composing = null },
            )
        } else {
            if (shown != null) key(shown.issue.id) {
                if (shown.group.kind == GroupKind.PROJECT) {
                    DisposableEffect(machine, shown.issue.id) {
                        actions.showTaskUsage(shown.issue.id)
                        onDispose { actions.showTaskUsage(null) }
                    }
                }
                val dependencies = DependencyView(
                    board = board,
                    lookup = { details[it]?.issue },
                    connected = live,
                    edit = edits[shown.issue.id],
                    onEdit = { change -> editsOf(shown.issue.id, change) },
                    onSave = { savePredecessors(shown.issue) },
                    onOpen = show,
                )
                IssueDetailSheet(
                    shown.group, shown.issue, live, shown.hidden, hideFailure, dependencies,
                    onAskBot = { group, issue ->
                        viewing = arrayListOf()
                        onAskBot(BotRequest(group, askBotText(issue)))
                    },
                    onHide = { hide(shown.issue) },
                    onEdit = {
                        compose(IssueSlot(shown.group, shown.issue))
                        close()
                    },
                    onClose = close,
                )
            }
        }
    }
}

@Composable
internal fun IssuesScreen(
    screen: Screen,
    navigation: IssueNavigator,
    filter: IssueFilter,
    onFilter: (IssueFilter) -> Unit,
    modifier: Modifier = Modifier,
    drawerOpen: Boolean = false,
) {
    val live = screen.standing == Standing.Live
    val board = screen.board
    val groups = remember(board, filter) { visibleGroups(board?.groups.orEmpty(), filter) }
    val list = rememberLazyListState()
    LaunchedEffect(groups, list) {
        snapshotFlow {
            visibleIssuePullRows(groups, list.layoutInfo.visibleItemsInfo.mapTo(mutableSetOf()) { it.key })
        }.collect { navigation.visiblePullRows(it) }
    }
    DisposableEffect(Unit) {
        onDispose { navigation.visiblePullRows(emptyList()) }
    }
    val bulk = navigation.bulk
    val selection = bulk.selection
    // What the switch at the top leaves out is not chosen either.
    LaunchedEffect(groups) { bulk.change { it.kept(groups) } }
    BackHandler(enabled = selection.active && !drawerOpen) { bulk.change { it.cancelled() } }
    val haptics = LocalHapticFeedback.current

    Column(modifier.fillMaxSize()) {
        if (selection.active) {
            SelectionBar(selection, groups, bulk)
        } else {
            PageHeading("Issues") {
                TextButton(
                    onClick = { bulk.change { it.start() } },
                    enabled = groups.any { it.issues.isNotEmpty() },
                ) { Text("Select") }
            }
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
            IssueFilter.entries.forEachIndexed { index, option ->
                SegmentedButton(
                    selected = filter == option,
                    onClick = { onFilter(option) },
                    shape = SegmentedButtonDefaults.itemShape(index, IssueFilter.entries.size),
                    label = { Text(option.label) },
                )
            }
        }
        navigation.hideFailure?.let {
            Text(
                it, Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error,
            )
        }
        if (groups.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(top = 24.dp), contentAlignment = Alignment.TopCenter) {
                WorkspaceEmpty(
                    R.drawable.ic_list_check,
                    if (board == null) "No issues received yet" else "No groups to show",
                    detail = if (board == null) "They appear once the machine has told of its work." else null,
                    kind = Kind.Issue,
                )
            }
        } else {
            LazyColumn(
                state = list,
                modifier = Modifier.fillMaxWidth().weight(1f),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (group in groups) {
                    item(key = "group/${group.kind}/${group.key}") {
                        GroupHeader(group, enabled = live, Modifier.padding(top = 8.dp)) {
                            navigation.compose(IssueSlot(group))
                        }
                    }
                    if (group.issues.isEmpty()) {
                        item(key = "empty/${group.kind}/${group.key}") {
                            Text(
                                "Nothing here yet.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                    items(group.issues, key = { issueRowKey(group, it) }) { issue ->
                        IssueRow(
                            issue, live,
                            selecting = selection.active,
                            checked = selection.contains(group, issue.id),
                            onHide = { navigation.hide(issue) },
                            onToggle = { bulk.change { it.toggle(group, issue) } },
                            onSelect = {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                bulk.change { it.toggle(group, issue) }
                            },
                        ) { navigation.show(issue.id) }
                    }
                }
            }
        }
        if (selection.active) SelectionActions(selection, groups, live, bulk)
    }
}

/** The new issue or the edit being written under `key`, while the group still takes it and the issue is not at work. */
private fun slotWritten(machine: String, board: Board, key: String?): IssueSlot? {
    if (key == null) return null
    for (group in board.groups) {
        if (issueDraftKey(machine, group.kind, group.key) == key) return IssueSlot(group)
        val issue = group.issues.firstOrNull { it.sheetable() && issueEditKey(machine, it.id) == key }
        if (issue != null) return IssueSlot(group, issue)
    }
    return null
}

private fun groupKind(kind: GroupKind): Kind = if (kind == GroupKind.PROJECT) Kind.Project else Kind.Repo

@Composable
private fun GroupHeader(group: IssueGroup, enabled: Boolean, modifier: Modifier, onAdd: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        KindTile(groupKind(group.kind))
        Column(Modifier.weight(1f).padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
            Text(
                group.name, Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            val where = when {
                group.archived -> "${groupKindLabel(group.kind)} · archived"
                group.kind == GroupKind.DIRECTORY -> "${groupKindLabel(group.kind)} · ${group.directory.orEmpty()}"
                else -> groupKindLabel(group.kind)
            }
            Text(
                where, style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
        if (group.showsAdd()) {
            IconButton(onClick = onAdd, enabled = enabled) {
                WorkspaceIcon(
                    R.drawable.ic_plus,
                    description = "Add ${if (group.kind == GroupKind.PROJECT) "a task" else "an issue"} to ${group.name}",
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun IssueRow(
    issue: IssueEntry,
    connected: Boolean,
    selecting: Boolean,
    checked: Boolean,
    onHide: () -> Unit,
    onToggle: () -> Unit,
    onSelect: () -> Unit,
    onOpen: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = Modifier.fillMaxWidth().combinedClickable(
            onClickLabel = if (selecting) "Check or uncheck" else null,
            onLongClickLabel = if (selecting) null else "Select",
            onClick = if (selecting) onToggle else onOpen,
            onLongClick = if (selecting) null else onSelect,
        ).semantics { role = if (selecting) Role.Checkbox else Role.Button },
        shape = MaterialTheme.shapes.medium,
        color = if (checked) colors.secondaryContainer else colors.surface,
        border = BorderStroke(if (checked) 2.dp else 1.dp, if (checked) colors.primary else colors.outlineVariant),
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.Top,
        ) {
            if (selecting) Checkbox(checked = checked, onCheckedChange = null)
            IssueNumber(issue, Modifier.widthIn(min = 48.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(issue.title, style = MaterialTheme.typography.titleSmall, maxLines = 3, overflow = TextOverflow.Ellipsis)
                IssueFacts(issue)
                for (pull in issue.pullRequests) PullRequestRow(pull, showTitle = false)
            }
            // Nothing is taken off by a tap meant to check a row.
            if (!selecting) {
                IconButton(onClick = onHide, enabled = connected && issue.hideable(), modifier = Modifier.size(TsumugiSpacing.touchTarget)) {
                    WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp), description = "Take ${issueTag(issue) ?: issue.title} off the list")
                }
            }
        }
    }
}

@Composable
private fun IssueNumber(issue: IssueEntry, modifier: Modifier = Modifier) {
    Text(
        issueTag(issue) ?: "–", modifier,
        style = MaterialTheme.typography.titleMedium, fontFamily = FontFamily.Monospace,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun IssueFacts(issue: IssueEntry) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        val tone = issue.tone.toStatusTone()
        if (tone == StatusTone.Attention) {
            StatusWords(issue.label, tone)
        } else {
            val palette = LocalStatusColors.current.of(tone)
            StatusBadge(issue.label, palette.container, palette.content, pulse = issue.pulse)
        }
        issue.workingSinceMs?.let { WorkElapsed(it) }
        priorityLabel(issue.priority)?.let {
            Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        issue.requestedBy?.let {
            Text("Requested by $it", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (issue.waitingOn.isNotEmpty()) {
            Text(
                "Waits for ${issue.waitingOn.joinToString(", ") { if (it > 0uL) "#$it" else "an issue" }}",
                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.tertiary,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun IssueDetailSheet(
    group: IssueGroup,
    issue: IssueEntry,
    connected: Boolean,
    hidden: Boolean,
    hideFailure: String?,
    dependencies: DependencyView,
    onAskBot: (IssueGroup, IssueEntry) -> Unit,
    onHide: () -> Unit,
    onEdit: () -> Unit,
    onClose: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp).padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Top) {
                IssueNumber(issue)
                Text(issue.title, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                KindIcon(groupKind(group.kind), 16.dp)
                Text(
                    "${groupKindLabel(group.kind)} · ${group.name}",
                    style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            IssueFacts(issue)
            val openUsageGuard = LocalOpenUsageGuard.current
            LocalHeldStarts.current.starts.ofIssue(issue.id)?.let { held ->
                HeldStartCard(held, onOpenSettings = openUsageGuard?.let { open -> { onClose(); open() } })
            }
            ReadinessEntryRow(taskReadinessPlace(issue), beforeOpen = onClose)
            for (pull in issue.pullRequests) PullRequestRow(pull, showTitle = false, beforeReview = onClose)
            issue.consumption?.let { ConsumptionFacts(it) }
            issue.keptWorktrees.forEach { reason ->
                Text(reason, style = MaterialTheme.typography.bodyMedium)
            }
            issue.error?.let {
                Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small) {
                    Text(
                        it, Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onErrorContainer,
                    )
                }
            }
            if (issue.body.isNotBlank()) {
                MarkdownText(issue.body)
            } else {
                Text("No request written.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Dependencies(issue, dependencies)
            FilledTonalButton(onClick = { onAskBot(group, issue) }, enabled = connected, modifier = Modifier.fillMaxWidth()) {
                KindIcon(Kind.Bot, 18.dp, enabled = connected)
                Text("Ask a bot", Modifier.padding(start = 8.dp))
            }
            Text(
                "A bot starts it on the work machine. Nothing is sent until you send the message.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (!hidden && issue.sheetable()) {
                OutlinedButton(onClick = onEdit, enabled = connected, modifier = Modifier.fillMaxWidth()) {
                    WorkspaceIcon(R.drawable.ic_pencil, Modifier.size(18.dp))
                    Text("Edit", Modifier.padding(start = 8.dp))
                }
            }
            if (hidden) {
                Text("Taken off the lists.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                OutlinedButton(onClick = onHide, enabled = connected && issue.hideable(), modifier = Modifier.fillMaxWidth()) {
                    WorkspaceIcon(R.drawable.ic_x, Modifier.size(18.dp))
                    Text("Hide", Modifier.padding(start = 8.dp))
                }
                Text(
                    if (issue.hideable()) "Takes it off the lists here and in the window. It is not deleted."
                    else "It is at work, so it cannot be taken off the list.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                hideFailure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ComposeSheet(
    slot: IssueSlot,
    draft: IssueDraft?,
    connected: Boolean,
    actions: IssueActions,
    onClose: () -> Unit,
) {
    // The draft is gone once the issue is saved; the one frame before it is made is not that.
    var seen by remember { mutableStateOf(false) }
    LaunchedEffect(draft == null) {
        if (draft != null) seen = true else if (seen) onClose()
    }
    val group = slot.group
    val editing = slot.issue != null
    val task = group.kind == GroupKind.PROJECT
    val most = remember { maxTaskTitleChars().toInt() }
    val shown = draft ?: IssueDraft("")
    val fieldKey = draft?.id
    val titleField = rememberSyncedTextFieldState(
        key = fieldKey,
        text = shown.title,
        onUserEdit = { actions.edit(slot, it, null) },
    )
    val bodyField = rememberSyncedTextFieldState(
        key = fieldKey,
        text = shown.body,
        onUserEdit = { actions.edit(slot, null, it) },
    )
    val unsure = shown.note is IssueNote.Unknown
    // Only an issue still open has its words changed; any other shows them.
    val wordsChange = slot.issue?.editable() ?: true
    val locked = shown.locked || draft == null || !wordsChange
    val savable by remember(titleField, shown, group.kind, most) {
        derivedStateOf { shown.copy(title = titleField.text).savable(group.kind, most) }
    }
    val canSave = connected && wordsChange && draft != null && savable
    fun flushFields() {
        titleField.flush { actions.edit(slot, it, null) }
        bodyField.flush { actions.edit(slot, null, it) }
    }
    val saveNow = {
        flushFields()
        actions.save(slot)
    }
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().imePadding().navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp).padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                slot.issue?.let { "Edit ${issueTag(it) ?: it.title}" }
                    ?: "${if (task) "New task" else "New issue"} in ${group.name}",
                Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge,
            )
            slot.issue?.let { StateMenu(it, connected, actions.move) }
            IssueTitleField(titleField, group.kind, most, locked)
            OutlinedTextField(
                state = bodyField.state,
                label = { Text("Request") },
                lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 4, maxHeightInLines = 10),
                readOnly = locked,
                modifier = Modifier.fillMaxWidth(),
            )
            if (wordsChange) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    AttachImageButton(
                        enabled = draft != null && draft.attachments.canChoose(draft.locked),
                        canTakeImage = draft != null && draft.attachments.canAttach(draft.locked),
                        onPick = { actions.pickImage(slot, it) },
                    )
                    Text(
                        "Images and files are saved on the work machine and named in the request.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                ComposerImages(
                    shown.attachments, locked, compactHeight = false,
                    onRemove = { actions.removeImage(slot, it) },
                    onReplace = { old, new -> actions.replaceImage(slot, old, new) },
                )
            } else {
                Text(
                    "Only an open issue's words can be changed. Reopen it to change them.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            shown.note?.let { note ->
                val (words, color) = when (note) {
                    is IssueNote.NotSaved -> "Not saved. ${note.why}" to MaterialTheme.colorScheme.error
                    is IssueNote.Refused -> "The work machine refused it. ${note.why}" to MaterialTheme.colorScheme.error
                    is IssueNote.Unknown -> "It may have been saved, but the answer was lost. ${note.why}" to MaterialTheme.colorScheme.tertiary
                }
                Text(words, style = MaterialTheme.typography.bodySmall, color = color)
            }
            if (!connected) {
                Text(
                    "Reconnect to save it.", style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(
                    onClick = {
                        actions.discard(slot)
                        onClose()
                    },
                    enabled = !shown.sending,
                ) { Text(if (wordsChange) "Discard" else "Close") }
                Box(Modifier.weight(1f))
                if (!wordsChange) {
                    // Nothing to save: the words are only shown.
                } else if (unsure) {
                    if (!editing) OutlinedButton(onClick = { flushFields(); actions.saveAsNew(slot) }) { Text("Save as new") }
                    FilledTonalButton(onClick = saveNow, enabled = canSave) { Text("Ask again") }
                } else {
                    Button(onClick = saveNow, enabled = canSave) {
                        Text(if (shown.sending) "Saving…" else "Save")
                    }
                }
            }
        }
    }
}

@Composable
private fun IssueTitleField(titleField: SyncedTextField, kind: GroupKind, most: Int, locked: Boolean) {
    val remaining = titleLeft(titleField.text, kind, most)
    OutlinedTextField(
        state = titleField.state,
        label = { Text("Title") },
        lineLimits = TextFieldLineLimits.SingleLine,
        readOnly = locked,
        isError = remaining != null && remaining < 0,
        supportingText = if (remaining != null) {
            { Text(if (remaining >= 0) "$remaining characters left" else "${-remaining} characters too many") }
        } else null,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** The state of an issue, with the moves its state offers, each asked of the work host as soon as it is chosen. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun StateMenu(
    issue: IssueEntry,
    connected: Boolean,
    move: (IssueEntry, IssueMove, (IssueOutcome) -> Unit) -> Unit,
) {
    val moves = issueMoves(issue.state)
    var expanded by remember { mutableStateOf(false) }
    var moving by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    val enabled = connected && moves.isNotEmpty() && !moving
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        ExposedDropdownMenuBox(expanded = expanded && enabled, onExpandedChange = { expanded = it && enabled }) {
            OutlinedTextField(
                value = stateLabel(issue.state),
                onValueChange = {},
                readOnly = true,
                enabled = enabled,
                singleLine = true,
                label = { Text("State") },
                trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded && enabled) },
                modifier = Modifier.menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable).fillMaxWidth(),
            )
            DropdownMenu(expanded = expanded && enabled, onDismissRequest = { expanded = false }) {
                for (to in moves) {
                    DropdownMenuItem(
                        text = { Text(to.label()) },
                        onClick = {
                            expanded = false
                            moving = true
                            note = null
                            move(issue, to) { outcome ->
                                moving = false
                                note = moveNote(outcome)
                            }
                        },
                    )
                }
            }
        }
        if (moves.isEmpty()) {
            Text(
                "It is at work, so its state cannot be changed.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    }
}
