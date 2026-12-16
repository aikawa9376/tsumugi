package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueLink
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.PredecessorChanges
import io.github.aikawa9376.tsumugi.core.PredecessorDraft
import io.github.aikawa9376.tsumugi.core.predecessorDraft
import io.github.aikawa9376.tsumugi.core.predecessorDraftAdd
import io.github.aikawa9376.tsumugi.core.predecessorDraftChanges
import io.github.aikawa9376.tsumugi.core.predecessorDraftClear
import io.github.aikawa9376.tsumugi.core.predecessorDraftRemove
import io.github.aikawa9376.tsumugi.core.predecessorDraftRevert

/** How many candidates the picker lists before it asks the person to search. */
internal const val CANDIDATES_SHOWN = 20

/** Which way along the follows a tree is walked. */
internal enum class Side { Before, After }

/** What the core says about a draft of the issues an issue follows; Kotlin only holds and shows it. */
internal class PredecessorRules(
    val draft: (List<String>) -> PredecessorDraft,
    val add: (PredecessorDraft, String) -> PredecessorDraft,
    val remove: (PredecessorDraft, String) -> PredecessorDraft,
    val clear: (PredecessorDraft) -> PredecessorDraft,
    val revert: (PredecessorDraft) -> PredecessorDraft,
    val changes: (PredecessorDraft) -> PredecessorChanges,
) {
    companion object {
        val native = PredecessorRules(
            ::predecessorDraft, ::predecessorDraftAdd, ::predecessorDraftRemove,
            ::predecessorDraftClear, ::predecessorDraftRevert, ::predecessorDraftChanges,
        )
    }
}

/** Why a save of the predecessors left the draft as it was. */
internal sealed interface PredecessorNote {
    val why: String

    /** The save was never sent, such as to a work machine too old to take it. */
    data class NotSaved(override val why: String) : PredecessorNote

    /** The work machine refused it, saving nothing; `changedElsewhere` when the list it follows was changed meanwhile. */
    data class Refused(override val why: String, val changedElsewhere: Boolean) : PredecessorNote

    /** The answer did not come back: it may have been saved. */
    data class Unknown(override val why: String) : PredecessorNote
}

/** The words the work host uses when the list was changed after the draft began. */
private const val CHANGED_ELSEWHERE = "changed elsewhere"

/** The edit of the issues one issue directly follows: the draft, and where the person is in it. */
internal data class PredecessorEdit(
    val draft: PredecessorDraft,
    /** Reading what saving would change, before it is asked. */
    val confirming: Boolean = false,
    val saving: Boolean = false,
    val note: PredecessorNote? = null,
) {
    /** The ids differ from the ones the draft began with: it was changed elsewhere, or by a save whose answer was lost. */
    fun stale(issue: IssueEntry): Boolean =
        issue.predecessors.map { it.id }.toSet() != draft.original.toSet() ||
            (note as? PredecessorNote.Refused)?.changedElsewhere == true

    fun changes(rules: PredecessorRules): PredecessorChanges = rules.changes(draft)

    fun canSave(issue: IssueEntry, connected: Boolean, rules: PredecessorRules): Boolean =
        connected && !saving && !stale(issue) && changes(rules).changed

    fun added(id: String, rules: PredecessorRules): PredecessorEdit = edited { rules.add(it, id) }

    fun removed(id: String, rules: PredecessorRules): PredecessorEdit = edited { rules.remove(it, id) }

    /** Follow none: saving frees the issue. Not [reverted], which gives the edits up. */
    fun cleared(rules: PredecessorRules): PredecessorEdit = edited { rules.clear(it) }

    fun reverted(rules: PredecessorRules): PredecessorEdit = if (saving) this else copy(draft = rules.revert(draft), note = null)

    /** Begin again from what the issue follows now, dropping the edits and what was said of the last save. */
    fun reloaded(issue: IssueEntry, rules: PredecessorRules): PredecessorEdit =
        if (saving) this else begin(issue, rules)

    /** The step that lists what saving does; only when it does something. */
    fun reviewed(rules: PredecessorRules): PredecessorEdit =
        if (!saving && changes(rules).changed) copy(confirming = true) else this

    fun back(): PredecessorEdit = if (saving) this else copy(confirming = false)

    fun sending(): PredecessorEdit = copy(saving = true, note = null)

    /** The edit once the work host answered; none when it saved the list, which ends the edit. */
    fun settled(outcome: IssueOutcome): PredecessorEdit? {
        val note = when (outcome) {
            IssueOutcome.Saved -> return null
            is IssueOutcome.NotSaved -> PredecessorNote.NotSaved(outcome.why)
            is IssueOutcome.Refused ->
                PredecessorNote.Refused(outcome.why, outcome.why.contains(CHANGED_ELSEWHERE))
            is IssueOutcome.Unknown -> PredecessorNote.Unknown(outcome.why)
        }
        // Nothing is known to be saved, so the draft stays for another try.
        return copy(saving = false, confirming = false, note = note)
    }

    private fun edited(change: (PredecessorDraft) -> PredecessorDraft): PredecessorEdit =
        if (saving) this else copy(draft = change(draft), confirming = false)

    companion object {
        fun begin(issue: IssueEntry, rules: PredecessorRules): PredecessorEdit =
            PredecessorEdit(rules.draft(issue.predecessors.map { it.id }))
    }
}

/** What the person is told of a save that did not end the edit. */
internal fun predecessorNote(note: PredecessorNote): String = when (note) {
    is PredecessorNote.NotSaved -> "Not saved. ${note.why}"
    is PredecessorNote.Refused -> "The work machine refused it. ${note.why}"
    is PredecessorNote.Unknown ->
        "The save is not confirmed: it may or may not have been saved, and nothing says which. ${note.why}"
}

/** The lines the confirmation lists, in the words of the window; `name` says an issue by its id. */
internal fun predecessorSummary(changes: PredecessorChanges, name: (String) -> String): List<String> =
    listOfNotNull("It will follow no issue.".takeIf { changes.cleared }) +
        changes.added.map { "Follow ${name(it)}" } +
        changes.removed.map { "Stop following ${name(it)}" }

/** An issue as a line names it: its number and title. */
internal fun issueName(number: ULong, title: String): String = if (number > 0uL) "#$number $title" else title

internal fun IssueLink.named(): String = issueName(number, title)

/** The candidates the picker lists: those the draft does not already hold, the first `limit` of them, and how many more there are. */
internal class Offered(val shown: List<IssueLink>, val more: Int)

internal fun offered(found: List<IssueLink>, chosen: List<String>, limit: Int = CANDIDATES_SHOWN): Offered {
    val rest = found.filter { it.id !in chosen }
    return Offered(rest.take(limit), (rest.size - limit).coerceAtLeast(0))
}

/**
 * What a link's badge says and its tone. The core words and tones the issue's own entry, so a link to an issue the
 * board lists takes them from there; one it does not list is shown by its standing, as nothing in particular.
 */
internal fun linkBadge(link: IssueLink, lookup: (String) -> IssueEntry?): Pair<String, StatusTone> =
    lookup(link.id)?.let { it.label to it.tone.toStatusTone() } ?: (link.standing to StatusTone.Idle)

/** One line of the tree: the issue an edge leads to, and whether it opens further. */
internal data class DependencyRow(
    val link: IssueLink,
    /** How many issues hang from it on the same side. */
    val more: Int,
    /** It is already above it on the path walked, so the row is shown but not opened again. */
    val repeated: Boolean,
) {
    val expandable: Boolean get() = more > 0 && !repeated
}

private fun IssueEntry.on(side: Side): List<IssueLink> = if (side == Side.Before) predecessors else successors

/** The issues on `side` of `of`, one level, each with what hangs from it. `path` holds the ids from the issue the tree began at down to `of`. */
internal fun dependencyRows(
    lookup: (String) -> IssueEntry?,
    of: IssueEntry,
    side: Side,
    path: List<String>,
): List<DependencyRow> = of.on(side).map { link ->
    DependencyRow(link, lookup(link.id)?.on(side)?.size ?: 0, repeated = link.id in path)
}

/** How many issues sit on `side` of `of`, one level. */
internal fun dependencyCount(of: IssueEntry, side: Side): Int = of.on(side).size

/** The words a row says of whether its edge still holds the issue back. */
internal fun blockingLabel(side: Side): String = when (side) {
    Side.Before -> "holds it back"
    Side.After -> "held back by it"
}
