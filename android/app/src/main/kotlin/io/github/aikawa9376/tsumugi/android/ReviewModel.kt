package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.compositionLocalOf
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewConfirmOutcome
import io.github.aikawa9376.tsumugi.core.ReviewHistoryOutcome
import io.github.aikawa9376.tsumugi.core.ReviewHunk
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewMoveOutcome
import io.github.aikawa9376.tsumugi.core.ReviewNavigation
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewResumeOutcome
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSectionKind
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSinceOutcome
import io.github.aikawa9376.tsumugi.core.ReviewSnapshot
import io.github.aikawa9376.tsumugi.core.ReviewTarget

internal fun orderedReviewSections(sections: List<ReviewSection>): List<ReviewSection> =
    orderedGuideSections(sections).map { it.section }

internal fun ReviewSection.initiallyOpen(): Boolean =
    kind == ReviewSectionKind.CORE || kind == ReviewSectionKind.SUPPORTING

internal fun ReviewItem.shownHunks(patch: List<ReviewHunk>): List<ReviewHunk> {
    val selected = hunks ?: return patch
    val byNumber = patch.associateBy { it.number }
    return selected.mapNotNull(byNumber::get)
}

data class ReviewDraftLine(
    val machine: String,
    val target: ReviewTarget,
    val path: String,
    val side: ReviewSide,
    val number: UInt,
    val quoted: String,
)

data class ReviewDrafts(
    private val text: Map<ReviewDraftLine, String> = emptyMap(),
    val externalRevision: Long = 0L,
) {
    operator fun get(line: ReviewDraftLine): String = text[line].orEmpty()

    fun edited(line: ReviewDraftLine, words: String): ReviewDrafts =
        ReviewDrafts(if (words.isEmpty()) text - line else text + (line to words), externalRevision)

    fun saved(line: ReviewDraftLine, words: String): ReviewDrafts =
        if (text[line] == words) ReviewDrafts(text - line, externalRevision + 1) else this
}

/** What a review reads: the session, and which range of its change the user chose to read. */
internal data class ReviewSource(
    val session: SessionKey,
    val generation: String,
    val directory: String,
    val uncommittedOnly: Boolean = false,
)

/**
 * What the Review tab reads: `live` as the machine tells it now, and the source `kept` from before while the
 * connection is lost, so that a short break neither takes the tab away nor turns to another.
 */
internal fun shownReviewSource(live: ReviewSource?, kept: ReviewSource?, answered: Boolean): ReviewSource? =
    live ?: kept.takeIf { !answered }

internal class ReviewActions(
    val count: suspend (ReviewSource) -> Result<UInt?>,
    val overview: suspend (ReviewSource) -> Result<ReviewSnapshot>,
    val patch: suspend (ReviewSource, ReviewTarget, String) -> Result<ReviewPatch>,
    /** Where the shared guide was left. Reads only. */
    val resume: suspend (ReviewSource) -> Result<ReviewResumeOutcome>,
    /** The user's own navigation: the one call that moves the shared position. It blocks while it asks. */
    val moveTo: suspend (ReviewSource, ReviewTarget, ReviewNavigation) -> Result<ReviewMoveOutcome>,
    val since: suspend (ReviewSource) -> Result<ReviewSinceOutcome>,
    /** "Reviewed up to here", with the token of the list shown. */
    val confirm: suspend (ReviewSource, ReviewTarget, String) -> Result<ReviewConfirmOutcome>,
    val history: suspend (ReviewSource) -> Result<ReviewHistoryOutcome>,
    /** Remembers which range the session's review reads; the pane reloads from the source that follows. */
    val chooseRange: (SessionKey, Boolean) -> Unit,
    val edit: (ReviewDraftLine, String) -> Unit,
    val apply: (ReviewSource, ReviewTarget, ReviewAction, ReviewDraftLine?, (ReplyOutcome) -> Unit) -> Unit,
)

internal val LocalReviewActions = compositionLocalOf<ReviewActions?> { null }
