package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry
import org.junit.Assert.assertEquals
import org.junit.Test

class NotificationTransitionsTest {
    private val tracker = NotificationTransitions("work")
    private val working = session("working")
    private val permission = session("waiting", Prompt.AtWindow("permission prompt"), 1uL)
    private val input = session("waiting", Prompt.AtWindow("waiting for input"), 2uL)
    private val question = session("waiting", Prompt.Question(2uL, emptyList()), 2uL)
    private val reply = session("done", Prompt.Reply(3uL), 3uL)
    private val done = session("done")

    @Test
    fun the_first_listing_for_a_work_host_sets_the_baseline_for_notifications() {
        assertEquals(emptyList<SessionAlert>(), listing(permission))
        assertEquals(emptyList<SessionAlert>(), tracker.take("restarted", listOf(reply), null))
    }

    @Test
    fun notifications_follow_permission_question_reply_and_done_transitions() {
        listing(working)
        assertEquals("Waiting for permission", listing(permission).single().status)
        assertEquals("Waiting for your answer", listing(question).single().status)
        assertEquals("Turn finished · Waiting for your reply", listing(reply).single().status)
        assertEquals(emptyList<SessionAlert>(), listing(done))
        assertEquals(emptyList<SessionAlert>(), listing(session("awaiting")))
        assertEquals("Done", listing(done).single().status)
    }

    @Test
    fun repeated_listings_and_a_change_in_how_the_same_answer_is_shown_stay_quiet() {
        listing(working)
        assertEquals(1, listing(input).size)
        assertEquals(emptyList<SessionAlert>(), listing(input))
        assertEquals(emptyList<SessionAlert>(), listing(question))
        assertEquals(emptyList<SessionAlert>(), listing(input))
    }

    @Test
    fun a_new_numbered_wait_can_notify_after_a_reconnect() {
        listing(reply)
        assertEquals(emptyList<SessionAlert>(), listing(reply))
        assertEquals(emptyList<SessionAlert>(), listing(done))
        val laterReply = session("done", Prompt.Reply(4uL), 4uL)
        assertEquals(1, listing(laterReply).size)
        assertEquals(emptyList<SessionAlert>(), listing(laterReply))
    }

    @Test
    fun a_selected_foreground_session_stays_quiet_without_deferring_an_alert() {
        listing(working)
        assertEquals(emptyList<SessionAlert>(), listing(permission, SessionKey("work", "session")))
        assertEquals(emptyList<SessionAlert>(), listing(permission))
        listing(working)
        assertEquals(1, listing(permission).size)
    }

    @Test
    fun notification_targets_keep_the_machine_and_session_together() {
        listing(working)
        val alert = listing(permission, SessionKey("other", "session")).single()
        assertEquals(SessionKey("work", "session"), alert.target)
    }

    private fun listing(entry: SessionEntry, viewing: SessionKey? = null) =
        tracker.take("host", listOf(entry), viewing)

    private fun session(state: String, prompt: Prompt = Prompt.Unavailable, wait: ULong? = null) =
        SessionEntry("session", "Session", "test", "Claude Code", "claude", state, wait, prompt, null, null)
}
