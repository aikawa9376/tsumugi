package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ReviewComparison

/** What the top of the review pane shows of the range; the core's verdicts only worded. */
internal data class ReviewRangeBar(
    /** What the change is compared with; none when the work host does not say. */
    val label: String?,
    /** Whether to offer the choice between the worktree and its uncommitted changes. */
    val toggle: Boolean,
    /** Whether the uncommitted changes alone are read. */
    val uncommittedOnly: Boolean,
) {
    /** Nothing to show: the work host says no comparison and offers no choice. */
    val hidden: Boolean get() = label == null && !toggle
}

internal fun reviewRangeBar(
    comparison: ReviewComparison,
    rangeChoosable: Boolean,
    uncommittedOnly: Boolean,
): ReviewRangeBar = ReviewRangeBar(
    label = when (comparison) {
        ReviewComparison.Unknown -> null
        ReviewComparison.Uncommitted -> "Uncommitted"
        is ReviewComparison.Base -> "vs ${comparison.name}"
    },
    toggle = rangeChoosable,
    uncommittedOnly = rangeChoosable && uncommittedOnly,
)
