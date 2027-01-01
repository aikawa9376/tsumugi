package io.github.aikawa9376.tsumugi.android

import android.text.format.DateUtils
import androidx.compose.foundation.layout.height
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import io.github.aikawa9376.tsumugi.core.CurrentStep as StepInfo
import androidx.compose.foundation.clickable
import io.github.aikawa9376.tsumugi.core.SubagentEntry
import io.github.aikawa9376.tsumugi.core.TimelineCards
import io.github.aikawa9376.tsumugi.core.TimelineTree
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LocalContentColor
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.canInterruptSession
import io.github.aikawa9376.tsumugi.core.queuePanel
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.PromptCommand
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.TimelineRollup
import io.github.aikawa9376.tsumugi.core.TimelineTask
import kotlin.math.roundToInt

private val SWIPE_BACK_DISTANCE = 96.dp

internal fun offersComposerSideChat(offered: Boolean, sendEnabled: Boolean): Boolean = offered && sendEnabled

/** Whether the prompt box shows: there is something to answer, to send or to pick for it. */
internal fun showsComposer(waited: Boolean, hasWords: Boolean, dictating: Boolean, history: Boolean, draft: Draft): Boolean =
    waited || hasWords || dictating || history || draft.images.isNotEmpty() || draft.files.isNotEmpty() ||
        draft.preparingImage || draft.imageProblem != null || draft.sending || draft.delivery != null

internal fun waitingInComposer(target: PromptTarget?, timeline: Boolean): Boolean =
    target?.wait != null && !timeline

@Composable
internal fun SessionPane(
    screen: Screen,
    session: SessionEntry?,
    selection: SessionKey,
    showTitle: Boolean,
    modifier: Modifier,
    draftFields: DraftFields,
    onPickImage: (SessionKey, ImageSource) -> Unit,
    onRemoveImage: (SessionKey, DraftAttachment) -> Unit,
    onReplaceImage: (SessionKey, DraftImage, DraftImage) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
    onChoose: (SessionKey, ULong, List<QuestionChoice>, List<String>?) -> Unit,
    onOpenSession: (String) -> Unit,
    onOpenEnded: (String) -> Unit,
    onClose: () -> Unit,
    requestedPage: DetailPage? = null,
    onPageOpened: () -> Unit = {},
) {
    val detail = screen.detail?.takeIf { it.session == selection.session }
    val tree = remember(screen.sessions) { SessionTree(screen.sessions) }
    val openTarget by rememberUpdatedState<(CatchUpDestination) -> Unit> { target ->
        when (target) {
            is CatchUpDestination.Session -> onOpenSession(target.id)
            is CatchUpDestination.Ended -> onOpenEnded(target.code)
            else -> Unit
        }
    }
    val sessionsNow by rememberUpdatedState(screen.sessions)
    val codes = remember(screen.sessions, detail?.endedCodes) { sessionCodes(screen.sessions, detail) }
    // One object while the codes stay: every paragraph drawn reads it.
    val sessionLinks = remember(codes) { SessionLinks(codes) { openTarget(sessionByCode(it, sessionsNow)) } }
    val reviewActions = LocalReviewActions.current
    val onPause = LocalPauseSession.current
    val connected = screen.standing == Standing.Live
    val liveSource = if (screen.reviewSupported && session != null) {
        screen.generation?.let { ReviewSource(selection, it, session.cwd, selection in screen.reviewUncommitted) }
    } else null
    val keptSource = remember(selection) { arrayOfNulls<ReviewSource>(1) }
    if (liveSource != null) keptSource[0] = liveSource
    val reviewSource = shownReviewSource(liveSource, keptSource[0], connected && screen.generation != null)
    // The button's number is that of the whole change, so choosing a range does not restart it.
    val countSource = reviewSource?.copy(uncommittedOnly = false)
    var changedFiles by remember(selection, countSource?.directory) { mutableStateOf<UInt?>(null) }
    val activeNow by rememberUpdatedState(reviewActive(session?.state, session?.workingSinceMs != null))
    ForegroundPolling(countSource, reviewActions, connected) {
        if (countSource != null && reviewActions != null && connected) {
            while (true) {
                val active = activeNow
                val next = reviewPoll(changedFiles, reviewActions.count(countSource), active)
                changedFiles = next.count
                if (next.refresh == ReviewRefresh.Stop) break
                suspend fun awaitChange() {
                    snapshotFlow { activeNow }.first { next.refresh.wakes(active, it) }
                }
                val interval = next.refresh.delayMs
                if (interval == null) awaitChange() else withTimeoutOrNull(interval) { awaitChange() }
            }
        }
    }
    val canReview = changedFiles != null
    val pageCount = DetailPage.pages(canReview).size
    val pager = rememberPagerState(initialPage = requestedPage?.ordinal ?: 0) { pageCount }
    LaunchedEffect(requestedPage, pageCount) {
        if (requestedPage != null && requestedPage.ordinal < pageCount) {
            pager.scrollToPage(requestedPage.ordinal)
            onPageOpened()
        } else if (pager.currentPage >= pageCount) {
            pager.scrollToPage(pageCount - 1)
        }
    }
    val scope = rememberCoroutineScope()
    val currentSelection by rememberUpdatedState(selection)
    val notices = remember(selection) { SnackbarHostState() }
    val startSideChat = LocalStartSideChat.current
    val starting = selection in screen.sideChatsStarting
    fun sideChat(item: ULong?) {
        startSideChat(selection, item) { result ->
            scope.launch {
                notices.currentSnackbarData?.dismiss()
                result.fold(
                    onSuccess = { id ->
                        val action = notices.showSnackbar("Side chat started", "Open", duration = SnackbarDuration.Long)
                        if (action == SnackbarResult.ActionPerformed) {
                            // The mutation reply can beat the session list on the watch connection.
                            val listed = withTimeoutOrNull(5_000) {
                                snapshotFlow { sessionsNow.any { it.session == id } }.first { it }
                            }
                            if (currentSelection == selection) {
                                if (listed == true) onOpenSession(id) else notices.showSnackbar("Side chat not listed yet")
                            }
                        }
                    },
                    onFailure = { notices.showSnackbar(it.message ?: "Could not start the side chat") },
                )
            }
        }
    }
    val page = DetailPage.at(pager.currentPage, canReview)
    val conversation = page == DetailPage.Conversation
    val queueEditor = remember(selection, screen.generation) { QueueEditor() }
    BoxWithConstraints(modifier.finishQueueOutside(queueEditor)) {
        if (session == null) {
            WorkspaceEmpty(
                R.drawable.ic_message,
                if (screen.asOfMs == null) "Waiting for the session list…" else "This session is no longer listed",
                modifier = Modifier.align(Alignment.Center),
                kind = Kind.Session,
            )
            return@BoxWithConstraints
        }
        val compactHeight = maxHeight < 340.dp
        val target = session.target(selection, screen.generation)
        val waitingInInput = waitingInComposer(target, !conversation)
        Column(Modifier.fillMaxSize()) {
            Surface(color = MaterialTheme.colorScheme.surface) {
                Column(
                    Modifier.fillMaxWidth().padding(
                        start = 16.dp, end = 16.dp,
                        top = if (showTitle) TsumugiSpacing.sm else 0.dp,
                        bottom = TsumugiSpacing.tight,
                    ),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (showTitle) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Box(Modifier.weight(1f)) { SessionTitle(session, detail?.model, selection.machine) }
                            SessionDetailsButton(session, detail?.model, detail?.effort, detail?.consumption)
                        }
                    }
                    if (session.prompt is Prompt.AtWindow) {
                        Text(
                            "Answer this at a window.", color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    WorkersRow(
                        path = tree.path(session),
                        current = session,
                        workers = tree.workers(session),
                        page = page,
                        reviewFiles = changedFiles,
                        runningCount = runningSubagents(detail?.subagents.orEmpty()),
                        onPage = { chosen -> scope.launch { pager.animateScrollToPage(chosen.ordinal) } },
                        onOpen = onOpenSession,
                        ports = { SessionPortsButton(detail, screen.generation) },
                    )
                }
            }
            HorizontalDivider()
            val density = LocalDensity.current
            val goBack by rememberUpdatedState {
                tree.backTarget(session)?.let(onOpenSession) ?: onClose()
            }
            val swipeBack = remember(density) {
                val swipe = SwipeBack(with(density) { SWIPE_BACK_DISTANCE.toPx() })
                swipeBackConnection(swipe, canBack = { pager.currentPage == DetailPage.Conversation.ordinal }) { goBack() }
            }
            Box(Modifier.weight(1f).fillMaxWidth().nestedScroll(swipeBack)) {
                val loading = detail == null && screen.standing == Standing.Live
                // Pages stay composed so each keeps its scroll position; the pager
                // takes only the drags that the content inside, such as a code block, leaves.
                HorizontalPager(
                    state = pager,
                    modifier = Modifier.fillMaxSize(),
                    beyondViewportPageCount = pageCount - 1,
                    key = { it },
                ) { index ->
                    when (DetailPage.at(index, canReview)) {
                        DetailPage.Conversation -> CompositionLocalProvider(LocalSessionLinks provides sessionLinks) {
                            ConversationContent(detail?.conversation, session.agent, loading)
                        }
                        DetailPage.Timeline -> TimelineContent(
                            detail?.timeline, detail?.rollup, detail?.subagents.orEmpty(), loading,
                            active = page == DetailPage.Timeline,
                        ) { openTarget(it) }
                        DetailPage.Review -> if (reviewActions != null && reviewSource != null) {
                            ReviewPane(
                                source = reviewSource,
                                actions = reviewActions,
                                active = page == DetailPage.Review,
                                connected = connected,
                                busy = selection in screen.reviewBusy,
                                drafts = screen.reviewDrafts,
                                onFileCount = { changedFiles = it },
                            )
                        }
                    }
                }
            }
            val asked = session.prompt as? Prompt.Question
            val permitting = session.prompt as? Prompt.Permission
            if (conversation && permitting != null) {
                HorizontalDivider()
                val answerPermission = LocalAnswerPermission.current
                PermissionPanel(
                    request = permitting.request,
                    status = screen.choices[selection]?.takeIf { it.wait == permitting.wait },
                    connected = screen.standing == Standing.Live,
                    onAnswer = { answerPermission(selection, permitting.wait, permitting.request.request, it) },
                )
            } else if (conversation && asked != null) {
                HorizontalDivider()
                key(selection, asked.wait) {
                    QuestionPanel(
                        questions = asked.questions,
                        status = screen.choices[selection]?.takeIf { it.wait == asked.wait },
                        connected = screen.standing == Standing.Live,
                        onChoose = { onChoose(selection, asked.wait, it, null) },
                        onSecrets = { onChoose(selection, asked.wait, emptyList(), it) },
                    )
                }
            } else if (conversation) {
                LocalHeldStarts.current.starts.askedBy(selection.session)?.let {
                    // In line with the composer under it, and touching neither it nor the conversation.
                    HeldStartCard(
                        it, folded = true,
                        modifier = Modifier.padding(horizontal = TsumugiSpacing.xl, vertical = TsumugiSpacing.md),
                    )
                }
                val queued = detail?.queued.orEmpty()
                if (queued.isNotEmpty()) {
                    HorizontalDivider()
                    val sendQueuedNow = LocalSendQueuedNow.current
                    QueuePanel(
                        queued = queued,
                        queuedIds = detail?.queuedIds.orEmpty(),
                        editableIds = detail?.editableIds.orEmpty(),
                        selection = selection,
                        editor = queueEditor,
                        onSideChat = { sideChat(it) },
                        words = remember(session.agentKey) { queuePanel(session.agentKey) },
                        send = screen.queueSends[selection],
                        canSend = !starting && screen.queueSends.canSend(selection, queued, screen.standing == Standing.Live),
                        onSendNow = { sendQueuedNow(selection) },
                    )
                }
                val draft = screen.drafts[selection]
                // The core says whether this session's agent has a key that only stops a turn.
                val canInterrupt = remember(screen.consoleSupported, session.agentKey, session.state) {
                    screen.consoleSupported && canInterruptSession(session.agentKey, session.state)
                }
                val pickerSource = screen.promptPickerSource()?.takeIf { it.session == selection }
                val hasWords by remember(selection, draftFields) {
                    derivedStateOf { draftFields[selection].text.isNotEmpty() }
                }
                val dictating = LocalVoiceDrafts.current?.dictating == selection
                val history = remember(selection, screen.promptSelectionRevision) { mutableStateOf(false) }
                if (pickerSource != null &&
                    showsComposer(target != null, hasWords, dictating, history.value, draft)
                ) {
                    Composer(
                        history = history,
                        draft = draft,
                        pickerSource = pickerSource,
                        board = screen.board,
                        project = session?.projectId,
                        directory = session?.cwd,
                        commands = detail?.commands.orEmpty(),
                        note = if (target == null) draft.delivery else screen.drafts.note(target),
                        reply = waitingInInput,
                        compactHeight = compactHeight,
                        canSend = { text -> !starting && target != null && connected && screen.drafts.canSend(target, text) },
                        sideChatStarting = starting,
                        onDismissReply = LocalReplyDismissals.current.action(selection.session),
                        onSideChat = if (detail?.offersSideChat == true) ({ sideChat(null) }) else null,
                        canAttach = screen.drafts.canAttach(selection),
                        canChoose = screen.drafts.canChoose(selection),
                        suggestions = detail?.suggestions.orEmpty(),
                        draftFields = draftFields,
                        onPickImage = { onPickImage(selection, it) },
                        onRemoveImage = { onRemoveImage(selection, it) },
                        onReplaceImage = { old, new -> onReplaceImage(selection, old, new) },
                        onSend = { if (target != null) onSend(target) },
                        onAllowAnotherSend = { onAllowAnotherSend(selection) },
                        consoleSupported = screen.consoleSupported,
                        live = connected,
                        canInterrupt = canInterrupt,
                        pause = screen.pauses[selection],
                        onPause = { onPause(selection) },
                    )
                }
            }
        }
        SnackbarHost(notices, Modifier.align(Alignment.TopCenter))
    }
}

internal fun timelineNeedsClock(
    active: Boolean,
    rollup: TimelineRollup?,
    subagents: List<SubagentEntry>,
): Boolean = active && (
    subagents.any { it.running && it.endedMs == null } ||
        rollup?.cards?.any { needsClock(it.standing) && it.endedMs == null } == true
)

internal enum class TimelineSection { Active, Below, Subagents, Completed }

internal fun timelineSections(active: Boolean, below: Boolean, agents: Boolean, completed: Boolean) = buildList {
    if (active) add(TimelineSection.Active)
    if (below) add(TimelineSection.Below)
    if (agents) add(TimelineSection.Subagents)
    if (completed) add(TimelineSection.Completed)
}

internal fun showCurrentStep(expanded: Boolean, hasSteps: Boolean) = !expanded || !hasSteps

@Composable
private fun TimelineHeading(divided: Boolean, content: @Composable () -> Unit) {
    Column {
        if (divided) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Box(if (divided) Modifier.padding(top = TsumugiSpacing.xs) else Modifier) { content() }
    }
}

@Composable
private fun TimelineContent(
    tasks: TimelineCards?,
    rollup: TimelineRollup?,
    subagents: List<SubagentEntry>,
    loading: Boolean,
    active: Boolean,
    onOpen: (CatchUpDestination) -> Unit,
) {
    // A session with nothing below it, or a host that does not tell, shows its own timeline alone.
    val own = tasks?.active.orEmpty()
    val completed = tasks?.completed.orEmpty()
    var history by rememberSaveable { mutableStateOf(false) }
    var all by rememberSaveable { mutableStateOf(false) }
    val recent = tasks?.recent ?: 0u
    val sections = timelineSections(
        own.isNotEmpty(), rollup != null && (rollup.cards.isNotEmpty() || rollup.cut > 0u),
        subagents.isNotEmpty(), completed.isNotEmpty(),
    )
    if (sections.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            WorkspaceEmpty(R.drawable.ic_timeline_event, if (loading) "Loading timeline…" else "No tasks recorded")
        }
        return
    }
    // What the user folded or unfolded, over how each card's standing starts it.
    var chosen by rememberSaveable { mutableStateOf(HashMap<String, Boolean>()) }
    val needsClock = timelineNeedsClock(active, rollup, subagents)
    var now by remember(needsClock) { mutableLongStateOf(System.currentTimeMillis()) }
    if (needsClock) ForegroundPolling(needsClock) {
        while (true) {
            now = System.currentTimeMillis()
            delay(ROLLUP_CLOCK_MS)
        }
    }
    var selectedCall by rememberSaveable { mutableStateOf<String?>(null) }
    subagents.firstOrNull { it.call == selectedCall }?.let { agent ->
        SubagentSheet(agent, now) { selectedCall = null }
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(TsumugiSpacing.xl),
        verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
    ) {
        sections.forEachIndexed { index, section ->
            when (section) {
                TimelineSection.Active -> items(own, key = { "tree:${it.top.id}" }) { TimelineCard(it) }
                TimelineSection.Below -> {
                    val below = requireNotNull(rollup)
                    item(key = "below") {
                        TimelineHeading(index > 0) {
                            Text("Below this session", style = MaterialTheme.typography.titleSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    if (below.showSummary) item(key = "rollup-summary") { RollupSummaryBar(below.summary, below.overall) }
                    items(rollupItems(below, chosen), key = { it.key }) { item ->
                        when (item) {
                            is RollupItem.Card -> RollupCardView(
                                item,
                                now,
                                onToggle = { chosen = HashMap(chosen).apply { put(item.card.key, !item.unfolded) } },
                                onOpen = onOpen,
                            )
                            is RollupItem.More -> RollupMoreRow(item)
                        }
                    }
                }
                TimelineSection.Subagents -> {
                    item(key = "subagents") {
                        TimelineHeading(index > 0) {
                            Text("Subagents", style = MaterialTheme.typography.titleSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    items(orderedSubagents(subagents), key = { "subagent:${it.call}" }) { agent ->
                        SubagentCard(agent, now) { selectedCall = agent.call }
                    }
                }
                TimelineSection.Completed -> {
                    item(key = "completed") {
                        val colors = MaterialTheme.colorScheme
                        TimelineHeading(index > 0) {
                            Row(
                                Modifier.fillMaxWidth().clickable {
                                    history = !history
                                    all = false
                                }.heightIn(min = TsumugiSpacing.touchTarget),
                                horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                WorkspaceIcon(R.drawable.ic_chevron_down,
                                    Modifier.size(TsumugiSpacing.xl).rotate(if (history) 0f else -90f),
                                    tint = colors.onSurfaceVariant)
                                Text("Completed (${completed.size})", style = MaterialTheme.typography.titleSmall,
                                    color = colors.onSurfaceVariant)
                            }
                        }
                    }
                    val page = completedPage(completed, history, if (all) UInt.MAX_VALUE else recent)
                    items(page, key = { "tree:${it.top.id}" }) { TimelineCard(it) }
                    if (history && page.size < completed.size) item(key = "more") {
                        Text("Show all", Modifier.fillMaxWidth().clickable { all = true }
                            .heightIn(min = TsumugiSpacing.touchTarget).padding(vertical = TsumugiSpacing.lg))
                    }
                }
            }
        }
    }
}

internal fun <T> completedPage(trees: List<T>, open: Boolean, limit: UInt): List<T> =
    if (open) trees.take(minOf(limit, trees.size.toUInt()).toInt()) else emptyList()

private const val ROLLUP_CLOCK_MS = 30_000L

@Composable
private fun TimelineCard(tree: TimelineTree) {
    val task = tree.top
    val hasSteps = tree.steps.isNotEmpty()
    var expanded by rememberSaveable(tree.open, hasSteps) { mutableStateOf(tree.open && hasSteps) }
    val colors = MaterialTheme.colorScheme
    val palette = LocalStatusColors.current
    val done = task.status == "completed"
    val face = if (done) colors.surfaceContainerLow else colors.surface
    val ink = when (task.status) {
        "in progress" -> palette.working.content
        "blocked" -> palette.error.content
        "completed" -> palette.done.content.copy(alpha = 0.7f)
        else -> colors.onSurfaceVariant
    }
    val border = when (task.status) {
        "in progress", "blocked" -> BorderStroke(1.5.dp, ink)
        "completed" -> BorderStroke(1.dp, colors.outlineVariant)
        else -> BorderStroke(1.dp, colors.outline)
    }
    Surface(
        onClick = { expanded = !expanded },
        modifier = Modifier.fillMaxWidth().semantics {
            stateDescription = if (expanded) "Expanded" else "Collapsed"
        },
        shape = MaterialTheme.shapes.medium,
        color = face,
        border = border,
    ) {
        Column(Modifier.padding(if (done) TsumugiSpacing.lg else TsumugiSpacing.cardInset), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
                Text(
                    task.title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium,
                    maxLines = 3, overflow = TextOverflow.Ellipsis,
                )
                if (hasSteps) {
                    WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(18.dp).rotate(if (expanded) 180f else 0f))
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
                Box(Modifier.weight(1f)) {
                    StatusBadge(task.status.replaceFirstChar(Char::uppercaseChar), timelineTaskTone(task.status))
                }
                Text(tree.progressLabel, style = MaterialTheme.typography.labelLarge, color = colors.onSurface)
            }
            TimelineBar((task.percent / 100.0).toFloat(), ink, if (done) 3.dp else 4.dp)
            if (showCurrentStep(expanded, hasSteps)) tree.current?.let { CurrentStep(it, face) }
            if (expanded) {
                TimelineSteps(tree.steps, face)
                if (!hasSteps) TaskHistory(task)
                else {
                    var details by rememberSaveable { mutableStateOf(false) }
                    Text("Task details", Modifier.clickable { details = !details }.heightIn(min = TsumugiSpacing.compactRow).padding(vertical = TsumugiSpacing.lg),
                        style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant)
                    if (details) TaskHistory(task)
                }
            }
        }
    }
}

@Composable
internal fun TimelineBar(fraction: Float, ink: Color, height: Dp = 3.dp, modifier: Modifier = Modifier) {
    LinearProgressIndicator(
        progress = { fraction.coerceIn(0f, 1f) },
        modifier = modifier.fillMaxWidth().height(height).clip(CircleShape),
        color = ink,
        trackColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        gapSize = 0.dp,
        drawStopIndicator = {},
    )
}

@Composable
internal fun CurrentStep(step: StepInfo, face: Color) {
    Row(horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md), verticalAlignment = Alignment.CenterVertically) {
        StepGlyph(step.status, step.percent.toFloat(), face)
        Text(step.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)
    }
}

@Composable
internal fun TimelineSteps(steps: List<TimelineTask>, face: Color) {
    for (step in steps) key(step.id) {
        var details by rememberSaveable { mutableStateOf(false) }
        val tone = timelineTaskTone(step.status)
        val prominent = tone == StatusTone.Working || tone == StatusTone.Error
        val text = if (prominent) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant
        Row(
            Modifier.fillMaxWidth().clickable { details = !details }
                .padding(start = TsumugiSpacing.lg * step.depth.coerceAtMost(4u).toInt(), top = TsumugiSpacing.sm, bottom = TsumugiSpacing.sm),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StepGlyph(step.status, step.percent.toFloat(), face)
            Text(step.title, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyMedium, color = text,
                fontWeight = if (prominent) FontWeight.SemiBold else FontWeight.Normal)
            Text(percent(step.percent), style = MaterialTheme.typography.labelSmall, color = text)
        }
        if (details) TaskHistory(step)
    }
}

@Composable
internal fun StepGlyph(status: String, percent: Float, face: Color) {
    val palette = LocalStatusColors.current
    val ink = when (status) {
        "completed" -> palette.done.content.copy(alpha = 0.85f)
        "in progress" -> palette.working.content
        "blocked" -> palette.error.content
        else -> MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f)
    }
    androidx.compose.foundation.Canvas(Modifier.size(TsumugiSpacing.xl).semantics { stateDescription = status }) {
        val stroke = 1.6.dp.toPx()
        val radius = (size.minDimension - stroke) / 2
        val round = StrokeCap.Round
        fun arc(start: Float, sweep: Float, width: Float) {
            val inset = width / 2
            drawArc(ink, start, sweep, false, Offset(inset, inset), Size(size.width - width, size.height - width),
                style = Stroke(width, cap = round))
        }
        when (status) {
            "completed" -> {
                drawCircle(ink, 7.5.dp.toPx())
                val bend = center + Offset(-1.dp.toPx(), 2.5.dp.toPx())
                drawLine(face, center - Offset(3.5.dp.toPx(), 0f), bend, 1.8.dp.toPx(), round)
                drawLine(face, bend, center + Offset(3.5.dp.toPx(), -2.5.dp.toPx()), 1.8.dp.toPx(), round)
            }
            "in progress" -> if (percent <= 0f) {
                drawCircle(ink.copy(alpha = 0.22f), radius, style = Stroke(stroke))
                arc(-90f, 135f, 1.8.dp.toPx())
                drawCircle(ink, 1.8.dp.toPx())
            } else {
                val width = 1.5.dp.toPx()
                drawCircle(ink.copy(alpha = 0.9f), (size.minDimension - width) / 2, style = Stroke(width))
                val inset = width + 2.dp.toPx()
                drawArc(ink, -90f, (percent * 3.6f).coerceIn(30f, 360f), true, Offset(inset, inset),
                    Size(size.width - 2 * inset, size.height - 2 * inset))
            }
            "blocked" -> {
                drawCircle(ink.copy(alpha = 0.14f), radius)
                drawCircle(ink, radius, style = Stroke(stroke))
                drawLine(ink, center - Offset(0f, 3.5.dp.toPx()), center + Offset(0f, 0.5.dp.toPx()), stroke, round)
                drawCircle(ink, 1.dp.toPx(), center + Offset(0f, 3.5.dp.toPx()))
            }
            else -> repeat(8) { arc(-90f + it * 45f, 25f, stroke) }
        }
    }
}

@Composable
private fun TaskHistory(task: TimelineTask) {
    task.description?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
    task.note?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
    task.history.forEach { change ->
        HorizontalDivider()
        Caption(recordedTime(change.atMs))
        val status = change.status.replaceFirstChar(Char::uppercaseChar)
        Text("$status · ${percent(change.beforePercent)} → ${percent(change.afterPercent)}")
        change.description?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
        change.note?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
    }
}

@Composable
private fun Composer(
    /** Whether the history is picked from, which a lost connection does not close. */
    history: MutableState<Boolean>,
    draft: Draft,
    pickerSource: PromptPickerSource,
    board: Board?,
    project: String?,
    directory: String?,
    commands: List<PromptCommand>,
    note: Delivery?,
    reply: Boolean,
    compactHeight: Boolean,
    canSend: (String) -> Boolean,
    canAttach: Boolean,
    canChoose: Boolean,
    suggestions: List<String>,
    draftFields: DraftFields,
    onPickImage: (ImageSource) -> Unit,
    onRemoveImage: (DraftAttachment) -> Unit,
    onReplaceImage: (DraftImage, DraftImage) -> Unit,
    onSend: () -> Unit,
    sideChatStarting: Boolean,
    onDismissReply: (() -> Unit)?,
    onSideChat: (() -> Unit)?,
    onAllowAnotherSend: () -> Unit,
    consoleSupported: Boolean,
    live: Boolean,
    canInterrupt: Boolean,
    pause: PauseStatus,
    onPause: () -> Unit,
) {
    val busy = draft.sending || sideChatStarting
    val actions = LocalComposerPickerActions.current
    var showIssues by remember(pickerSource.selection) { mutableStateOf(false) }
    var showCommands by remember(pickerSource) { mutableStateOf(false) }
    var showHistory by history
    var restoreFocus by remember(pickerSource.selection) { mutableStateOf(false) }
    val inputFocus = remember(pickerSource.session) { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val field = draftFields[pickerSource.session]
    val dismissPicker = {
        showIssues = false
        showCommands = false
        showHistory = false
        restoreFocus = true
    }
    LaunchedEffect(pickerSource.selection, restoreFocus) {
        if (restoreFocus) {
            withFrameNanos { }
            if (!busy) {
                inputFocus.requestFocus()
                keyboard?.show()
            }
            restoreFocus = false
        }
    }

    Surface(modifier = Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surface) {
        Column {
            HorizontalDivider()
            Column(
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
            ) {
                // A message that went through needs no words: the send button
                // tells it. Only what went wrong is said here.
                if (note != null && note != Delivery.Sent) {
                    val message = when (note) {
                        Delivery.Sent -> "Sent"
                        is Delivery.NotSent -> "Not sent. ${note.why}"
                        is Delivery.Refused -> "Refused. ${note.why}"
                        is Delivery.Unknown -> "Delivery unconfirmed. ${note.why}"
                        is Delivery.Held -> note.why
                    }
                    ComposerProblem(message)
                }
                pause.note?.let { ComposerProblem(it) }
                if (draft.canAllowAnotherSend) {
                    TextButton(onClick = onAllowAnotherSend) { Text("Allow another send") }
                }
                val input = remember(field, canSend) { ComposerInput(field, canSend) }
                val typing = input.typing
                val offered by remember(field, suggestions, draft) {
                    derivedStateOf { offeredSuggestions(suggestions, draft.copy(text = field.text.toString())) }
                }
                // Before the dictation panel, whose closing would otherwise show the mark again.
                var markExpired by remember(note) { mutableStateOf(false) }
                LaunchedEffect(note) {
                    if (note == Delivery.Sent) {
                        delay(SentMarkMs)
                        markExpired = true
                    }
                }
                val voice = rememberVoiceInput(pickerSource.session, enabled = !busy)
                val voiceDrafts = LocalVoiceDrafts.current
                val voiceNote by remember(voiceDrafts, pickerSource.session) {
                    derivedStateOf { voiceDrafts?.note(pickerSource.session) }
                }
                ComposerImages(draft.attachments, busy, compactHeight, onRemoveImage, onReplaceImage)
                voice?.dictation?.let {
                    DictationPanel(it, compactHeight)
                    return@Column
                }
                SuggestionChips(offered) { suggestion ->
                    draftFields.edit(pickerSource.session) { if (it.isBlank()) suggestion else it }
                }
                voiceNote?.let { note ->
                    VoiceNoteRow(note, field.text.toString(), enabled = !busy) {
                        voiceDrafts?.swap(pickerSource.session)
                    }
                }
                // Send always sits beside the field at the right, grey while there is nothing
                // to send and green once typed. Empty, the plus sits inside the field at the
                // left and dictation at the right; once typed, the plus floats over the field's
                // top left corner, taking no room from the text. Dictation folds into the plus
                // menu once typed and while the session can be paused.
                val attached = draft.images.isNotEmpty() || draft.files.isNotEmpty() || draft.preparingImage
                val button = composerButton(consoleSupported, live, canInterrupt, typing, attached, busy)
                val mic = micInField(typing, button)
                val menu: @Composable () -> Unit = {
                    ComposerMenuButton(
                        floating = typing,
                        onDismissReply = onDismissReply,
                        onSideChat = if (offersComposerSideChat(onSideChat != null, input.sendEnabled)) onSideChat else null,
                        enabled = !busy,
                        canAttach = canAttach,
                        canChoose = canChoose,
                        canReadCommands = pickerSource.generation != null,
                        voice = if (mic) null else voice,
                        onCommands = { showCommands = true },
                        onHistory = { showHistory = true },
                        onIssue = { showIssues = true },
                        onPickImage = onPickImage,
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    val colors = MaterialTheme.colorScheme
                    Box(Modifier.weight(1f)) {
                        OutlinedTextField(
                            state = field,
                            placeholder = { Text(if (reply) "Reply · Waiting" else "Message…") },
                            leadingIcon = if (typing) null else menu,
                            trailingIcon = if (!mic || voice == null) null else ({ VoiceInputButton(voice) }),
                            enabled = !busy,
                            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (compactHeight) 2 else 4),
                            // A pill while empty; typed, a rounded box that holds several lines.
                            shape = if (typing) RoundedCornerShape(14.dp) else CircleShape,
                            colors = OutlinedTextFieldDefaults.colors(
                                focusedContainerColor = colors.surfaceContainerLow,
                                unfocusedContainerColor = colors.surfaceContainerLow,
                                disabledContainerColor = colors.surfaceContainerLow,
                                focusedBorderColor = colors.outlineVariant,
                                unfocusedBorderColor = colors.outlineVariant,
                                cursorColor = MaterialTheme.colorScheme.primary,
                            ),
                            modifier = Modifier.fillMaxWidth().padding(top = if (typing) TsumugiSpacing.touchTarget / 2 else 0.dp).focusRequester(inputFocus),
                        )
                        if (typing) {
                            // Floating over the corner, half above the field's top edge.
                            Box(Modifier.align(Alignment.TopStart).offset(x = -TsumugiSpacing.xl)) { menu() }
                        }
                    }
                    when (button) {
                        // The work stops with one key, and the same place sends again once words are typed.
                        ComposerButton.Pause -> PauseButton(pause, onPause)
                        ComposerButton.Send -> SendButton(
                            onSend = onSend,
                            enabled = input.sendEnabled,
                            sending = busy,
                            justSent = showSentMark(note, markExpired),
                            ready = typing,
                        )
                    }
                }
            }
        }
    }

    when {
        showCommands -> {
            val recent = remember { actions.recentCommands() }
            CommandPicker(commands, recent, dismissPicker) { command ->
                actions.pick(pickerSource, command.draftText, command.name)
                dismissPicker()
            }
        }
        showIssues -> IssuePicker(board, project, directory, dismissPicker) { issue ->
            if (!busy) field.insertIssue(issue)
            dismissPicker()
        }
        showHistory -> HistoryPicker(pickerSource, actions.history, dismissPicker) { message ->
            actions.pick(pickerSource, message, null)
            dismissPicker()
        }
    }
}

@Composable
private fun ComposerMenuButton(
    floating: Boolean,
    onDismissReply: (() -> Unit)?,
    onSideChat: (() -> Unit)?,
    enabled: Boolean,
    canAttach: Boolean,
    canChoose: Boolean,
    canReadCommands: Boolean,
    voice: VoiceInput?,
    onCommands: () -> Unit,
    onHistory: () -> Unit,
    onIssue: () -> Unit,
    onPickImage: (ImageSource) -> Unit,
) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        if (floating) {
            // A small disc floating over the typed field's corner.
            val colors = MaterialTheme.colorScheme
            IconButton(
                onClick = { expanded = true },
                enabled = enabled,
                modifier = Modifier.size(TsumugiSpacing.touchTarget),
            ) {
                Surface(Modifier.size(TsumugiSpacing.smallControl), shape = CircleShape, color = colors.surfaceContainerHighest) {
                    WorkspaceIcon(R.drawable.ic_plus, Modifier.padding(TsumugiSpacing.md), description = "Open composer menu")
                }
            }
        } else {
            IconButton(onClick = { expanded = true }, enabled = enabled) {
                WorkspaceIcon(R.drawable.ic_plus, Modifier.size(20.dp), description = "Open composer menu")
            }
        }
        DropdownMenu(expanded = enabled && expanded, onDismissRequest = { expanded = false }) {
            if (onDismissReply != null) {
                DropdownMenuItem(text = { Text("Dismiss reply wait") }, onClick = {
                    expanded = false
                    onDismissReply()
                })
            }
            if (onSideChat != null) {
                DropdownMenuItem(text = { Text("Send as side chat") }, onClick = {
                    expanded = false
                    onSideChat()
                })
            }
            if (voice != null) {
                DropdownMenuItem(text = { Text("Voice input") }, enabled = voice.enabled, onClick = {
                    expanded = false
                    voice.start()
                })
            }
            DropdownMenuItem(
                text = { Text("Slash command") },
                enabled = canReadCommands,
                onClick = {
                    expanded = false
                    onCommands()
                },
            )
            DropdownMenuItem(text = { Text("Issue") }, onClick = {
                expanded = false
                onIssue()
            })
            DropdownMenuItem(text = { Text("History") }, onClick = {
                expanded = false
                onHistory()
            })
            HorizontalDivider()
            DropdownMenuItem(text = { Text("Choose photo") }, enabled = canAttach, onClick = {
                expanded = false
                onPickImage(ImageSource.Photos)
            })
            DropdownMenuItem(text = { Text("Take photo") }, enabled = canAttach, onClick = {
                expanded = false
                onPickImage(ImageSource.Camera)
            })
            DropdownMenuItem(text = { Text("Choose file") }, enabled = canChoose, onClick = {
                expanded = false
                onPickImage(ImageSource.Files)
            })
        }
    }
}

@Composable
private fun ComposerProblem(message: String) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = colors.errorContainer,
        contentColor = colors.onErrorContainer,
    ) {
        Text(message, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
    }
}

/** Takes the send button's place while the agent works and nothing is typed: tap to stop the turn. */
@Composable
private fun PauseButton(pause: PauseStatus, onPause: () -> Unit) {
    var seen by remember { mutableIntStateOf(pause.sent) }
    var justPaused by remember { mutableStateOf(false) }
    LaunchedEffect(pause.sent) {
        if (pause.sent > seen) {
            justPaused = true
            delay(SentMarkMs)
            justPaused = false
        }
        seen = pause.sent
    }
    val colors = MaterialTheme.colorScheme
    FilledIconButton(
        onClick = onPause,
        enabled = !pause.sending,
        modifier = Modifier.size(48.dp),
        shape = CircleShape,
        colors = IconButtonDefaults.filledIconButtonColors(
            containerColor = colors.tertiaryContainer,
            contentColor = colors.onTertiaryContainer,
            disabledContainerColor = colors.tertiaryContainer.copy(alpha = 0.7f),
            disabledContentColor = colors.onTertiaryContainer.copy(alpha = 0.6f),
        ),
    ) {
        when {
            pause.sending -> CircularProgressIndicator(
                modifier = Modifier.size(18.dp),
                strokeWidth = 2.dp,
                color = LocalContentColor.current,
            )
            justPaused -> WorkspaceIcon(R.drawable.ic_check, Modifier.size(20.dp), description = "Pause sent")
            else -> WorkspaceIcon(R.drawable.ic_player_pause, Modifier.size(20.dp), description = "Pause")
        }
    }
}

@Composable
internal fun SendButton(
    onSend: () -> Unit,
    enabled: Boolean,
    sending: Boolean,
    justSent: Boolean,
    ready: Boolean,
    description: String = "Send",
    modifier: Modifier = Modifier,
) {
    val icon: @Composable (Modifier) -> Unit = { iconModifier ->
        when {
            sending -> CircularProgressIndicator(
                modifier = iconModifier.size(18.dp),
                strokeWidth = 2.dp,
                color = LocalContentColor.current,
            )
            justSent -> WorkspaceIcon(R.drawable.ic_check, iconModifier.size(20.dp), description = "Sent")
            else -> WorkspaceIcon(R.drawable.ic_send, iconModifier.size(20.dp), description = description)
        }
    }
    // A green disc once there is text to send; a quiet grey one before.
    val colors = MaterialTheme.colorScheme
    FilledIconButton(
        onClick = onSend,
        enabled = enabled,
        modifier = modifier.size(48.dp),
        shape = CircleShape,
        colors = IconButtonDefaults.filledIconButtonColors(
            containerColor = if (ready) colors.primary else colors.surfaceContainerHighest,
            contentColor = if (ready) colors.onPrimary else colors.onSurfaceVariant,
            disabledContainerColor = colors.surfaceContainerHighest.copy(alpha = 0.7f),
            disabledContentColor = colors.onSurfaceVariant.copy(alpha = 0.6f),
        ),
    ) { icon(Modifier) }
}

/** Whether the send button shows a check: only for the message last sent, until its time is up. */
internal fun showSentMark(note: Delivery?, expired: Boolean) = note == Delivery.Sent && !expired

/** How long the send button shows a check once a message went through. */
internal const val SentMarkMs = 1500L

private fun percent(value: Double): String = "${value.roundToInt()}%"

@Composable
internal fun recordedTime(atMs: ULong): String = DateUtils.formatDateTime(
    LocalContext.current, atMs.toLong(), DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME,
)

@Composable
private fun SelectableText(text: String, monospace: Boolean = false) {
    SelectionContainer {
        Text(
            text,
            style = MaterialTheme.typography.bodyMedium,
            fontFamily = if (monospace) FontFamily.Monospace else null,
        )
    }
}

@Composable
internal fun Caption(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
