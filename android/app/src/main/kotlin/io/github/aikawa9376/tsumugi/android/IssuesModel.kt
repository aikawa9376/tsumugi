package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueCounts
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.SessionCounts
import io.github.aikawa9376.tsumugi.core.issueCanHide
import io.github.aikawa9376.tsumugi.core.issueMoves

/** What the work area shows besides the drawer and the top bar. */
internal enum class WorkView { Sessions, Overview, Issues, CatchUp, Settings }

/** What the Overview asks of the model for the usage it lists. */
internal class UsageActions(
    val show: (Boolean) -> Unit,
    val refresh: suspend () -> Unit,
)

/** Which groups the issues screen lists. */
internal enum class IssueFilter(val label: String) {
    All("All"),
    Tasks("Tasks"),
    Issues("Issues"),
}

internal fun visibleGroups(groups: List<IssueGroup>, filter: IssueFilter): List<IssueGroup> = when (filter) {
    IssueFilter.All -> groups
    IssueFilter.Tasks -> groups.filter { it.kind == GroupKind.PROJECT }
    IssueFilter.Issues -> groups.filter { it.kind == GroupKind.DIRECTORY }
}

internal fun issueRowKey(group: IssueGroup, issue: IssueEntry): String =
    "issue/${group.kind}/${group.key}/${issue.id}"

internal fun visibleIssuePullRows(groups: List<IssueGroup>, visible: Set<Any>): List<String> =
    groups.flatMap { group ->
        group.issues.filter { it.pullRequests.isNotEmpty() && issueRowKey(group, it) in visible }.map { it.id }
    }

internal fun groupKindLabel(kind: GroupKind): String = when (kind) {
    GroupKind.PROJECT -> "Project"
    GroupKind.DIRECTORY -> "Repo"
}

internal fun IssueGroup.showsAdd(): Boolean = canAdd

/** An issue's state as the colour of a session's status says it; an unmerged ending keeps the colour of how it ended. */
internal fun issueTone(standing: String): StatusTone = when (standing.substringBefore(" · ")) {
    "queued", "starting", "running" -> StatusTone.Working
    "waiting" -> StatusTone.Attention
    "done" -> StatusTone.Done
    "failed" -> StatusTone.Error
    else -> StatusTone.Idle
}

internal fun priorityLabel(priority: String): String? = when (priority) {
    "high" -> "High priority"
    "low" -> "Low priority"
    else -> null
}

/** The number as a person types it, `#12`; none for an issue the work host did not number. */
internal fun issueTag(issue: IssueEntry): String? = issue.number.takeIf { it > 0uL }?.let { "#$it" }

/** What the user sends a bot to have `issue` worked. */
internal fun askBotText(issue: IssueEntry): String =
    issueTag(issue)?.let { "issue $it を進めて" } ?: "「${issue.title}」を進めて"

/** The bots an issue of `group` is offered to: a project's task only to its own project's. */
internal fun botsFor(group: IssueGroup, projects: List<BotProject>): List<BotProject> =
    if (group.kind == GroupKind.PROJECT) projects.filter { it.id == group.project } else projects

internal data class CountRow(val label: String, val count: Int, val tone: StatusTone)

private fun rows(vararg rows: CountRow): List<CountRow> = rows.filter { it.count > 0 }

internal fun sessionRows(counts: SessionCounts): List<CountRow> = rows(
    CountRow("Waiting on you", counts.waiting.toInt(), StatusTone.Attention),
    CountRow("Working", (counts.working + counts.background + counts.starting).toInt(), StatusTone.Working),
    CountRow("Failed", counts.failed.toInt(), StatusTone.Error),
    CountRow("Idle", counts.idle.toInt(), StatusTone.Idle),
    CountRow("Done", counts.done.toInt(), StatusTone.Done),
    CountRow("Asleep", counts.resting.toInt(), StatusTone.Idle),
)

internal fun issueRows(counts: IssueCounts): List<CountRow> = rows(
    CountRow("Running", counts.running.toInt(), StatusTone.Working),
    CountRow("Waiting", counts.waiting.toInt(), StatusTone.Attention),
    CountRow("Queued", counts.queued.toInt(), StatusTone.Working),
    CountRow("Failed", counts.failed.toInt(), StatusTone.Error),
    CountRow("Open", counts.open.toInt(), StatusTone.Idle),
    CountRow("Done", counts.done.toInt(), StatusTone.Done),
    CountRow("Closed", counts.closed.toInt(), StatusTone.Idle),
)

internal fun issueDraftKey(machine: String, kind: GroupKind, group: String): String = "$machine/$kind/$group"

/** What is written for the changes to one issue, apart from what is written for a new issue of its group. */
internal fun issueEditKey(machine: String, issue: String): String = "$machine/edit/$issue"

/** Only an issue that is still open can be edited; the work host refuses the rest. */
internal fun IssueEntry.editable(): Boolean = state == "open"

/** An issue not at work has a sheet: its words to change while it is open, and its State menu. */
internal fun IssueEntry.sheetable(): Boolean = editable() || issueMoves(state).isNotEmpty()

/** What the State menu calls the state a move leads to. */
internal fun IssueMove.label(): String = when (this) {
    IssueMove.DONE -> "Done"
    IssueMove.CLOSE -> "Closed"
    IssueMove.REOPEN -> "Open"
    IssueMove.CANCEL -> "Cancelled"
}

/** An issue's state as the State menu shows it. */
internal fun stateLabel(state: String): String = state.replaceFirstChar { it.uppercase() }

/** What is said when the work machine did not move the issue to the state chosen, or may not have; nothing when it did. */
internal fun moveNote(outcome: IssueOutcome): String? = when (outcome) {
    IssueOutcome.Saved -> null
    is IssueOutcome.NotSaved -> "Not changed. ${outcome.why}"
    is IssueOutcome.Refused -> "The work machine refused it. ${outcome.why}"
    is IssueOutcome.Unknown -> "It may have been changed, but the answer was lost. ${outcome.why}"
}

/** Only an issue not at work can be taken off the list; the work host refuses the rest. */
internal fun IssueEntry.hideable(): Boolean = issueCanHide(state)

/** What is said when the work machine did not take the issue off the list, or may not have; nothing when it did. */
internal fun hideNote(outcome: IssueOutcome): String? = when (outcome) {
    IssueOutcome.Saved -> null
    is IssueOutcome.NotSaved -> "Not taken off the list. ${outcome.why}"
    is IssueOutcome.Refused -> "The work machine refused it. ${outcome.why}"
    is IssueOutcome.Unknown -> "It may have been taken off, but the answer was lost. ${outcome.why}"
}

/** What the issue sheet is written for: a new issue of `group`, or the changes to `issue` of it. */
internal class IssueSlot(val group: IssueGroup, val issue: IssueEntry? = null) {
    fun key(machine: String): String =
        issue?.let { issueEditKey(machine, it.id) } ?: issueDraftKey(machine, group.kind, group.key)
}

/** How saving a written issue ended, when it did not end by saving it. */
sealed interface IssueNote {
    val why: String

    data class NotSaved(override val why: String) : IssueNote
    data class Refused(override val why: String) : IssueNote
    data class Unknown(override val why: String) : IssueNote
}

data class IssueDraft(
    /** Chosen once for the issue, so that asking again saves it once. */
    val id: String,
    val title: String = "",
    val body: String = "",
    val attachments: Attachments = Attachments(),
    val sending: Boolean = false,
    val note: IssueNote? = null,
) {
    /** Once it is on its way, or may already be saved, what is written stays as it was sent. */
    val locked: Boolean
        get() = sending || note is IssueNote.Unknown
}

/** How many characters of a title are left to a task's limit; none for an issue that has no limit. */
internal fun titleLeft(title: String, kind: GroupKind, most: Int): Int? {
    if (kind != GroupKind.PROJECT) return null
    val trimmed = title.trim()
    return most - trimmed.codePointCount(0, trimmed.length)
}

internal fun IssueDraft.savable(kind: GroupKind, most: Int): Boolean =
    !sending && !attachments.preparing && title.isNotBlank() && (titleLeft(title, kind, most) ?: 0) >= 0

/** What the user wrote for each group and has not yet saved. */
class IssueDrafts(private val byGroup: Map<String, IssueDraft> = emptyMap()) {
    operator fun get(group: String): IssueDraft? = byGroup[group]

    /** The draft of `group`, started with an id from `newId` only when it has none. */
    fun opened(group: String, newId: () -> String): IssueDrafts =
        if (group in byGroup) this else IssueDrafts(byGroup + (group to IssueDraft(newId())))

    /** The changes to issue `id`, started from its words only when none were begun. */
    fun openedEdit(key: String, id: String, title: String, body: String): IssueDrafts =
        if (key in byGroup) this else IssueDrafts(byGroup + (key to IssueDraft(id, title, body)))

    /** The draft with the words given; none while it is being sent or when it may already be saved. */
    fun edited(group: String, title: String? = null, body: String? = null): IssueDrafts = change(group) {
        if (it.locked) it else {
            it.copy(title = title ?: it.title, body = body ?: it.body, note = null)
        }
    }

    fun canAttach(group: String): Boolean = byGroup[group]?.let { it.attachments.canAttach(it.locked) } == true

    fun canChoose(group: String): Boolean = byGroup[group]?.let { it.attachments.canChoose(it.locked) } == true

    fun preparingImage(group: String): IssueDrafts = change(group) { it.copy(attachments = it.attachments.prepare()) }

    fun attach(group: String, image: DraftImage): IssueDrafts = change(group) {
        it.copy(attachments = it.attachments.attach(image, it.locked))
    }

    fun attachFile(group: String, file: DraftFile): IssueDrafts = change(group) {
        it.copy(attachments = it.attachments.attachFile(file, it.locked))
    }

    fun replaceImage(group: String, old: DraftImage, new: DraftImage): IssueDrafts = change(group) {
        it.copy(attachments = it.attachments.replace(old, new, it.locked))
    }

    fun imageFailed(group: String, message: String): IssueDrafts = change(group) {
        it.copy(attachments = it.attachments.failed(message))
    }

    fun removeImage(group: String, image: DraftImage): IssueDrafts = remove(group, image)

    fun remove(group: String, attachment: DraftAttachment): IssueDrafts = change(group) {
        it.copy(attachments = it.attachments.remove(attachment, it.locked))
    }

    fun canSave(group: String, kind: GroupKind, most: Int): Boolean = byGroup[group]?.savable(kind, most) == true

    /** The draft of `group` dropped, unless it is being sent. */
    fun discarded(group: String): IssueDrafts =
        if (byGroup[group]?.sending == false) IssueDrafts(byGroup - group) else this

    fun sending(group: String): IssueDrafts = change(group) { it.copy(sending = true, note = null) }

    fun settled(group: String, outcome: IssueOutcome): IssueDrafts = when (outcome) {
        IssueOutcome.Saved -> IssueDrafts(byGroup - group)
        is IssueOutcome.NotSaved -> change(group) { it.copy(sending = false, note = IssueNote.NotSaved(outcome.why)) }
        is IssueOutcome.Refused -> change(group) { it.copy(sending = false, note = IssueNote.Refused(outcome.why)) }
        is IssueOutcome.Unknown -> change(group) { it.copy(sending = false, note = IssueNote.Unknown(outcome.why)) }
    }

    /** An issue that may already be saved, written again as one of its own, which may be saved a second time. */
    fun savedAsNew(group: String, newId: () -> String): IssueDrafts = change(group) {
        if (it.note is IssueNote.Unknown) it.copy(id = newId(), note = null) else it
    }

    private fun change(group: String, update: (IssueDraft) -> IssueDraft): IssueDrafts {
        val draft = byGroup[group] ?: return this
        val next = update(draft)
        return if (next == draft) this else IssueDrafts(byGroup + (group to next))
    }
}
