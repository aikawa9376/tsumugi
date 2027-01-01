package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.CatchUpGroup
import io.github.aikawa9376.tsumugi.core.CatchUpQuestion
import io.github.aikawa9376.tsumugi.core.HeldStartEntry
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.QuestionOption
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HeldStartsTest {
    private val question = PendingQuestion(
        header = "Usage", text = "“Fix the login” is held.",
        options = listOf("Start it from Work", "Start it as it is", "Wait until the limit resets")
            .map { QuestionOption(it, "") },
        multiple = false, allowsOwn = false, secrets = emptyList(),
    )

    private fun held(key: Int, paused: Boolean = false, issue: String? = null, opener: String? = null) = HeldStartEntry(
        id = "held-$key", name = "Fix the login", profile = "Main", agentKey = "claude",
        reading = "Session 14% left", resetsMs = 6_660_000uL, paused = paused, noConfiguredFallbacks = false,
        issue = issue, opener = opener,
        wait = key.toULong(), questions = listOf(question),
    )

    @Test
    fun heldStartsStayInCatchUpAndAreAnsweredInPlace() {
        val asks = held(1, issue = "i")
        val waits = held(2, paused = true)
        assertEquals(listOf(asks), listOf(asks, waits).asking())
        val session = CatchUpQuestion("a", "A", "waiting for input")
        val group = CatchUpGroup(
            null, "Other work", listOf(CatchUpQuestion("held-1", "Fix the login", "waiting for input"), session),
            emptyList(), emptyList(), emptyList(),
        )
        // The card that answers it takes the place of a row that would open a session.
        val live = group.withLiveQuestions(mapOf("a" to testSession("a")))
        assertTrue(live.questions.none { isHeldStart(it.session) })
        assertTrue(sentByChoosing(asks.questions))
    }

    @Test
    fun aHeldStartIsFoundByItsIssueAndByTheSessionThatAskedForIt() {
        val waits = held(1, paused = true, opener = "s")
        val asks = held(2, opener = "s")
        val issue = held(3, issue = "i")
        val starts = listOf(waits, asks, issue)
        assertEquals(asks, starts.askedBy("s"))
        assertEquals(issue, starts.ofIssue("i"))
        assertNull(starts.askedBy("other"))
        assertNull(starts.ofIssue("other"))
        assertTrue(isHeldStart(asks.id))
        assertFalse(isHeldStart("0f3a"))
    }

    @Test
    fun aHeldStartSaysItsProfileWhatIsLeftAndWhenThatResets() {
        assertEquals("Main · Session 14% left · resets in 1 h 51 min", heldWords(held(1), 0))
        assertEquals("Main · Session 14% left", heldWords(held(1), 6_660_000))
    }

    @Test
    fun everyChoiceOfAHeldStartFitsItsNotification() {
        val actions = questionNotificationActions(listOf(question))
        assertEquals(question.options.map { it.label }, actions.options)
        assertFalse(actions.reply)
    }
}
