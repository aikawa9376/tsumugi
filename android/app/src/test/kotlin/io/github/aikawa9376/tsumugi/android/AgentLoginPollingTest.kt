package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AgentLoginPollingTest {
    private val signedIn = AgentLoginProfile("work", "Work", "claude", false)
    private val idle = AgentLoginPolling(dialog = false, settings = false, profiles = listOf(signedIn))

    @Test
    fun eachConnectionOrForegroundStartChecksOnceWhenEveryoneIsSignedIn() {
        assertEquals(0L, idle.delayAfter(null))
        assertNull(idle.delayAfter(idle))
        assertNull(idle.copy(profiles = emptyList()).delayAfter(idle))
    }

    @Test
    fun openingEitherScreenChecksImmediatelyThenEveryMinuteUntilClosed() {
        val settings = idle.copy(settings = true)
        val dialog = settings.copy(dialog = true)
        assertEquals(0L, settings.delayAfter(idle))
        assertEquals(0L, dialog.delayAfter(settings))
        assertEquals(60_000L, dialog.delayAfter(dialog))
        assertEquals(60_000L, settings.delayAfter(dialog))
        assertNull(idle.delayAfter(settings))
    }

    @Test
    fun missingOrSignedOutProfilesRetryEveryMinuteUntilSignedIn() {
        val missing = idle.copy(profiles = null)
        val mixed = idle.copy(profiles = listOf(signedIn, signedIn.copy(id = "other", loggedOut = true)))
        assertEquals(60_000L, missing.delayAfter(idle))
        assertEquals(60_000L, mixed.delayAfter(missing))
        assertNull(idle.delayAfter(mixed))
    }

    @Test
    fun anUnansweredCheckIsTriedAgainInAMinuteWithTheLastKnownProfiles() {
        assertEquals(60_000L, idle.delayAfter(idle, answered = false))
        assertNull(idle.delayAfter(idle, answered = true))
    }
}
