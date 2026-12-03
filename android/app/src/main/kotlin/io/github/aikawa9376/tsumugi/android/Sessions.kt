package io.github.aikawa9376.tsumugi.android

import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationMessage
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.TimelineTask
import kotlin.math.roundToInt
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WorkScreen(
    screen: Screen,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onOpen: (SessionKey?) -> Unit,
    onOpenBot: (String, String) -> Unit,
    onDraft: (SessionKey, String) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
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
            topBar = {
                if (detailsOnly) {
                    TopAppBar(
                        title = {
                            Column {
                                Text(
                                    selected?.name ?: "Session",
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                selected?.let { SessionContext(it) }
                            }
                        },
                        navigationIcon = {
                            IconButton(
                                onClick = { open(null) },
                                modifier = Modifier.semantics { contentDescription = "Back to sessions" },
                            ) {
                                Text(
                                    "←", Modifier.clearAndSetSemantics {},
                                    style = MaterialTheme.typography.titleLarge,
                                )
                            }
                        },
                    )
                } else {
                    MachineBar(
                        screen.machines, machine, onSelect, onAdd, onEdit,
                        botsEnabled = screen.standing == Standing.Live && !screen.openingBot,
                        onBots = { choosingBot = true },
                    )
                }
            },
        ) { padding ->
            Column(Modifier.padding(padding).consumeWindowInsets(padding).fillMaxSize()) {
                StandingLine(screen.standing, screen.asOfMs)
                if (screen.openingBot) LinearProgressIndicator(Modifier.fillMaxWidth())
                Row(Modifier.weight(1f).fillMaxWidth()) {
                    if (!detailsOnly) {
                        val list = if (split) Modifier.width(320.dp) else Modifier.weight(1f)
                        Surface(list.fillMaxHeight(), color = MaterialTheme.colorScheme.surfaceContainerLow) {
                            paneState.SaveableStateProvider("list/${machine.key}") {
                                SessionList(screen, selectedId = selection?.session) {
                                    open(SessionKey(machine.key, it))
                                }
                            }
                        }
                    }
                    if (split) VerticalDivider(Modifier.fillMaxHeight())
                    if (panes != SessionPanes.List) {
                        Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.TopCenter) {
                            if (selection == null) {
                                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                    Text("Select a session", style = MaterialTheme.typography.titleMedium)
                                }
                            } else {
                                paneState.SaveableStateProvider("detail/${selection.machine}/${selection.session}") {
                                    SessionPane(
                                        screen = screen,
                                        session = selected,
                                        selection = selection,
                                        showTitle = split,
                                        modifier = Modifier.widthIn(max = 760.dp).fillMaxSize(),
                                        onDraft = onDraft,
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
private fun BotChooser(
    projects: List<BotProject>,
    connected: Boolean,
    onDismiss: () -> Unit,
    onOpen: (String, String) -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Bots") },
        text = {
            if (projects.isEmpty()) {
                Text("No project bots on this machine.")
            } else {
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
                    for (project in projects) {
                        item(key = "project/${project.id}") {
                            Text(
                                project.name,
                                Modifier.padding(top = 8.dp),
                                style = MaterialTheme.typography.titleSmall,
                            )
                        }
                        items(project.bots, key = { "bot/${project.id}/${it.id}" }) { bot ->
                            TextButton(onClick = { onOpen(project.id, bot.id) }, enabled = connected) {
                                Text(bot.name)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Close") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MachineBar(
    machines: List<MachineEntry>,
    machine: MachineEntry,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    botsEnabled: Boolean,
    onBots: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    TopAppBar(
        title = { Text("Sessions") },
        actions = {
            TextButton(onClick = onBots, enabled = botsEnabled) { Text("Bots") }
            Box {
                TextButton(onClick = { menu = true }) {
                    Text(machine.name, Modifier.widthIn(max = 156.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(" ▾")
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    machines.forEach {
                        DropdownMenuItem(text = { Text(it.name) }, onClick = {
                            menu = false
                            onSelect(it.key)
                        })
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
    )
}

@Composable
private fun SessionList(screen: Screen, selectedId: String?, onOpen: (String) -> Unit) {
    if (screen.sessions.isEmpty() && screen.standing == Standing.Live) {
        Text("No sessions on this machine.", Modifier.padding(16.dp))
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(screen.sessions, key = { it.session }) { session ->
            val isSelected = session.session == selectedId
            Card(
                onClick = { onOpen(session.session) },
                modifier = Modifier.fillMaxWidth().semantics { selected = isSelected },
                colors = CardDefaults.cardColors(
                    containerColor = if (isSelected) MaterialTheme.colorScheme.secondaryContainer
                    else MaterialTheme.colorScheme.surface,
                ),
                border = if (isSelected) BorderStroke(1.dp, MaterialTheme.colorScheme.outline) else null,
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        session.name, style = MaterialTheme.typography.titleMedium,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                    SessionContext(session)
                    SessionStatus(session)
                    session.lastAgent?.let { Preview(session.agent, it) }
                    session.lastUser?.let { Preview("You", it) }
                }
            }
        }
    }
}

@Composable
private fun Preview(who: String, text: String) {
    Text(
        "$who · $text",
        style = MaterialTheme.typography.bodySmall,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
private fun SessionContext(session: SessionEntry) {
    Text(
        listOf(session.workspace, session.agent).filter(String::isNotBlank).joinToString(" · "),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
private fun SessionStatus(session: SessionEntry) {
    val (text, color) = when (val prompt = session.prompt) {
        is Prompt.AtWindow -> "Answer at a window · ${prompt.asks}" to MaterialTheme.colorScheme.tertiary
        is Prompt.Reply -> "Waiting for your reply" to MaterialTheme.colorScheme.primary
        else -> session.state.replaceFirstChar(Char::uppercaseChar) to MaterialTheme.colorScheme.onSurfaceVariant
    }
    Text(text, style = MaterialTheme.typography.labelMedium, color = color)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SessionPane(
    screen: Screen,
    session: SessionEntry?,
    selection: SessionKey,
    showTitle: Boolean,
    modifier: Modifier,
    onDraft: (SessionKey, String) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
) {
    val detail = screen.detail?.takeIf { it.session == selection.session }
    var timeline by rememberSaveable { mutableStateOf(false) }
    val readingState = rememberSaveableStateHolder()
    BoxWithConstraints(modifier) {
        if (session == null) {
            Text("This session is no longer listed.", Modifier.padding(16.dp))
            return@BoxWithConstraints
        }
        val compactHeight = maxHeight < 340.dp
        Column(Modifier.fillMaxSize()) {
            Column(
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                if (showTitle) {
                    Text(
                        session.name, style = MaterialTheme.typography.headlineSmall,
                        maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                    SessionContext(session)
                }
                SessionStatus(session)
            }
            PrimaryTabRow(selectedTabIndex = if (timeline) 1 else 0) {
                Tab(selected = !timeline, onClick = { timeline = false }, text = { Text("Conversation") })
                Tab(selected = timeline, onClick = { timeline = true }, text = { Text("Timeline") })
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                val loading = detail == null && screen.standing == Standing.Live
                if (timeline) {
                    readingState.SaveableStateProvider("timeline") {
                        TimelineContent(detail?.timeline, loading)
                    }
                } else {
                    readingState.SaveableStateProvider("conversation") {
                        ConversationContent(detail?.conversation, session.agent, loading)
                    }
                }
            }
            if (!timeline) {
                val target = session.target(selection, screen.generation)
                val draft = screen.drafts[selection]
                if (target != null || draft.text.isNotEmpty() || draft.sending || draft.delivery != null) {
                    Composer(
                        draft = draft,
                        note = if (target == null) draft.delivery else screen.drafts.note(target),
                        reply = target?.wait != null,
                        compactHeight = compactHeight,
                        canSend = target != null && screen.standing == Standing.Live && screen.drafts.canSend(target),
                        onDraft = { onDraft(selection, it) },
                        onSend = { if (target != null) onSend(target) },
                        onAllowAnotherSend = { onAllowAnotherSend(selection) },
                    )
                }
            }
        }
    }
}

@Composable
private fun ConversationContent(conversation: Conversation?, agent: String, loading: Boolean) {
    if (conversation == null || conversation.messages.isEmpty()) {
        Text(
            if (loading) "Loading conversation…" else "No conversation recorded.",
            Modifier.padding(16.dp),
        )
        return
    }
    key(conversation.id) {
        val messages = conversation.messages
        val list = rememberLazyListState(initialFirstVisibleItemIndex = messages.lastIndex)
        val scope = rememberCoroutineScope()
        val showLatest by remember(list, messages.lastIndex) {
            derivedStateOf {
                list.layoutInfo.visibleItemsInfo.lastOrNull()?.index?.let { it < messages.lastIndex } ?: false
            }
        }
        Box(Modifier.fillMaxSize()) {
            LazyColumn(
                state = list,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                itemsIndexed(messages, key = { index, _ -> index }) { _, message ->
                    MessageCard(message, agent)
                }
            }
            if (showLatest) {
                FilledTonalButton(
                    onClick = { scope.launch { list.scrollToItem(messages.lastIndex) } },
                    modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
                ) {
                    Text("Latest")
                }
            }
        }
    }
}

@Composable
private fun MessageCard(message: ConversationMessage, agent: String) {
    val who = if (message.user) "You" else agent
    val time = message.atMs?.let { recordedTime(it) }
    val tool = message.tool
    Box(Modifier.fillMaxWidth(), contentAlignment = if (message.user) Alignment.TopEnd else Alignment.TopStart) {
        Card(
            modifier = Modifier.fillMaxWidth(if (message.user) 0.88f else 0.96f),
            colors = CardDefaults.cardColors(
                containerColor = if (message.user) MaterialTheme.colorScheme.primaryContainer
                else MaterialTheme.colorScheme.surfaceContainer,
            ),
        ) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Caption(listOfNotNull(who, time).joinToString(" · "))
                if (tool != null) {
                    var expanded by rememberSaveable { mutableStateOf(false) }
                    Text(
                        tool.name + if (tool.failed) " · Failed" else "",
                        style = MaterialTheme.typography.titleSmall,
                    )
                    if (tool.summary.isNotEmpty()) SelectableText(tool.summary)
                    TextButton(onClick = { expanded = !expanded }) {
                        Text(if (expanded) "Hide tool details" else "Show tool details")
                    }
                    if (expanded) {
                        if (tool.input.isNotEmpty()) {
                            Caption("Input")
                            SelectableText(tool.input, monospace = true)
                        }
                        tool.output?.let {
                            Caption("Output")
                            SelectableText(it, monospace = true)
                        }
                    }
                } else {
                    if (message.thinking) Caption("Thinking")
                    SelectableText(message.text)
                }
            }
        }
    }
}

@Composable
private fun TimelineContent(tasks: List<TimelineTask>?, loading: Boolean) {
    if (tasks.isNullOrEmpty()) {
        Text(if (loading) "Loading timeline…" else "No tasks recorded.", Modifier.padding(16.dp))
        return
    }
    LazyColumn(
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(tasks, key = { it.id }) { task -> TimelineCard(task) }
    }
}

@Composable
private fun TimelineCard(task: TimelineTask) {
    val depth = task.depth.coerceAtMost(4u).toInt()
    var expanded by rememberSaveable { mutableStateOf(false) }
    Card(
        onClick = { expanded = !expanded },
        modifier = Modifier.padding(start = (depth * 12).dp).fillMaxWidth(),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(task.title, style = MaterialTheme.typography.titleMedium)
            Caption("${task.status.replaceFirstChar(Char::uppercaseChar)} · ${percent(task.percent)}")
            LinearProgressIndicator(
                progress = { (task.percent / 100.0).toFloat().coerceIn(0f, 1f) },
                modifier = Modifier.fillMaxWidth(),
            )
            if (expanded) {
                task.description?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
                task.note?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
                task.history.forEach { change ->
                    HorizontalDivider()
                    Caption(recordedTime(change.atMs))
                    Text("${change.status} · ${percent(change.beforePercent)} → ${percent(change.afterPercent)}")
                    change.description?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
                    change.note?.takeIf(String::isNotBlank)?.let { SelectableText(it) }
                }
            }
        }
    }
}

@Composable
private fun Composer(
    draft: Draft,
    note: Delivery?,
    reply: Boolean,
    compactHeight: Boolean,
    canSend: Boolean,
    onDraft: (String) -> Unit,
    onSend: () -> Unit,
    onAllowAnotherSend: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surface,
        tonalElevation = 2.dp,
    ) {
        Column {
            HorizontalDivider()
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                when (note) {
                    null -> {}
                    Delivery.Sent -> Caption("Sent")
                    is Delivery.NotSent -> Caption("Not sent. ${note.why}", error = true)
                    is Delivery.Refused -> Caption("Refused. ${note.why}", error = true)
                    is Delivery.Unknown -> Caption("Delivery unconfirmed. ${note.why}", error = true)
                    is Delivery.Held -> Caption(note.why, error = true)
                }
                if (draft.canAllowAnotherSend) {
                    TextButton(onClick = onAllowAnotherSend) { Text("Allow another send") }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.Bottom,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    OutlinedTextField(
                        value = draft.text,
                        onValueChange = onDraft,
                        label = { Text(if (reply) "Reply" else "Message") },
                        enabled = !draft.sending,
                        maxLines = if (compactHeight) 2 else 4,
                        modifier = Modifier.weight(1f),
                    )
                    Button(
                        onClick = onSend,
                        enabled = canSend,
                        modifier = Modifier.padding(bottom = 4.dp),
                    ) {
                        Text(if (draft.sending) "Sending…" else "Send")
                    }
                }
            }
        }
    }
}

private fun percent(value: Double): String = "${value.roundToInt()}%"

@Composable
private fun recordedTime(atMs: ULong): String = DateUtils.formatDateTime(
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
private fun Caption(text: String, error: Boolean = false) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun StandingLine(standing: Standing?, asOfMs: Long?) {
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
    Surface(
        color = if (standing is Standing.Refused) MaterialTheme.colorScheme.errorContainer
        else MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall,
            color = if (standing is Standing.Refused) MaterialTheme.colorScheme.onErrorContainer
            else MaterialTheme.colorScheme.onSurface,
        )
    }
}
