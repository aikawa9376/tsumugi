package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ReviewCommentHistory
import io.github.aikawa9376.tsumugi.core.ReviewConfirmOutcome
import io.github.aikawa9376.tsumugi.core.ReviewGoneReason
import io.github.aikawa9376.tsumugi.core.ReviewGuideMention
import io.github.aikawa9376.tsumugi.core.ReviewHistoryOutcome
import io.github.aikawa9376.tsumugi.core.ReviewMoveOutcome
import io.github.aikawa9376.tsumugi.core.ReviewNavigation
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewPlace
import io.github.aikawa9376.tsumugi.core.ReviewResumeOutcome
import io.github.aikawa9376.tsumugi.core.ReviewResumeState
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSectionKind
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSinceChange
import io.github.aikawa9376.tsumugi.core.ReviewSinceFile
import io.github.aikawa9376.tsumugi.core.ReviewSinceOutcome
import io.github.aikawa9376.tsumugi.core.ReviewSinceView
import io.github.aikawa9376.tsumugi.core.ReviewSpot

// What the review screen draws of resuming a guided review. The core tells the position's state, the
// files the guide leaves out and the comments worth showing; this file only maps those answers to what
// the screen shows and offers, and never derives a verdict of its own.

/**
 * A section of the guide with the index the core knows it by. The screen shows sections in another order
 * than the guide has them, and a navigation names the guide's own.
 */
internal data class GuideSection(val index: Int, val section: ReviewSection)

internal fun orderedGuideSections(sections: List<ReviewSection>): List<GuideSection> =
    sections.mapIndexed(::GuideSection).sortedBy {
        when (it.section.kind) {
            ReviewSectionKind.CORE -> 0
            ReviewSectionKind.SUPPORTING -> 1
            ReviewSectionKind.GLUE, ReviewSectionKind.TEST -> 2
        }
    }

/** The place in the shown order of the section the guide knows as `index`. */
internal fun List<GuideSection>.shownAt(index: Int): Int = indexOfFirst { it.index == index }

internal fun sectionNavigation(section: GuideSection) = ReviewNavigation(section.index.toUInt(), null, null)

internal fun itemNavigation(section: GuideSection, item: Int) =
    ReviewNavigation(section.index.toUInt(), item.toUInt(), null)

/** The file a navigation lands on in the shown guide, by its path or its item. */
internal fun List<GuideSection>.focusPath(to: ReviewNavigation): String? =
    to.path ?: to.item?.let { item ->
        firstOrNull { it.index == to.section.toInt() }?.section?.items?.getOrNull(item.toInt())?.path
    }

/** The sections the user folded or unfolded against how they start, after the one at `index` was toggled. */
internal fun List<Int>.toggled(index: Int): List<Int> = if (index in this) this - index else this + index

/** Where a place the core reports is, as a navigation. */
internal fun ReviewPlace.navigation() = ReviewNavigation(section, item, path)

internal fun ReviewPlace.label(): String = path?.let { "$title · $it" } ?: title

/** Whether the user is at `place` already, by what they last went to on this screen. */
internal fun ReviewPlace.isWhere(here: ReviewNavigation?): Boolean =
    here != null && here.section == section && (here.path == path || here.item != null && here.item == item)

/** Where a file the guide names to be reviewed again is found in the guide shown. */
internal sealed interface FileSpot {
    data class InGuide(val navigation: ReviewNavigation) : FileSpot

    /** The guide shown does not name it; it is read from the list of all files. */
    data class OnlyListed(val path: String) : FileSpot
}

internal fun fileSpot(sections: List<GuideSection>, path: String): FileSpot {
    for (guide in sections) {
        val item = guide.section.items.indexOfFirst { it.path == path }
        if (item >= 0) return FileSpot.InGuide(itemNavigation(guide, item))
    }
    return FileSpot.OnlyListed(path)
}

internal data class GoneFile(val path: String, val missing: Boolean)

internal data class GoneSection(val title: String, val files: List<GoneFile>)

internal sealed interface ResumeStrip {
    /** The shared position, which the user may continue from. `canJump` is false for a section the shown guide lacks. */
    data class Continue(val place: ReviewPlace, val canJump: Boolean) : ResumeStrip

    /** Another device moved first and this one's move was not kept. */
    data class Elsewhere(val place: ReviewPlace, val canJump: Boolean) : ResumeStrip

    data class Gone(val why: String, val previous: String, val sections: List<GoneSection>) : ResumeStrip
}

internal fun goneReason(reason: ReviewGoneReason): String = when (reason) {
    ReviewGoneReason.GUIDE_REPLACED -> "The guide was regenerated"
    ReviewGoneReason.GUIDE_DELETED -> "The guide was deleted"
    ReviewGoneReason.FILE_REMOVED -> "The open file is no longer in the diff"
}

/**
 * What the screen knows of resuming a review, built only from the core's answers. Nothing here is written:
 * a move is sent only by the user's own tap, and an old work host leaves `supported` false and the screen
 * as it was.
 */
internal data class ResumeUi(
    /** False once the work host said it keeps no positions; nothing is shown or asked then. */
    val supported: Boolean = true,
    /** Whether the position was read, which a move is based on. */
    val known: Boolean = false,
    val position: ReviewResumeState = ReviewResumeState.Unread,
    /** Where another device is, when it refused this one's move. */
    val elsewhere: ReviewPlace? = null,
    val notice: String? = null,
    val since: ReviewSinceView? = null,
    val sinceFailure: String? = null,
    val history: List<ReviewCommentHistory>? = null,
    val historyFailure: String? = null,
) {
    /** Whether the user's tap may be sent as a move. */
    val canMove: Boolean get() = supported && known

    fun read(outcome: ReviewResumeOutcome): ResumeUi = when (outcome) {
        is ReviewResumeOutcome.Read -> copy(
            known = true,
            position = outcome.state,
            elsewhere = elsewhere?.takeIf { (outcome.state as? ReviewResumeState.Continue)?.place == it },
        )
        ReviewResumeOutcome.Unsupported -> unsupported()
        is ReviewResumeOutcome.Failed -> this
    }

    fun moved(outcome: ReviewMoveOutcome): ResumeUi = when (outcome) {
        is ReviewMoveOutcome.Moved -> copy(known = true, position = outcome.state, elsewhere = null, notice = null)
        is ReviewMoveOutcome.Refused -> copy(
            known = true,
            position = outcome.state,
            elsewhere = (outcome.state as? ReviewResumeState.Continue)?.place,
            notice = null,
        )
        ReviewMoveOutcome.Skipped, ReviewMoveOutcome.Queued -> this
        ReviewMoveOutcome.Unsupported -> unsupported()
        is ReviewMoveOutcome.Failed -> copy(notice = outcome.why)
        is ReviewMoveOutcome.Lost -> copy(known = false, elsewhere = null, notice = outcome.why)
    }

    /** The user took the offer to continue at the other device's position. */
    fun adopted(): ResumeUi = copy(elsewhere = null, notice = null)

    fun sinceRead(outcome: ReviewSinceOutcome): ResumeUi = when (outcome) {
        is ReviewSinceOutcome.Read -> copy(since = outcome.since, sinceFailure = null)
        ReviewSinceOutcome.Unsupported -> unsupported()
        is ReviewSinceOutcome.Failed -> copy(sinceFailure = outcome.why)
    }

    fun confirmed(outcome: ReviewConfirmOutcome): ResumeUi = when (outcome) {
        is ReviewConfirmOutcome.Confirmed -> copy(since = outcome.since, sinceFailure = null, notice = null)
        is ReviewConfirmOutcome.Refused -> copy(
            since = outcome.since,
            sinceFailure = null,
            notice = "Changes arrived during review. Check the latest list and confirm again.",
        )
        ReviewConfirmOutcome.Unsupported -> unsupported()
        is ReviewConfirmOutcome.Failed -> copy(notice = outcome.why)
        is ReviewConfirmOutcome.Lost -> copy(notice = outcome.why)
    }

    fun historyRead(outcome: ReviewHistoryOutcome): ResumeUi = when (outcome) {
        is ReviewHistoryOutcome.Read -> copy(history = outcome.comments, historyFailure = null)
        ReviewHistoryOutcome.Unsupported -> unsupported()
        is ReviewHistoryOutcome.Failed -> copy(historyFailure = outcome.why)
    }

    private fun unsupported() = ResumeUi(supported = false)

    /**
     * What stands above the guide: the offer to continue, the position another device holds, or why the
     * position no longer stands. None where nothing is to offer.
     */
    fun strip(sections: List<GuideSection>, here: ReviewNavigation?): ResumeStrip? {
        if (!supported) return null
        fun jumpable(place: ReviewPlace) = sections.shownAt(place.section.toInt()) >= 0
        elsewhere?.let { return ResumeStrip.Elsewhere(it, jumpable(it)) }
        return when (val state = position) {
            ReviewResumeState.Unread -> null
            is ReviewResumeState.Continue ->
                if (state.place.isWhere(here)) null else ResumeStrip.Continue(state.place, jumpable(state.place))
            is ReviewResumeState.Gone -> ResumeStrip.Gone(
                goneReason(state.reason),
                state.previous.label(),
                state.reReview.map { section ->
                    GoneSection(section.title, section.paths.map { GoneFile(it, it in state.missing) })
                },
            )
        }
    }
}

// ------------------------------------------------------------------ changes since

internal enum class SinceGroup(val change: ReviewSinceChange, val label: String) {
    ADDED(ReviewSinceChange.ADDED, "Added"),
    CHANGED(ReviewSinceChange.CHANGED, "Changed"),
    REMOVED(ReviewSinceChange.REMOVED, "Removed"),
}

internal data class SinceList(val group: SinceGroup, val files: List<ReviewSinceFile>)

/** The listed files by what happened to them, in the host's order within each, leaving out a group with none. */
internal fun sinceLists(view: ReviewSinceView): List<SinceList> =
    SinceGroup.entries.mapNotNull { group ->
        view.files.filter { it.change == group.change }.takeIf { it.isNotEmpty() }?.let { SinceList(group, it) }
    }

/** What a listed file is marked with, besides its kind of change. */
internal fun sinceBadges(file: ReviewSinceFile): List<String> = buildList {
    if (file.mention == ReviewGuideMention.LEFT_OUT) add("Outside the guide")
    if (file.historyExpired) add("History expired")
}

internal fun sinceHeadline(view: ReviewSinceView): String = when {
    view.confirmedAtMs == null -> "No review checkpoint yet"
    view.files.isEmpty() -> "No changes since the last review"
    else -> buildList {
        if (view.added > 0u) add("Added ${view.added}")
        if (view.changed > 0u) add("Changed ${view.changed}")
        if (view.removed > 0u) add("Removed ${view.removed}")
        if (view.leftOut > 0u) add("Outside the guide ${view.leftOut}")
    }.joinToString(" · ")
}

internal fun sinceUnchanged(view: ReviewSinceView): String? =
    if (view.unchanged > 0u) "${view.unchanged} files unchanged since confirmation" else null

// ------------------------------------------------------------------ comment history

/** The comments to list: those worth showing, or every one when the user asks. */
internal fun shownHistory(comments: List<ReviewCommentHistory>, all: Boolean): List<ReviewCommentHistory> =
    if (all) comments else comments.filter { it.notable }

internal fun historyPlace(comment: ReviewCommentHistory): String {
    val side = if (comment.side == ReviewSide.OLD) "old" else "new"
    val lines = if (comment.start == comment.end) "${comment.start}" else "${comment.start}-${comment.end}"
    return "${comment.path}:$lines ($side)"
}

internal fun historyBadges(comment: ReviewCommentHistory): List<String> = buildList {
    if (comment.outdated) add("Outdated")
    if (comment.edited) add("Edited")
    if (comment.resolved) add("Resolved")
}

/** What the lines of a comment's spot read like now, in words, with the lines to draw. */
internal data class SpotNote(val words: String, val lines: ReviewPatch?)

internal fun spotNote(spot: ReviewSpot): SpotNote = when (spot) {
    is ReviewSpot.Same -> SpotNote("The lines are unchanged.", spot.lines)
    is ReviewSpot.Edited -> SpotNote("The content at these line numbers has changed.", spot.lines)
    is ReviewSpot.Moved -> SpotNote("The quoted lines moved. The comment stays here and remains outdated.", spot.lines)
    ReviewSpot.Gone -> SpotNote("These lines were removed.", null)
}
