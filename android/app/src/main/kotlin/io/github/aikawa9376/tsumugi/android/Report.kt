package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.ProjectStatus
import io.github.aikawa9376.tsumugi.core.ReportEntry
import io.github.aikawa9376.tsumugi.core.ReportOutcome
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing

/** A report asked of the work machine over one connection. */
internal data class ReportAsk(val id: ULong, val generation: String)

/** What the report page shows: only the answer to the report it last asked for. */
internal data class ReportPage(val asked: ReportAsk? = null, val outcome: ReportOutcome? = null) {
    /** The report once its words were read; a lost connection does not take them away. */
    val read: ReportOutcome.Read? get() = outcome as? ReportOutcome.Read

    fun ask(next: ReportAsk): ReportPage =
        ReportPage(next, read?.takeIf { it.report.id == next.id })

    fun answered(of: ReportAsk, answer: ReportOutcome): ReportPage =
        if (of != asked || read != null) this else copy(outcome = answer)
}

/** The session that wrote the report while it is listed, or else the issue it came from while it exists. */
internal fun ReportEntry.source(sessions: List<SessionEntry>, groups: List<IssueGroup>): CatchUpDestination? {
    val writer = sessionCode?.let { code -> sessions.find { it.code == code } }
    if (writer != null) return CatchUpDestination.Session(writer.session)
    val id = issue ?: return null
    return id.takeIf { groups.any { group -> group.issues.any { it.id == id } } }?.let(CatchUpDestination::Issue)
}

/** What a folded list of reports says; none for a project without reports. */
internal fun reportsSummary(reports: List<ReportEntry>, time: (Long) -> String): String? {
    val newest = reports.firstOrNull() ?: return null
    val unread = reports.count { it.unread }
    return listOfNotNull(
        if (reports.size == 1) "1 report" else "${reports.size} reports",
        "$unread unread".takeIf { unread > 0 },
        "${newest.title} (${time(newest.atMs.toLong())})",
    ).joinToString(" · ")
}

/** Who wrote a report and when. */
internal fun ReportEntry.said(time: (Long) -> String): String =
    listOfNotNull(bot, time(atMs.toLong())).joinToString(" · ")

/** The bot that wrote the report, while [project], or any project when none is given, still has it. */
internal fun ReportEntry.writer(projects: List<ProjectStatus>, project: String?): String? = bot?.let { name ->
    projects.filter { project == null || it.id == project }
        .flatMap { it.detail.bots.rows }.filter { it.title == name }.singleOrNull()?.id
}

/** What stands before a report in a list: the picture of the bot that wrote it, else a page. */
@Composable
internal fun ReportMark(machine: String?, writer: String?, sizeDp: Int) {
    if (writer != null) BotMark(machine, writer, sizeDp) else HueTile(R.drawable.ic_file, Kind.Bot, sizeDp.dp)
}

/** [said] under a report's title, after a badge while it is still to be read. */
@Composable
internal fun ReportLine(unread: Boolean, said: String, modifier: Modifier = Modifier) {
    Row(
        modifier, horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (unread) StatusBadge("Unread", StatusTone.Attention)
        Text(said, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** Every project of the machine shown, archived ones after the rest. */
internal fun Screen.projects(): List<ProjectStatus> =
    board?.overview?.let { it.projects + it.archivedProjects }.orEmpty()

@Composable
internal fun ReportScreen(
    id: ULong,
    screen: Screen,
    read: suspend (ReportAsk) -> ReportOutcome,
    onSource: (CatchUpDestination) -> Unit,
    onClose: () -> Unit,
) {
    var page by remember(id) { mutableStateOf(ReportPage()) }
    var tries by remember(id) { mutableIntStateOf(0) }
    val generation = screen.generation?.takeIf { screen.standing == Standing.Live }
    LaunchedEffect(id, generation, tries) {
        if (generation == null || page.read != null) return@LaunchedEffect
        val ask = ReportAsk(id, generation)
        page = page.ask(ask)
        page = page.answered(ask, read(ask))
    }
    val shown = page.read
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding().padding(horizontal = 16.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    shown?.report?.let { report ->
                        ReportMark(screen.machine, report.writer(screen.projects(), null), BOT_ICON_LIST_DP)
                    }
                    Text(
                        shown?.report?.title ?: "Report", Modifier.weight(1f).semantics { heading() },
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    TextButton(onClick = onClose) { Text("Back") }
                }
                if (shown != null) {
                    val source = shown.report.source(
                        screen.sessions, screen.board?.let { it.groups + it.hiddenGroups }.orEmpty(),
                    )
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        ReportLine(shown.report.unread, shown.report.said(::catchUpTime), Modifier.weight(1f))
                        if (source != null) TextButton(onClick = { onSource(source) }) {
                            Text(if (source is CatchUpDestination.Session) "Open session" else "Open issue")
                        }
                    }
                }
                HorizontalDivider()
                Column(
                    Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()).padding(vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    when (val outcome = page.outcome) {
                        is ReportOutcome.Read -> MarkdownText(outcome.markdown)
                        is ReportOutcome.Failed -> {
                            StatusWords(outcome.why, StatusTone.Error, maxLines = Int.MAX_VALUE)
                            TextButton(enabled = generation != null, onClick = { page = ReportPage(); tries += 1 }) { Text("Try again") }
                        }
                        ReportOutcome.Unsupported -> Quiet("This work machine does not offer reports.")
                        null -> Quiet(
                            if (generation == null) "Connect to the work machine to read the report." else "Reading the report…",
                        )
                    }
                }
            }
        }
    }
}
