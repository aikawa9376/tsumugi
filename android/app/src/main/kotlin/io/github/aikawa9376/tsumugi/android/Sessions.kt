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
import androidx.compose.foundation.layout.RowScope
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
    onNavigate: ((NavStack) -> NavStack) -> Unit,
    onBack: () -> Unit,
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
    val nav = screen.nav
    val page = nav.current
    var asking by remember(machine.key) { mutableStateOf<BotRequest?>(null) }
    var openEnded by rememberSaveable(machine.key) { mutableStateOf<String?>(null) }
    LaunchedEffect(page) {
        // The Review page is there only once the session is known to have changes; a request not met soon is dropped.
        if ((page as? NavEntry.Session)?.page != null) {
            delay(4_000)
            onNavigate(NavStack::pageOpened)
        }
    }
    val uri = LocalUriHandler.current
    val paneState = rememberSaveableStateHolder()
    val focus = LocalFocusManager.current
    val stateKeys = nav.stateKeys
    val keptKeys = remember(machine.key) { mutableSetOf<String>() }
    LaunchedEffect(machine.key, stateKeys) {
        // A screen that has left the history is not come back to, only opened anew.
        (keptKeys - stateKeys).forEach { paneState.removeState("$it/${machine.key}") }
        keptKeys.clear()
        keptKeys += stateKeys
    }
    val navigate = { change: (NavStack) -> NavStack ->
        focus.clearFocus()
        onNavigate(change)
    }
    val show = { entry: NavEntry -> navigate { it.push(entry) } }

    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    var handledNotification by rememberSaveable { mutableStateOf<String?>(null) }
    val closeSheets = {
        choosingBot = false
        asking = null
        editBot = null
        openEnded = null
    }
    val app = LocalContext.current.applicationContext as TsumugiApplication
    val viewing = selection.takeIf { selected != null && !drawer.isOpen }
    LifecycleResumeEffect(viewing) {
        app.visibleSession = viewing
        onPauseOrDispose {
            if (app.visibleSession == viewing) app.visibleSession = null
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
                onOpenBot(project, bot, about)
            },
        )
    }
    editBot?.let { BotEditor(it, screen, botEditorActions) { editBot = null } }
    CompositionLocalProvider(
        LocalPullFeedbackLinks provides screen.board?.pullFeedback?.let { PullFeedbackLinks(it, feedbackActions.open) },
        LocalEditBot provides editBotHere.takeIf { screen.standing == Standing.Live },
        LocalOpenUsageGuard provides { navigate { it.settings(SettingsRoute.General) } },
        LocalReadinessEntries provides remember(readiness, screen.machine, screen.liveGeneration(), onNavigate) {
            ReadinessEntries(readiness, screen.machine, screen.liveGeneration()) { place ->
                onNavigate { it.push(NavEntry.Readiness(place)) }
            }
        },
    ) {
        WithIssueSheets(screen, issueActions, onAskBot = { asking = it }) { issueNavigation ->
            LaunchedEffect(screen.notificationOpen) {
                if (screen.notificationOpen != null && screen.notificationOpen != handledNotification) {
                    handledNotification = screen.notificationOpen
                    closeSheets()
                    issueNavigation.dismiss()
                    focus.clearFocus()
                    drawer.close()
                }
            }
            val stands = screen.navStands()
            val goBack = {
                focus.clearFocus()
                // Leaving the last readiness shows again the task it was opened from.
                nav.taskLeftFor(nav.back(stands))?.let(issueNavigation.show)
                onBack()
            }
            BackHandler(enabled = drawer.isOpen) { scope.launch { drawer.close() } }
            BackHandler(enabled = !drawer.isOpen && nav.canGoBack(stands), onBack = goBack)
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val sheetWidth = maxWidth * 0.8f
                val sections = drawerSections(
                    screen.machines, machine.key, screen.standing == Standing.Live, standingWord(screen.standing),
                    nav.view, screen.board?.overview?.needsYou?.size ?: 0,
                )
                ModalNavigationDrawer(
                    drawerState = drawer,
                    gesturesEnabled = page !is NavEntry.Session || drawer.isOpen,
                    drawerContent = {
                        ModalDrawerSheet(Modifier.width(sheetWidth)) {
                            DrawerContent(sections) { destination ->
                                scope.launch { drawer.close() }
                                val goTo = { to: NavEntry ->
                                    feedbackActions.close()
                                    navigate { it.switchTopLevel(to) }
                                }
                                closeSheets()
                                issueNavigation.dismiss()
                                when (destination) {
                                    DrawerDestination.Sessions -> goTo(NavEntry.Sessions)
                                    DrawerDestination.Overview -> goTo(NavEntry.Overview)
                                    DrawerDestination.Projects -> goTo(NavEntry.Projects)
                                    DrawerDestination.Issues -> goTo(nav.issues)
                                    DrawerDestination.Bots -> choosingBot = true
                                    DrawerDestination.Settings -> goTo(NavEntry.Settings())
                                    is DrawerDestination.Machine -> onSelect(destination.key)
                                    DrawerDestination.PairMachine -> onAdd()
                                }
                            }
                        }
                    },
                ) {
                    WorkContent(
                        screen, machine, page,
                        goBack = goBack,
                        show = show,
                        navigate = navigate,
                        settingsActions = settingsActions,
                        manageActions = manageActions,
                        readiness = readiness,
                        selection, selected, paneState,
                        drawerOpen = drawer.isOpen,
                        onProjectBot = { project, bot -> onOpenBot(project, bot, null) },
                        usageActions, secretActions, projectChanges, issueNavigation, catchUpActions,
                        onCatchUpDestination = { destination ->
                            when (destination) {
                                is CatchUpDestination.Question ->
                                    show(NavEntry.Session(destination.session.session, destination.page))
                                is CatchUpDestination.Session -> show(NavEntry.Session(destination.id))
                                is CatchUpDestination.Ended -> openEnded = destination.code
                                is CatchUpDestination.Issue -> issueNavigation.show(destination.id)
                                is CatchUpDestination.Report -> show(NavEntry.Report(destination.id.toLong()))
                                is CatchUpDestination.Pull -> {
                                    runCatching { uri.openUri(destination.url) }
                                }
                            }
                        },
                        onOpenDrawer = { scope.launch { drawer.open() } },
                        onAdd, onEdit, onBots = { choosingBot = true },
                        draftFields, onPickImage, onRemoveImage, onReplaceImage, onSend, onAllowAnotherSend, onChoose,
                        onDownloadUpdate, onInstallUpdate, onAgentLogin, notifications,
                    )
                    openEnded?.let { code ->
                        EndedSheet(
                            code, screen, endedActions,
                            onIssue = { issue ->
                                openEnded = null
                                issueNavigation.show(issue)
                            },
                            onResumed = { openEnded = null },
                            onClose = { openEnded = null },
                        )
                    }
                }
            }
        }
    }
    screen.pullComments?.let { pull ->
        PullFeedbackSheet(screen, pull, feedbackActions)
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
    page: NavEntry,
    goBack: () -> Unit,
    show: (NavEntry) -> Unit,
    navigate: ((NavStack) -> NavStack) -> Unit,
    settingsActions: MachineSettingsActions,
    manageActions: ManageActions,
    readiness: ReadinessHub,
    selection: SessionKey?,
    selected: SessionEntry?,
    paneState: androidx.compose.runtime.saveable.SaveableStateHolder,
    drawerOpen: Boolean,
    onProjectBot: (String, String) -> Unit,
    usageActions: UsageActions,
    secretActions: SecretActions,
    projectChanges: ProjectChanges,
    issueNavigation: IssueNavigator,
    catchUpActions: CatchUpActions,
    onCatchUpDestination: (CatchUpDestination) -> Unit,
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
        val project = (page as? NavEntry.Project)?.let { shown -> screen.projects().find { it.id == shown.id } }
        var creating by rememberSaveable(screen.machine) { mutableStateOf<String?>(null) }
        var editing by rememberSaveable(screen.machine, page.identity) { mutableStateOf(false) }
        val openSession = { id: String -> show(NavEntry.Session(id)) }
        val openProject = { id: String -> show(NavEntry.Project(id)) }
        val draftId = creating
        if (page == NavEntry.Projects && draftId != null) {
            val arrived = screen.projects().any { it.id == draftId } && !projectChanges.pending(screen.machine, draftId)
            val created = {
                creating = null
                openProject(draftId)
            }
            LaunchedEffect(arrived) { if (arrived) created() }
            ProjectEditor(screen, draftId, null, projectChanges, onCancel = { creating = null }, onSaved = created)
        } else if (editing && project != null) {
            ProjectEditor(screen, project.id, project, projectChanges, onCancel = { editing = false }) { editing = false }
        }
        if (page is NavEntry.Readiness) {
            paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                ReadinessScreen(
                    screen = screen,
                    hub = readiness,
                    place = page.place,
                    onBack = goBack,
                    onOpenPlace = { show(NavEntry.Readiness(it)) },
                    onOpenReview = { show(NavEntry.Session(it, DetailPage.Review)) },
                    modifier = Modifier.fillMaxSize(),
                )
            }
            return@BoxWithConstraints
        }
        val sessionsShown = page == NavEntry.Sessions || page is NavEntry.Session
        val panes = if (sessionsShown) sessionPanes(maxWidth.value, hasSession = page is NavEntry.Session) else SessionPanes.List
        val split = panes == SessionPanes.SideBySide
        val detailsOnly = panes == SessionPanes.Detail
        val liveDetail = screen.detail?.takeIf { it.session == selection?.session }
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            topBar = {
                if (page is NavEntry.Settings) {
                    val settingsRoute = page.route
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
                            IconButton(onClick = goBack) {
                                WorkspaceIcon(
                                    R.drawable.ic_arrow_back,
                                    description = if (settingsRoute == SettingsRoute.Home) "Close settings" else "Back",
                                )
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
                    )
                } else if (page is NavEntry.Project) {
                    PageBar(project?.name ?: "Project", goBack) {
                        TextButton(
                            enabled = project != null && screen.standing == Standing.Live,
                            onClick = { editing = true },
                        ) { Text("Edit") }
                    }
                } else if (page is NavEntry.Report) {
                    PageBar("Report", goBack)
                } else if (detailsOnly) {
                    TopAppBar(
                        title = { SessionTitle(selected, liveDetail?.model, machine.key) },
                        actions = { selected?.let { SessionDetailsButton(it, liveDetail?.model, liveDetail?.effort, liveDetail?.consumption) } },
                        navigationIcon = {
                            IconButton(onClick = goBack) {
                                WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back")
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
                when (page) {
                    is NavEntry.Settings -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            CompositionLocalProvider(
                                LocalTextFields provides if (isManagePage(page.route)) {
                                    remember(machine.key, page.route) { TextFieldGroup() }
                                } else settingsActions.fields(machine.key),
                            ) {
                                SettingsScreen(
                                    screen = screen,
                                    machine = machine,
                                    route = page.route,
                                    onNavigate = { route -> navigate { it.settings(route) } },
                                    settingsActions = settingsActions,
                                    manageActions = manageActions,
                                    notifications = notifications,
                                    onAgentLogin = onAgentLogin,
                                    onEditMachine = onEdit,
                                    onAddMachine = onAdd,
                                    modifier = Modifier.fillMaxSize(),
                                )
                            }
                        }
                    }
                    is NavEntry.Project -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        if (project == null) {
                            WorkspaceEmpty(
                                R.drawable.ic_briefcase,
                                if (screen.board?.overview == null) "No projects received yet" else "This project is not listed",
                                modifier = Modifier.align(Alignment.Center),
                                kind = Kind.Project,
                            )
                        } else {
                            paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                                ProjectDetailScreen(
                                    project, openSession, issueNavigation.show,
                                    machine = screen.machine,
                                    sessions = screen.sessions,
                                    live = screen.standing == Standing.Live,
                                    secretSource = screen.secretSource(project.id, secretActions.supported),
                                    secretActions = secretActions,
                                    onBot = { onProjectBot(project.id, it) },
                                    onReport = { onCatchUpDestination(CatchUpDestination.Report(it)) },
                                    canOpenBot = screen.standing == Standing.Live && !screen.openingBot,
                                )
                            }
                        }
                    }
                    is NavEntry.Report -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            ReportScreen(page.id.toULong(), screen, catchUpActions.readReport, onSource = onCatchUpDestination)
                        }
                    }
                    NavEntry.Projects -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            ProjectsScreen(screen, openProject, onCreate = { creating = newProjectId() })
                        }
                    }
                    NavEntry.Overview -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            OverviewScreen(
                                screen, usageActions, catchUpActions.refresh, openSession,
                                onCatchUp = { show(NavEntry.CatchUp) },
                                onBots,
                                onOpenProjects = { show(NavEntry.Projects) },
                                openProject,
                                onOpenSessions = { show(NavEntry.Sessions) },
                                onOpenIssues = { show(NavEntry.Issues(it)) },
                                onOpenIssue = issueNavigation.show, onAgentLogin, Modifier.fillMaxSize(),
                            )
                        }
                    }
                    NavEntry.CatchUp -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            CatchUpScreen(screen, machine, catchUpActions, onCatchUpDestination, Modifier.fillMaxSize())
                        }
                    }
                    is NavEntry.Issues -> Box(Modifier.weight(1f).fillMaxWidth()) {
                        paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                            IssuesScreen(
                                screen, issueNavigation, page.filter,
                                onFilter = { filter -> navigate { it.filter(filter) } },
                                Modifier.fillMaxSize(),
                                drawerOpen = drawerOpen,
                            )
                        }
                    }
                    is NavEntry.Readiness -> Unit
                    NavEntry.Sessions, is NavEntry.Session -> Row(Modifier.weight(1f).fillMaxWidth()) {
                        if (!detailsOnly) {
                            val list = if (split) Modifier.width(352.dp) else Modifier.weight(1f)
                            paneState.SaveableStateProvider("${NavEntry.Sessions.stateKey}/${machine.key}") {
                                var filter by rememberSaveable { mutableStateOf<String?>(null) }
                                SessionList(
                                    machine = machine.key,
                                    project = filter,
                                    onProject = { filter = it },
                                    screen = screen,
                                    selectedId = selection?.session,
                                    modifier = list.fillMaxHeight(),
                                    onBots = onBots,
                                    onOpen = { id -> navigate { it.choose(id) } },
                                )
                            }
                        }
                        if (split) VerticalDivider(Modifier.fillMaxHeight())
                        if (panes != SessionPanes.List) {
                            Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.Center) {
                                if (selection == null && page is NavEntry.Session) {
                                    WorkspaceEmpty(R.drawable.ic_message, "Opening the Home Chat…", kind = Kind.Session)
                                } else if (selection == null) {
                                    WorkspaceEmpty(
                                        R.drawable.ic_message, "Select a session",
                                        detail = "Its conversation and timeline will open here.", kind = Kind.Session,
                                    )
                                } else {
                                    paneState.SaveableStateProvider("${page.stateKey}/${machine.key}") {
                                        SessionPane(
                                            screen = screen,
                                            session = selected,
                                            selection = selection,
                                            requestedPage = (page as? NavEntry.Session)?.page,
                                            onPageOpened = { navigate(NavStack::pageOpened) },
                                            showTitle = split,
                                            modifier = Modifier.fillMaxSize(),
                                            draftFields = draftFields,
                                            onPickImage = onPickImage,
                                            onRemoveImage = onRemoveImage,
                                            onReplaceImage = onReplaceImage,
                                            onSend = onSend,
                                            onAllowAnotherSend = onAllowAnotherSend,
                                            onChoose = onChoose,
                                            onOpenSession = openSession,
                                            onOpenEnded = { onCatchUpDestination(CatchUpDestination.Ended(it)) },
                                            onBack = goBack,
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

/** The bar of a page that going back leaves. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PageBar(title: String, onBack: () -> Unit, actions: @Composable RowScope.() -> Unit = {}) {
    TopAppBar(
        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        actions = actions,
        navigationIcon = {
            IconButton(onClick = onBack) { WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back") }
        },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
    )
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
