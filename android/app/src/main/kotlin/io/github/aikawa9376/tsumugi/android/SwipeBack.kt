package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.unit.Velocity

/**
 * How far a drag to the right has gone past the edge of the first page, which
 * counts as a swipe back once it is let go past [threshold].
 */
internal class SwipeBack(private val threshold: Float) {
    private var pulled = 0f

    /** Adds the part of a drag that the page and the pager left over; to the right is positive. */
    fun pull(dx: Float) {
        pulled = (pulled + dx).coerceAtLeast(0f)
    }

    /** Ends the drag; whether it went far enough to go back. */
    fun release(): Boolean = (pulled >= threshold).also { pulled = 0f }
}

/**
 * Takes what the pager cannot scroll to the right of its first page, so a
 * content that scrolls sideways, such as a code block, and the pager take the
 * drag before it is a swipe back.
 */
internal fun swipeBackConnection(swipe: SwipeBack, canBack: () -> Boolean, onBack: () -> Unit): NestedScrollConnection =
    object : NestedScrollConnection {
        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
            if (source == NestedScrollSource.UserInput && canBack()) swipe.pull(available.x)
            return Offset.Zero
        }

        override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
            if (swipe.release()) onBack()
            return Velocity.Zero
        }
    }
