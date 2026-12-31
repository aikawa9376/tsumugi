package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.SessionAutoNudge
import org.junit.Assert.assertEquals
import org.junit.Test

class AutoNudgeTest {
    @Test
    fun the_limit_is_shown_only_while_enabled() {
        assertEquals("Auto-nudge", autoNudgeLabel(null))
        assertEquals("Auto-nudge · 1/3", autoNudgeLabel(SessionAutoNudge(1u, 3u)))
    }
}
