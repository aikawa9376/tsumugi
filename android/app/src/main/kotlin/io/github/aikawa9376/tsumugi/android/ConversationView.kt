package io.github.aikawa9376.tsumugi.android

import androidx.annotation.DrawableRes
import androidx.compose.material3.TextButton
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.CallKind
import io.github.aikawa9376.tsumugi.core.CallLine
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.DiffKind
import io.github.aikawa9376.tsumugi.core.DiffLine
import io.github.aikawa9376.tsumugi.core.Given
import io.github.aikawa9376.tsumugi.core.IncomingKind
import io.github.aikawa9376.tsumugi.core.PlanStep
import io.github.aikawa9376.tsumugi.core.RunHeading
import io.github.aikawa9376.tsumugi.core.RunItem
import io.github.aikawa9376.tsumugi.core.StepState
import io.github.aikawa9376.tsumugi.core.WorkState
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** What opens a part again after the conversation grows: the message each begins at. */
internal fun partKey(part: ConversationPart): Long = when (part) {
    is ConversationPart.Incoming -> part.index.toLong()
    is ConversationPart.Said -> part.index.toLong()
    is ConversationPart.Plan -> part.index.toLong()
    is ConversationPart.Asked -> part.index.toLong()
    is ConversationPart.TurnError -> part.index.toLong()
    is ConversationPart.Progress -> part.index.toLong()
    is ConversationPart.Work -> part.index.toLong()
}

/**
 * The list's keys for a conversation read from its end. Where it was cut may lie inside a run of
 * work, which then begins earlier once more is read: the run keeps the key it was first shown with.
 */
internal class PartKeys {
    private val cuts = linkedSetOf<Long>()

    fun of(parts: List<ConversationPart>): List<Long> {
        val keys = parts.mapIndexed { i, part ->
            val start = partKey(part)
            val end = parts.getOrNull(i + 1)?.let(::partKey) ?: Long.MAX_VALUE
            if (part is ConversationPart.Work) cuts.firstOrNull { it in start until end } ?: start else start
        }
        if (parts.firstOrNull() is ConversationPart.Work) cuts += keys.first()
        return keys
    }
}

/** How a plan stands, as its header counts it. */
internal fun planProgress(steps: List<PlanStep>): String =
    "${steps.count { it.state == StepState.DONE }} of ${steps.size}"

/** The lines an edit added and removed, as a line tells them. */
internal fun editCounts(added: UInt, removed: UInt): Pair<String, String>? =
    if (added == 0u && removed == 0u) null else "+$added" to "−$removed"

/** How near the first part shown the reader comes before what precedes it is asked for. */
private const val NEAR_START = 8

/** Asks for the open conversation from further back, by how many of its last messages to read. */
internal val LocalShowEarlier = staticCompositionLocalOf<(UInt) -> Unit> { {} }

@Composable
internal fun ConversationContent(conversation: Conversation?, agent: String, loading: Boolean) {
    val showEarlier = LocalShowEarlier.current
    if (conversation == null || conversation.parts.isEmpty()) {
        // What was read may hold nothing to show, with more before it.
        val earlier = conversation?.earlier
        LaunchedEffect(conversation?.id, earlier) { earlier?.let(showEarlier) }
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            WorkspaceEmpty(R.drawable.ic_message, if (loading || earlier != null) "Loading conversation…" else "No conversation recorded", kind = Kind.Session)
        }
        return
    }
    key(conversation.id) {
        val parts = conversation.parts
        val list = rememberLazyListState(initialFirstVisibleItemIndex = parts.lastIndex)
        val scope = rememberCoroutineScope()
        val showLatest by remember(list, parts.lastIndex) {
            derivedStateOf {
                list.layoutInfo.visibleItemsInfo.lastOrNull()?.index?.let { it < parts.lastIndex } ?: false
            }
        }
        // The parts keep their keys as more come before them, so the place read stays.
        val keys = remember { PartKeys() }.let { kept -> remember(parts) { kept.of(parts) } }
        val count by rememberUpdatedState(parts.size)
        LaunchedEffect(list, conversation.earlier) {
            val earlier = conversation.earlier ?: return@LaunchedEffect
            // Parts just come before the place read move it only once they are laid out.
            snapshotFlow {
                list.layoutInfo.totalItemsCount == count && list.firstVisibleItemIndex < NEAR_START
            }.first { it }
            showEarlier(earlier)
        }
        Box(Modifier.fillMaxSize()) {
            LazyColumn(
                state = list,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp),
            ) {
                itemsIndexed(parts, key = { i, _ -> keys[i] }) { index, part ->
                    Box(Modifier.padding(top = part.spaceBefore(index))) { PartView(part, agent) }
                }
            }
            if (showLatest) {
                FilledTonalButton(
                    onClick = { scope.launch { list.scrollToItem(parts.lastIndex) } },
                    modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
                ) {
                    Text("Latest")
                    WorkspaceIcon(R.drawable.ic_chevron_down, Modifier.padding(start = 4.dp).size(18.dp))
                }
            }
        }
    }
}

/** User and incoming messages start turns, including when older history is prepended. */
internal fun ConversationPart.spaceBefore(index: Int) = when {
    index == 0 -> 0.dp
    this is ConversationPart.Incoming || (this is ConversationPart.Said && user) -> TsumugiSpacing.xl
    else -> TsumugiSpacing.blockGap
}

@Composable
private fun PartView(part: ConversationPart, agent: String) {
    when (part) {
        is ConversationPart.Incoming -> IncomingCard(part)
        is ConversationPart.Said -> Said(part, agent)
        is ConversationPart.Plan -> PlanCard(part)
        is ConversationPart.Asked -> QuestionsCard(part)
        is ConversationPart.TurnError -> TurnErrorCard(part)
        is ConversationPart.Progress -> ProgressNote(part)
        is ConversationPart.Work -> WorkRun(part)
    }
}

@Composable
private fun IncomingCard(part: ConversationPart.Incoming) {
    var open by rememberSaveable { mutableStateOf(part.open) }
    var more by rememberSaveable { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val icon = when (part.kind) {
        IncomingKind.MESSAGE -> R.drawable.ic_message
        IncomingKind.REPORT -> R.drawable.ic_bot
        IncomingKind.SCHEDULE, IncomingKind.COMPACTION -> R.drawable.ic_timeline_event
        IncomingKind.SLACK -> R.drawable.ic_world
    }
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(8.dp),
        color = colors.surfaceVariant.copy(alpha = 0.35f),
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.compactRow).clickable(role = Role.Button) { open = !open }
                    .semantics { stateDescription = if (open) "Expanded" else "Collapsed" },
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WorkspaceIcon(icon, Modifier.size(16.dp), tint = colors.onSurfaceVariant)
                val compacted = part.kind == IncomingKind.COMPACTION
                val sender = if (compacted && part.summary.isNotEmpty()) {
                    "${part.sender} · ${part.summary}"
                } else {
                    part.sender + (part.role?.let { " · $it" } ?: "")
                }
                Text(
                    sender, Modifier.weight(1f, fill = open), style = MaterialTheme.typography.labelMedium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                part.code?.let { code ->
                    val links = LocalSessionLinks.current
                    val linked = code in links.codes.running || code in links.codes.ended
                    Text(
                        code, if (linked) Modifier.clickable { links.open(code) } else Modifier,
                        color = if (linked) colors.primary else colors.onSurfaceVariant,
                        style = MaterialTheme.typography.labelMedium, fontFamily = FontFamily.Monospace,
                    )
                }
                if (!open && !compacted) {
                    Text(
                        part.summary, Modifier.weight(2f), style = MaterialTheme.typography.bodySmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                part.atMs?.let { Caption(recordedTime(it)) }
                Chevron(open)
            }
            if (open) {
                val preview = part.preview
                MarkdownText(if (more || preview == null) part.body else preview)
                if (!more && preview != null) {
                    TextButton(onClick = { more = true }) { Text("Show more") }
                }
            }
        }
    }
}

@Composable
private fun TurnErrorCard(part: ConversationPart.TurnError) {
    var open by rememberSaveable { mutableStateOf(false) }
    val context = LocalContext.current
    val danger = LocalConversationColors.current.danger
    Column(
        Modifier.fillMaxWidth().background(danger.copy(alpha = 0.08f), RoundedCornerShape(8.dp)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md),
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.workRow).clickable(role = Role.Button) { open = !open }
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Turn error: ${part.preview}", Modifier.weight(1f), color = danger)
            Chevron(open)
        }
        if (open) SelectionContainer { Text(part.text) }
        TextButton(onClick = { copyToClipboard(context, part.text, "Turn error") }) { Text("Copy") }
    }
}

/** A summary of progress the agent wrote before a call: dimmed, never folded, and headed as a summary. */
@Composable
private fun ProgressNote(part: ConversationPart.Progress) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.alpha(0.85f), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
        Text("Progress (summary)", style = MaterialTheme.typography.labelSmall, color = colors.onSurfaceVariant)
        MarkdownText(part.text, color = colors.onSurfaceVariant)
    }
}

internal inline fun ConversationPart.Said.drawReply(
    markdown: (String) -> Unit,
    thumbnails: (List<String>) -> Unit,
) {
    markdown(text)
    if (pictures.isNotEmpty()) thumbnails(pictures)
}

/** What the user and the agent said: the user's in a bubble, the agent's as prose. */
@Composable
private fun Said(part: ConversationPart.Said, agent: String) {
    val colors = MaterialTheme.colorScheme
    val time = part.atMs?.let { recordedTime(it) }
    if (part.user) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopEnd) {
            Surface(
                modifier = Modifier.fillMaxWidth(0.88f),
                shape = MaterialTheme.shapes.medium,
                color = colors.primaryContainer,
                contentColor = colors.onPrimaryContainer,
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val words = withoutPictureChips(part.text, part.pictures.isNotEmpty())
                    if (part.pictures.isNotEmpty()) MessagePictures(part.pictures, part.pictureStamps)
                    if (words.isNotEmpty()) MarkdownText(words)
                    time?.let { Caption(it) }
                }
            }
        }
    } else {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                WeaveMark(18.dp)
                Text(agent, style = MaterialTheme.typography.labelLarge)
                time?.let { Caption(it) }
            }
            part.drawReply(
                markdown = { MarkdownText(it, color = colors.onSurface) },
                thumbnails = { MessagePictures(it, part.pictureStamps) },
            )
        }
    }
}

@Composable
private fun QuestionsCard(part: ConversationPart.Asked) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            CardHeader(
                R.drawable.ic_message_question,
                if (part.questions.size == 1) "Question" else "Questions",
                colors.primary,
            )
            QuestionCard(part.questions)
        }
    }
}

@Composable
private fun PlanCard(part: ConversationPart.Plan) {
    val colors = MaterialTheme.colorScheme
    val work = LocalConversationColors.current
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, if (part.failed) work.danger else colors.outlineVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f)) { CardHeader(R.drawable.ic_list_tree, "Plan", work.plan) }
                Caption(planProgress(part.steps))
            }
            SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (step in part.steps) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                            val (icon, tint) = when (step.state) {
                                StepState.DONE -> R.drawable.ic_check to work.success
                                StepState.DOING -> R.drawable.ic_arrow_right to colors.primary
                                StepState.PENDING -> R.drawable.ic_circle to colors.onSurfaceVariant
                            }
                            WorkspaceIcon(icon, Modifier.padding(top = 2.dp).size(16.dp), tint = tint)
                            Text(
                                step.text,
                                style = MaterialTheme.typography.bodyMedium,
                                color = if (step.state == StepState.DONE) colors.onSurfaceVariant else colors.onSurface,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CardHeader(@DrawableRes icon: Int, title: String, tint: Color) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        WorkspaceIcon(icon, Modifier.size(18.dp), tint = tint)
        Text(title, style = MaterialTheme.typography.titleSmall)
    }
}

/** The thinking and the calls between two things said: one folded line, or the one line when there is only one. */
@Composable
private fun WorkRun(part: ConversationPart.Work) {
    val heading = part.heading
    if (heading == null) {
        Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
            part.items.forEach { RunLine(it) }
            if (part.pictures.isNotEmpty()) MessagePictures(part.pictures, part.pictureStamps)
        }
        return
    }
    var open by rememberSaveable { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
        RunHeader(heading, open) { open = !open }
        if (open) {
            val line = MaterialTheme.colorScheme.outlineVariant
            Column(
                Modifier.padding(start = TsumugiSpacing.md).drawBehind {
                    drawLine(line, Offset(0f, 0f), Offset(0f, size.height), strokeWidth = 1.dp.toPx())
                }.padding(start = 12.dp),
                verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
            ) {
                part.items.forEach { RunLine(it) }
            }
        }
        if (part.pictures.isNotEmpty()) MessagePictures(part.pictures, part.pictureStamps)
    }
}

@Composable
private fun RunHeader(heading: RunHeading, open: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val work = LocalConversationColors.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.workRow).clickable(role = Role.Button, onClick = onClick)
            .padding(vertical = TsumugiSpacing.xs)
            .semantics { stateDescription = if (open) "Expanded" else "Collapsed" },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StateMark(heading.state)
        Text(
            heading.text,
            Modifier.weight(1f),
            style = MaterialTheme.typography.bodyMedium,
            color = if (heading.state == WorkState.RUNNING) colors.onSurface else colors.onSurfaceVariant,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Counts(heading.added, heading.removed)
        if (heading.failed > 0u) {
            Text("${heading.failed} failed", style = MaterialTheme.typography.labelMedium, color = work.danger)
        }
        Chevron(open)
    }
}

@Composable
private fun Chevron(open: Boolean) {
    WorkspaceIcon(
        R.drawable.ic_chevron_down,
        Modifier.size(18.dp).rotate(if (open) 180f else 0f),
    )
}

@Composable
private fun StateMark(state: WorkState) {
    val work = LocalConversationColors.current
    when (state) {
        WorkState.RUNNING -> CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        WorkState.DONE -> WorkspaceIcon(R.drawable.ic_check, Modifier.size(16.dp), tint = work.success)
        WorkState.FAILED -> WorkspaceIcon(R.drawable.ic_alert_triangle, Modifier.size(16.dp), tint = work.danger)
    }
}

@Composable
private fun Counts(added: UInt, removed: UInt) {
    val work = LocalConversationColors.current
    val counts = editCounts(added, removed) ?: return
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(counts.first, style = MaterialTheme.typography.labelMedium, color = work.added)
        Text(counts.second, style = MaterialTheme.typography.labelMedium, color = work.removed)
    }
}

@Composable
private fun RunLine(item: RunItem) {
    when (item) {
        is RunItem.Thought -> ThoughtLine(item)
        is RunItem.Call -> CallLineView(item.call)
    }
}

@Composable
private fun ThoughtLine(item: RunItem.Thought) {
    var open by rememberSaveable { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.workRow).clickable(role = Role.Button) { open = !open }
                .padding(vertical = TsumugiSpacing.xs)
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" },
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            WorkspaceIcon(R.drawable.ic_message, Modifier.size(16.dp), tint = colors.onSurfaceVariant)
            Text("Thought", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
            Chevron(open)
        }
        if (open) {
            MarkdownText(
                item.text,
                Modifier.padding(start = 24.dp, top = TsumugiSpacing.sm, bottom = TsumugiSpacing.sm),
                color = colors.onSurfaceVariant,
            )
        }
    }
}

@DrawableRes
internal fun callIcon(kind: CallKind): Int = when (kind) {
    CallKind.COMMAND -> R.drawable.ic_terminal_2
    CallKind.READ -> R.drawable.ic_file
    CallKind.EDIT -> R.drawable.ic_file_pencil
    CallKind.SEARCH -> R.drawable.ic_search
    CallKind.LIST -> R.drawable.ic_folder_search
    CallKind.WEB -> R.drawable.ic_world
    CallKind.AGENT -> R.drawable.ic_users_group
    CallKind.PLAN -> R.drawable.ic_list_tree
    CallKind.OTHER -> R.drawable.ic_dots
}

/** A tool call as one line telling what it did, which opens to what it was given and what it returned. */
@Composable
private fun CallLineView(call: CallLine) {
    var open by rememberSaveable { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val work = LocalConversationColors.current
    val kind = work.of(call.kind, colors.onSurfaceVariant)
    val hasBody = call.given != Given.Nothing || call.output != null
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.workRow)
                .then(if (hasBody) Modifier.clickable(role = Role.Button) { open = !open } else Modifier)
                .padding(vertical = TsumugiSpacing.xs)
                .semantics { if (hasBody) stateDescription = if (open) "Expanded" else "Collapsed" },
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            when (call.state) {
                WorkState.RUNNING -> CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = kind)
                WorkState.FAILED -> WorkspaceIcon(R.drawable.ic_x, Modifier.size(16.dp), tint = work.danger)
                WorkState.DONE -> WorkspaceIcon(callIcon(call.kind), Modifier.size(16.dp), tint = kind)
            }
            Text(
                call.verb,
                style = MaterialTheme.typography.labelLarge,
                color = if (call.state == WorkState.FAILED) work.danger else kind,
            )
            Text(
                call.target,
                Modifier.weight(1f),
                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Counts(call.added, call.removed)
            if (hasBody) Chevron(open)
        }
        if (open && hasBody) CallBody(call)
    }
}

@Composable
private fun CallBody(call: CallLine) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.padding(start = 24.dp, top = TsumugiSpacing.sm, bottom = TsumugiSpacing.sm), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        when (val given = call.given) {
            Given.Nothing -> {}
            is Given.Command -> CodeBlock(given.text, "bash", colors.onSurface)
            is Given.Diff -> DiffBlock(given.lines)
            is Given.Input -> TextPart("Input", given.text, colors.onSurfaceVariant)
        }
        call.output?.let {
            TextPart(it.label, it.text, if (it.label == "Error") LocalConversationColors.current.danger else colors.onSurfaceVariant)
        }
    }
}

/** What a call was given or returned, as written, which scrolls when it is long. */
@Composable
private fun TextPart(label: String, text: String, labelColor: Color) {
    val colors = MaterialTheme.colorScheme
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = labelColor)
        SelectionContainer {
            Text(
                text,
                Modifier.fillMaxWidth()
                    .background(colors.onSurface.copy(alpha = 0.06f), RoundedCornerShape(8.dp))
                    .heightIn(max = 260.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(12.dp),
                style = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp),
                color = colors.onSurface,
            )
        }
    }
}

/** An edit's lines, each coloured in the language of the file it is in. */
@Composable
private fun DiffBlock(lines: List<DiffLine>) {
    val colors = MaterialTheme.colorScheme
    val work = LocalConversationColors.current
    val text = rememberDiffCode(lines)
    SelectionContainer {
        Column(
            Modifier.fillMaxWidth().background(colors.onSurface.copy(alpha = 0.04f), RoundedCornerShape(8.dp))
                .horizontalScroll(rememberScrollState()).padding(vertical = 6.dp),
        ) {
            lines.forEachIndexed { index, line ->
                val background = when (line.kind) {
                    DiffKind.ADDED -> work.addedBackground
                    DiffKind.REMOVED -> work.removedBackground
                    else -> Color.Transparent
                }
                Row(Modifier.background(background).padding(horizontal = 8.dp)) {
                    Text(
                        when (line.kind) {
                            DiffKind.ADDED -> "+"
                            DiffKind.REMOVED -> "−"
                            else -> " "
                        },
                        Modifier.width(14.dp),
                        style = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp),
                        color = when (line.kind) {
                            DiffKind.ADDED -> work.added
                            DiffKind.REMOVED -> work.removed
                            else -> colors.onSurfaceVariant
                        },
                    )
                    Text(
                        text?.get(index) ?: remember(line) { AnnotatedString(line.displayText()) },
                        style = TextStyle(
                            fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp,
                            fontWeight = if (line.kind == DiffKind.GAP) FontWeight.Medium else null,
                        ),
                        color = colors.onSurface,
                        softWrap = false,
                    )
                }
            }
        }
    }
}
