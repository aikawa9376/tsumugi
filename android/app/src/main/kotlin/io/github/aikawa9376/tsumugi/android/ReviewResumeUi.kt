package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ReviewCommentHistory
import io.github.aikawa9376.tsumugi.core.ReviewNavigation
import io.github.aikawa9376.tsumugi.core.ReviewPlace
import io.github.aikawa9376.tsumugi.core.ReviewSinceFile
import io.github.aikawa9376.tsumugi.core.ReviewSinceView

/** A move the screen was told to show, by where it went and in which order the user asked. */
internal data class Jump(val to: ReviewNavigation, val serial: Int)

/** What the guide draws and calls to resume a review; the pane holds the state and does the asking. */
internal class ResumeControls(
    val strip: ResumeStrip?,
    val jump: Jump?,
    val jumped: () -> Unit,
    /** The user's own tap on a section or file of the guide: the only call that writes the position. */
    val navigate: (ReviewNavigation) -> Unit,
    /** Take the offer to continue at the position: only a local jump, nothing is written. */
    val continueAt: (ReviewPlace) -> Unit,
    /** Go where another device is, which it never writes over. */
    val goElsewhere: (ReviewPlace) -> Unit,
    /** Review a file named by the sections to review again. */
    val reviewFile: (String) -> Unit,
)

@Composable
internal fun ResumeStripView(strip: ResumeStrip, controls: ResumeControls) {
    when (strip) {
        is ResumeStrip.Continue -> StripRow(
            "Last position: ${strip.place.label()}",
            "Resume",
            strip.canJump,
        ) { controls.continueAt(strip.place) }
        is ResumeStrip.Elsewhere -> StripRow(
            "Another device moved to ${strip.place.label()}. Your local position was not saved.",
            "Go there",
            strip.canJump,
        ) { controls.goElsewhere(strip.place) }
        is ResumeStrip.Gone -> Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.tertiaryContainer) {
            Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    "${strip.why}. Cannot resume at ${strip.previous}.",
                    style = MaterialTheme.typography.labelLarge,
                )
                Caption("Review again")
                for (section in strip.sections) {
                    Text(section.title, style = MaterialTheme.typography.titleSmall)
                    for (file in section.files) {
                        if (file.missing) {
                            Text(
                                "${file.path} (no longer in the diff)",
                                Modifier.padding(start = 8.dp),
                                style = MaterialTheme.typography.bodySmall,
                                textDecoration = TextDecoration.LineThrough,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        } else {
                            Text(
                                file.path,
                                Modifier.fillMaxWidth().clickable { controls.reviewFile(file.path) }
                                    .padding(start = 8.dp, top = 6.dp, bottom = 6.dp),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun StripRow(text: String, action: String, enabled: Boolean, act: () -> Unit) {
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.primaryContainer) {
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = act, enabled = enabled) { Text(action) }
        }
    }
}

// ------------------------------------------------------------------ changes since the last review

@Composable
internal fun SincePage(
    ui: ResumeUi,
    wrap: Boolean,
    canConfirm: Boolean,
    reload: () -> Unit,
    confirm: (ReviewSinceView) -> Unit,
) {
    val view = ui.since
    if (view == null) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            val failure = ui.sinceFailure
            if (failure == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            else {
                ReviewError(failure)
                TextButton(onClick = reload) { Text("Reload") }
            }
        }
        return
    }
    LazyColumn(contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm)) {
        item {
            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
                Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(sinceHeadline(view), style = MaterialTheme.typography.labelLarge)
                    sinceUnchanged(view)?.let { Caption(it) }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        // The token is the list's: a change that moved since is refused and listed again.
                        Button(onClick = { confirm(view) }, enabled = canConfirm) { Text("Mark as reviewed") }
                        TextButton(onClick = reload) { Text("Refresh") }
                    }
                }
            }
        }
        for (list in sinceLists(view)) {
            item(list.group) { Caption("${list.group.label} (${list.files.size})") }
            items(list.files, key = { "${list.group}:${it.path}" }) { file -> SinceRow(list.group, file, wrap) }
        }
    }
}

@Composable
private fun SinceRow(group: SinceGroup, file: ReviewSinceFile, wrap: Boolean) {
    // Opening a file only reads it; nothing here confirms or marks it viewed.
    var open by rememberSaveable(group.name, file.path) { mutableStateOf(false) }
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerLow) {
        Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                Modifier.fillMaxWidth().clickable { open = !open },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(file.path, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
                    val badges = sinceBadges(file)
                    if (badges.isNotEmpty()) Caption(badges.joinToString(" · "))
                }
                ReviewChevron(open)
            }
            if (open) ReadOnlyPatch(file.patch, wrap)
        }
    }
}

// ------------------------------------------------------------------ comment history

@Composable
internal fun HistoryPage(ui: ResumeUi, wrap: Boolean, reload: () -> Unit) {
    val comments = ui.history
    if (comments == null) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            val failure = ui.historyFailure
            if (failure == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            else {
                ReviewError(failure)
                TextButton(onClick = reload) { Text("Reload") }
            }
        }
        return
    }
    var all by rememberSaveable { mutableStateOf(false) }
    val shown = shownHistory(comments, all)
    LazyColumn(contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Caption(
                    if (all) "Comments (${comments.size})" else "Flagged comments (${shown.size} of ${comments.size})",
                    Modifier.weight(1f),
                )
                TextButton(onClick = { all = !all }) { Text(if (all) "Flagged only" else "Show all") }
                TextButton(onClick = reload) { Text("Refresh") }
            }
        }
        if (shown.isEmpty()) item { Caption("No outdated or edited comments") }
        items(shown, key = { it.id.toLong() }) { comment -> HistoryCard(comment, wrap) }
    }
}

@Composable
private fun HistoryCard(comment: ReviewCommentHistory, wrap: Boolean) {
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerLow) {
        Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(historyPlace(comment), style = MaterialTheme.typography.labelLarge)
            val badges = historyBadges(comment)
            if (badges.isNotEmpty()) Caption(badges.joinToString(" · "))
            Caption("When written")
            Text(comment.firstText, style = MaterialTheme.typography.bodySmall)
            if (comment.firstText != comment.text) {
                Caption("Now")
                Text(comment.text, style = MaterialTheme.typography.bodySmall)
            }
            comment.before?.let {
                Caption("Original lines")
                ReadOnlyPatch(it, wrap)
            }
            val now = spotNote(comment.now)
            Caption(now.words)
            now.lines?.let { ReadOnlyPatch(it, wrap) }
        }
    }
}
