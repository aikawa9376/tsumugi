package io.github.aikawa9376.tsumugi.android

import android.text.format.DateUtils
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationMessage
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.TimelineTask
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

internal fun waitingInComposer(target: PromptTarget?, timeline: Boolean): Boolean =
    target?.wait != null && !timeline

@Composable
internal fun SessionPane(
    screen: Screen,
    session: SessionEntry?,
    selection: SessionKey,
    showTitle: Boolean,
    modifier: Modifier,
    onDraft: (SessionKey, String) -> Unit,
    onPickImage: (SessionKey, ImageSource) -> Unit,
    onRemoveImage: (SessionKey, DraftImage) -> Unit,
    onSend: (PromptTarget) -> Unit,
    onAllowAnotherSend: (SessionKey) -> Unit,
    onChoose: (SessionKey, ULong, List<QuestionChoice>) -> Unit,
) {
    val detail = screen.detail?.takeIf { it.session == selection.session }
    var timeline by rememberSaveable { mutableStateOf(false) }
    val readingState = rememberSaveableStateHolder()
    BoxWithConstraints(modifier) {
        if (session == null) {
            WorkspaceEmpty(
                R.drawable.ic_message, "This session is no longer listed",
                modifier = Modifier.align(Alignment.Center),
            )
            return@BoxWithConstraints
        }
        val compactHeight = maxHeight < 340.dp
        val target = session.target(selection, screen.generation)
        val waitingInInput = waitingInComposer(target, timeline)
        Column(Modifier.fillMaxSize()) {
            Surface(color = MaterialTheme.colorScheme.surface) {
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (showTitle) SessionTitle(session)
                    if (session.prompt is Prompt.AtWindow) {
                        Text(
                            "Answer this at a window.", color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    DetailTabs(timeline = timeline, onChange = { timeline = it })
                }
            }
            HorizontalDivider()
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
            val asked = session.prompt as? Prompt.Question
            if (!timeline && asked != null) {
                HorizontalDivider()
                QuestionPanel(
                    questions = asked.questions,
                    status = screen.choices[selection]?.takeIf { it.wait == asked.wait },
                    connected = screen.standing == Standing.Live,
                    onChoose = { onChoose(selection, asked.wait, it) },
                )
            } else if (!timeline) {
                val draft = screen.drafts[selection]
                if (target != null || draft.text.isNotEmpty() || draft.images.isNotEmpty() ||
                    draft.preparingImage || draft.imageProblem != null || draft.sending || draft.delivery != null
                ) {
                    Composer(
                        draft = draft,
                        note = if (target == null) draft.delivery else screen.drafts.note(target),
                        reply = waitingInInput,
                        compactHeight = compactHeight,
                        canSend = target != null && screen.standing == Standing.Live && screen.drafts.canSend(target),
                        canAttach = screen.drafts.canAttach(selection),
                        onDraft = { onDraft(selection, it) },
                        onPickImage = { onPickImage(selection, it) },
                        onRemoveImage = { onRemoveImage(selection, it) },
                        onSend = { if (target != null) onSend(target) },
                        onAllowAnotherSend = { onAllowAnotherSend(selection) },
                    )
                }
            }
        }
    }
}

@Composable
private fun DetailTabs(timeline: Boolean, onChange: (Boolean) -> Unit) {
    val conversationLabel = "Conversation"
    val timelineLabel = "Timeline"
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelLarge
    val density = LocalDensity.current
    val conversationText = with(density) { measurer.measure(conversationLabel, style).size.width.toDp() }
    val timelineText = with(density) { measurer.measure(timelineLabel, style).size.width.toDp() }

    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val gap = 8.dp
        val available = maxWidth - gap
        val padding = 16.dp
        val iconSpace = 24.dp
        val showIcons = conversationText + timelineText + (padding + iconSpace) * 2 <= available
        val extras = padding + if (showIcons) iconSpace else 0.dp
        val conversationMin = conversationText + extras
        val timelineMin = timelineText + extras
        val conversationWidth = maxOf(conversationMin, minOf(available / 2, available - timelineMin))
        val timelineWidth = maxOf(timelineMin, available - conversationWidth)
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(gap),
        ) {
            DetailTab(
                conversationLabel, R.drawable.ic_message.takeIf { showIcons }, selected = !timeline,
                modifier = Modifier.width(conversationWidth), onClick = { onChange(false) },
            )
            DetailTab(
                timelineLabel, R.drawable.ic_timeline_event.takeIf { showIcons }, selected = timeline,
                modifier = Modifier.width(timelineWidth), onClick = { onChange(true) },
            )
        }
    }
}

@Composable
private fun DetailTab(
    label: String,
    icon: Int?,
    selected: Boolean,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = modifier,
        shape = CircleShape,
        color = if (selected) colors.primaryContainer else colors.surfaceContainerLow,
        contentColor = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
    ) {
        Row(
            Modifier.selectable(selected = selected, role = Role.Tab, onClick = onClick)
                .heightIn(min = 48.dp).padding(horizontal = 8.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (icon != null) WorkspaceIcon(icon, Modifier.size(17.dp))
            Text(label, style = MaterialTheme.typography.labelLarge, softWrap = false)
        }
    }
}

@Composable
private fun ConversationContent(conversation: Conversation?, agent: String, loading: Boolean) {
    if (conversation == null || conversation.messages.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            WorkspaceEmpty(R.drawable.ic_message, if (loading) "Loading conversation…" else "No conversation recorded")
        }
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
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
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
                    WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.padding(start = 5.dp).size(18.dp))
                }
            }
        }
    }
}

@Composable
private fun MessageCard(message: ConversationMessage, agent: String) {
    val time = message.atMs?.let { recordedTime(it) }
    val tool = message.tool
    val colors = MaterialTheme.colorScheme
    val container = when {
        message.user -> colors.primaryContainer
        tool != null || message.thinking -> colors.surfaceContainerLow
        else -> colors.surface
    }
    Box(Modifier.fillMaxWidth(), contentAlignment = if (message.user) Alignment.TopEnd else Alignment.TopStart) {
        Surface(
            modifier = Modifier.fillMaxWidth(if (message.user) 0.86f else 1f),
            shape = MaterialTheme.shapes.medium,
            color = container,
            border = if (message.user) null else BorderStroke(1.dp, colors.outlineVariant),
        ) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (!message.user) WeaveMark(21.dp)
                    Column(Modifier.weight(1f)) {
                        Text(if (message.user) "You" else agent, style = MaterialTheme.typography.titleSmall)
                        time?.let { Caption(it) }
                    }
                }
                if (message.questions.isNotEmpty()) {
                    QuestionCard(message.questions)
                } else if (tool != null) {
                    var expanded by rememberSaveable { mutableStateOf(false) }
                    Text(
                        tool.name + if (tool.failed) " · Failed" else "",
                        style = MaterialTheme.typography.titleSmall,
                        color = if (tool.failed) colors.error else colors.onSurface,
                    )
                    if (tool.summary.isNotEmpty()) SelectableText(tool.summary)
                    TextButton(onClick = { expanded = !expanded }) {
                        Text(if (expanded) "Hide tool details" else "Show tool details")
                        WorkspaceIcon(
                            R.drawable.ic_chevron_down,
                            Modifier.padding(start = 6.dp).size(16.dp).rotate(if (expanded) 180f else 0f),
                        )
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
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            WorkspaceEmpty(R.drawable.ic_timeline_event, if (loading) "Loading timeline…" else "No tasks recorded")
        }
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        items(tasks, key = { it.id }) { task -> TimelineCard(task) }
    }
}

@Composable
private fun TimelineCard(task: TimelineTask) {
    val depth = task.depth.coerceAtMost(4u).toInt()
    var expanded by rememberSaveable { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = { expanded = !expanded },
        modifier = Modifier.padding(start = (depth * 12).dp).fillMaxWidth().semantics {
            stateDescription = if (expanded) "Expanded" else "Collapsed"
        },
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(task.title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.size(18.dp).rotate(if (expanded) 180f else 0f))
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f)) {
                    val (background, foreground) = when (task.status) {
                        "in progress" -> colors.primaryContainer to colors.onPrimaryContainer
                        "completed" -> colors.secondaryContainer to colors.onSecondaryContainer
                        "blocked" -> colors.tertiaryContainer to colors.onTertiaryContainer
                        else -> colors.surfaceContainer to colors.onSurfaceVariant
                    }
                    StatusBadge(task.status.replaceFirstChar(Char::uppercaseChar), background, foreground)
                }
                Text(percent(task.percent), style = MaterialTheme.typography.labelLarge, color = colors.primary)
            }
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
                    val status = change.status.replaceFirstChar(Char::uppercaseChar)
                    Text("$status · ${percent(change.beforePercent)} → ${percent(change.afterPercent)}")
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
    canAttach: Boolean,
    onDraft: (String) -> Unit,
    onPickImage: (ImageSource) -> Unit,
    onRemoveImage: (DraftImage) -> Unit,
    onSend: () -> Unit,
    onAllowAnotherSend: () -> Unit,
) {
    Surface(modifier = Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surface) {
        Column {
            HorizontalDivider()
            Column(
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (note != null) {
                    val message = when (note) {
                        Delivery.Sent -> "Sent"
                        is Delivery.NotSent -> "Not sent. ${note.why}"
                        is Delivery.Refused -> "Refused. ${note.why}"
                        is Delivery.Unknown -> "Delivery unconfirmed. ${note.why}"
                        is Delivery.Held -> note.why
                    }
                    val colors = MaterialTheme.colorScheme
                    Surface(
                        modifier = Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.small,
                        color = if (note == Delivery.Sent) colors.primaryContainer else colors.errorContainer,
                        contentColor = if (note == Delivery.Sent) colors.onPrimaryContainer else colors.onErrorContainer,
                    ) {
                        Text(message, Modifier.padding(10.dp), style = MaterialTheme.typography.bodySmall)
                    }
                }
                if (draft.canAllowAnotherSend) {
                    TextButton(onClick = onAllowAnotherSend) { Text("Allow another send") }
                }
                ComposerImages(draft, compactHeight, onRemoveImage)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.Bottom,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    AttachImageButton(canAttach, onPickImage, Modifier.padding(bottom = 4.dp))
                    OutlinedTextField(
                        value = draft.text,
                        onValueChange = onDraft,
                        label = { Text(if (reply) "Reply · Waiting" else "Message") },
                        trailingIcon = voiceInputIcon(draft.text, enabled = !draft.sending, onDraft = onDraft),
                        enabled = !draft.sending,
                        maxLines = if (compactHeight) 2 else 4,
                        shape = MaterialTheme.shapes.medium,
                        modifier = Modifier.weight(1f),
                    )
                    Button(
                        onClick = onSend,
                        enabled = canSend,
                        modifier = Modifier.padding(bottom = 4.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                    ) {
                        Text(if (draft.sending) "Sending…" else "Send")
                        if (!draft.sending) {
                            WorkspaceIcon(R.drawable.ic_send, Modifier.padding(start = 6.dp).size(20.dp))
                        }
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
private fun Caption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
