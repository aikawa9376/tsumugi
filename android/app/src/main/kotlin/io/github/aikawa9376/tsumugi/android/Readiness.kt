package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.LastKnownWhy
import io.github.aikawa9376.tsumugi.core.ReadinessCheck
import io.github.aikawa9376.tsumugi.core.ReadinessLine
import io.github.aikawa9376.tsumugi.core.ReadinessLink
import io.github.aikawa9376.tsumugi.core.ReadinessModel
import io.github.aikawa9376.tsumugi.core.ReadinessOutcome
import io.github.aikawa9376.tsumugi.core.ReadinessSnapshot
import io.github.aikawa9376.tsumugi.core.ReadinessSource
import io.github.aikawa9376.tsumugi.core.ReadinessTone
import io.github.aikawa9376.tsumugi.core.ReadinessView
import io.github.aikawa9376.tsumugi.core.ReadinessWorktree
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private fun readinessBackoff() = Backoff(25_000L, 100_000L)

private fun ReadinessView.content(): ReadinessView = when (this) {
    is ReadinessView.Current -> copy(snapshot = snapshot.copy(readAtMs = 0uL), refreshing = false)
    is ReadinessView.LastKnown -> copy(snapshot = snapshot.copy(readAtMs = 0uL), readAtMs = 0uL, refreshing = false)
    else -> this
}

private fun ReadinessView.pending(): Boolean = snapshotShown()?.let { snapshot ->
    snapshot.attentionPending || snapshot.checks.any { it.tone == ReadinessTone.PENDING }
} == true

/** The connection a read is made over: only a live one has one. */
internal fun Screen.liveGeneration(): String? = generation.takeIf { standing == Standing.Live }

/**
 * A worktree or a task folder whose readiness is shown, and where Back leads once it is closed:
 * [issue] is the task it was opened from, whose details are shown again.
 */
internal data class ReadinessPlace(val path: String, val title: String, val issue: String? = null) {
    fun encoded(): String = listOf(path, title, issue.orEmpty()).joinToString(SEPARATOR)

    companion object {
        private const val SEPARATOR = "\u0000"

        fun decoded(text: String): ReadinessPlace? {
            val parts = text.split(SEPARATOR)
            if (parts.size != 3 || parts[0].isEmpty()) return null
            return ReadinessPlace(parts[0], parts[1], parts[2].ifEmpty { null })
        }
    }
}

/**
 * A session's readiness is of its working directory; a session without one, or in one the core says has none,
 * such as a bot's home, has none to show.
 */
internal fun sessionReadinessPlace(session: SessionEntry): ReadinessPlace? =
    session.cwd.takeIf { it.isNotBlank() && session.offersReadiness }?.let { ReadinessPlace(it, session.name) }

/** A project task's readiness is of its folder; an issue of a directory has none. */
internal fun taskReadinessPlace(issue: IssueEntry): ReadinessPlace? =
    issue.folder?.takeIf { it.isNotBlank() }?.let { ReadinessPlace(it, issue.title, issue.id) }

internal fun readinessOpened(stack: List<ReadinessPlace>, place: ReadinessPlace): List<ReadinessPlace> =
    if (stack.lastOrNull()?.path == place.path) stack else stack + place

/** The stack once Back is pressed, and the task whose details are shown again when it is left. */
internal fun readinessClosed(stack: List<ReadinessPlace>): Pair<List<ReadinessPlace>, String?> {
    val closing = stack.lastOrNull() ?: return stack to null
    val rest = stack.dropLast(1)
    return rest to closing.issue.takeIf { rest.isEmpty() }
}

/** What a [ReadinessModel] answers, so that the rules that use it can be tried without the native library. */
internal interface ReadinessState {
    fun begin(): ULong
    fun finish(ticket: ULong, generation: String, outcome: ReadinessOutcome): Boolean
    fun away()
    fun wantsRead(live: String?): Boolean
    fun view(live: String?): ReadinessView
}

internal class NativeReadiness(private val model: ReadinessModel) : ReadinessState {
    override fun begin(): ULong = model.begin()
    override fun finish(ticket: ULong, generation: String, outcome: ReadinessOutcome): Boolean =
        model.finish(ticket, generation, outcome)
    override fun away() = model.away()
    override fun wantsRead(live: String?): Boolean = model.wantsRead(live)
    override fun view(live: String?): ReadinessView = model.view(live)
}

/**
 * The reads of one path's readiness: when one is due, one at a time, each settled by its own ticket
 * whatever became of the screen that asked for it. It judges nothing; the model says what is shown.
 */
internal class ReadinessController(
    private val state: ReadinessState,
    private val fetch: suspend (generation: String) -> ReadinessOutcome,
    private val changed: () -> Unit,
) {
    private var timer: Job? = null
    private var inFlight = false
    private var unsupportedOn: String? = null

    fun view(live: String?): ReadinessView = state.view(live)

    /** Makes one read over `live`; false when there is none to make over or one is already on its way. */
    suspend fun read(live: String?): Boolean {
        if (live == null || inFlight) return false
        inFlight = true
        val ticket = state.begin()
        changed()
        try {
            val outcome: ReadinessOutcome = try {
                fetch(live)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                ReadinessOutcome.Failed(failure.message ?: "Merge readiness could not be read")
            }
            unsupportedOn = live.takeIf { outcome is ReadinessOutcome.Unsupported }
            state.finish(ticket, live, outcome)
            // A read during the wait was started by hand. Give it a fresh interval.
            timer?.cancel()
        } finally {
            inFlight = false
            changed()
        }
        return true
    }

    /**
     * Reads while the screen is in sight and there is a connection: at once when the model wants it, as when
     * opened, returned to or reconnected, then at an interval. A work machine that needs an update is not read again.
     */
    suspend fun keepFresh(
        live: String?,
        visible: Boolean,
        start: (String) -> Job,
        wait: suspend (Long) -> Unit = { delay(it) },
    ) {
        if (!visible || live == null) return
        if (state.wantsRead(live)) start(live).join()
        val backoff = readinessBackoff()
        var previous: ReadinessView? = null
        coroutineScope {
            while (true) {
                val current = view(live).content()
                val interval = backoff.next(current != previous || current.pending())
                val waiting = launch { wait(interval) }
                timer = waiting
                try {
                    waiting.join()
                } finally {
                    if (timer === waiting) timer = null
                }
                previous = current.takeUnless { waiting.isCancelled }
                if (!waiting.isCancelled && unsupportedOn != live) start(live).join()
            }
        }
    }

    /** The app or the screen left the foreground: what was read may be old on return. */
    fun leftForeground() {
        state.away()
        changed()
    }
}

/** The readings of the paths of a machine, kept while the app runs so that a row can say what was last read. */
internal class ReadinessHub(
    private val scope: CoroutineScope,
    private val read: suspend (generation: String, path: String) -> ReadinessOutcome,
    private val create: (String) -> ReadinessState,
) {
    /** Changes whenever any reading does, so that what shows one is drawn again. */
    var revision by mutableIntStateOf(0)
        private set
    private val controllers = HashMap<String, ReadinessController>()

    fun controller(machine: String, path: String): ReadinessController =
        controllers.getOrPut("$machine\u0000$path") {
            ReadinessController(create(path), { generation -> read(generation, path) }, { revision++ })
        }

    /** Starts a read that lives as long as the app does, so that it is settled when the screen is gone. */
    fun start(controller: ReadinessController, live: String): Job =
        scope.launch { controller.read(live) }
}

internal enum class ReadinessMark { Blocker, Warning, Pending, Okay, Muted }

/** What the headline is painted as: green only of a current reading, and muted whatever it says of one that is not. */
internal fun readinessMark(tone: ReadinessTone?, confirmed: Boolean): ReadinessMark = when {
    tone == ReadinessTone.BLOCKER && confirmed -> ReadinessMark.Blocker
    tone == ReadinessTone.WARNING && confirmed -> ReadinessMark.Warning
    tone == ReadinessTone.PENDING && confirmed -> ReadinessMark.Pending
    tone == ReadinessTone.OKAY && confirmed -> ReadinessMark.Okay
    else -> ReadinessMark.Muted
}

/** A row keeps what it says of a problem when last read, but is green only in a current reading. */
internal fun rowMark(tone: ReadinessTone?, confirmed: Boolean): ReadinessMark = when (tone) {
    ReadinessTone.BLOCKER -> ReadinessMark.Blocker
    ReadinessTone.WARNING -> ReadinessMark.Warning
    ReadinessTone.PENDING -> ReadinessMark.Pending
    ReadinessTone.OKAY -> if (confirmed) ReadinessMark.Okay else ReadinessMark.Muted
    null -> ReadinessMark.Muted
}

internal data class ReadinessHeader(
    val text: String,
    val mark: ReadinessMark,
    /** When it was read and, of a reading that is not current, why it may be old. */
    val caption: String?,
    /** The commit the checks were judged for. */
    val head: String?,
    val refreshing: Boolean,
)

internal fun lastKnownReason(why: LastKnownWhy): String = when (why) {
    LastKnownWhy.Disconnected -> "not connected to the work machine"
    LastKnownWhy.Away -> "the app was left since it was read"
    LastKnownWhy.Reconnected -> "read before the connection was restored"
    is LastKnownWhy.ReadFailed -> "could not be read again: ${why.why}"
    LastKnownWhy.HostUnsupported -> "the work machine no longer speaks this"
}

internal fun shortHead(head: String?): String? = head?.takeIf { it.isNotBlank() }?.take(8)

internal fun readinessHeader(view: ReadinessView, line: ReadinessLine, nowMs: Long): ReadinessHeader {
    // A reading that is not current is never green, whatever the line says.
    val mark = readinessMark(line.tone, line.confirmed && view is ReadinessView.Current)
    return when (view) {
        is ReadinessView.Current -> ReadinessHeader(
            line.text, mark, "Read ${age(nowMs, view.snapshot.readAtMs.toLong())}", shortHead(view.snapshot.head), view.refreshing,
        )
        is ReadinessView.LastKnown -> ReadinessHeader(
            line.text, mark, "As of ${age(nowMs, view.readAtMs.toLong())} · ${lastKnownReason(view.why)}",
            shortHead(view.snapshot.head), view.refreshing,
        )
        ReadinessView.Loading -> ReadinessHeader(line.text, ReadinessMark.Muted, null, null, true)
        ReadinessView.Unsupported, is ReadinessView.Failed -> ReadinessHeader(line.text, ReadinessMark.Muted, null, null, false)
    }
}

/** The snapshot shown, whatever the reading is, and whether it is of a current one. */
internal fun ReadinessView.snapshotShown(): ReadinessSnapshot? = when (this) {
    is ReadinessView.Current -> snapshot
    is ReadinessView.LastKnown -> snapshot
    else -> null
}

internal fun ReadinessView.isCurrent(): Boolean = this is ReadinessView.Current

/** What the entry row says under its name: the counts once read, and nothing of a verdict before. */
internal data class ReadinessEntryNote(val text: String, val mark: ReadinessMark)

internal fun readinessEntryNote(view: ReadinessView, line: ReadinessLine): ReadinessEntryNote? = when (view) {
    is ReadinessView.Current, is ReadinessView.LastKnown ->
        ReadinessEntryNote(line.text, readinessMark(line.tone, line.confirmed && view is ReadinessView.Current))
    ReadinessView.Unsupported -> ReadinessEntryNote(line.text, ReadinessMark.Muted)
    ReadinessView.Loading, is ReadinessView.Failed -> null
}

/** What a check's link does when it is chosen. */
internal sealed interface ReadinessAction {
    val label: String

    data class OpenUrl(override val label: String, val url: String) : ReadinessAction
    data class OpenReview(override val label: String, val session: String) : ReadinessAction
    data class OpenWorktree(override val label: String, val path: String) : ReadinessAction

    /** Nothing to open here: the change is only at a window of the work machine. */
    data class AtDesktop(override val label: String) : ReadinessAction
}

private fun isWebAddress(url: String): Boolean {
    val lower = url.trim().lowercase()
    return lower.startsWith("https://") || lower.startsWith("http://")
}

/** The session listed in `path`, whose Review shows what a local review is about. */
internal fun reviewSessionFor(path: String, sessions: List<SessionEntry>): SessionEntry? =
    sessions.firstOrNull { it.cwd == path }

internal fun worktreeTitle(worktree: ReadinessWorktree): String =
    listOfNotNull(worktree.repositoryName.ifBlank { null }, worktree.branch?.ifBlank { null }).joinToString(" · ")
        .ifEmpty { worktree.path }

internal fun readinessActions(
    check: ReadinessCheck,
    snapshot: ReadinessSnapshot,
    sessions: List<SessionEntry>,
    reviewSupported: Boolean,
): List<ReadinessAction> = check.links.mapNotNull { link ->
    when (link) {
        is ReadinessLink.PullRequest ->
            ReadinessAction.OpenUrl("Pull request", link.url).takeIf { isWebAddress(link.url) }
        is ReadinessLink.CheckLog ->
            ReadinessAction.OpenUrl("Log of ${link.name}", link.url).takeIf { isWebAddress(link.url) }
        is ReadinessLink.ReviewThreads ->
            ReadinessAction.OpenUrl("Review threads", link.url).takeIf { isWebAddress(link.url) }
        is ReadinessLink.LocalReview -> {
            val session = reviewSessionFor(snapshot.path, sessions)
            if (session != null && reviewSupported) ReadinessAction.OpenReview("Open review", session.session)
            else ReadinessAction.AtDesktop("Review opens at the desktop")
        }
        is ReadinessLink.TaskWorktree -> ReadinessAction.OpenWorktree(
            "Open " + (snapshot.worktrees.firstOrNull { it.path == link.path }?.let(::worktreeTitle) ?: link.path),
            link.path,
        )
    }
}

internal data class ReadinessRow(
    val key: String,
    val label: String,
    /** What came of the check in words: not a verdict unless the reading is current. */
    val status: String,
    /** The host's words for a check that was read. */
    val text: String?,
    val mark: ReadinessMark,
    val actions: List<ReadinessAction>,
    val notes: List<String>,
)

/** A row for each check, in the host's order, each said as what the phone knows of it and never as passed unless it was. */
internal fun readinessRows(
    snapshot: ReadinessSnapshot,
    confirmed: Boolean,
    sessions: List<SessionEntry>,
    reviewSupported: Boolean,
): List<ReadinessRow> = snapshot.checks.mapIndexed { index, check ->
    val notes = buildList {
        if (check.logOnDesktop) add("Log is on the desktop")
        check.linksUnreadable?.let { add("Links could not be read") }
    }
    val actions = readinessActions(check, snapshot, sessions, reviewSupported)
    val key = "${check.kind}/$index"
    when (val source = check.source) {
        ReadinessSource.Read -> {
            val mark = rowMark(check.tone, confirmed)
            val status = when (mark) {
                ReadinessMark.Blocker -> if (confirmed) "Blocker" else "Blocker when last read"
                ReadinessMark.Warning -> if (confirmed) "Warning" else "Warning when last read"
                ReadinessMark.Pending -> if (confirmed) "Pending" else "Pending when last read"
                ReadinessMark.Okay -> "OK"
                ReadinessMark.Muted -> "Not confirmed"
            }
            ReadinessRow(key, check.label, status, check.text, mark, actions, notes)
        }
        ReadinessSource.NotConfigured ->
            ReadinessRow(key, check.label, "Not set up", null, ReadinessMark.Muted, actions, notes)
        ReadinessSource.NotApplicable ->
            ReadinessRow(key, check.label, "n/a", null, ReadinessMark.Muted, actions, notes)
        is ReadinessSource.Unavailable ->
            ReadinessRow(key, check.label, "Could not be read: ${source.reason}", null, ReadinessMark.Muted, actions, notes)
    }
}

internal data class ReadinessWorktreeRow(val path: String, val title: String, val detail: String)

/** The worktrees of a task folder, each told apart by its repository and branch and by what is left to merge. */
internal fun readinessWorktrees(snapshot: ReadinessSnapshot): List<ReadinessWorktreeRow> =
    snapshot.worktrees.map { worktree ->
        val ahead = worktree.ahead?.let { "$it ahead" } ?: "ahead unknown"
        ReadinessWorktreeRow(
            worktree.path,
            worktreeTitle(worktree),
            "$ahead · " + if (worktree.unmerged) "unmerged" else "nothing unmerged",
        )
    }
