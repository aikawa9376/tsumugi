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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.AiSummaryOutcome
import io.github.aikawa9376.tsumugi.core.EndedOutcome
import io.github.aikawa9376.tsumugi.core.EndedStep
import io.github.aikawa9376.tsumugi.core.EndedSummary
import io.github.aikawa9376.tsumugi.core.ResumeOutcome
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.launch

/** An ended session asked of the work machine over one connection. */
internal data class EndedAsk(val code: String, val generation: String)

internal class EndedActions(
    val read: suspend (EndedAsk) -> EndedOutcome,
    val resume: suspend (EndedAsk) -> ResumeOutcome,
    val summarize: suspend (EndedAsk) -> AiSummaryOutcome,
)

/** What the sheet of an ended session shows: only the answer to what it last asked for. */
internal data class EndedPage(
    val asked: EndedAsk? = null,
    val outcome: EndedOutcome? = null,
    val resuming: Boolean = false,
    val problem: String? = null,
    /** What a model wrote of the session, once asked for. */
    val ai: AiSummaryOutcome? = null,
    val summarizing: Boolean = false,
) {
    /** The summary once read; a lost connection does not take it away. */
    val read: EndedSummary? get() = (outcome as? EndedOutcome.Read)?.summary

    /** Whether the summary offers to resume the session. */
    val offersResume: Boolean get() = read?.let { it.refused == null } == true

    /** Whether the sheet offers to have a model write a summary: only of a machine that can, until one is written. */
    val offersSummary: Boolean get() = read?.summarizes == true && ai !is AiSummaryOutcome.Written

    fun summarize(): EndedPage = if (offersSummary && !summarizing) copy(summarizing = true, ai = null) else this

    fun summarized(outcome: AiSummaryOutcome): EndedPage = copy(summarizing = false, ai = outcome)

    fun ask(next: EndedAsk): EndedPage = EndedPage(next, outcome?.takeIf { read?.code == next.code })

    fun answered(of: EndedAsk, answer: EndedOutcome): EndedPage =
        if (of != asked || read != null) this else copy(outcome = answer)

    fun resume(): EndedPage = if (offersResume && !resuming) copy(resuming = true, problem = null) else this

    fun resumed(outcome: ResumeOutcome): EndedPage = copy(
        resuming = false,
        problem = when (outcome) {
            is ResumeOutcome.Resumed -> null
            is ResumeOutcome.Failed -> outcome.why
            is ResumeOutcome.Unknown -> "It may have been resumed: ${outcome.why}"
        },
    )
}

/** From when to when the session ran, as far as that is known. */
internal fun EndedSummary.ran(time: (Long) -> String): String =
    listOfNotNull(time(startedMs.toLong()), endedMs?.let { time(it.toLong()) }).joinToString(" – ")

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EndedSheet(
    code: String,
    screen: Screen,
    actions: EndedActions,
    onIssue: (String) -> Unit,
    onResumed: () -> Unit,
    onClose: () -> Unit,
) {
    var page by remember(code) { mutableStateOf(EndedPage()) }
    var tries by remember(code) { mutableIntStateOf(0) }
    val generation = screen.generation?.takeIf { screen.standing == Standing.Live }
    val scope = rememberCoroutineScope()
    LaunchedEffect(code, generation, tries) {
        if (generation == null || page.read != null) return@LaunchedEffect
        val ask = EndedAsk(code, generation)
        page = page.ask(ask)
        page = page.answered(ask, actions.read(ask))
    }
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.9f).navigationBarsPadding().padding(horizontal = 16.dp)) {
            val shown = page.read
            Text(shown?.name ?: code, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Column(
                Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (shown != null) {
                    AiSummaryPart(page)
                    EndedBody(shown)
                } else when (val outcome = page.outcome) {
                    is EndedOutcome.Failed -> {
                        StatusWords(outcome.why, StatusTone.Error, maxLines = Int.MAX_VALUE)
                        TextButton(enabled = generation != null, onClick = { page = EndedPage(); tries += 1 }) { Text("Try again") }
                    }
                    EndedOutcome.Unsupported -> Quiet("This work machine does not tell of ended sessions.")
                    else -> Quiet(
                        if (generation == null) "Connect to the work machine to read what the session did."
                        else "Reading what the session did…",
                    )
                }
            }
            HorizontalDivider()
            page.problem?.let { StatusWords(it, StatusTone.Error, maxLines = Int.MAX_VALUE) }
            shown?.refused?.let { Quiet(it) }
            EndedButtons(
                shown, page, live = generation != null, onIssue = onIssue, onClose = onClose,
                onSummarize = {
                    if (generation != null && page.offersSummary && !page.summarizing) {
                        page = page.summarize()
                        scope.launch { page = page.summarized(actions.summarize(EndedAsk(code, generation))) }
                    }
                },
                onResume = {
                    if (generation != null && page.offersResume && !page.resuming) {
                        page = page.resume()
                        scope.launch {
                            val outcome = actions.resume(EndedAsk(code, generation))
                            page = page.resumed(outcome)
                            if (outcome is ResumeOutcome.Resumed) onResumed()
                        }
                    }
                },
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EndedButtons(
    shown: EndedSummary?,
    page: EndedPage,
    live: Boolean,
    onIssue: (String) -> Unit,
    onClose: () -> Unit,
    onSummarize: () -> Unit,
    onResume: () -> Unit,
) {
    FlowRow(Modifier.fillMaxWidth().padding(vertical = 4.dp), horizontalArrangement = Arrangement.End) {
        TextButton(onClick = onClose) { Text("Close") }
        shown?.issue?.let { issue ->
            TextButton(onClick = { onIssue(issue.id) }) {
                Text(if (issue.number == 0uL) "Open issue" else "Open #${issue.number}")
            }
        }
        if (page.offersSummary) TextButton(enabled = live && !page.summarizing, onClick = onSummarize) {
            Text(if (page.summarizing) "Summarizing…" else "Summarize with AI")
        }
        if (page.offersResume) Button(enabled = live && !page.resuming, onClick = onResume) {
            Text(if (page.resuming) "Resuming…" else "Resume")
        }
    }
}

/** What a model wrote of the session, above its record; nothing until it is asked for. */
@Composable
private fun AiSummaryPart(page: EndedPage) {
    if (!page.summarizing && page.ai == null) return
    Part("AI summary") {
        when (val ai = page.ai) {
            is AiSummaryOutcome.Written -> SelectionContainer { MarkdownText(ai.text) }
            is AiSummaryOutcome.Failed -> StatusWords("Could not summarize it. ${ai.why}", StatusTone.Error, maxLines = Int.MAX_VALUE)
            AiSummaryOutcome.Unsupported -> Quiet("This work machine cannot summarize sessions.")
            null -> Quiet("Summarizing what the session did…")
        }
    }
}

@Composable
private fun EndedBody(session: EndedSummary) {
    val colors = MaterialTheme.colorScheme
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        StatusBadge(session.word, session.tone.toStatusTone())
        Text(session.code, style = MaterialTheme.typography.labelLarge, fontFamily = FontFamily.Monospace)
    }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        for (fact in listOf(session.line, session.ran(::catchUpTime), session.directory)) {
            Text(fact, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
        }
    }
    session.report?.let { report ->
        Part("Report") {
            MarkdownText(report.summary)
            for (file in report.files) {
                Text(file, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
        }
    }
    if (session.steps.isNotEmpty()) Part("Timeline") { for (step in session.steps) StepLine(step) }
    session.exitTail?.let { tail -> Part("Last output") { CodeBlock(tail, null, colors.onSurface) } }
    if (session.turns.isNotEmpty()) Part("Conversation") {
        for (turn in session.turns) {
            Text(turn.who, style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant)
            SelectionContainer { Text(turn.text, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

@Composable
private fun Part(title: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        content()
    }
}

@Composable
private fun StepLine(step: EndedStep) {
    Row(
        Modifier.padding(start = (step.depth.coerceAtMost(4u).toInt() * 12).dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StepGlyph(step.status, if (step.status == "completed") 100f else 0f, MaterialTheme.colorScheme.surface)
        Text(step.title, style = MaterialTheme.typography.bodyMedium)
    }
}
