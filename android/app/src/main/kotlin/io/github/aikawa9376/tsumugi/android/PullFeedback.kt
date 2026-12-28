package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.PullFeedback
import io.github.aikawa9376.tsumugi.core.PullFeedbackDelivery
import io.github.aikawa9376.tsumugi.core.PullFeedbackEntry
import io.github.aikawa9376.tsumugi.core.PullFeedbackSelection
import io.github.aikawa9376.tsumugi.core.PullFeedbackSummary
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.launch

internal data class PullFeedbackTarget(val machine: String, val pull: PullRequest)

internal class PullFeedbackActions(
    val open: (PullRequest) -> Unit,
    val close: () -> Unit,
    val read: suspend (PullRequest) -> Result<PullFeedback>,
    val send: suspend (PullRequest, List<PullFeedbackSelection>) -> PullFeedbackDelivery,
    val askBot: (PullRequest, String, String, () -> Unit) -> Unit,
)

internal data class PullFeedbackLinks(
    val inbox: List<PullFeedbackSummary>,
    val open: (PullRequest) -> Unit,
)

internal val LocalPullFeedbackLinks = staticCompositionLocalOf<PullFeedbackLinks?> { null }

private fun PullRequest.key() = repository.lowercase() to number

internal fun extraFeedbackPulls(awaiting: List<PullRequest>, inbox: List<PullFeedbackSummary>?): List<PullRequest> {
    val shown = awaiting.mapTo(mutableSetOf()) { it.key() }
    return inbox.orEmpty()
        .filter { it.pending > 0uL || it.draftReady }
        .map { it.pull }
        .filter { shown.add(it.key()) }
}

internal fun keepFeedbackSelection(
    selected: Set<PullFeedbackSelection>,
    latest: List<PullFeedbackSelection>,
): Set<PullFeedbackSelection> = selected.intersect(latest.toSet())

internal fun pullFeedbackPrompt(pull: PullRequest) =
    "Please address the review feedback on ${pull.repository}#${pull.number} (${pull.url}). " +
        "Read the feedback with the pull_request_comments tool and work in the matching worktree."

internal fun PullFeedbackLinks.label(pull: PullRequest): String {
    val row = inbox.firstOrNull { it.pull.key() == pull.key() }
    return when {
        row == null -> "Review comments"
        row.failedChecks.isNotEmpty() -> "CI failed · ${row.failedChecks.joinToString(", ")}"
        row.pending > 0uL -> "Review comments (${row.pending})"
        row.draftReady -> "Review comments · Draft ready"
        else -> "Review comments"
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun PullFeedbackSheet(
    screen: Screen,
    pull: PullRequest,
    actions: PullFeedbackActions,
    onBotOpened: () -> Unit,
) {
    val live = screen.standing == Standing.Live
    val supported = screen.board?.pullFeedback != null
    var feedback by remember(pull) { mutableStateOf<PullFeedback?>(null) }
    var chosen by remember(pull) { mutableStateOf(emptySet<PullFeedbackSelection>()) }
    var problem by remember(pull) { mutableStateOf<String?>(null) }
    var delivery by remember(pull) { mutableStateOf<String?>(null) }
    var loading by remember(pull) { mutableStateOf(false) }
    var sending by remember(pull) { mutableStateOf(false) }
    var uncertain by remember(pull) { mutableStateOf(false) }
    var reads by remember(pull) { mutableIntStateOf(0) }
    var choosingBot by remember(pull) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val busy = loading || sending || screen.openingBot
    val canClose = !sending && !screen.openingBot
    val projects = screen.botProjects.filter { it.id in feedback?.projects.orEmpty() && it.bots.isNotEmpty() }

    LaunchedEffect(pull, reads, live, supported, screen.watchId, screen.generation) {
        if (live && supported && !sending) {
            loading = true
            try {
                actions.read(pull).fold(
                    onSuccess = { latest ->
                        chosen = keepFeedbackSelection(chosen, latest.pending.map { it.selection })
                        feedback = latest
                        problem = null
                        uncertain = false
                    },
                    onFailure = { problem = it.message ?: "Could not read review comments" },
                )
            } finally {
                loading = false
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = actions.close,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        sheetGesturesEnabled = canClose,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = canClose, shouldDismissOnClickOutside = canClose),
    ) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.9f).navigationBarsPadding().padding(horizontal = 16.dp)) {
            Text("Review comments", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Text("${pull.repository}#${pull.number}", style = MaterialTheme.typography.labelLarge)
            if (pull.title.isNotBlank()) Text(pull.title, style = MaterialTheme.typography.bodyMedium)
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth().padding(vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (!live) item { Text("Connect to the work machine to refresh or send comments.") }
                else if (!supported) item { Text("Review comments are unavailable on this work machine.") }
                problem?.let { why -> item { Text(why, color = MaterialTheme.colorScheme.error) } }
                delivery?.let { message -> item { Text(message) } }
                feedback?.let { read ->
                    if (read.stale) item { Text("Comments could not be refreshed. Showing the last reading.") }
                    read.sendUnavailable?.let { why -> item { Text(why) } }
                    if (read.draftReady) item { Text("A draft is ready in the desktop pull request tab.") }
                    if (read.pending.isEmpty()) item { Text("No pending comments.") }
                    items(read.pending, key = { it.selection.id }) { comment ->
                        FeedbackComment(comment, comment.selection in chosen, !busy) { checked ->
                            chosen = if (checked) chosen + comment.selection else chosen - comment.selection
                        }
                    }
                }
            }
            HorizontalDivider()
            FlowRow(
                Modifier.fillMaxWidth().padding(vertical = 4.dp),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = actions.close, enabled = canClose) { Text("Close") }
                TextButton(onClick = { reads++ }, enabled = live && supported && !busy) { Text("Refresh") }
                if (supported && projects.isNotEmpty()) {
                    TextButton(onClick = { choosingBot = true }, enabled = live && !busy) { Text("Ask a bot") }
                }
                val canSend = live && supported && !busy && chosen.isNotEmpty() && problem == null && !uncertain &&
                    feedback?.let { !it.stale && it.sendUnavailable == null } == true
                Button(enabled = canSend, onClick = {
                    if (!canSend || sending) return@Button
                    sending = true
                    delivery = null
                    val entries = chosen.toList()
                    scope.launch {
                        try {
                            when (val sent = actions.send(pull, entries)) {
                                is PullFeedbackDelivery.Session -> {
                                    chosen = emptySet()
                                    delivery = if (sent.queued) "Queued for session ${sent.session}" else "Sent to session ${sent.session}"
                                    reads++
                                }
                                PullFeedbackDelivery.Draft -> {
                                    chosen = emptySet()
                                    delivery = "A draft is ready in the desktop pull request tab."
                                    reads++
                                }
                                is PullFeedbackDelivery.Failed -> {
                                    delivery = sent.why
                                    reads++
                                }
                                is PullFeedbackDelivery.Unconfirmed -> {
                                    chosen = emptySet()
                                    uncertain = true
                                    delivery = "Delivery could not be confirmed. ${sent.why}"
                                }
                            }
                        } finally {
                            sending = false
                        }
                    }
                }) { Text("Send") }
            }
        }
    }
    if (choosingBot && supported && projects.isNotEmpty()) {
        BotChooser(
            machine = screen.machine,
            projects = projects,
            connected = live && !busy,
            onDismiss = { choosingBot = false },
            onOpen = { project, bot ->
                choosingBot = false
                actions.askBot(pull, project, bot, onBotOpened)
            },
        )
    }
}

@Composable
private fun FeedbackComment(
    comment: PullFeedbackEntry,
    checked: Boolean,
    enabled: Boolean,
    choose: (Boolean) -> Unit,
) {
    val uri = LocalUriHandler.current
    HorizontalDivider()
    Row(verticalAlignment = Alignment.CenterVertically) {
        val author = comment.author ?: "Unknown author"
        val description = listOfNotNull(author, comment.kind, comment.reviewState).joinToString(" · ")
        Checkbox(checked, choose, enabled = enabled, modifier = Modifier.semantics {
            contentDescription = "Select $description"
        })
        Text(description, Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
        if (comment.url.startsWith("https://") || comment.url.startsWith("http://")) {
            TextButton(onClick = { runCatching { uri.openUri(comment.url) } }) { Text("GitHub") }
        }
    }
    comment.location?.let { location ->
        val line = location.startLine ?: location.endLine
        val range = line?.let { first ->
            location.endLine?.takeIf { it != first }?.let { "lines $first–$it" } ?: "line $first"
        }
        Text(
            listOfNotNull(location.path, location.side, range, "outdated".takeIf { location.outdated },
                "resolved".takeIf { location.resolved }).joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
        )
        location.quote?.let { quote ->
            SelectionContainer { Text(quote, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) }
        }
    }
    if (comment.body.isNotBlank()) {
        SelectionContainer { Text(comment.body, style = MaterialTheme.typography.bodyMedium) }
    }
}
