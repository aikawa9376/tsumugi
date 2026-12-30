package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ReviewComparison
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReviewRangeTest {
    @Test
    fun a_work_host_that_says_nothing_shows_nothing() {
        val bar = reviewRangeBar(ReviewComparison.Unknown, rangeChoosable = false, uncommittedOnly = false)
        assertNull(bar.label)
        assertFalse(bar.toggle)
        assertTrue(bar.hidden)
    }

    @Test
    fun the_worktree_is_named_by_what_it_is_compared_with() {
        val bar = reviewRangeBar(ReviewComparison.Base("main"), rangeChoosable = true, uncommittedOnly = false)
        assertEquals("vs main", bar.label)
        assertTrue(bar.toggle)
        assertFalse(bar.uncommittedOnly)
    }

    @Test
    fun the_uncommitted_changes_alone_are_named_and_stay_chosen() {
        val bar = reviewRangeBar(ReviewComparison.Uncommitted, rangeChoosable = true, uncommittedOnly = true)
        assertEquals("Uncommitted", bar.label)
        assertTrue(bar.toggle)
        assertTrue(bar.uncommittedOnly)
    }

    @Test
    fun a_worktree_with_no_base_names_its_uncommitted_changes_and_offers_no_choice() {
        val bar = reviewRangeBar(ReviewComparison.Uncommitted, rangeChoosable = false, uncommittedOnly = false)
        assertEquals("Uncommitted", bar.label)
        assertFalse(bar.toggle)
        assertFalse(bar.hidden)
    }

    @Test
    fun a_choice_is_not_shown_chosen_where_it_is_not_offered() {
        val bar = reviewRangeBar(ReviewComparison.Uncommitted, rangeChoosable = false, uncommittedOnly = true)
        assertFalse(bar.uncommittedOnly)
    }
}
