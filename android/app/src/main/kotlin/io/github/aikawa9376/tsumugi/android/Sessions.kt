package io.github.aikawa9376.tsumugi.android

import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationMessage
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.TimelineTask
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

@Composable
fun WorkScreen(
    screen: Screen,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onOpen: (SessionKey?) -> Unit,
    onDraft: (SessionKey, String) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
) {
    val machine = screen.machines.firstOrNull { it.key == screen.machine } ?: return
    val id = screen.session
    if (id == null) {
        key(machine.key) {
            SessionsScreen(screen, machine, onSelect, onAdd, onEdit) { session ->
                onOpen(SessionKey(machine.key, session))
            }
        }
    } else {
        val session = SessionKey(machine.key, id)
        key(session) {
            SessionScreen(
                screen, session, { onOpen(null) }, onDraft, onSend, onAllowAnotherSend,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SessionsScreen(
    screen: Screen,
    machine: MachineEntry,
    onSelect: (String) -> Unit,
    onAdd: () -> Unit,
    onEdit: (MachineEntry) -> Unit,
    onOpen: (String) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Scaffold(
        topBar = {
            TopAppBar(title = {
                TextButton(onClick = { menu = true }) {
                    Text(machine.name, style = MaterialTheme.typography.titleLarge)
                    Text(" ▾")
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    screen.machines.forEach {
                        DropdownMenuItem(text = { Text(it.name) }, onClick = {
                            menu = false
                            onSelect(it.key)
                        })
                    }
                    DropdownMenuItem(text = { Text("Edit ${machine.name}…") }, onClick = {
                        menu = false
                        onEdit(machine)
                    })
                    DropdownMenuItem(text = { Text("Pair another machine…") }, onClick = {
                        menu = false
                        onAdd()
                    })
                }
            })
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            StandingLine(screen.standing, screen.asOfMs)
            if (screen.sessions.isEmpty() && screen.standing == Standing.Live) {
                Text("No sessions on this machine.", Modifier.padding(16.dp))
            }
            LazyColumn(
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(screen.sessions, key = { it.session }) { session ->
                    Card(onClick = { onOpen(session.session) }, modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(session.name, style = MaterialTheme.typography.titleMedium)
                            SessionStanding(session)
                            session.lastUser?.let { Preview("You", it) }
                            session.lastAgent?.let { Preview(session.agent, it) }
                        }
                    }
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
        maxLines = 3,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
private fun SessionStanding(session: SessionEntry) {
    val prompt = session.prompt
    val status = when (prompt) {
        is Prompt.AtWindow -> "Answer at a window · ${prompt.asks}"
        is Prompt.Reply -> "Waiting for your reply"
        else -> session.state.replaceFirstChar(Char::uppercaseChar)
    }
    Caption(listOf(session.workspace, session.agent, status).filter(String::isNotBlank).joinToString(" · "))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SessionScreen(
    screen: Screen,
    key: SessionKey,
    onBack: () -> Unit,
    onDraft: (SessionKey, String) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
) {
    BackHandler(onBack = onBack)
    val session = screen.sessions.firstOrNull { it.session == key.session }
    val detail = screen.detail?.takeIf { it.session == key.session }
    var timeline by rememberSaveable { mutableStateOf(false) }
    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                navigationIcon = { TextButton(onClick = onBack) { Text("Back") } },
                title = {
                    Text(session?.name ?: "Session", maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
            )
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            StandingLine(screen.standing, screen.asOfMs)
            if (session == null) {
                Text("This session is no longer listed.", Modifier.padding(16.dp))
                return@Column
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                SessionStanding(session)
            }
            PrimaryTabRow(selectedTabIndex = if (timeline) 1 else 0) {
                Tab(selected = !timeline, onClick = { timeline = false }, text = { Text("Conversation") })
                Tab(selected = timeline, onClick = { timeline = true }, text = { Text("Timeline") })
            }
            Column(Modifier.weight(1f)) {
                if (timeline) {
                    TimelineContent(detail?.timeline, loading = detail == null && screen.standing == Standing.Live)
                } else {
                    ConversationContent(
                        detail?.conversation, session.agent,
                        loading = detail == null && screen.standing == Standing.Live,
                    )
                }
            }
            if (!timeline) {
                val target = session.target(key, screen.generation)
                val draft = screen.drafts[key]
                if (target != null || draft.text.isNotEmpty() || draft.sending || draft.delivery != null) {
                    Composer(
                        draft = draft,
                        note = if (target == null) draft.delivery else screen.drafts.note(target),
                        reply = target?.wait != null,
                        canSend = target != null && screen.standing == Standing.Live && screen.drafts.canSend(target),
                        onDraft = { onDraft(key, it) },
                        onSend = { if (target != null) onSend(target) },
                        onAllowAnotherSend = { onAllowAnotherSend(key) },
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
        val list = rememberLazyListState()
        val scope = rememberCoroutineScope()
        val messages = conversation.messages
        LaunchedEffect(conversation.id) { list.scrollToItem(messages.lastIndex) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = { scope.launch { list.scrollToItem(messages.lastIndex) } }) {
                Text("Latest")
            }
        }
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            itemsIndexed(messages, key = { index, _ -> index }) { _, message ->
                MessageCard(message, agent)
            }
        }
    }
}

@Composable
private fun MessageCard(message: ConversationMessage, agent: String) {
    val who = if (message.user) "You" else agent
    val time = message.atMs?.let { recordedTime(it) }
    val tool = message.tool
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Caption(listOfNotNull(who, time).joinToString(" · "))
            if (tool != null) {
                var expanded by rememberSaveable { mutableStateOf(false) }
                Text(tool.name + if (tool.failed) " · Failed" else "", style = MaterialTheme.typography.titleSmall)
                if (tool.summary.isNotEmpty()) SelectableText(tool.summary)
                TextButton(onClick = { expanded = !expanded }) {
                    Text(if (expanded) "Hide tool details" else "Show tool details")
                }
                if (expanded) {
                    if (tool.input.isNotEmpty()) {
                        Caption("Input")
                        SelectableText(tool.input)
                    }
                    tool.output?.let {
                        Caption("Output")
                        SelectableText(it)
                    }
                }
            } else {
                if (message.thinking) Caption("Thinking")
                SelectableText(message.text)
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
    canSend: Boolean,
    onDraft: (String) -> Unit,
    onSend: () -> Unit,
    onAllowAnotherSend: () -> Unit,
) {
    HorizontalDivider()
    Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp)) {
        OutlinedTextField(
            value = draft.text,
            onValueChange = onDraft,
            label = { Text(if (reply) "Reply" else "Message") },
            enabled = !draft.sending,
            maxLines = 4,
            modifier = Modifier.fillMaxWidth(),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(Modifier.weight(1f)) {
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
            }
            Button(onClick = onSend, enabled = canSend) { Text(if (draft.sending) "Sending…" else "Send") }
        }
    }
}

private fun percent(value: Double): String = "${value.roundToInt()}%"

@Composable
private fun recordedTime(atMs: ULong): String = DateUtils.formatDateTime(
    LocalContext.current, atMs.toLong(), DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME,
)

@Composable
private fun SelectableText(text: String) {
    SelectionContainer { Text(text, style = MaterialTheme.typography.bodyMedium) }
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
    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
        Caption(text, error = standing is Standing.Refused)
    }
}
