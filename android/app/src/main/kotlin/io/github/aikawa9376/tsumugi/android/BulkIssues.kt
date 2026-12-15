package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.IssuePriority
import io.github.aikawa9376.tsumugi.core.issueCanHide
import io.github.aikawa9376.tsumugi.core.issueMoves

// What several issues at once need, apart from how the screen shows it. The window's own batch
// actions (crates/window/src/bulk_issues.rs) are the model for the rules and the wording.

/** A group by what the board names it by: its kind and key, which another kind may share. */
internal data class IssueGroupRef(val kind: GroupKind, val key: String)

internal fun IssueGroup.ref() = IssueGroupRef(kind, key)

/**
 * The issues checked in one group, by id, so a refresh or a new order never changes them. `active`
 * is selecting itself: it stays on until it is left, even with nothing checked.
 */
internal data class IssueSelection(
    val active: Boolean = false,
    val group: IssueGroupRef? = null,
    val ids: Set<String> = emptySet(),
) {
    val count: Int get() = ids.size

    fun start() = copy(active = true)

    /** Leaving selecting: nothing is kept. */
    fun cancelled() = IssueSelection()

    fun contains(group: IssueGroup, id: String): Boolean = this.group == group.ref() && id in ids

    /** `issue` checked or unchecked; one of another group starts a selection there. */
    fun toggle(group: IssueGroup, issue: IssueEntry): IssueSelection {
        if (this.group != group.ref()) return IssueSelection(true, group.ref(), setOf(issue.id))
        return copy(active = true, ids = if (issue.id in ids) ids - issue.id else ids + issue.id)
    }

    /** Every issue of the group already chosen; nothing before one is. */
    fun selectAll(groups: List<IssueGroup>): IssueSelection {
        val chosen = group?.let { ref -> groups.firstOrNull { it.ref() == ref } } ?: return this
        return copy(ids = chosen.issues.mapTo(linkedSetOf()) { it.id })
    }

    fun clearedChecks() = copy(ids = emptySet())

    /** What is still listed in `groups`: the group goes when it is not shown, the ids when their issue is not. */
    fun kept(groups: List<IssueGroup>): IssueSelection {
        val ref = group
        if (!active || ref == null) return this
        val chosen = groups.firstOrNull { it.ref() == ref } ?: return copy(group = null, ids = emptySet())
        val listed = chosen.issues.mapTo(hashSetOf()) { it.id }
        val left = ids.filterTo(linkedSetOf()) { it in listed }
        return if (left.size == ids.size) this else copy(ids = left)
    }

    /** The checked issues in the order of the list, once each. */
    fun issues(groups: List<IssueGroup>): List<IssueEntry> {
        val chosen = group?.let { ref -> groups.firstOrNull { it.ref() == ref } } ?: return emptyList()
        return chosen.issues.filter { it.id in ids }.distinctBy { it.id }
    }

    fun without(done: Set<String>): IssueSelection = if (done.isEmpty()) this else copy(ids = ids - done)

    fun toSaved(): List<String> {
        val flag = if (active) "1" else "0"
        val ref = group ?: return listOf(flag)
        return listOf(flag, ref.kind.name, ref.key) + ids.sorted()
    }

    companion object {
        fun fromSaved(saved: List<String>): IssueSelection {
            val active = when (saved.firstOrNull()) {
                "1" -> true
                "0" -> false
                else -> return IssueSelection()
            }
            if (saved.size < 3) return IssueSelection(active)
            val kind = runCatching { GroupKind.valueOf(saved[1]) }.getOrNull() ?: return IssueSelection(active)
            return IssueSelection(active, IssueGroupRef(kind, saved[2]), saved.drop(3).toSet())
        }
    }
}

/** What is copied of the selected issues, and how many of them had no number to copy. */
internal data class NumbersCopy(val text: String, val withoutNumber: Int)

/** The numbers as they are typed, `#206、#207`, once each in the order given. */
internal fun copyNumbers(issues: List<IssueEntry>): NumbersCopy {
    val numbered = issues.filter { it.number > 0uL }.distinctBy { it.number }
    return NumbersCopy(
        numbered.joinToString("、") { "#${it.number}" },
        issues.filter { it.number == 0uL }.distinctBy { it.id }.size,
    )
}

/** What the user sends a bot to have `issues` worked; an issue without a number is named by its title. */
internal fun askBotAboutText(issues: List<IssueEntry>): String {
    val names = issues.distinctBy { if (it.number > 0uL) "n${it.number}" else "i${it.id}" }
        .joinToString("、") { issueTag(it) ?: "「${it.title}」" }
    return "$names を進めてください。"
}

/** A bot to open for some issues: what its draft is given, and what is done once its Home Chat is open. */
internal class BotRequest(
    val group: IssueGroup,
    val text: String,
    /** Several issues are asked below what is written; one is asked of an empty draft only. */
    val several: Boolean = false,
    val opened: () -> Unit = {},
)

/** What the work host's own rules say about an issue in a state, by its word. */
internal class IssueRules(
    val canHide: (String) -> Boolean,
    val moves: (String) -> List<IssueMove>,
) {
    companion object {
        val native = IssueRules(::issueCanHide, ::issueMoves)
    }
}

internal sealed interface BulkAction {
    data object Hide : BulkAction
    data class Priority(val priority: IssuePriority) : BulkAction
    data object Done : BulkAction
    data object Close : BulkAction
}

internal fun BulkAction.title(): String = when (this) {
    BulkAction.Hide -> "Hide"
    is BulkAction.Priority -> "Change priority"
    BulkAction.Done -> "Mark done"
    BulkAction.Close -> "Close"
}

internal fun IssuePriority.word(): String = when (this) {
    IssuePriority.HIGH -> "high"
    IssuePriority.NORMAL -> "normal"
    IssuePriority.LOW -> "low"
}

/** What it does, said before it is confirmed. */
internal fun BulkAction.explanation(): String = when (this) {
    BulkAction.Hide -> "Takes the issues off the lists here and in the desktop window. They are not deleted."
    is BulkAction.Priority -> "Sets the priority of the issues to ${priority.word()}. What each issue waits for stays as it is."
    BulkAction.Done ->
        "Marks the issues as done: their work was finished. Issues waiting for them may proceed once " +
            "everything else they wait for has settled."
    BulkAction.Close ->
        "Closes the issues: they are given up. Issues waiting for them may proceed once " +
            "everything else they wait for has settled."
}

/** An issue as it was when chosen, to name it even when it has left the board. */
internal data class BulkTarget(val id: String, val number: ULong, val title: String) {
    val label: String get() = if (number > 0uL) "#$number" else "「$title」"
}

internal fun bulkTargets(issues: List<IssueEntry>): List<BulkTarget> =
    issues.map { BulkTarget(it.id, it.number, it.title) }

/** Why `issue` is left out of `action`, by the rules of the single-issue action; none when it is changed. */
internal fun bulkSkip(action: BulkAction, issue: IssueEntry?, rules: IssueRules): String? {
    if (issue == null) return "no longer on the list"
    return when (action) {
        BulkAction.Hide -> "cannot be hidden while ${issue.state}".takeUnless { rules.canHide(issue.state) }
        BulkAction.Done ->
            "cannot be marked done while ${issue.state}".takeUnless { IssueMove.DONE in rules.moves(issue.state) }
        BulkAction.Close ->
            "cannot be closed while ${issue.state}".takeUnless { IssueMove.CLOSE in rules.moves(issue.state) }
        is BulkAction.Priority -> null
    }
}

internal data class BulkRow(val target: BulkTarget, val skip: String?)

/** Each target with why it is skipped, read from the live board through `lookup`. */
internal fun bulkPlan(
    action: BulkAction,
    targets: List<BulkTarget>,
    lookup: (String) -> IssueEntry?,
    rules: IssueRules,
): List<BulkRow> = targets.map { BulkRow(it, bulkSkip(action, lookup(it.id), rules)) }

internal sealed interface BulkResult {
    data object Succeeded : BulkResult
    data class Failed(val why: String) : BulkResult
    data class Unknown(val why: String) : BulkResult
    data class Skipped(val why: String) : BulkResult
}

internal data class BulkReport(val target: BulkTarget, val result: BulkResult)

private const val ConnectionLost = "the connection was lost"
private const val NeedsChecking = "an earlier change could not be confirmed"

/**
 * Asks `action` of each target in turn, each at most once, re-reading the live issue just before.
 * Once the connection is lost, or an answer is, the rest are skipped. `send` is called off the main
 * thread and `connected` says whether the connection the run began on still stands.
 */
internal fun runBulk(
    action: BulkAction,
    targets: List<BulkTarget>,
    lookup: (String) -> IssueEntry?,
    rules: IssueRules,
    connected: () -> Boolean,
    send: (BulkAction, IssueEntry) -> IssueOutcome,
    progress: (Int) -> Unit = {},
): List<BulkReport> {
    var stopped: String? = null
    val reports = ArrayList<BulkReport>(targets.size)
    for ((index, target) in targets.withIndex()) {
        val issue = lookup(target.id)
        val skip = bulkSkip(action, issue, rules)
        val result = when {
            skip != null -> BulkResult.Skipped(skip)
            stopped != null -> BulkResult.Skipped(stopped)
            !connected() -> {
                stopped = ConnectionLost
                BulkResult.Skipped(ConnectionLost)
            }
            else -> when (val outcome = send(action, issue!!)) {
                IssueOutcome.Saved -> BulkResult.Succeeded
                is IssueOutcome.NotSaved ->
                    if (connected()) BulkResult.Failed("Not changed. ${outcome.why}") else {
                        stopped = ConnectionLost
                        BulkResult.Skipped(ConnectionLost)
                    }
                is IssueOutcome.Refused -> BulkResult.Failed("The work machine refused it. ${outcome.why}")
                is IssueOutcome.Unknown -> {
                    stopped = NeedsChecking
                    BulkResult.Unknown("It may have been changed, but the answer was lost. ${outcome.why}")
                }
            }
        }
        reports += BulkReport(target, result)
        progress(index + 1)
    }
    return reports
}

/** The issues that were definitely not changed: not those that succeeded, nor those that may have. */
internal fun List<BulkReport>.retryable(): List<BulkTarget> =
    filter { it.result is BulkResult.Failed }.map { it.target }

internal fun List<BulkReport>.succeeded(): Set<String> =
    filter { it.result == BulkResult.Succeeded }.mapTo(hashSetOf()) { it.target.id }

internal fun bulkSummary(reports: List<BulkReport>): String {
    val parts = listOf(
        reports.count { it.result == BulkResult.Succeeded } to "changed",
        reports.count { it.result is BulkResult.Failed } to "not changed",
        reports.count { it.result is BulkResult.Unknown } to "may have been changed",
        reports.count { it.result is BulkResult.Skipped } to "skipped",
    )
    return parts.filter { it.first > 0 }.joinToString(", ") { "${it.first} ${it.second}" }
}

internal fun bulkLine(report: BulkReport): String = "${report.target.label}: " + when (val result = report.result) {
    BulkResult.Succeeded -> "changed"
    is BulkResult.Failed -> result.why
    is BulkResult.Unknown -> result.why
    is BulkResult.Skipped -> "skipped, ${result.why}"
}
