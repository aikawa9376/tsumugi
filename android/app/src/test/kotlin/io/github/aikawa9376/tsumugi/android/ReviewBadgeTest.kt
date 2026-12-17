package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class ReviewBadgeTest {
    @Test
    fun the_review_badge_hides_nothing_and_caps_at_ninety_nine() {
        val cases = listOf(
            null to null,
            0u to null,
            1u to "1",
            42u to "42",
            99u to "99",
            100u to "99+",
            1234u to "99+",
        )
        for ((files, badge) in cases) assertEquals("$files", badge, reviewBadge(files))
    }
}
