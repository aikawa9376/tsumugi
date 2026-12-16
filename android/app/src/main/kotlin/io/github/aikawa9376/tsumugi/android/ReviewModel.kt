package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.compositionLocalOf
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewHunk
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSectionKind
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSnapshot
import io.github.aikawa9376.tsumugi.core.ReviewTarget

internal fun orderedReviewSections(sections: List<ReviewSection>): List<ReviewSection> =
    sections.sortedBy {
        when (it.kind) {
            ReviewSectionKind.CORE -> 0
            ReviewSectionKind.SUPPORTING -> 1
            ReviewSectionKind.GLUE, ReviewSectionKind.TEST -> 2
        }
    }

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

internal data class ReviewSource(val session: SessionKey, val generation: String, val directory: String)

internal class ReviewActions(
    val count: suspend (ReviewSource) -> Result<UInt?>,
    val overview: suspend (ReviewSource) -> Result<ReviewSnapshot>,
    val patch: suspend (ReviewSource, ReviewTarget, String) -> Result<ReviewPatch>,
    val edit: (ReviewDraftLine, String) -> Unit,
    val apply: (ReviewSource, ReviewTarget, ReviewAction, ReviewDraftLine?, (ReplyOutcome) -> Unit) -> Unit,
)

internal val LocalReviewActions = compositionLocalOf<ReviewActions?> { null }
