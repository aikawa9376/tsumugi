package io.github.aikawa9376.tsumugi.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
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
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.delay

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

internal fun sessionSections(sessions: List<SessionEntry>): Pair<List<SessionEntry>, List<SessionEntry>> =
    sessions.partition { it.wait != null || it.prompt is Prompt.AtWindow }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun WorkScreen(
    screen: Screen,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onOpen: (SessionKey?) -> Unit,
    onOpenBot: (String, String) -> Unit,
    onDraft: (SessionKey, String) -> Unit,
    onPickImage: (SessionKey, ImageSource) -> Unit,
    onRemoveImage: (SessionKey, DraftImage) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
    onDownloadUpdate: () -> Unit,
    onInstallUpdate: () -> Unit,
    onAgentLogin: () -> Unit,
) {
    val machine = screen.machines.firstOrNull { it.key == screen.machine } ?: return
    val selection = screen.session?.let { SessionKey(machine.key, it) }
    val selected = screen.sessions.firstOrNull { it.session == selection?.session }
    var choosingBot by rememberSaveable(machine.key) { mutableStateOf(false) }
    val paneState = rememberSaveableStateHolder()
    val focus = LocalFocusManager.current
    val open = { session: SessionKey? ->
        if (session != selection) {
            focus.clearFocus()
            onOpen(session)
        }
    }

    BackHandler(enabled = selection != null) { open(null) }
    if (choosingBot) {
        BotChooser(
            projects = screen.botProjects,
            connected = screen.standing == Standing.Live,
            onDismiss = { choosingBot = false },
            onOpen = { project, bot ->
                choosingBot = false
                focus.clearFocus()
                onOpenBot(project, bot)
            },
        )
    }
    BoxWithConstraints(
        Modifier.fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .imePadding(),
    ) {
        val panes = sessionPanes(maxWidth.value, hasSession = selection != null)
        val split = panes == SessionPanes.SideBySide
        val detailsOnly = panes == SessionPanes.Detail
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            topBar = {
                if (detailsOnly) {
                    TopAppBar(
                        title = { SessionTitle(selected) },
                        navigationIcon = {
                            IconButton(onClick = { open(null) }) {
                                WorkspaceIcon(R.drawable.ic_arrow_back, description = "Back to sessions")
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
                    )
                } else {
                    MachineBar(
                        screen.machines, machine, screen.standing,
                        nameWidth = (maxWidth * 0.37f).coerceIn(88.dp, 176.dp),
                        onSelect, onAdd, onEdit,
                    )
                }
            },
        ) { padding ->
            Column(Modifier.padding(padding).consumeWindowInsets(padding).fillMaxSize()) {
                HorizontalDivider()
                StandingLine(screen.standing, screen.asOfMs)
                UpdateLine(screen, onDownloadUpdate, onInstallUpdate)
                if (screen.agentLoginProfiles != null || screen.loginAttempt != null) {
                    val signedOut = screen.agentLoginProfiles.orEmpty().count { it.loggedOut }
                    val label = when {
                        screen.loginAttempt?.progress?.pending() == true -> "Agent sign-in in progress"
                        signedOut == 1 -> "Agent sign-in · 1 profile signed out"
                        signedOut > 1 -> "Agent sign-in · $signedOut profiles signed out"
                        else -> "Agent sign-in"
                    }
                    TextButton(onClick = onAgentLogin) { Text(label) }
                }
                if (screen.openingBot) LinearProgressIndicator(Modifier.fillMaxWidth())
                Row(Modifier.weight(1f).fillMaxWidth()) {
                    if (!detailsOnly) {
                        val list = if (split) Modifier.width(352.dp) else Modifier.weight(1f)
                        paneState.SaveableStateProvider("list/${machine.key}") {
                            SessionList(
                                screen = screen,
                                selectedId = selection?.session,
                                modifier = list.fillMaxHeight(),
                                onBots = { choosingBot = true },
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
                                    detail = "Its conversation and timeline will open here.",
                                )
                            } else {
                                paneState.SaveableStateProvider("detail/${selection.machine}/${selection.session}") {
                                    SessionPane(
                                        screen = screen,
                                        session = selected,
                                        selection = selection,
                                        showTitle = split,
                                        modifier = Modifier.fillMaxSize(),
                                        onDraft = onDraft,
                                        onPickImage = onPickImage,
                                        onRemoveImage = onRemoveImage,
                                        onSend = onSend,
                                        onAllowAnotherSend = onAllowAnotherSend,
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

@Composable
private fun BotChooser(
    projects: List<BotProject>,
    connected: Boolean,
    onDismiss: () -> Unit,
    onOpen: (String, String) -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { IconTile(R.drawable.ic_bot, size = 48.dp) },
        title = { Text("Bots", Modifier.semantics { heading() }) },
        text = {
            if (projects.isEmpty()) {
                Text("No project bots on this machine.")
            } else {
                LazyColumn(
                    Modifier.fillMaxWidth().heightIn(max = 360.dp),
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
                            SectionHeading(project.name, Modifier.padding(top = 12.dp))
                        }
                        items(project.bots, key = { "bot/${project.id}/${it.id}" }) { bot ->
                            Surface(
                                color = MaterialTheme.colorScheme.surface,
                                shape = MaterialTheme.shapes.small,
                            ) {
                                ListItem(
                                    leadingContent = { WorkspaceIcon(R.drawable.ic_bot, Modifier.size(20.dp)) },
                                    trailingContent = { WorkspaceIcon(R.drawable.ic_arrow_right, Modifier.size(18.dp)) },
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
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Close") } },
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MachineBar(
    machines: List<MachineEntry>,
    machine: MachineEntry,
    standing: Standing?,
    nameWidth: Dp,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val (status, statusColor) = when (standing) {
        Standing.Live -> "Connected" to colors.primary
        null, Standing.Connecting -> "Connecting" to colors.onSurfaceVariant
        is Standing.Lost -> "Offline" to colors.tertiary
        is Standing.Refused -> "Connection refused" to colors.error
    }
    TopAppBar(
        title = {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                WeaveMark(29.dp)
                Text("Tsumugi", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        },
        actions = {
            Box(Modifier.padding(end = 12.dp)) {
                Surface(
                    onClick = { menu = true },
                    shape = MaterialTheme.shapes.small,
                    color = colors.surfaceContainerLow,
                    border = BorderStroke(1.dp, colors.outlineVariant),
                ) {
                    Row(
                        Modifier.heightIn(min = 48.dp).padding(horizontal = 10.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        WorkspaceIcon(R.drawable.ic_device_desktop, Modifier.size(18.dp))
                        Column(Modifier.widthIn(max = nameWidth)) {
                            Text(
                                machine.name, style = MaterialTheme.typography.labelLarge,
                                maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                status, style = MaterialTheme.typography.labelMedium,
                                color = statusColor, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                        }
                        WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(14.dp))
                    }
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    machines.forEach {
                        val current = it.key == machine.key
                        DropdownMenuItem(
                            text = {
                                Column {
                                    Text(it.name)
                                    if (current) Text("Selected", style = MaterialTheme.typography.labelMedium)
                                }
                            },
                            onClick = {
                                menu = false
                                onSelect(it.key)
                            },
                            modifier = Modifier.semantics { selected = current },
                        )
                    }
                    HorizontalDivider()
                    DropdownMenuItem(text = { Text("Edit work machine…") }, onClick = {
                        menu = false
                        onEdit(machine)
                    })
                    DropdownMenuItem(text = { Text("Pair another machine…") }, onClick = {
                        menu = false
                        onAdd()
                    })
                }
            }
        },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = colors.surface),
    )
}

@Composable
private fun SessionList(
    screen: Screen,
    selectedId: String?,
    modifier: Modifier,
    onBots: () -> Unit,
    onOpen: (String) -> Unit,
) {
    val (waiting, other) = remember(screen.sessions) { sessionSections(screen.sessions) }
    Box(modifier, contentAlignment = Alignment.TopCenter) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 18.dp, bottom = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Sessions", Modifier.weight(1f).semantics { heading() },
                    style = MaterialTheme.typography.headlineMedium,
                )
                FilledTonalButton(
                    onClick = onBots,
                    enabled = screen.standing == Standing.Live && !screen.openingBot,
                    contentPadding = PaddingValues(horizontal = 13.dp, vertical = 8.dp),
                ) {
                    WorkspaceIcon(R.drawable.ic_bot, Modifier.size(18.dp))
                    Text("Bots", Modifier.padding(start = 7.dp))
                }
            }
            LazyColumn(
                modifier = Modifier.fillMaxWidth().weight(1f),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (waiting.isNotEmpty()) {
                    item(key = "waiting-heading") {
                        SectionHeading("Waiting on you · ${waiting.size}", Modifier.padding(bottom = 2.dp))
                    }
                    items(waiting, key = { "session/${it.session}" }) {
                        SessionCard(it, selectedId == it.session) { onOpen(it.session) }
                    }
                }
                if (other.isNotEmpty()) {
                    if (waiting.isNotEmpty()) {
                        item(key = "other-heading") {
                            SectionHeading("Other sessions", Modifier.padding(top = 12.dp, bottom = 2.dp))
                        }
                    }
                    items(other, key = { "session/${it.session}" }) {
                        SessionCard(it, selectedId == it.session) { onOpen(it.session) }
                    }
                }
                if (screen.sessions.isEmpty() && screen.standing == Standing.Live) {
                    item(key = "empty") {
                        Box(Modifier.fillMaxWidth().padding(top = 24.dp), contentAlignment = Alignment.Center) {
                            WorkspaceEmpty(R.drawable.ic_message, "No sessions on this machine")
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SectionHeading(title: String, modifier: Modifier = Modifier) {
    Text(
        title, modifier.semantics { heading() },
        style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun SessionCard(session: SessionEntry, isSelected: Boolean, onOpen: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onOpen,
        modifier = Modifier.fillMaxWidth().semantics { selected = isSelected },
        shape = MaterialTheme.shapes.medium,
        color = if (isSelected) colors.primaryContainer else colors.surface,
        border = BorderStroke(1.dp, if (isSelected) colors.primary else colors.outlineVariant),
    ) {
        Column(
            Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        session.name, style = MaterialTheme.typography.titleMedium,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                    SessionContext(session)
                }
                WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.padding(top = 2.dp).size(17.dp))
            }
            SessionStatus(session)
            val prompt = session.prompt
            if (prompt is Prompt.AtWindow) {
                Text(
                    prompt.asks, style = MaterialTheme.typography.bodySmall,
                    color = colors.tertiary, maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
            }
            session.lastAgent?.let { SessionPreview(session.agent, it) }
            session.lastUser?.let { SessionPreview("You", it) }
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

@Composable
internal fun SessionTitle(session: SessionEntry?) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            session?.name ?: "Session", Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        session?.let { SessionContext(it) }
    }
}

@Composable
private fun SessionContext(session: SessionEntry) {
    val context = listOf(session.workspace, session.agent).filter(String::isNotBlank).joinToString(" · ")
    if (context.isNotEmpty()) {
        Text(
            context, color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
internal fun SessionStatus(session: SessionEntry) {
    val colors = MaterialTheme.colorScheme
    when {
        session.prompt is Prompt.AtWindow ->
            StatusBadge("Answer at a window", colors.tertiaryContainer, colors.onTertiaryContainer)
        session.prompt is Prompt.Reply ->
            StatusBadge("Waiting for your reply", colors.tertiaryContainer, colors.onTertiaryContainer)
        session.wait != null ->
            StatusBadge("Waiting", colors.tertiaryContainer, colors.onTertiaryContainer)
        else ->
            StatusBadge(session.state.replaceFirstChar(Char::uppercaseChar), colors.surfaceContainer, colors.onSurfaceVariant)
    }
}

@Composable
private fun StandingLine(standing: Standing?, asOfMs: Long?) {
    if (standing == Standing.Live) return
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(asOfMs) {
        now = System.currentTimeMillis()
        while (true) {
            delay(30_000)
            now = System.currentTimeMillis()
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
