package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewConfirmOutcome
import io.github.aikawa9376.tsumugi.core.ReviewFile
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewMoveOutcome
import io.github.aikawa9376.tsumugi.core.ReviewNavigation
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSnapshot
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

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
    var page by rememberSaveable { mutableStateOf(ReviewPage.GUIDE) }
    var filePath by rememberSaveable { mutableStateOf<String?>(null) }
    var wrap by rememberSaveable { mutableStateOf(true) }
    var activeLine by remember(source) { mutableStateOf<ReviewDraftLine?>(null) }
    var preview by remember(source) { mutableStateOf<String?>(null) }
    var showRemarks by rememberSaveable { mutableStateOf(false) }
    var resume by remember(source) { mutableStateOf(ResumeUi()) }
    // Where the user last went on this screen. It is never read back from the host, so that opening or
    // turning the screen cannot move the shared position.
    var here by remember(source) { mutableStateOf<ReviewNavigation?>(null) }
    var jump by remember(source) { mutableStateOf<Jump?>(null) }
    var jumps by remember(source) { mutableIntStateOf(0) }
    var sinceRefresh by remember(source) { mutableIntStateOf(0) }
    var historyRefresh by remember(source) { mutableIntStateOf(0) }
    var confirming by remember(source) { mutableStateOf(false) }
    // What the range bar shows is kept across a change of range, so that choosing one does not hide the choice
    // while the other range loads.
    var rangeBar by remember(source.session, source.generation) { mutableStateOf<ReviewRangeBar?>(null) }
    val scope = rememberCoroutineScope()
    val chooseRange: (Boolean) -> Unit = { uncommitted ->
        if (uncommitted != source.uncommittedOnly) {
            filePath = null
            actions.chooseRange(source.session, uncommitted)
        }
    }

    ForegroundPolling(source, actions, active, connected, refresh) {
        if (!active || !connected) return@ForegroundPolling
        while (true) {
            val next = actions.overview(source).getOrElse {
                problem = it.message ?: "Could not load the review"
                return@ForegroundPolling
            }
            problem = null
            snapshot = next
            rangeBar = reviewRangeBar(next.comparison, next.rangeChoosable, source.uncommittedOnly)
            // The session's button counts the whole change, whichever range is read here.
            if (!source.uncommittedOnly) onFileCount(next.files.size.toUInt())
            // The host's position is read after the overview, which tells the core the guide shown. Reading
            // writes nothing.
            if (resume.supported) actions.resume(source).onSuccess { resume = resume.read(it) }
            if (!next.generating) break
            delay(6_000)
        }
    }

    val shown = if (!resume.supported && page.needsResume) ReviewPage.GUIDE else page
    LaunchedEffect(source, actions, active, connected, shown, sinceRefresh) {
        if (!active || !connected || shown != ReviewPage.SINCE || !resume.supported) return@LaunchedEffect
        actions.since(source).onSuccess { resume = resume.sinceRead(it) }
    }
    LaunchedEffect(source, actions, active, connected, shown, historyRefresh) {
        if (!active || !connected || shown != ReviewPage.HISTORY || !resume.supported) return@LaunchedEffect
        actions.history(source).onSuccess { resume = resume.historyRead(it) }
    }

    val review = snapshot
    if (review == null) {
        if (active) Column(Modifier.fillMaxWidth()) {
            rangeBar?.let { RangeBar(it.copy(uncommittedOnly = source.uncommittedOnly), chooseRange) }
            Column(Modifier.fillMaxWidth().padding(16.dp)) {
            when {
                !connected -> Caption("Waiting for a connection")
                problem != null -> {
                    ReviewError(problem.orEmpty())
                    TextButton(onClick = { refresh++ }) { Text("Reload") }
                }
                else -> LinearProgressIndicator(Modifier.fillMaxWidth())
            }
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
                is ReplyOutcome.Unknown -> "Could not confirm delivery. Check the review before trying again.\n${outcome.why}"
                is ReplyOutcome.Held -> outcome.why
            }
            if (outcome == ReplyOutcome.Sent && draft == activeLine && draft != null) activeLine = null
            refresh++
        }
    }
    val content = ReviewDiffContent(
        source, review, actions, drafts, activeLine, { activeLine = it }, change, wrap, canChange,
    )
    val sections = remember(review.guide) { orderedGuideSections(review.guide?.sections.orEmpty()) }
    // The user's own tap on a section or file: the only thing that writes the shared position. A refused
    // move shows where the other device is; it is never sent again.
    val navigate: (ReviewNavigation) -> Unit = { to ->
        here = to
        if (resume.canMove && review.guide != null) scope.launch {
            actions.moveTo(source, review.target, to).onSuccess { outcome ->
                resume = resume.moved(outcome)
                if (outcome is ReviewMoveOutcome.Lost) actions.resume(source).onSuccess { resume = resume.read(it) }
            }
        }
    }
    // Showing a place takes the user there on this screen only.
    val goTo: (ReviewNavigation) -> Unit = { to ->
        here = to
        page = ReviewPage.GUIDE
        jump = Jump(to, ++jumps)
    }
    val controls = ResumeControls(
        strip = resume.strip(sections, here),
        jump = jump,
        jumped = { jump = null },
        navigate = navigate,
        continueAt = { goTo(it.navigation()) },
        goElsewhere = {
            resume = resume.adopted()
            goTo(it.navigation())
        },
        reviewFile = { path ->
            when (val spot = fileSpot(sections, path)) {
                is FileSpot.InGuide -> {
                    goTo(spot.navigation)
                    navigate(spot.navigation)
                }
                is FileSpot.OnlyListed -> {
                    filePath = spot.path
                    page = ReviewPage.FILES
                }
            }
        },
    )

    Column {
        RangeBar(reviewRangeBar(review.comparison, review.rangeChoosable, source.uncommittedOnly), chooseRange)
        Row(
            Modifier.fillMaxWidth().selectableGroup().padding(horizontal = TsumugiSpacing.md, vertical = TsumugiSpacing.sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                ReviewChoice("Guide", shown == ReviewPage.GUIDE) { page = ReviewPage.GUIDE }
                ReviewChoice("All files", shown == ReviewPage.FILES) { page = ReviewPage.FILES }
                if (resume.supported) {
                    ReviewChoice("Since last review", shown == ReviewPage.SINCE) { page = ReviewPage.SINCE }
                    ReviewChoice("Comment history", shown == ReviewPage.HISTORY) { page = ReviewPage.HISTORY }
                }
            }
            TextButton(onClick = { wrap = !wrap }) { Text(if (wrap) "Scroll horizontally" else "Wrap lines") }
        }
        HorizontalDivider()
        if (busy || review.generating) LinearProgressIndicator(Modifier.fillMaxWidth())
        (notice ?: problem ?: resume.notice)?.let {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 6.dp)) { ReviewError(it) }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val wide = maxWidth >= 560.dp
            key(review.target, shown, wide) {
                when (shown) {
                    ReviewPage.FILES -> FileReview(content, wide, filePath) { filePath = it }
                    ReviewPage.GUIDE ->
                        GuidedReview(content, sections, wide, canChange && !review.generating, { refresh++ }, controls)
                    ReviewPage.SINCE -> SincePage(
                        resume,
                        wrap,
                        canConfirm = canChange && !confirming,
                        reload = { sinceRefresh++ },
                        confirm = { view ->
                            confirming = true
                            scope.launch {
                                actions.confirm(source, review.target, view.token).onSuccess { outcome ->
                                    resume = resume.confirmed(outcome)
                                    if (outcome is ReviewConfirmOutcome.Lost) sinceRefresh++
                                }
                                confirming = false
                            }
                        },
                    )
                    ReviewPage.HISTORY -> HistoryPage(resume, wrap) { historyRefresh++ }
                }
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
                    modifier = Modifier.semantics { contentDescription = "Comments and notes (${review.remarks.size})" },
                ) { WorkspaceIcon(R.drawable.ic_list_check, Modifier.size(20.dp)) }
                if (review.openComments > 0u) {
                    Button(
                        onClick = { preview = review.preview },
                        enabled = canChange,
                        modifier = Modifier.weight(1f),
                    ) { Text("Send comments to session (${review.openComments})") }
                }
            }
        }
    }

    preview?.let { text ->
        AlertDialog(
            onDismissRequest = { preview = null },
            title = { Text("Comments to send") },
            text = { LazyColumn { item { Text(text) } } },
            confirmButton = {
                TextButton(
                    enabled = canChange,
                    onClick = {
                        preview = null
                        change(ReviewAction.Send(text), null)
                    },
                ) { Text("Send") }
            },
            dismissButton = { TextButton(onClick = { preview = null }) { Text("Back") } },
        )
    }
    if (showRemarks) {
        AlertDialog(
            onDismissRequest = { showRemarks = false },
            title = { Text("Comments and notes") },
            text = {
                LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(review.remarks, key = { it.id.toLong() }) { remark ->
                        Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
                            Caption("${remark.path} · ${if (remark.side == ReviewSide.OLD) "old" else "new"} ${remark.start}")
                            if (remark.outdated || !remark.onChange) {
                                Caption(remark.quoted.joinToString("\n"))
                            }
                            Remark(remark, canChange) { change(ReviewAction.Delete(remark.id), null) }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { showRemarks = false }) { Text("Close") } },
        )
    }
}

/** What the review pane shows. The last two exist only on a work host that keeps review positions. */
private enum class ReviewPage(val needsResume: Boolean) {
    GUIDE(false),
    FILES(false),
    SINCE(true),
    HISTORY(true),
}

/** What the review is compared with, and where the host allows it, the choice of the whole worktree or its uncommitted changes. */
@Composable
private fun RangeBar(bar: ReviewRangeBar, choose: (Boolean) -> Unit) {
    if (bar.hidden) return
    Row(
        Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 8.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        bar.label?.let {
            Text(
                it,
                Modifier.weight(1f),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (bar.toggle) {
            Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                ReviewChoice("Worktree", !bar.uncommittedOnly) { choose(false) }
                ReviewChoice("Uncommitted only", bar.uncommittedOnly) { choose(true) }
            }
        }
    }
}

@Composable
private fun ReviewChoice(label: String, selected: Boolean, select: () -> Unit) {
    Surface(
        Modifier.selectable(selected, role = Role.Tab, onClick = select),
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
    ) {
        Text(label, Modifier.padding(horizontal = 12.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
private fun GuidedReview(
    content: ReviewDiffContent,
    sections: List<GuideSection>,
    wide: Boolean,
    generateEnabled: Boolean,
    refresh: () -> Unit,
    resume: ResumeControls,
) {
    var focus by rememberSaveable { mutableStateOf<String?>(null) }
    val jump = resume.jump
    val strip: LazyListScope.() -> Unit = {
        resume.strip?.let { strip -> item("resume") { ResumeStripView(strip, resume) } }
    }
    if (wide && sections.isNotEmpty()) {
        var selected by rememberSaveable(sections) {
            mutableIntStateOf(sections.indexOfFirst { it.section.initiallyOpen() })
        }
        LaunchedEffect(jump) {
            if (jump == null) return@LaunchedEffect
            sections.shownAt(jump.to.section.toInt()).takeIf { it >= 0 }?.let { selected = it }
            focus = sections.focusPath(jump.to)
            resume.jumped()
        }
        ReviewSplit(
            list = {
                itemsIndexed(sections, key = { _, guide -> guide.index }) { index, _ ->
                    ReviewNav(sections[index].section.title, selected == index) {
                        selected = index
                        resume.navigate(sectionNavigation(sections[index]))
                    }
                }
            },
            detail = {
                strip()
                item { ReviewSummary(content, generateEnabled, refresh) }
                sections.getOrNull(selected)?.let { guide ->
                    item(selected) { SectionContent(guide, content, focus, resume.navigate) { focus = it } }
                }
            },
        )
    } else {
        // The sections the user folded or unfolded against how they start; a jump unfolds its section.
        var toggled by rememberSaveable(sections.map { it.section.title to it.section.kind }) {
            mutableStateOf(emptyList<Int>())
        }
        fun isOpen(guide: GuideSection) = guide.section.initiallyOpen() != (guide.index in toggled)
        val list = rememberLazyListState()
        val before = if (resume.strip != null) 2 else 1
        LaunchedEffect(jump) {
            if (jump == null) return@LaunchedEffect
            val at = sections.shownAt(jump.to.section.toInt())
            focus = sections.focusPath(jump.to)
            if (at >= 0) {
                if (!isOpen(sections[at])) toggled = toggled.toggled(sections[at].index)
                list.animateScrollToItem(before + at)
            }
            resume.jumped()
        }
        LazyColumn(
            Modifier.fillMaxWidth(),
            list,
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
        ) {
            strip()
            item { ReviewSummary(content, generateEnabled, refresh) }
            itemsIndexed(sections, key = { _, guide -> guide.index }) { _, guide ->
                val section = guide.section
                val open = isOpen(guide)
                ChapterCard {
                    Row(
                        Modifier.fillMaxWidth().clickable {
                            toggled = toggled.toggled(guide.index)
                            // Unfolding is the user's going there; folding writes nothing.
                            if (!open) resume.navigate(sectionNavigation(guide))
                        }.padding(vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(section.title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                        ReviewChevron(open)
                    }
                    Text(section.explanation, style = MaterialTheme.typography.bodyMedium)
                    if (open) SectionDiffs(guide, content, focus, resume.navigate) { focus = it }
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
                    "Files: ${review.files.size}",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.labelLarge,
                )
                DiffCounts(review.files.sumOf { it.added.toLong() }, review.files.sumOf { it.removed.toLong() })
            }
            if (guide != null) {
                Text(guide.summary, style = MaterialTheme.typography.bodyMedium)
                if (guide.staleFiles.isEmpty()) Caption("Matches the latest diff")
                else {
                    Caption("Files changed since guide generation")
                    Text(guide.staleFiles.joinToString("\n"), style = MaterialTheme.typography.bodySmall)
                }
            } else if (review.files.isEmpty()) {
                Caption("No changes")
            }
            review.generationError?.let { ReviewError(it) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (review.generating) Caption("Generating guide…")
                else if (review.files.isNotEmpty() && (guide == null || guide.staleFiles.isNotEmpty())) {
                    TextButton(
                        enabled = generateEnabled,
                        onClick = { content.change(ReviewAction.Generate, null) },
                    ) { Text(if (guide == null) "Generate guide" else "Regenerate guide") }
                }
                Box(Modifier.weight(1f))
                TextButton(onClick = refresh) { Text("Refresh") }
            }
        }
    }
}

@Composable
private fun SectionContent(
    guide: GuideSection,
    content: ReviewDiffContent,
    focus: String?,
    navigate: (ReviewNavigation) -> Unit,
    focused: (String?) -> Unit,
) {
    ChapterCard {
        Text(guide.section.title, style = MaterialTheme.typography.titleMedium)
        Text(guide.section.explanation, style = MaterialTheme.typography.bodyMedium)
        SectionDiffs(guide, content, focus, navigate, focused)
    }
}

@Composable
private fun SectionDiffs(
    guide: GuideSection,
    content: ReviewDiffContent,
    focus: String?,
    navigate: (ReviewNavigation) -> Unit,
    focused: (String?) -> Unit,
) {
    Column {
        for ((index, item) in guide.section.items.withIndex()) key(item.path, index) {
            val file = content.review.files.firstOrNull { it.path == item.path }
            // Tapping a file's name is going to it, which moves the shared position.
            Text(
                item.path,
                Modifier.fillMaxWidth().clickable {
                    focused(item.path)
                    navigate(itemNavigation(guide, index))
                }.padding(top = TsumugiSpacing.md, bottom = TsumugiSpacing.xs),
                color = if (item.path == focus) MaterialTheme.colorScheme.primary else Color.Unspecified,
                style = MaterialTheme.typography.labelLarge,
            )
            if (file == null) Caption("This file is no longer in the diff")
            else ReviewFileDiff(file, item, content)
        }
    }
}

@Composable
private fun FileReview(content: ReviewDiffContent, wide: Boolean, selectedPath: String?, select: (String?) -> Unit) {
    val files = content.review.files
    val selected = files.firstOrNull { it.path == selectedPath } ?: files.firstOrNull()?.takeIf { wide }
    if (files.isEmpty()) {
        Box(Modifier.padding(16.dp)) { Caption("No changes") }
    } else if (wide) {
        ReviewSplit(
            list = {
                items(files, key = { it.path }) { file ->
                    FileRow(file, selected == file, content) { select(file.path) }
                }
            },
            detail = { selected?.let { file -> item(file.path) { SelectedFile(file, content) } } },
        )
    } else if (selected != null) {
        Column {
            TextButton(onClick = { select(null) }) {
                WorkspaceIcon(R.drawable.ic_arrow_back, Modifier.size(18.dp))
                Text("Files", Modifier.padding(start = TsumugiSpacing.sm))
            }
            LazyColumn(contentPadding = PaddingValues(12.dp)) {
                item(selected.path) { SelectedFile(selected, content) }
            }
        }
    } else {
        LazyColumn(contentPadding = PaddingValues(TsumugiSpacing.md), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
            items(files, key = { it.path }) { file ->
                FileRow(file, false, content) { select(file.path) }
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
        LazyColumn(
            Modifier.width(204.dp).fillMaxHeight(),
            contentPadding = PaddingValues(TsumugiSpacing.sm),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
            content = list,
        )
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
    ) { Text(label, Modifier.padding(12.dp), style = MaterialTheme.typography.labelLarge) }
}

@Composable
private fun FileRow(file: ReviewFile, selected: Boolean, content: ReviewDiffContent, open: () -> Unit) {
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).clickable(onClick = open).padding(horizontal = 8.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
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

/** A guide chapter in either the split or stacked review. */
@Composable
private fun ChapterCard(content: @Composable () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(TsumugiSpacing.lg),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
        ) { content() }
    }
}

/** The disclosure indicator for chapters, hunks and files. */
@Composable
internal fun ReviewChevron(open: Boolean) {
    WorkspaceIcon(
        if (open) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right,
        Modifier.size(18.dp),
        description = if (open) "Collapse" else "Expand",
    )
}
