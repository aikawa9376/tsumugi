package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewFile
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSnapshot
import kotlinx.coroutines.delay

@Composable
internal fun ReviewPane(
    source: ReviewSource,
    actions: ReviewActions,
    active: Boolean,
    connected: Boolean,
    busy: Boolean,
    drafts: ReviewDrafts,
    onFileCount: (UInt) -> Unit,
) {
    var snapshot by remember(source) { mutableStateOf<ReviewSnapshot?>(null) }
    var problem by remember(source) { mutableStateOf<String?>(null) }
    var notice by remember(source) { mutableStateOf<String?>(null) }
    var refresh by remember(source) { mutableIntStateOf(0) }
    var allFiles by rememberSaveable { mutableStateOf(false) }
    var wrap by rememberSaveable { mutableStateOf(true) }
    var activeLine by remember(source) { mutableStateOf<ReviewDraftLine?>(null) }
    var preview by remember(source) { mutableStateOf<String?>(null) }
    var showRemarks by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(source, actions, active, connected, refresh) {
        if (!active || !connected) return@LaunchedEffect
        while (true) {
            val next = actions.overview(source).getOrElse {
                problem = it.message ?: "レビューを読み込めませんでした"
                return@LaunchedEffect
            }
            problem = null
            snapshot = next
            onFileCount(next.files.size.toUInt())
            if (!next.generating) break
            delay(6_000)
        }
    }

    val review = snapshot
    if (review == null) {
        if (active) Column(Modifier.fillMaxWidth().padding(16.dp)) {
            when {
                !connected -> Caption("接続を待っています")
                problem != null -> {
                    ReviewError(problem.orEmpty())
                    TextButton(onClick = { refresh++ }) { Text("再読み込み") }
                }
                else -> LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        }
        return
    }

    val canChange = active && connected && !busy
    val change: (ReviewAction, ReviewDraftLine?) -> Unit = { action, draft ->
        notice = null
        actions.apply(source, review.target, action, draft) { outcome ->
            notice = when (outcome) {
                ReplyOutcome.Sent -> null
                is ReplyOutcome.NotSent -> outcome.why
                is ReplyOutcome.Refused -> outcome.why
                is ReplyOutcome.Unknown -> "結果を確認できませんでした。再試行する前にレビューを確認してください。\n${outcome.why}"
                is ReplyOutcome.Held -> outcome.why
            }
            if (outcome == ReplyOutcome.Sent && draft == activeLine && draft != null) activeLine = null
            refresh++
        }
    }
    val content = ReviewDiffContent(
        source, review, actions, drafts, activeLine, { activeLine = it }, change, wrap, canChange,
    )

    Column {
        Row(
            Modifier.fillMaxWidth().selectableGroup().padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ReviewChoice("ガイド", !allFiles) { allFiles = false }
            ReviewChoice("全ファイル一覧", allFiles) { allFiles = true }
            Box(Modifier.weight(1f))
            TextButton(onClick = { wrap = !wrap }) { Text(if (wrap) "横スクロール" else "折り返す") }
        }
        HorizontalDivider()
        if (busy || review.generating) LinearProgressIndicator(Modifier.fillMaxWidth())
        (notice ?: problem)?.let {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 6.dp)) { ReviewError(it) }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val wide = maxWidth >= 560.dp
            key(review.target, allFiles, wide) {
                if (allFiles) FileReview(content, wide)
                else GuidedReview(content, wide, canChange && !review.generating, { refresh++ })
            }
        }
        if (review.remarks.isNotEmpty()) {
            HorizontalDivider()
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                IconButton(
                    onClick = { showRemarks = true },
                    modifier = Modifier.semantics { contentDescription = "コメントとメモ (${review.remarks.size})" },
                ) { WorkspaceIcon(R.drawable.ic_list_check, Modifier.size(20.dp)) }
                if (review.openComments > 0u) {
                    Button(
                        onClick = { preview = review.preview },
                        enabled = canChange,
                        modifier = Modifier.weight(1f),
                    ) { Text("コメント ${review.openComments} 件をセッションに送る") }
                }
            }
        }
    }

    preview?.let { text ->
        AlertDialog(
            onDismissRequest = { preview = null },
            title = { Text("送信するコメント") },
            text = { LazyColumn { item { Text(text) } } },
            confirmButton = {
                TextButton(
                    enabled = canChange,
                    onClick = {
                        preview = null
                        change(ReviewAction.Send(text), null)
                    },
                ) { Text("送る") }
            },
            dismissButton = { TextButton(onClick = { preview = null }) { Text("戻る") } },
        )
    }
    if (showRemarks) {
        AlertDialog(
            onDismissRequest = { showRemarks = false },
            title = { Text("コメントとメモ") },
            text = {
                LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(review.remarks, key = { it.id.toLong() }) { remark ->
                        Column {
                            Caption("${remark.path} · ${if (remark.side == ReviewSide.OLD) "変更前" else "変更後"} ${remark.start}")
                            if (remark.outdated || !remark.onChange) {
                                Caption(remark.quoted.joinToString("\n"))
                            }
                            Remark(remark, canChange) { change(ReviewAction.Delete(remark.id), null) }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { showRemarks = false }) { Text("閉じる") } },
        )
    }
}

@Composable
private fun ReviewChoice(label: String, selected: Boolean, select: () -> Unit) {
    Surface(
        Modifier.selectable(selected, role = Role.Tab, onClick = select),
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
    ) {
        Text(label, Modifier.padding(horizontal = 10.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
private fun GuidedReview(content: ReviewDiffContent, wide: Boolean, generateEnabled: Boolean, refresh: () -> Unit) {
    val review = content.review
    val sections = remember(review.guide) { orderedReviewSections(review.guide?.sections.orEmpty()) }
    if (wide && sections.isNotEmpty()) {
        var selected by rememberSaveable(sections) { mutableIntStateOf(sections.indexOfFirst { it.initiallyOpen() }) }
        ReviewSplit(
            list = {
                items(sections.size) { index ->
                    ReviewNav(sections[index].title, selected == index) { selected = index }
                }
            },
            detail = {
                item { ReviewSummary(content, generateEnabled, refresh) }
                sections.getOrNull(selected)?.let { section ->
                    item(selected) { SectionContent(section, content) }
                }
            },
        )
    } else {
        LazyColumn(contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            item { ReviewSummary(content, generateEnabled, refresh) }
            items(sections.size) { index ->
                val section = sections[index]
                var open by rememberSaveable(section.title, section.kind.name) { mutableStateOf(section.initiallyOpen()) }
                Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerLow) {
                    Column(Modifier.fillMaxWidth().padding(12.dp)) {
                        Row(
                            Modifier.fillMaxWidth().clickable { open = !open }.padding(vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(section.title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                            Caption(if (open) "▾" else "▸")
                        }
                        Text(section.explanation, style = MaterialTheme.typography.bodyMedium)
                        if (open) SectionDiffs(section, content)
                    }
                }
            }
        }
    }
}

@Composable
private fun ReviewSummary(content: ReviewDiffContent, generateEnabled: Boolean, refresh: () -> Unit) {
    val review = content.review
    val guide = review.guide
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "${review.files.size} ファイル",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.labelLarge,
                )
                DiffCounts(review.files.sumOf { it.added.toLong() }, review.files.sumOf { it.removed.toLong() })
            }
            if (guide != null) {
                Text(guide.summary, style = MaterialTheme.typography.bodyMedium)
                if (guide.staleFiles.isEmpty()) Caption("最新の差分と一致")
                else {
                    Caption("ガイド作成後に変更されたファイル")
                    Text(guide.staleFiles.joinToString("\n"), style = MaterialTheme.typography.bodySmall)
                }
            } else if (review.files.isEmpty()) {
                Caption("差分はありません")
            }
            review.generationError?.let { ReviewError(it) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (review.generating) Caption("ガイドを生成中…")
                else if (review.files.isNotEmpty() && (guide == null || guide.staleFiles.isNotEmpty())) {
                    TextButton(
                        enabled = generateEnabled,
                        onClick = { content.change(ReviewAction.Generate, null) },
                    ) { Text(if (guide == null) "ガイドを生成" else "ガイドを再生成") }
                }
                Box(Modifier.weight(1f))
                TextButton(onClick = refresh) { Text("更新") }
            }
        }
    }
}

@Composable
private fun SectionContent(section: ReviewSection, content: ReviewDiffContent) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(section.title, style = MaterialTheme.typography.titleMedium)
        Text(section.explanation, style = MaterialTheme.typography.bodyMedium)
        SectionDiffs(section, content)
    }
}

@Composable
private fun SectionDiffs(section: ReviewSection, content: ReviewDiffContent) {
    Column(Modifier.padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for ((index, item) in section.items.withIndex()) key(item.path, index) {
            val file = content.review.files.firstOrNull { it.path == item.path }
            Text(item.path, style = MaterialTheme.typography.labelLarge)
            if (file == null) Caption("現在の差分にこのファイルはありません")
            else ReviewFileDiff(file, item, content)
        }
    }
}

@Composable
private fun FileReview(content: ReviewDiffContent, wide: Boolean) {
    val files = content.review.files
    var selectedPath by rememberSaveable { mutableStateOf<String?>(null) }
    val selected = files.firstOrNull { it.path == selectedPath } ?: files.firstOrNull()?.takeIf { wide }
    if (files.isEmpty()) {
        Box(Modifier.padding(16.dp)) { Caption("差分はありません") }
    } else if (wide) {
        ReviewSplit(
            list = {
                items(files, key = { it.path }) { file ->
                    FileRow(file, selected == file, content) { selectedPath = file.path }
                }
            },
            detail = { selected?.let { file -> item(file.path) { SelectedFile(file, content) } } },
        )
    } else if (selected != null) {
        Column {
            TextButton(onClick = { selectedPath = null }) { Text("‹ ファイル一覧") }
            LazyColumn(contentPadding = PaddingValues(12.dp)) {
                item(selected.path) { SelectedFile(selected, content) }
            }
        }
    } else {
        LazyColumn(contentPadding = PaddingValues(8.dp)) {
            items(files, key = { it.path }) { file ->
                FileRow(file, false, content) { selectedPath = file.path }
            }
        }
    }
}

@Composable
private fun ReviewSplit(
    list: LazyListScope.() -> Unit,
    detail: LazyListScope.() -> Unit,
) {
    Row {
        LazyColumn(Modifier.width(204.dp).fillMaxHeight(), contentPadding = PaddingValues(6.dp), content = list)
        VerticalDivider(Modifier.fillMaxHeight())
        LazyColumn(
            Modifier.weight(1f).fillMaxHeight(),
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = detail,
        )
    }
}

@Composable
private fun ReviewNav(label: String, selected: Boolean, open: () -> Unit) {
    Surface(
        Modifier.fillMaxWidth().selectable(selected, role = Role.Tab, onClick = open),
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface,
    ) { Text(label, Modifier.padding(10.dp), style = MaterialTheme.typography.labelLarge) }
}

@Composable
private fun FileRow(file: ReviewFile, selected: Boolean, content: ReviewDiffContent, open: () -> Unit) {
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).clickable(onClick = open).padding(horizontal = 8.dp, vertical = 9.dp)) {
                Text(file.path, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
                DiffCounts(file.added.toLong(), file.removed.toLong())
            }
            ViewedBox(file, content)
        }
    }
}

@Composable
private fun SelectedFile(file: ReviewFile, content: ReviewDiffContent) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(file.path, style = MaterialTheme.typography.titleSmall)
                DiffCounts(file.added.toLong(), file.removed.toLong())
            }
            ViewedBox(file, content)
        }
        ReviewFileDiff(file, ReviewItem(file.path, null), content)
    }
}

@Composable
private fun ViewedBox(file: ReviewFile, content: ReviewDiffContent) {
    Checkbox(
        file.viewed,
        { content.change(ReviewAction.SetViewed(file, it), null) },
        Modifier.semantics { contentDescription = "${file.path} Viewed" },
        enabled = content.canChange,
    )
}

@Composable
private fun DiffCounts(added: Long, removed: Long) {
    val colors = LocalConversationColors.current
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("+$added", color = colors.added, style = MaterialTheme.typography.labelMedium)
        Text("−$removed", color = colors.removed, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
internal fun ReviewError(text: String) {
    Text(text, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
}
