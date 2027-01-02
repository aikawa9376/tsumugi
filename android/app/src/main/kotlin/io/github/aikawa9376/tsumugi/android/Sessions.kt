package io.github.aikawa9376.tsumugi.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotChoices
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.newProjectId
import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal enum class SessionPanes {
    List,
    Detail,
    SideBySide,
}

internal fun sessionPanes(widthDp: Float, hasSession: Boolean): SessionPanes = when {
    widthDp >= 840f -> SessionPanes.SideBySide
    hasSession -> SessionPanes.Detail
    else -> SessionPanes.List
}

/** The words for the menu's sign-in row and, when there is something to say, under it. */
internal fun agentLoginMenu(profiles: List<AgentLoginProfile>?, attempt: LoginAttempt?): Pair<String, String?>? {
    if (profiles == null && attempt == null) return null
    val signedOut = profiles.orEmpty().count { it.loggedOut }
    val detail = when {
        attempt?.progress?.pending() == true -> "In progress"
        signedOut == 1 -> "1 profile signed out"
        signedOut > 1 -> "$signedOut profiles signed out"
        else -> null
    }
    return "Agent sign-in" to detail
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun WorkScreen(
    screen: Screen,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onOpen: (SessionKey?) -> Unit,
    onOpenBot: (String, String, BotRequest?) -> Unit,
    botEditorActions: BotEditorActions,
    feedbackActions: PullFeedbackActions,
    usageActions: UsageActions,
    secretActions: SecretActions,
    projectChanges: ProjectChanges,
    catchUpActions: CatchUpActions,
    endedActions: EndedActions,
    readiness: ReadinessHub,
    settingsActions: MachineSettingsActions,
    manageActions: ManageActions,
    issueActions: IssueActions,
    draftFields: DraftFields,
    onPickImage: (SessionKey, ImageSource) -> Unit,
    onRemoveImage: (SessionKey, DraftAttachment) -> Unit,
    onReplaceImage: (SessionKey, DraftImage, DraftImage) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
    onDownloadUpdate: () -> Unit,
    onInstallUpdate: () -> Unit,
    onChoose: (SessionKey, ULong, List<QuestionChoice>, List<String>?) -> Unit,
    onAgentLogin: () -> Unit,
    notifications: NotificationMenu,
) {
    val machine = screen.machines.firstOrNull { it.key == screen.machine } ?: return
    val selection = screen.session?.let { SessionKey(machine.key, it) }
    val selected = screen.sessions.firstOrNull { it.session == selection?.session }
    var choosingBot by rememberSaveable(machine.key) { mutableStateOf(false) }
    var editBot by remember(machine.key) { mutableStateOf<BotEditorTarget?>(null) }
    val botListState = rememberLazyListState()
    var botListChoices by remember(machine.key) { mutableStateOf<BotChoices?>(null) }
    val firstBot = screen.botProjects.firstOrNull()?.let { project ->
        project.bots.firstOrNull()?.let { BotAddress(project.id, it.id) }
    }
    val botListSource = firstBot?.let { screen.botSource(BotEditorKey(machine.key, it)) }
    LaunchedEffect(choosingBot, botListSource) {
        if (choosingBot && botListSource != null) {
            botEditorActions.choices(botListSource).onSuccess { botListChoices = it }
        }
    }
    val openBotEditor: (BotAddress) -> Unit = openEditor@{ address ->
        val project = screen.botProjects.firstOrNull { it.id == address.project } ?: return@openEditor
        val bot = project.bots.firstOrNull { it.id == address.bot } ?: return@openEditor
        editBot = BotEditorTarget(BotEditorKey(machine.key, address), project.name, bot.fields)
    }
    // Everything under the provider is drawn again when it is given another function, so it keeps this one.
    val openBotEditorNow by rememberUpdatedState(openBotEditor)
    val editBotHere = remember<(BotAddress) -> Unit> { { openBotEditorNow(it) } }
    var view by rememberSaveable(machine.key) { mutableStateOf(WorkView.Sessions) }
    var returnView by rememberSaveable(machine.key) { mutableStateOf(WorkView.Sessions) }
    // The screen the Overview sent the user to; Back from it returns to the Overview.
    var overviewTarget by rememberSaveable(machine.key) { mutableStateOf<WorkView?>(null) }
    var issueFilter by rememberSaveable(machine.key) { mutableStateOf(IssueFilter.All) }
    val leaveOverviewFor = { target: WorkView ->
        overviewTarget = target
        view = target
    }
    var settingsRoute by remember(machine.key) { mutableStateOf<SettingsRoute>(SettingsRoute.Home) }
    var asking by remember(machine.key) { mutableStateOf<BotRequest?>(null) }
    var openReport by rememberSaveable(machine.key) { mutableStateOf<Long?>(null) }
    var openEnded by rememberSaveable(machine.key) { mutableStateOf<String?>(null) }
    var catchUpQuestion by remember(machine.key) { mutableStateOf<CatchUpDestination.Question?>(null) }
    // The places whose merge readiness is open, the last on top; Back leaves one at a time.
    var readinessStack by rememberSaveable(machine.key) { mutableStateOf(arrayListOf<String>()) }
    val readinessPlaces = remember(readinessStack) { readinessStack.mapNotNull(ReadinessPlace::decoded) }
    var reviewRequest by remember(machine.key) { mutableStateOf<SessionKey?>(null) }
    LaunchedEffect(reviewRequest) {
        // The Review page is there only once the session is known to have changes; a request not met soon is dropped.
        if (reviewRequest != null) {
            delay(4_000)
            reviewRequest = null
        }
    }
    val uri = LocalUriHandler.current
    val paneState = rememberSaveableStateHolder()
    val focus = LocalFocusManager.current
    val open = { session: SessionKey? ->
        if (session != selection) {
            focus.clearFocus()
            onOpen(session)
        }
    }

    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    var handledNotification by rememberSaveable { mutableStateOf<String?>(null) }
    LaunchedEffect(screen.notificationOpen) {
        if (screen.notificationOpen != null && screen.notificationOpen != handledNotification) {
            handledNotification = screen.notificationOpen
            view = when {
                screen.pullComments != null -> WorkView.Overview
                screen.heldOpen -> WorkView.CatchUp
                else -> WorkView.Sessions
            }
            overviewTarget = null
            settingsRoute = SettingsRoute.Home
            choosingBot = false
            asking = null
            editBot = null
            focus.clearFocus()
            drawer.close()
        }
    }
    val app = LocalContext.current.applicationContext as TsumugiApplication
    val viewing = selection.takeIf { selected != null && view == WorkView.Sessions && !drawer.isOpen }
    LifecycleResumeEffect(viewing) {
        app.visibleSession = viewing
        onPauseOrDispose {
            if (app.visibleSession == viewing) app.visibleSession = null
        }
    }
    val openSettingsAt = { route: SettingsRoute ->
        if (view != WorkView.Settings) returnView = view
        settingsRoute = route
        view = WorkView.Settings
    }
    val openSettings = { openSettingsAt(SettingsRoute.Home) }
    val stepBackSettings = {
        val parent = settingsBack(settingsRoute)
        if (parent != null) {
            settingsRoute = parent
        } else {
            view = returnView
        }
    }
    val openReadiness = { place: ReadinessPlace ->
        readinessStack = ArrayList(readinessOpened(readinessPlaces, place).map(ReadinessPlace::encoded))
    }
    BackHandler(enabled = drawer.isOpen) { scope.launch { drawer.close() } }
    BackHandler(enabled = view == WorkView.Settings && !drawer.isOpen) { stepBackSettings() }
    val backStep = OverviewTrail(overviewTarget).back(view, hasSession = selection != null)
    BackHandler(enabled = backStep != null && !drawer.isOpen) {
        backStep?.let {
            if (it.closeSession) open(null)
            view = it.view
            if (it.view == WorkView.Overview) overviewTarget = null
        }
    }
    if (editBot == null && (choosingBot || asking != null)) {
        val about = asking
        BotChooser(
            machine = screen.machine,
            projects = if (about == null) screen.botProjects else botsFor(about.group, screen.botProjects),
            connected = screen.standing == Standing.Live,
            listState = if (about == null) botListState else null,
            choices = if (about == null) botListChoices else null,
            onEdit = openBotEditor.takeIf { about == null },
            onDismiss = {
                choosingBot = false
                asking = null
            },
            onOpen = { project, bot ->
                choosingBot = false
                asking = null
                focus.clearFocus()
                if (view == WorkView.Overview) leaveOverviewFor(WorkView.Sessions)
                else view = WorkView.Sessions
                onOpenBot(project, bot, about)
            },
        )
    }
    editBot?.let { BotEditor(it, screen, botEditorActions) { editBot = null } }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val sheetWidth = maxWidth * 0.8f
        val sections = drawerSections(
            screen.machines, machine.key, screen.standing == Standing.Live, standingWord(screen.standing),
            view, screen.board?.overview?.needsYou?.size ?: 0,
        )
        ModalNavigationDrawer(
            drawerState = drawer,
            gesturesEnabled = selection == null || view != WorkView.Sessions || drawer.isOpen,
            drawerContent = {
                ModalDrawerSheet(Modifier.width(sheetWidth)) {
                    DrawerContent(sections) { destination ->
                        scope.launch { drawer.close() }
                        // A screen chosen from the drawer is a place of its own, not a step from the Overview.
                        overviewTarget = null
                        when (destination) {
                            DrawerDestination.Sessions -> {
                                settingsRoute = SettingsRoute.Home
                                view = WorkView.Sessions
                            }
                            DrawerDestination.Overview -> {
                                settingsRoute = SettingsRoute.Home
                                view = WorkView.Overview
                            }
                            DrawerDestination.Projects -> {
                                settingsRoute = SettingsRoute.Home
                                view = WorkView.Projects
                            }
                            DrawerDestination.Issues -> {
                                settingsRoute = SettingsRoute.Home
                                view = WorkView.Issues
                            }
                            DrawerDestination.Bots -> choosingBot = true
                            DrawerDestination.Settings -> openSettings()
                            is DrawerDestination.Machine -> onSelect(destination.key)
                            DrawerDestination.PairMachine -> onAdd()
                        }
                    }
                }
            },
        ) {
            CompositionLocalProvider(
                LocalPullFeedbackLinks provides screen.board?.pullFeedback?.let { PullFeedbackLinks(it, feedbackActions.open) },
                LocalEditBot provides editBotHere.takeIf { screen.standing == Standing.Live },
                LocalOpenUsageGuard provides { openSettingsAt(SettingsRoute.General) },
                LocalReadinessEntries provides remember(readiness, screen.machine, screen.liveGeneration(), openReadiness) {
                    ReadinessEntries(readiness, screen.machine, screen.liveGeneration(), openReadiness)
                },
            ) {
                WithIssueSheets(screen, issueActions, onAskBot = { asking = it }) { issueNavigation ->
                  Box(Modifier.fillMaxSize()) {
                    WorkContent(
                        screen, machine, view, settingsRoute,
                        onSettingsRoute = { settingsRoute = it },
                        onSettingsBack = stepBackSettings,
                        settingsActions = settingsActions,
                        manageActions = manageActions,
                        selection, selected, paneState, open,
                        onOpenSessionFromOverview = { session ->
                            if (view == WorkView.Overview) leaveOverviewFor(WorkView.Sessions) else view = WorkView.Sessions
                            open(SessionKey(machine.key, session))
                        },
                        onProjectBot = { project, bot ->
                            if (view == WorkView.Overview) leaveOverviewFor(WorkView.Sessions) else view = WorkView.Sessions
                            onOpenBot(project, bot, null)
                        },
                        onOpenProjects = { leaveOverviewFor(WorkView.Projects) },
                        onOpenSessions = { leaveOverviewFor(WorkView.Sessions) },
                        onOpenIssues = { filter ->
                            issueFilter = filter
                            leaveOverviewFor(WorkView.Issues)
                        },
                        issueFilter = issueFilter,
                        onIssueFilter = { issueFilter = it },
                        usageActions, secretActions, projectChanges, issueNavigation, catchUpActions,
                        onCatchUp = {
                            overviewTarget = null
                            view = WorkView.CatchUp
                        },
                        onCatchUpDestination = { destination ->
                            when (destination) {
                                is CatchUpDestination.Question -> {
                                    catchUpQuestion = destination
                                    view = WorkView.Sessions
                                    open(destination.session)
                                }
                                is CatchUpDestination.Session -> {
                                    view = WorkView.Sessions
                                    open(SessionKey(machine.key, destination.id))
                                }
                                is CatchUpDestination.Ended -> openEnded = destination.code
                                is CatchUpDestination.Issue -> issueNavigation.show(destination.id)
                                is CatchUpDestination.Report -> {
                                    openReport = destination.id.toLong()
                                }
                                is CatchUpDestination.Pull -> {
                                    runCatching { uri.openUri(destination.url) }
                                }
                            }
                        },
                        requestedPage = catchUpQuestion?.takeIf { it.session == selection }?.page
                            ?: DetailPage.Review.takeIf { reviewRequest == selection },
                        onPageOpened = {
                            catchUpQuestion = null
                            reviewRequest = null
                        },
                        onOpenDrawer = { scope.launch { drawer.open() } },
                        onAdd, onEdit, onBots = { choosingBot = true },
                        draftFields, onPickImage, onRemoveImage, onReplaceImage, onSend, onAllowAnotherSend, onChoose,
                        onDownloadUpdate, onInstallUpdate, onAgentLogin, notifications,
                    )
                    openReport?.let { id ->
                        ReportScreen(
                            id.toULong(), screen, catchUpActions.readReport,
                            onSource = { source ->
                                openReport = null
                                when (source) {
                                    is CatchUpDestination.Session -> {
                                        if (view == WorkView.Overview) leaveOverviewFor(WorkView.Sessions)
                                        else view = WorkView.Sessions
                                        open(SessionKey(machine.key, source.id))
                                    }
                                    is CatchUpDestination.Issue -> issueNavigation.show(source.id)
                                    else -> Unit
                                }
                            },
                            onClose = { openReport = null },
                        )
                    }
                    openEnded?.let { code ->
                        EndedSheet(
                            code, screen, endedActions,
                            onIssue = { issue ->
                                openEnded = null
                                issueNavigation.show(issue)
                            },
                            onResumed = {
                                openEnded = null
                                if (view == WorkView.Overview) leaveOverviewFor(WorkView.Sessions)
                                else view = WorkView.Sessions
                            },
                            onClose = { openEnded = null },
                        )
                    }
                    readinessPlaces.lastOrNull()?.let { place ->
                        key(place.path) {
                            // Leaving the last place shows again the task it was opened from.
                            val leave = {
                                val (rest, details) = readinessClosed(readinessPlaces)
                                readinessStack = ArrayList(rest.map(ReadinessPlace::encoded))
                                details?.let(issueNavigation.show)
                                Unit
                            }
                            BackHandler(onBack = leave)
                            ReadinessScreen(
                                screen = screen,
                                hub = readiness,
                                place = place,
                                onBack = leave,
                                onOpenPlace = openReadiness,
                                onOpenReview = { session ->
                                    readinessStack = arrayListOf()
                                    view = WorkView.Sessions
                                    val key = SessionKey(machine.key, session)
                                    reviewRequest = key
                                    open(key)
                                },
                                modifier = Modifier.fillMaxSize(),
                            )
                        }
                    }
                  }
                }
            }
        }
    }
    screen.pullComments?.let { pull ->
        PullFeedbackSheet(screen, pull, feedbackActions, onBotOpened = { view = WorkView.Sessions })
    }
}

private fun standingWord(standing: Standing?): String = when (standing) {
    Standing.Live -> "Connected"
    null, Standing.Connecting -> "Connecting"
    is Standing.Lost -> "Offline"
    is Standing.Refused -> "Connection refused"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun WorkContent(
    screen: Screen,
    machine: MachineEntry,
    view: WorkView,
    settingsRoute: SettingsRoute,
    onSettingsRoute: (SettingsRoute) -> Unit,
    onSettingsBack: () -> Unit,
    settingsActions: MachineSettingsActions,
    manageActions: ManageActions,
    selection: SessionKey?,
    selected: SessionEntry?,
    paneState: androidx.compose.runtime.saveable.SaveableStateHolder,
    open: (SessionKey?) -> Unit,
    onOpenSessionFromOverview: (String) -> Unit,
    onProjectBot: (String, String) -> Unit,
    onOpenProjects: () -> Unit,
    onOpenSessions: () -> Unit,
    onOpenIssues: (IssueFilter) -> Unit,
    issueFilter: IssueFilter,
    onIssueFilter: (IssueFilter) -> Unit,
    usageActions: UsageActions,
    secretActions: SecretActions,
    projectChanges: ProjectChanges,
    issueNavigation: IssueNavigator,
    catchUpActions: CatchUpActions,
    onCatchUp: () -> Unit,
    onCatchUpDestination: (CatchUpDestination) -> Unit,
    requestedPage: DetailPage?,
    onPageOpened: () -> Unit,
    onOpenDrawer: () -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onBots: () -> Unit,
    draftFields: DraftFields,
    onPickImage: (SessionKey, ImageSource) -> Unit,
    onRemoveImage: (SessionKey, DraftAttachment) -> Unit,
    onReplaceImage: (SessionKey, DraftImage, DraftImage) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
    onChoose: (SessionKey, ULong, List<QuestionChoice>, List<String>?) -> Unit,
    onDownloadUpdate: () -> Unit,
    onInstallUpdate: () -> Unit,
    onAgentLogin: () -> Unit,
    notifications: NotificationMenu,
) {
    BoxWithConstraints(
        Modifier.fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .imePadding(),
    ) {
        val overview = screen.board?.overview
        var selectedProject by rememberSaveable(screen.machine) { mutableStateOf<String?>(null) }
        var creating by rememberSaveable(screen.machine) { mutableStateOf<String?>(null) }
        var editing by rememberSaveable(screen.machine) { mutableStateOf(false) }
        // The screen the sheets were opened on: they never stand over the other one.
        var projectHost by rememberSaveable(screen.machine) { mutableStateOf(WorkView.Projects) }
        val openProject = { id: String ->
            projectHost = view
            selectedProject = id
        }
        if (view == projectHost) {
            val selected = overview?.projects?.find { it.id == selectedProject }
                ?: overview?.archivedProjects?.find { it.id == selectedProject }
            selected?.let { project ->
                ProjectDetailScreen(
                    project, onOpenSessionFromOverview, issueNavigation.show,
                    machine = screen.machine,
                    sessions = screen.sessions,
                    live = screen.standing == Standing.Live,
                    secretSource = screen.secretSource(project.id, secretActions.supported),
                    secretActions = secretActions,
                    onBot = { onProjectBot(project.id, it) },
                    onReport = { onCatchUpDestination(CatchUpDestination.Report(it)) },
                    canOpenBot = screen.standing == Standing.Live && !screen.openingBot,
                    onEdit = if (screen.standing == Standing.Live) ({ editing = true }) else null,
                    onClose = { selectedProject = null },
                )
            }
            val draftId = creating
            if (draftId != null) {
                val arrived = (overview?.projects?.any { it.id == draftId } == true ||
                    overview?.archivedProjects?.any { it.id == draftId } == true) &&
                    !projectChanges.pending(screen.machine, draftId)
                LaunchedEffect(arrived) {
                    if (arrived) {
                        selectedProject = draftId
                        creating = null
                    }
                }
                ProjectEditor(screen, draftId, null, projectChanges, onCancel = { creating = null }) {
                    selectedProject = draftId
                    creating = null
                }
            } else if (editing && selected != null) {
                ProjectEditor(screen, selected.id, selected, projectChanges, onCancel = { editing = false }) {
                    editing = false
                }
            }
        }
        val sessionsShown = view == WorkView.Sessions
        val panes = if (sessionsShown) sessionPanes(maxWidth.value, hasSession = selection != null) else SessionPanes.List
        val split = panes == SessionPanes.SideBySide
        val detailsOnly = panes == SessionPanes.Detail
        val liveDetail = screen.detail?.takeIf { it.session == selection?.session }
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            topBar = {
                if (view == WorkView.Settings) {
                    val settingsProfiles = screen.machineSettings[machine.key]?.let {
                        (it.draft ?: it.snapshot?.settings)?.profiles
                    }.orEmpty()
                    val subtitle = when {
                        settingsRoute == SettingsRoute.Home -> null
                        isWorkMachineRoute(settingsRoute) -> "Work machine · ${machine.name}"
                        else -> "This phone"
                    }
                    TopAppBar(
                        title = {
                            Column {
                                Text(
                                    settingsTitle(settingsRoute, settingsProfiles),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                subtitle?.let {
                                    Text(
                                        it,
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        },
                        navigationIcon = {
                            IconButton(onClick = onSettingsBack) {
                                WorkspaceIcon(
                                    R.drawable.ic_arrow_back,
                                    description = if (settingsRoute == SettingsRoute.Home) "Close settings" else "Back",
                                )
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
                    )
                } else if (detailsOnly) {
                    TopAppBar(
                        title = { SessionTitle(selected, liveDetail?.model, machine.key) },
                        actions = { selected?.let { SessionDetailsButton(it, liveDetail?.model, liveDetail?.effort, liveDetail?.consumption) } },
                        navigationIcon = {
                            IconButton(onClick = { open(null) }) {
                                WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back to sessions")
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
                    )
                } else {
                    TsumugiBar(
                        machine, screen.standing,
                        agentLogin = agentLoginMenu(screen.agentLoginProfiles, screen.loginAttempt),
                        onOpenDrawer, onEdit = { onEdit(machine) }, onAgentLogin, notifications,
                    )
                }
            },
        ) { padding ->
            Column(Modifier.padding(padding).consumeWindowInsets(padding).fillMaxSize()) {
                HorizontalDivider()
                StandingLine(screen.standing, screen.asOfMs)
                UpdateLine(screen, onDownloadUpdate, onInstallUpdate)
                if (screen.openingBot) LinearProgressIndicator(Modifier.fillMaxWidth())
                when (view) {
                    WorkView.Settings -> CompositionLocalProvider(
                        LocalTextFields provides if (isManagePage(settingsRoute)) {
                            remember(machine.key, settingsRoute) { TextFieldGroup() }
                        } else settingsActions.fields(machine.key),
                    ) {
                        SettingsScreen(
                            screen = screen,
                            machine = machine,
                            route = settingsRoute,
                            onNavigate = onSettingsRoute,
                            settingsActions = settingsActions,
                            manageActions = manageActions,
                            notifications = notifications,
                            onAgentLogin = onAgentLogin,
                            onEditMachine = onEdit,
                            onAddMachine = onAdd,
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    WorkView.Projects -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("projects/${machine.key}") {
                            ProjectsScreen(
                                screen, openProject,
                                onCreate = {
                                    projectHost = view
                                    creating = newProjectId()
                                },
                            )
                        }
                    }
                    WorkView.Overview -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("overview/${machine.key}") {
                            OverviewScreen(
                                screen, usageActions, catchUpActions.refresh, onOpenSessionFromOverview,
                                onCatchUp, onBots, onOpenProjects, openProject, onOpenSessions,
                                onOpenIssues, onOpenIssue = issueNavigation.show, onAgentLogin, Modifier.fillMaxSize(),
                            )
                        }
                    }
                    WorkView.CatchUp -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("catchup/${machine.key}") {
                            CatchUpScreen(screen, machine, catchUpActions, onCatchUpDestination, Modifier.fillMaxSize())
                        }
                    }
                    WorkView.Issues -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("issues/${machine.key}") {
                            IssuesScreen(screen, issueNavigation, issueFilter, onIssueFilter, Modifier.fillMaxSize())
                        }
                    }
                    WorkView.Sessions -> Row(Modifier.weight(1f).fillMaxWidth()) {
                        var project by rememberSaveable(machine.key) { mutableStateOf<String?>(null) }
                        if (!detailsOnly) {
                            val list = if (split) Modifier.width(352.dp) else Modifier.weight(1f)
                            paneState.SaveableStateProvider("list/${machine.key}") {
                                SessionList(
                                    machine = machine.key,
                                    project = project,
                                    onProject = { project = it },
                                    screen = screen,
                                    selectedId = selection?.session,
                                    modifier = list.fillMaxHeight(),
                                    onBots = onBots,
                                    onOpen = { open(SessionKey(machine.key, it)) },
                                )
                            }
                        }
                        if (split) VerticalDivider(Modifier.fillMaxHeight())
                        if (panes != SessionPanes.List) {
                            Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.Center) {
                                if (selection == null) {
                                    WorkspaceEmpty(
                                        R.drawable.ic_message, "Select a session",
                                        detail = "Its conversation and timeline will open here.", kind = Kind.Session,
                                    )
                                } else {
                                    paneState.SaveableStateProvider("detail/${selection.machine}/${selection.session}") {
                                        SessionPane(
                                            screen = screen,
                                            session = selected,
                                            selection = selection,
                                            requestedPage = requestedPage,
                                            onPageOpened = onPageOpened,
                                            showTitle = split,
                                            modifier = Modifier.fillMaxSize(),
                                            draftFields = draftFields,
                                            onPickImage = onPickImage,
                                            onRemoveImage = onRemoveImage,
                                            onReplaceImage = onReplaceImage,
                                            onSend = onSend,
                                            onAllowAnotherSend = onAllowAnotherSend,
                                            onChoose = onChoose,
                                            onOpenSession = { open(SessionKey(machine.key, it)) },
                                            onOpenEnded = { onCatchUpDestination(CatchUpDestination.Ended(it)) },
                                            onClose = { open(null) },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun UpdateLine(screen: Screen, onDownload: () -> Unit, onInstall: () -> Unit) {
    val transfer = screen.updateTransfer
    if (transfer == UpdateTransfer.Idle && screen.updateOffer == null) return
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                when (transfer) {
                    UpdateTransfer.Idle -> "Android update available"
                    UpdateTransfer.Downloading -> "Downloading update"
                    UpdateTransfer.Ready -> "Update ready"
                    UpdateTransfer.Installing -> "Waiting for Android to install the update"
                },
                Modifier.weight(1f),
                style = MaterialTheme.typography.bodyMedium,
            )
            when (transfer) {
                UpdateTransfer.Idle -> TextButton(onClick = onDownload) { Text("Download update") }
                UpdateTransfer.Ready -> TextButton(onClick = onInstall) { Text("Install update") }
                UpdateTransfer.Downloading, UpdateTransfer.Installing -> Unit
            }
        }
        if (transfer == UpdateTransfer.Downloading || transfer == UpdateTransfer.Installing) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        HorizontalDivider()
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BotChooser(
    machine: String?,
    projects: List<BotProject>,
    connected: Boolean,
    onDismiss: () -> Unit,
    listState: LazyListState? = null,
    choices: BotChoices? = null,
    onEdit: ((BotAddress) -> Unit)? = null,
    onOpen: (String, String) -> Unit,
) {
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(TsumugiSpacing.xl),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
        ) {
            SectionHeading("Bots", kind = Kind.Bot)
            if (projects.isEmpty()) {
                Text("No project bots on this machine.")
            } else {
                LazyColumn(
                    Modifier.fillMaxWidth().weight(1f, fill = false),
                    state = listState ?: rememberLazyListState(),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    item {
                        Text(
                            if (connected) "Choose a bot to open its Home Chat." else "Reconnect to open a Home Chat.",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    for (project in projects) {
                        item(key = "project/${project.id}") {
                            SectionHeading(project.name, Modifier.padding(top = 12.dp), Kind.Project)
                        }
                        items(project.bots, key = { "bot/${project.id}/${it.id}" }) { bot ->
                            Surface(
                                color = MaterialTheme.colorScheme.surface,
                                shape = MaterialTheme.shapes.small,
                            ) {
                                ListItem(
                                    leadingContent = {
                                        if (bot.picture == null) KindIcon(Kind.Bot, 20.dp, enabled = connected)
                                        else BotPictureIcon(machine, bot.id, BOT_ICON_LIST_DP, bot.picture)
                                    },
                                    supportingContent = if (onEdit == null) {
                                        bot.role?.let { role -> @Composable { Text(role) } }
                                    } else {
                                        {
                                            Text(listOfNotNull(
                                                project.name,
                                                bot.role,
                                                botAgentLabel(bot.fields.profile, choices),
                                                editorChoiceLabel(
                                                    bot.fields.model,
                                                    editorModels(choices?.profiles.orEmpty(), choices?.defaultProfile, bot.fields.profile),
                                                    "Default model",
                                                ),
                                            ).joinToString(" · "))
                                        }
                                    },
                                    trailingContent = {
                                        if (onEdit == null) {
                                            WorkspaceIcon(R.drawable.ic_arrow_right, Modifier.size(18.dp))
                                        } else {
                                            BotRowMenu(bot.name, connected) { onEdit(BotAddress(project.id, bot.id)) }
                                        }
                                    },
                                    colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surface),
                                    modifier = Modifier.clickable(enabled = connected, role = Role.Button) {
                                        onOpen(project.id, bot.id)
                                    },
                                ) { Text(bot.name) }
                            }
                        }
                    }
                }
            }
            TextButton(onClick = onDismiss) { Text("Close") }
        }
    }
}


private fun botAgentLabel(profile: String?, choices: BotChoices?): String {
    val id = profile ?: choices?.defaultProfile
    val label = choices?.profiles?.firstOrNull { it.id == id }?.label
    return when {
        profile != null -> label ?: profile
        label != null -> "Default ($label)"
        else -> "Default agent"
    }
}

@Composable
private fun BotRowMenu(name: String, enabled: Boolean, onEdit: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { menu = true }, enabled = enabled) {
            WorkspaceIcon(R.drawable.ic_dots_vertical, description = "Actions for $name")
        }
        DropdownMenu(expanded = menu && enabled, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("Edit") }, onClick = {
                menu = false
                onEdit()
            })
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TsumugiBar(
    machine: MachineEntry,
    standing: Standing?,
    agentLogin: Pair<String, String?>?,
    onOpenDrawer: () -> Unit,
    onEdit: () -> Unit,
    onAgentLogin: () -> Unit,
    notifications: NotificationMenu,
) {
    var menu by remember { mutableStateOf(false) }
    var choosingKinds by remember { mutableStateOf(false) }
    if (choosingKinds) {
        NotificationSettingsDialog(notifications.kinds, notifications.choose) { choosingKinds = false }
    }
    val colors = MaterialTheme.colorScheme
    val statusColor = when (standing) {
        null, Standing.Live, Standing.Connecting -> colors.onSurfaceVariant
        is Standing.Lost -> colors.tertiary
        is Standing.Refused -> colors.error
    }
    TopAppBar(
        navigationIcon = {
            IconButton(onClick = onOpenDrawer, modifier = Modifier.size(TsumugiSpacing.touchTarget)) {
                WorkspaceIcon(R.drawable.ic_menu_2, description = "Open the menu")
            }
        },
        title = {
            Row(
                Modifier.clickable(role = Role.Button, onClickLabel = "Open the menu", onClick = onOpenDrawer)
                    .heightIn(min = TsumugiSpacing.touchTarget),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WeaveMark(28.dp)
                Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.tight)) {
                    Text("Tsumugi", style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        "${machine.name} · ${standingWord(standing)}",
                        style = MaterialTheme.typography.labelMedium, color = statusColor,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        },
        actions = {
            Box {
                IconButton(onClick = { menu = true }) {
                    WorkspaceIcon(R.drawable.ic_dots_vertical, description = "More")
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (agentLogin != null) {
                        DropdownMenuItem(
                            text = {
                                Column {
                                    Text(agentLogin.first)
                                    agentLogin.second?.let {
                                        Text(it, style = MaterialTheme.typography.labelMedium, color = colors.tertiary)
                                    }
                                }
                            },
                            onClick = {
                                menu = false
                                onAgentLogin()
                            },
                        )
                    }
                    DropdownMenuItem(text = { Text("Edit work machine…") }, onClick = {
                        menu = false
                        onEdit()
                    })
                    DropdownMenuItem(
                        text = { Text(if (notifications.enabled) "Turn off background notifications" else "Enable background notifications") },
                        onClick = {
                            menu = false
                            notifications.toggle()
                        },
                    )
                    DropdownMenuItem(text = { Text("Notification settings…") }, onClick = {
                        menu = false
                        choosingKinds = true
                    })
                }
            }
        },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = colors.surface),
    )
}

@Composable
private fun SessionList(
    machine: String,
    project: String?,
    onProject: (String?) -> Unit,
    screen: Screen,
    selectedId: String?,
    modifier: Modifier,
    onBots: () -> Unit,
    onOpen: (String) -> Unit,
) {
    val page = remember(screen.sessions, project) { sessionPage(screen.sessions, project) }
    LaunchedEffect(project, page.selected) {
        if (project != page.selected) onProject(page.selected)
    }
    val waiting = page.waiting
    var opened by rememberSaveable { mutableStateOf(ArrayList<String>()) }
    val openNow by rememberUpdatedState(onOpen)
    // The rows are skipped only while this is the same object.
    val rows = remember(machine, page.tree, selectedId, opened) {
        SessionRows(
            machine = machine,
            tree = page.tree,
            selectedId = selectedId,
            opened = opened,
            onToggle = { id -> opened = ArrayList(if (id in opened) opened - id else opened + id) },
            onOpen = { openNow(it) },
        )
    }
    Box(modifier, contentAlignment = Alignment.TopCenter) {
        Column(Modifier.fillMaxSize()) {
            PageHeading("Sessions") {
                val canOpenBot = screen.standing == Standing.Live && !screen.openingBot
                FilledTonalButton(
                    onClick = onBots,
                    enabled = canOpenBot,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                ) {
                    KindIcon(Kind.Bot, 18.dp, enabled = canOpenBot)
                    Text("Bots", Modifier.padding(start = 8.dp))
                }
            }
            if (page.filters.isNotEmpty()) {
                Row(
                    Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FilterChip(selected = page.selected == null, onClick = { onProject(null) }, label = { Text("All") })
                    page.filters.forEach { (key, title) ->
                        FilterChip(selected = page.selected == key, onClick = { onProject(key) }, label = { Text(title) })
                    }
                }
            }
            LazyColumn(
                state = key(page.selected) { rememberLazyListState() },
                modifier = Modifier.fillMaxWidth().weight(1f),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.blockGap),
            ) {
                if (waiting.isNotEmpty()) {
                    item(key = "waiting-heading") {
                        SectionHeading("Waiting on you · ${waiting.size}", Modifier.padding(bottom = 2.dp))
                    }
                    items(waiting, key = { "session/${it.session}" }) { rows.Branch(it, depth = 0) }
                }
                for (group in page.groups) {
                    item(key = "project/${group.key}") {
                        SectionHeading(
                            group.title, Modifier.padding(top = 12.dp, bottom = 2.dp),
                            // The group without a key holds the sessions of no project.
                            Kind.Project.takeIf { group.key.isNotEmpty() },
                        )
                    }
                    items(group.roots, key = { "session/${it.session}" }) { rows.Branch(it, depth = 0) }
                }
                if (screen.sessions.isEmpty() && screen.standing == Standing.Live) {
                    item(key = "empty") {
                        Box(Modifier.fillMaxWidth().padding(top = 24.dp), contentAlignment = Alignment.Center) {
                            WorkspaceEmpty(R.drawable.ic_message, "No sessions on this machine", kind = Kind.Session)
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun SectionHeading(title: String, modifier: Modifier = Modifier, kind: Kind? = null) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (kind != null) KindIcon(kind, 16.dp)
        Text(
            title, Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** A session's row: [caption] says whose worker it is, and [below] holds what folds into it. */
@Composable
internal fun SessionCard(
    machine: String,
    session: SessionEntry,
    isSelected: Boolean,
    caption: String?,
    below: @Composable () -> Unit,
    onOpen: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onOpen,
        modifier = Modifier.fillMaxWidth().semantics { selected = isSelected },
        shape = MaterialTheme.shapes.medium,
        color = if (isSelected) colors.secondaryContainer else colors.surface,
        border = BorderStroke(1.dp, if (isSelected) colors.primary else colors.outlineVariant),
    ) {
        Column(
            Modifier.padding(TsumugiSpacing.cardInset),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
                    if (caption != null) {
                        Text(
                            "↳ $caption", color = colors.onSurfaceVariant,
                            style = MaterialTheme.typography.labelMedium,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    NameWithStatus(machine, session, MaterialTheme.typography.titleMedium, maxLines = 2)
                    SessionContext(session)
                }
                WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.padding(top = 2.dp).size(18.dp))
            }
            session.lastAgent?.let { SessionPreview(session.agent, it) }
            session.lastUser?.let { SessionPreview("You", it) }
            below()
        }
    }
}

@Composable
private fun SessionPreview(who: String, text: String) {
    Text(
        buildAnnotatedString {
            withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)) {
                append(who)
            }
            append("  ·  ")
            append(text)
        },
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
    )
}

/** A session's name with its status beside it, which wraps below the name only when the name leaves no room. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun NameWithStatus(
    machine: String,
    session: SessionEntry,
    style: androidx.compose.ui.text.TextStyle,
    maxLines: Int,
    modifier: Modifier = Modifier,
) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        WithBotPicture(machine, session.botId, BOT_ICON_INLINE_DP) {
            Text(
                session.name, Modifier.semantics { heading() },
                style = style, maxLines = maxLines, overflow = TextOverflow.Ellipsis,
            )
        }
        SessionStatusBadge(session)
        session.workingSinceMs?.let { WorkElapsed(it) }
    }
}

@Composable
internal fun WithBotPicture(machine: String?, botId: String?, sizeDp: Int, content: @Composable () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        botId?.let { BotPictureIcon(machine, it, sizeDp) }
        content()
    }
}

@Composable
internal fun SessionTitle(session: SessionEntry?, liveModel: String? = null, machine: String? = null) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (session == null) {
            Text("Session", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        } else {
            WithBotPicture(machine, session.botId, BOT_ICON_TITLE_DP) {
                Text(
                    session.name, Modifier.semantics { heading() },
                    style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            // The status, in its colour as words, leads the second line, and the line scrolls sideways when it is longer than the header.
            SessionContext(session, liveModel, scrolls = true) {
                SessionStatusWords(session)
                Text("·", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

@Composable
private fun StandingLine(standing: Standing?, asOfMs: Long?) {
    if (standing == Standing.Live) return
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    ForegroundPolling(asOfMs) {
        while (true) {
            now = System.currentTimeMillis()
            delay(30_000)
        }
    }
    val age = asOfMs?.let { " Shown as of ${age(now, it)}." } ?: ""
    val text = when (standing) {
        null, Standing.Connecting -> "Connecting…$age"
        Standing.Live -> return
        is Standing.Lost -> "${standing.why}. Trying again.$age"
        is Standing.Refused -> "${standing.why}.$age"
    }
    val colors = MaterialTheme.colorScheme
    val (background, foreground) = when (standing) {
        is Standing.Refused -> colors.errorContainer to colors.onErrorContainer
        is Standing.Lost -> colors.tertiaryContainer to colors.onTertiaryContainer
        else -> colors.surfaceContainer to colors.onSurfaceVariant
    }
    Surface(
        color = background,
        contentColor = foreground,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text(
            text, Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall,
        )
    }
}
