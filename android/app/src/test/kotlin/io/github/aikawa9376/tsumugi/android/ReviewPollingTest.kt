package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ReviewPollingTest {
    @Test fun outsideGitStopsEvenWhileWorking() {
        assertFalse(ReviewRefresh.Stop.wakes(false, true))
        assertEquals(ReviewPoll(null, ReviewRefresh.Stop), reviewPoll(3u, Result.success(null), true))
    }

    @Test fun failureKeepsTheCountAndRetriesEvenAtRest() {
        for (working in listOf(true, false)) {
            assertEquals(ReviewPoll(3u, ReviewRefresh.Periodic), reviewPoll(3u, Result.failure(Exception()), working))
        }
    }

    @Test fun restingSessionsWaitForWorkAfterOneCount() {
        for (state in listOf("idle", "done", "failed", "exited", "sleeping")) {
            assertEquals(ReviewPoll(0u, ReviewRefresh.OnWork), reviewPoll(null, Result.success(0u), reviewActive(state, false)))
        }
    }

    @Test fun workIncludingBackgroundWorkRefreshesEveryEightSeconds() {
        assertEquals(8_000L, ReviewRefresh.Periodic.delayMs)
        for (state in listOf("starting", "working", "background", "awaiting", "waiting")) {
            assertEquals(ReviewPoll(2u, ReviewRefresh.Periodic), reviewPoll(null, Result.success(2u), reviewActive(state, false)))
        }
        assertTrue(reviewActive("idle", true))
    }

    @Test fun startingAndFinishingWorkEachWakeTheCount() {
        val idle = reviewPoll(null, Result.success(1u), false)
        assertFalse(idle.refresh.wakes(false, false))
        assertTrue(idle.refresh.wakes(false, true))
        val working = reviewPoll(idle.count, Result.success(2u), true)
        assertTrue(working.refresh.wakes(true, false))
        assertEquals(ReviewPoll(3u, ReviewRefresh.OnWork), reviewPoll(working.count, Result.success(3u), false))
    }
}
