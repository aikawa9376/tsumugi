package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldLineLimits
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.DiffKind
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewFile
import io.github.aikawa9376.tsumugi.core.ReviewHunk
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewLine
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewRemark
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSnapshot

internal class ReviewDiffContent(
    val source: ReviewSource,
    val review: ReviewSnapshot,
    val actions: ReviewActions,
    val drafts: ReviewDrafts,
    val activeLine: ReviewDraftLine?,
    val selectLine: (ReviewDraftLine?) -> Unit,
    val change: (ReviewAction, ReviewDraftLine?) -> Unit,
    val wrap: Boolean,
    val canChange: Boolean,
)

@Composable
internal fun ReviewFileDiff(file: ReviewFile, item: ReviewItem, content: ReviewDiffContent) {
    var retry by remember { mutableIntStateOf(0) }
    val target = content.review.target
    val result by produceState<Result<ReviewPatch>?>(
        null, content.source, target, file.path, file.digest, retry,
    ) {
        value = null
        value = content.actions.patch(content.source, target, file.path)
    }
    val patch = result?.getOrNull()
    when {
        result == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
        patch == null -> Column {
            ReviewError(result?.exceptionOrNull()?.message ?: "Could not load the diff")
            TextButton(onClick = { retry++ }) { Text("Reload") }
        }
        else -> {
            val hunks = item.shownHunks(patch.hunks)
            if (hunks.isEmpty()) Caption(
                if (item.hunks == null) "No line changes" else "Referenced changes not found",
            )
            Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
                val remarks = remember(content.review.remarks, file.path) {
                    content.review.remarks.filter {
                        it.path == file.path && it.onChange && !it.outdated
                    }
                }
                for (hunk in hunks) key(hunk.number, hunk.heading) {
                    HunkBlock(hunk, file.path, remarks, content)
                }
            }
        }
    }
}

/**
 * A patch as read, with no comments or drafts: the changes since the last review and the lines around a
 * comment. Drawn the way the diff is, so that opening one is only reading.
 */
@Composable
internal fun ReadOnlyPatch(patch: ReviewPatch, wrap: Boolean) {
    if (patch.hunks.all { it.lines.isEmpty() }) {
        Caption("No line changes")
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.md)) {
        for ((index, hunk) in patch.hunks.withIndex()) key(index, hunk.heading) {
            Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceContainerLowest) {
                Column(Modifier.fillMaxWidth()) {
                    if (hunk.heading.isNotEmpty()) {
                        Text(
                            hunk.heading,
                            Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh)
                                .padding(horizontal = 8.dp, vertical = 8.dp),
                            style = DiffTextStyle,
                        )
                    }
                    val code = rememberDiffCode(remember(hunk.lines) { hunk.lines.map { it.code } })
                    BoxWithConstraints(Modifier.fillMaxWidth()) {
                        val width = maxWidth
                        val scroll = if (wrap) Modifier.fillMaxWidth() else Modifier.horizontalScroll(rememberScrollState())
                        Column(scroll) {
                            hunk.lines.forEachIndexed { at, line ->
                                ReviewCodeLine(
                                    line,
                                    code?.get(at) ?: AnnotatedString(line.code.displayText()),
                                    wrap,
                                    if (wrap) Modifier.fillMaxWidth() else Modifier.widthIn(min = width),
                                    active = false,
                                    drafted = false,
                                    onTap = null,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private val DiffTextStyle = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp)

@Composable
private fun HunkBlock(
    hunk: ReviewHunk,
    path: String,
    remarks: List<ReviewRemark>,
    content: ReviewDiffContent,
) {
    var open by rememberSaveable { mutableStateOf(true) }
    val colors = MaterialTheme.colorScheme
    Surface(shape = MaterialTheme.shapes.small, color = colors.surfaceContainerLowest) {
        Column(Modifier.fillMaxWidth()) {
            if (hunk.number != null) {
                Row(
                    Modifier.fillMaxWidth().background(colors.surfaceContainerHigh)
                        .clickable { open = !open }.padding(horizontal = 8.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(hunk.heading, Modifier.weight(1f), style = DiffTextStyle)
                    ReviewChevron(open)
                }
            }
            if (open) {
                val codeLines = remember(hunk.lines) { hunk.lines.map { it.code } }
                val code = rememberDiffCode(codeLines)
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val width = maxWidth
                    val scroll = if (content.wrap) Modifier.fillMaxWidth()
                    else Modifier.horizontalScroll(rememberScrollState())
                    Column(scroll) {
                        hunk.lines.forEachIndexed { index, line ->
                            val anchor = line.draftLine(content, path)
                            val draft = anchor?.let { content.drafts[it] }.orEmpty()
                            val row = if (content.wrap) Modifier.fillMaxWidth() else Modifier.widthIn(min = width)
                            ReviewCodeLine(
                                line,
                                code?.get(index) ?: AnnotatedString(line.code.displayText()),
                                content.wrap,
                                row,
                                active = anchor != null && anchor == content.activeLine,
                                drafted = draft.isNotEmpty(),
                                onTap = anchor?.let { { content.selectLine(it) } },
                            )
                            val notes = remarks.filter { it.startsAt(line) }
                            if (notes.isNotEmpty() || anchor != null && anchor == content.activeLine) {
                                Column(
                                    Modifier.width(width).padding(horizontal = TsumugiSpacing.md, vertical = TsumugiSpacing.sm),
                                    verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
                                ) {
                                    for (remark in notes) {
                                        Remark(remark, content.canChange) { content.change(ReviewAction.Delete(remark.id), null) }
                                    }
                                    if (anchor != null && anchor == content.activeLine) {
                                        CommentDraft(anchor, draft, content)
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

private fun ReviewLine.draftLine(content: ReviewDiffContent, path: String): ReviewDraftLine? {
    val number = new ?: old ?: return null
    val side = if (new == null) ReviewSide.OLD else ReviewSide.NEW
    return ReviewDraftLine(content.source.session.machine, content.review.target, path, side, number, code.text)
}

private fun ReviewRemark.startsAt(line: ReviewLine): Boolean =
    start == if (side == ReviewSide.OLD) line.old else line.new

@Composable
private fun ReviewCodeLine(
    line: ReviewLine,
    text: AnnotatedString,
    wrap: Boolean,
    modifier: Modifier,
    active: Boolean,
    drafted: Boolean,
    onTap: (() -> Unit)?,
) {
    val colors = MaterialTheme.colorScheme
    val diff = LocalConversationColors.current
    val sign = when (line.code.kind) {
        DiffKind.ADDED -> "+"
        DiffKind.REMOVED -> "−"
        else -> " "
    }
    val accent = when (line.code.kind) {
        DiffKind.ADDED -> diff.added
        DiffKind.REMOVED -> diff.removed
        else -> colors.onSurfaceVariant
    }
    val background = when {
        active -> colors.primaryContainer
        line.code.kind == DiffKind.ADDED -> diff.addedBackground
        line.code.kind == DiffKind.REMOVED -> diff.removedBackground
        else -> Color.Transparent
    }
    val mark = accent.copy(alpha = 0.24f)
    val words = remember(text, line.words, mark) {
        AnnotatedString.Builder(text).apply {
            line.words.forEach {
                addStyle(SpanStyle(background = mark), it.start.toInt(), it.end.toInt())
            }
        }.toAnnotatedString()
    }
    val click = if (onTap == null) Modifier else Modifier.clickable(role = Role.Button, onClick = onTap)
    Row(modifier.background(background).then(click).padding(horizontal = TsumugiSpacing.sm, vertical = TsumugiSpacing.xs)) {
        Text(line.old?.toString().orEmpty(), Modifier.width(32.dp), style = DiffTextStyle, color = colors.onSurfaceVariant)
        Text(line.new?.toString().orEmpty(), Modifier.width(32.dp), style = DiffTextStyle, color = colors.onSurfaceVariant)
        Text(if (drafted) "•" else sign, Modifier.width(13.dp), style = DiffTextStyle, color = accent)
        Text(words, style = DiffTextStyle, softWrap = wrap)
    }
}

@Composable
private fun CommentDraft(line: ReviewDraftLine, draft: String, content: ReviewDiffContent) {
    val field = rememberSyncedTextFieldState(
        key = line,
        text = draft,
        externalRevision = content.drafts.externalRevision,
        // A save can finish after the reviewer has already started the next comment.
        keepPending = true,
        onUserEdit = { content.actions.edit(line, it) },
    )
    OutlinedTextField(
        state = field.state,
        modifier = Modifier.fillMaxWidth(),
        label = { Text("Comment on line ${line.number}") },
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 2, maxHeightInLines = 6),
    )
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        TextButton(onClick = { content.selectLine(null) }) { Text("Close") }
        val hasWords = remember(field) { derivedStateOf { field.state.text.isNotBlank() } }
        TextButton(
            enabled = hasWords.value && content.canChange,
            onClick = {
                field.flush { content.actions.edit(line, it) }
                content.change(ReviewAction.Add(line.path, line.side, line.number, line.quoted, field.text), line)
            },
        ) { Text("Save") }
    }
}

@Composable
internal fun Remark(remark: ReviewRemark, canChange: Boolean, remove: () -> Unit) {
    val label = buildList {
        add(remark.author ?: "Comment")
        if (remark.sent) add("Sent")
        if (remark.resolved) add("Resolved")
        if (remark.outdated) add("Outdated")
    }.joinToString(" · ")
    Surface(
        color = if (remark.author == null) MaterialTheme.colorScheme.surfaceContainer
        else MaterialTheme.colorScheme.secondaryContainer,
        shape = MaterialTheme.shapes.small,
    ) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = TsumugiSpacing.lg, vertical = TsumugiSpacing.md),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
        ) {
            Caption(label)
            Text(remark.text, style = MaterialTheme.typography.bodySmall)
            if (remark.author == null) {
                TextButton(onClick = remove, enabled = canChange, modifier = Modifier.align(Alignment.End)) { Text("Delete") }
            }
        }
    }
}
