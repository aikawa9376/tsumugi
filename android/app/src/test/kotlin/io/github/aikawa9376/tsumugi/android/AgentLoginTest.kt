package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import io.github.aikawa9376.tsumugi.core.AgentLoginProgress
import io.github.aikawa9376.tsumugi.core.Standing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentLoginTest {
    private val attempt = LoginAttempt("office", "host-generation", "profile", "Work", "attempt-key")

    @Test
    fun losingTheGatewayReleasesAnInFlightStartOrSubmissionForPolling() {
        for (step in listOf(AgentLoginProgress.Preparing, AgentLoginProgress.PasteCode("https://example.org"))) {
            val sending = attempt.copy(progress = step, inFlight = true)
            val live = Screen(machine = attempt.machine, standing = Standing.Live, generation = "first",
                loginAttempts = mapOf(attempt.machine to sending))
            val offline = live.withStanding(Standing.Connecting, null)
            assertEquals(null, offline.generation)
            val back = offline.copy(generation = "second").withStanding(Standing.Live, null)
            assertEquals(attempt, back.loginAttempt)
        }
    }

    @Test
    fun aNewSignInUsesTheWorkHostGenerationAcrossDisplayRevisions() {
        val profile = AgentLoginProfile("profile", "Work", "claude", true)
        val live = Screen(
            machine = "office", standing = Standing.Live, agentLoginProfiles = listOf(profile),
            generation = "opaque-display-generation", workGeneration = "host-generation",
        )
        val started = checkNotNull(live.newAgentLoginAttempt(profile))
        val resumed = live.copy(generation = "next-display-generation")
        assertTrue(started.uses(live.machine, live.workGeneration))
        assertTrue(started.uses(resumed.machine, resumed.workGeneration))
        assertFalse(started.uses(live.machine, live.generation))
        assertFalse(started.uses(live.machine, "restarted-host"))
    }

    @Test
    fun aCompletedSignInClearsTheChallengeAndStopsPolling() {
        val ready = attempt.copy(progress = AgentLoginProgress.PasteCode("https://claude.ai/oauth/authorize"))
        val completed = ready.receive(ready, AgentLoginProgress.Succeeded)
        assertTrue(ready.progress.pending())
        assertEquals(AgentLoginProgress.Succeeded, completed.progress)
        assertFalse(completed.progress.pending())
    }

    @Test
    fun aSignInForAPreviousMachineOrAttemptCannotUpdateTheCurrentDialog() {
        val before = attempt.copy(progress = AgentLoginProgress.Verifying)
        for (current in listOf(before.copy(machine = "home"), before.copy(key = "new-attempt"))) {
            assertEquals(current, current.receive(before, AgentLoginProgress.Succeeded))
        }
        assertEquals(before, before.receive(attempt, AgentLoginProgress.Preparing))
    }

    @Test
    fun theSameAttemptCanBeCheckedAfterTheAppReturnsFromTheBrowser() {
        val challenge = AgentLoginProgress.DeviceCode("https://auth.openai.com/codex/device", "FAKE-1234")
        val backgrounded = attempt.copy(progress = challenge, inFlight = true).pause()
        assertEquals(AgentLoginProgress.Preparing, backgrounded.progress)
        assertFalse(backgrounded.inFlight)
        assertEquals(attempt.key, backgrounded.key)
        assertTrue(backgrounded.uses("office", "host-generation"))
        assertFalse(backgrounded.uses("office", "new-generation"))
        assertFalse(backgrounded.uses("home", "host-generation"))
        assertEquals(challenge, backgrounded.receive(backgrounded, challenge).progress)
    }
}
