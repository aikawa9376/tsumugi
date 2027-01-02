package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.CatchUpCounts
import io.github.aikawa9376.tsumugi.core.CatchUpEvent
import io.github.aikawa9376.tsumugi.core.CatchUpEventKind
import io.github.aikawa9376.tsumugi.core.CatchUpGroup
import io.github.aikawa9376.tsumugi.core.CatchUpPullFreshness
import io.github.aikawa9376.tsumugi.core.CatchUpQuestion
import io.github.aikawa9376.tsumugi.core.CatchUpSnapshot
import io.github.aikawa9376.tsumugi.core.CatchUpTrigger
import io.github.aikawa9376.tsumugi.core.HeldStartEntry
import io.github.aikawa9376.tsumugi.core.PullFeedbackSummary
import io.github.aikawa9376.tsumugi.core.LessonEdit
import io.github.aikawa9376.tsumugi.core.LessonEntry
import io.github.aikawa9376.tsumugi.core.LessonOutcome
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.PreviousReply
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.ReportEntry
import io.github.aikawa9376.tsumugi.core.ReportOutcome
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.catchUpCountRows
import java.text.DateFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Date
import java.util.Locale

data class CatchUpSource(val machine: String, val watchId: Long, val generation: String)

sealed interface CatchUpStatus {
    data object Initial : CatchUpStatus
    data object Loading : CatchUpStatus
    data object Ready : CatchUpStatus
    data object Unsupported : CatchUpStatus
    data object Stale : CatchUpStatus
    data object Confirming : CatchUpStatus
    data class Failed(val message: String) : CatchUpStatus
    data class Confirmed(val more: Boolean) : CatchUpStatus
}

data class CatchUpState(
    val snapshot: CatchUpSnapshot? = null,
    val lastFetchMs: Long? = null,
    val status: CatchUpStatus = CatchUpStatus.Initial,
    private val source: CatchUpSource? = null,
) {
    fun connection(current: CatchUpSource?): CatchUpState {
        if (source == current || source == null) return this
        val next = when (status) {
            CatchUpStatus.Confirming -> CatchUpStatus.Failed("The connection changed before acknowledgment was confirmed.")
            is CatchUpStatus.Failed -> status
            else -> CatchUpStatus.Stale
        }
        return copy(status = next, source = null)
    }

    fun beginRead(current: CatchUpSource): CatchUpState = copy(status = CatchUpStatus.Loading, source = current)

    fun read(snapshot: CatchUpSnapshot?, at: Long): CatchUpState {
        if (status != CatchUpStatus.Loading) return this
        return if (snapshot != null) copy(snapshot = snapshot, lastFetchMs = at, status = CatchUpStatus.Ready)
        else copy(status = CatchUpStatus.Unsupported)
    }

    fun canRefresh(): Boolean = status != CatchUpStatus.Loading && status != CatchUpStatus.Confirming

    fun confirmation(current: CatchUpSource): ULong? =
        through(current).takeIf { status == CatchUpStatus.Ready }

    private fun through(current: CatchUpSource): ULong? =
        snapshot?.takeIf { source == current && it.through > it.checkpoint }?.through

    fun beginAck(current: CatchUpSource, shown: ULong): CatchUpState =
        if (confirmation(current) == shown) copy(status = CatchUpStatus.Confirming) else this

    fun ackBoundary(current: CatchUpSource): ULong? =
        if (status == CatchUpStatus.Confirming) through(current) else null

    fun acknowledged(checkpoint: ULong, through: ULong): CatchUpState {
        val shown = snapshot ?: return this
        if (status != CatchUpStatus.Confirming) return this
        if (checkpoint < shown.through) return failed("The work host returned an unexpected acknowledgment.")
        return copy(
            snapshot = shown.copy(
                lostThrough = null, lostAtMs = null,
                groups = shown.groups.map { group ->
                    group.copy(
                        previousReplies = emptyList(),
                        reports = group.reports.filter { it.sequence > checkpoint },
                        events = group.events.filter { it.sequence > checkpoint },
                    )
                },
            ),
            status = CatchUpStatus.Confirmed(more = through > checkpoint),
        )
    }

    fun failed(why: String): CatchUpState = copy(status = CatchUpStatus.Failed(why))

    /** The review once the lesson [id] was saved or dismissed: it leaves the list, all else as it was. */
    fun lessonSettled(id: ULong): CatchUpState {
        val shown = snapshot ?: return this
        return copy(
            snapshot = shown.copy(groups = shown.groups.map { group -> group.copy(lessons = group.lessons.filter { it.id != id }) }),
        )
    }
}

/** A lesson to settle: saved as [edit] says, or dismissed without one. */
internal data class LessonAsk(val machine: String, val source: CatchUpSource, val id: ULong, val edit: LessonEdit?)

/** What the user reads of a lesson that was not settled; none once it was. */
internal fun LessonOutcome.problem(): String? = when (this) {
    LessonOutcome.Settled -> null
    LessonOutcome.Unsupported -> "Update Tsumugi on the work machine to save lessons."
    is LessonOutcome.Refused -> why
    is LessonOutcome.Failed -> why
}

/** The lesson saved as the work host recommended. */
internal fun LessonEntry.asRecommended() = LessonEdit(title, lesson, place)

internal fun Screen.catchUpSource(machine: String): CatchUpSource? =
    generation?.takeIf { this.machine == machine && standing == Standing.Live }?.let {
        CatchUpSource(machine, watchId, it)
    }

internal sealed interface CatchUpDestination {
    data class Question(val session: SessionKey, val page: DetailPage = DetailPage.Conversation) : CatchUpDestination
    data class Session(val id: String) : CatchUpDestination
    /** An ended session, by the code it keeps. */
    data class Ended(val code: String) : CatchUpDestination
    data class Issue(val id: String) : CatchUpDestination
    data class Pull(val url: String) : CatchUpDestination
    data class Report(val id: ULong) : CatchUpDestination
}

internal fun CatchUpDestination?.botId(sessions: Map<String, SessionEntry>): String? = when (this) {
    is CatchUpDestination.Question -> sessions[session.session]?.botId
    is CatchUpDestination.Session -> sessions[id]?.botId
    else -> null
}

internal fun CatchUpQuestion.destination(machine: String) =
    CatchUpDestination.Question(SessionKey(machine, session))

internal fun PreviousReply.destination() = CatchUpDestination.Ended(code)

internal fun ReportEntry.destination() = CatchUpDestination.Report(id)

internal fun CatchUpEvent.destination(sessions: List<SessionEntry>): CatchUpDestination? =
    issue?.let { CatchUpDestination.Issue(it) }
        ?: session?.takeIf { id -> sessions.any { it.session == id } }?.let { CatchUpDestination.Session(it) }
        ?: sessionCode?.let { sessionByCode(it, sessions) }
        ?: url?.let { CatchUpDestination.Pull(it) }

/** The session listed under `code`, which one resumed runs under again, or else the summary of the one that ended. */
internal fun sessionByCode(code: String, sessions: List<SessionEntry>): CatchUpDestination =
    sessions.find { it.code == code }?.let { CatchUpDestination.Session(it.session) } ?: CatchUpDestination.Ended(code)

internal fun CatchUpTrigger.destination() = CatchUpDestination.Pull(url)

internal class CatchUpActions(
    val refresh: (String) -> Unit,
    val acknowledge: (CatchUpSource, ULong) -> Unit,
    val readReport: suspend (ReportAsk) -> ReportOutcome,
    /** Settles a lesson; on success the review has already let it go. */
    val settleLesson: suspend (LessonAsk) -> LessonOutcome,
)

/** The questions that still stand, held starts aside: each has a card of its own that answers it in place. */
internal fun CatchUpGroup.withLiveQuestions(sessions: Map<String, SessionEntry>): CatchUpGroup = copy(
    questions = questions.mapNotNull { question ->
        val session = sessions[question.session] ?: return@mapNotNull null
        val reason = when (val prompt = session.prompt) {
            is Prompt.Permission -> "Permission prompt"
            is Prompt.Question -> "Waiting for input"
            is Prompt.Reply -> "Awaiting a reply"
            is Prompt.AtWindow -> prompt.asks
            else -> return@mapNotNull null
        }
        question.copy(name = session.name, reason = reason)
    },
)

internal fun CatchUpState.shouldRead(source: CatchUpSource?, nowMs: Long, overview: Boolean): Boolean {
    if (source == null || !canRefresh() || status == CatchUpStatus.Unsupported) return false
    if (!overview && status is CatchUpStatus.Confirmed) return false
    val minimumAgeMs = if (overview) 60_000L else 30_000L
    return lastFetchMs == null || nowMs - lastFetchMs >= minimumAgeMs
}

internal data class CatchUpBadge(val count: Int, val urgent: Boolean) {
    val label get() = if (count > 99) "99+" else count.toString()
}

internal class CatchUpItems(
    val sessions: Map<String, SessionEntry>,
    val groups: List<CatchUpGroup>,
    val held: List<HeldStartEntry>,
    val failedPulls: List<PullFeedbackSummary>,
) {
    val events = groups.flatMap { it.events }.groupingBy { it.kind }.eachCount()
    val questions = groups.sumOf { it.questions.size } + held.size
    val previousReplies = groups.sumOf { it.previousReplies.size }
    val reports = groups.sumOf { it.reports.size }
    val lessons = groups.sumOf { it.lessons.size }
    private val count = questions + reports + previousReplies + lessons + events.values.sum() + failedPulls.size
    val badge = if (count == 0) null else CatchUpBadge(
        count, urgent = questions > 0 || failedPulls.isNotEmpty() ||
            CatchUpEventKind.TASK_FAILED in events || CatchUpEventKind.SESSION_FAILED in events,
    )
}

internal fun CatchUpState.items(
    source: CatchUpSource?,
    screen: Screen,
    inbox: List<PullFeedbackSummary>,
): CatchUpItems {
    val sessions = screen.sessions.associateBy { it.session }
    val groups = snapshot?.groups.orEmpty().map { group ->
        if (source == null) group else group.withLiveQuestions(sessions)
    }.filter {
        it.questions.isNotEmpty() || it.lessons.isNotEmpty() || it.reports.isNotEmpty() ||
            it.previousReplies.isNotEmpty() || it.events.isNotEmpty()
    }
    return CatchUpItems(
        sessions, groups,
        if (source == null) emptyList() else screen.heldStarts.asking(),
        if (source == null) emptyList() else inbox.filter { it.failedChecks.isNotEmpty() },
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CatchUpScreen(
    screen: Screen,
    machine: MachineEntry,
    actions: CatchUpActions,
    onOpen: (CatchUpDestination) -> Unit,
    modifier: Modifier = Modifier,
) {
    val source = screen.catchUpSource(machine.key)
    val review = (screen.catchUp[machine.key] ?: CatchUpState()).connection(source)
    LaunchedEffect(source) {
        if (review.shouldRead(source, System.currentTimeMillis(), overview = false)) actions.refresh(machine.key)
    }
    val snapshot = review.snapshot
    val feedback = LocalPullFeedbackLinks.current
    val shown = review.items(source, screen, feedback?.inbox.orEmpty())
    val groups = shown.groups
    val held = shown.held
    val events = shown.events
    Column(modifier.fillMaxWidth()) {
        PageHeading("Catch Up") {
            TextButton(
                enabled = source != null && review.canRefresh(),
                onClick = { actions.refresh(machine.key) },
            ) { Text(if (review.status is CatchUpStatus.Failed) "Retry" else "Refresh") }
        }
        LazyColumn(
            Modifier.fillMaxWidth().weight(1f),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            feedback?.let { links ->
                for (row in shown.failedPulls) {
                    item { androidx.compose.material3.TextButton(onClick = { links.open(row.pull) }) {
                        Text("${row.pull.repository}#${row.pull.number} · ${links.label(row.pull)}")
                    } }
                }
            }
            item("summary") {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    when {
                        screen.standing == Standing.Connecting -> StatusWords("Connecting", StatusTone.Working)
                        source == null -> StatusWords("Offline", StatusTone.Idle)
                    }
                    val status = when (val status = review.status) {
                        CatchUpStatus.Initial -> "Waiting for a connection" to StatusTone.Idle
                        CatchUpStatus.Loading -> "Loading Catch Up…" to StatusTone.Working
                        CatchUpStatus.Unsupported -> "This work machine does not support Catch Up." to StatusTone.Idle
                        CatchUpStatus.Stale -> "Snapshot is stale. Refresh to review current activity." to StatusTone.Attention
                        CatchUpStatus.Confirming -> "Confirming acknowledgment…" to StatusTone.Working
                        is CatchUpStatus.Confirmed -> (
                            if (status.more) "Acknowledged. Newer activity is pending. Refresh to review it."
                            else "Activity acknowledged."
                        ) to StatusTone.Done
                        is CatchUpStatus.Failed -> status.message to StatusTone.Error
                        CatchUpStatus.Ready -> null
                    }
                    status?.let { (words, tone) -> StatusWords(words, tone, maxLines = Int.MAX_VALUE) }
                    if (snapshot != null) {
                        val times = CatchUpTimes(
                            Instant.now(), ZoneId.systemDefault(),
                            android.text.format.DateFormat.is24HourFormat(LocalContext.current),
                        )
                        val detail = times.summary(snapshot, review.lastFetchMs)
                        if (review.status == CatchUpStatus.Ready && groups.isEmpty() && held.isEmpty() &&
                            shown.failedPulls.isEmpty() && snapshot.lostThrough == null
                        ) {
                            WorkspaceEmpty(
                                R.drawable.ic_timeline_event, "All caught up",
                                Modifier.align(Alignment.CenterHorizontally), detail = detail,
                            )
                        } else {
                            Quiet(detail)
                        }
                        snapshot.lostThrough?.let { lost ->
                            val date = snapshot.lostAtMs?.let { " through ${times.format(it.toLong())}" }.orEmpty()
                            Quiet("Missing activity #${snapshot.checkpoint + 1uL}–#$lost$date")
                        }
                        val rows = catchUpCountRows(
                            CatchUpCounts(
                                questions = shown.questions.toUInt(),
                                failedTasks = (events[CatchUpEventKind.TASK_FAILED] ?: 0).toUInt(),
                                failedSessions = (events[CatchUpEventKind.SESSION_FAILED] ?: 0).toUInt(),
                                failedChecks = shown.failedPulls.size.toUInt(),
                                completed = (events[CatchUpEventKind.TASK_COMPLETED] ?: 0).toUInt(),
                                pullsReady = (events[CatchUpEventKind.PULL_READY] ?: 0).toUInt(),
                                reports = shown.reports.toUInt(),
                                previousReplies = shown.previousReplies.toUInt(),
                                newTasks = (events[CatchUpEventKind.TASK_CREATED] ?: 0).toUInt(),
                                lessons = shown.lessons.toUInt(),
                                newIssues = (events[CatchUpEventKind.ISSUE_CREATED] ?: 0).toUInt(),
                            ),
                        )
                        if (rows.isNotEmpty()) {
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                for (row in rows) StatusBadge("${row.label} ${row.count}", row.tone.toStatusTone())
                            }
                        }
                    }
                    val confirmation = source?.let(review::confirmation)
                    if (review.showAcknowledgment(confirmation)) {
                        FilledTonalButton(
                            enabled = confirmation != null,
                            onClick = {
                                if (source != null && confirmation != null) actions.acknowledge(source, confirmation)
                            },
                        ) { Text("Acknowledge all projects") }
                    }
                }
            }
            items(held, key = { "held/${it.id}" }) { HeldStartCard(it) }
            for (group in groups) {
                item("project/${group.project}") {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        HorizontalDivider(Modifier.padding(top = TsumugiSpacing.sm))
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (group.project != null) KindIcon(Kind.Project, 18.dp)
                            Text(group.name, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                        }
                    }
                }
                items(group.questions, key = { "question/${it.session}" }) { question ->
                    val target = question.destination(machine.key)
                    val modifier = if (shown.sessions.containsKey(question.session)) Modifier.clickable { onOpen(target) } else Modifier
                    ListItem(
                        modifier = modifier,
                        supportingContent = { Text(question.reason) },
                    ) {
                        WithBotPicture(machine.key, target.botId(shown.sessions), BOT_ICON_INLINE_DP) {
                            Text(question.name)
                        }
                    }
                }
                items(group.lessons, key = { "lesson/${it.id}" }) { lesson ->
                    LessonCard(lesson, source?.let { s -> { edit: LessonEdit? -> actions.settleLesson(LessonAsk(machine.key, s, lesson.id, edit)) } })
                }
                items(group.reports, key = { "report/${it.id}" }) { report ->
                    ListItem(
                        modifier = Modifier.clickable { onOpen(report.destination()) },
                        leadingContent = {
                            ReportMark(machine.key, report.writer(screen.projects(), group.project), BOT_ICON_LIST_DP)
                        },
                        supportingContent = {
                            ReportLine(report.unread, "Report · ${report.said(::catchUpTime)}")
                        },
                    ) { Text(report.title, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                }
                items(group.previousReplies, key = { "previous/${it.code}" }) { reply ->
                    PreviousReplyRow(reply) { onOpen(reply.destination()) }
                }
                items(group.events, key = { "event/${it.sequence}" }) { event ->
                    val target = event.destination(screen.sessions)
                    val modifier = if (target != null) Modifier.clickable { onOpen(target) } else Modifier
                    val endedSinceFetch = event.session != null && source != null && event.currentState != ENDED &&
                        (target == null || target is CatchUpDestination.Ended)
                    ListItem(
                        modifier = modifier,
                        supportingContent = {
                            Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
                                Text("${event.kind.label()} · ${catchUpTime(event.atMs.toLong())}")
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs),
                                    itemVerticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text("Then")
                                    StatusWords(event.stateAtEvent, event.stateAtEventTone.toStatusTone())
                                    Text("· At fetch")
                                    StatusWords(event.currentState, event.currentTone.toStatusTone())
                                    if (endedSinceFetch) Text("· Session ended")
                                }
                                event.freshness?.let { Text(it.label()) }
                                event.trigger?.let { TriggerRun(it, onOpen) }
                            }
                        },
                    ) {
                        WithBotPicture(machine.key, target.botId(shown.sessions), BOT_ICON_INLINE_DP) {
                            Text(event.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PreviousReplyRow(reply: PreviousReply, open: () -> Unit) {
    var expanded by rememberSaveable(reply.code) { mutableStateOf(false) }
    ListItem(
        modifier = Modifier.clickable { expanded = !expanded },
        supportingContent = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("${reply.heading} · ${catchUpTime(reply.atMs.toLong())}")
                if (expanded) {
                    MarkdownText(reply.text)
                    TextButton(onClick = open) { Text("Open conversation") }
                } else {
                    Text(reply.text, maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
            }
        },
    ) { Text(reply.bot) }
}

/** The event that started a task, its pull request to open and what the bot found. */
@Composable
private fun TriggerRun(trigger: CatchUpTrigger, onOpen: (CatchUpDestination) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.xs)) {
        Text("${trigger.event} · ${trigger.mode}")
        Text(
            trigger.url,
            Modifier.clickable { onOpen(trigger.destination()) },
            color = MaterialTheme.colorScheme.primary,
        )
        trigger.report?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
    }
}

/** What the core says of a session that is no longer listed when Catch Up was fetched. */
private const val ENDED = "Ended"

internal fun CatchUpState.showAcknowledgment(confirmation: ULong?): Boolean =
    confirmation != null || status == CatchUpStatus.Confirming

internal class CatchUpTimes(now: Instant, private val zone: ZoneId, private val use24Hour: Boolean) {
    private val today = now.atZone(zone).toLocalDate()

    fun format(ms: Long): String {
        val at = Instant.ofEpochMilli(ms).atZone(zone)
        val date = when {
            at.toLocalDate() == today -> ""
            at.year == today.year -> "M/d "
            else -> "yyyy/M/d "
        }
        val time = if (use24Hour) "H:mm" else "h:mm a"
        return at.format(DateTimeFormatter.ofPattern(date + time, Locale.ENGLISH))
    }

    fun summary(snapshot: CatchUpSnapshot, lastFetchMs: Long?): String {
        val acknowledged = snapshot.acknowledgedAtMs
        val start = when {
            snapshot.checkpoint == 0uL -> format(snapshot.coverageStartedAtMs.toLong())
            acknowledged != null -> format(acknowledged.toLong())
            else -> "confirmation #${snapshot.checkpoint}"
        }
        val end = snapshot.snapshotAtMs?.toLong() ?: lastFetchMs
        return "Since $start" + (end?.let { " · Updated ${format(it)}" }.orEmpty())
    }
}

internal fun catchUpTime(at: Long): String = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(at))

private fun CatchUpEventKind.label(): String = when (this) {
    CatchUpEventKind.ISSUE_CREATED -> "Issue created"
    CatchUpEventKind.TASK_CREATED -> "Task created"
    CatchUpEventKind.TASK_COMPLETED -> "Task completed"
    CatchUpEventKind.TASK_FAILED -> "Task failed"
    CatchUpEventKind.SESSION_FAILED -> "Session failed"
    CatchUpEventKind.PULL_READY -> "Pull ready for review"
}

private fun CatchUpPullFreshness.label(): String = when (this) {
    is CatchUpPullFreshness.Observed -> "Last observed ${catchUpTime(atMs.toLong())}"
    is CatchUpPullFreshness.Failed -> "Observation failed ${catchUpTime(atMs.toLong())}" +
        (lastSuccessAtMs?.let { " · Last observed ${catchUpTime(it.toLong())}" } ?: "")
    CatchUpPullFreshness.Unobserved -> "Observation time unavailable"
}
