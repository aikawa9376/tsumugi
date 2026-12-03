package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DraftsTest {
    private val session = SessionKey("machine", "a")
    private val message = PromptTarget(session, "first")
    private val wait = PromptTarget(session, "first", 1uL)

    @Test
    fun an_in_flight_reply_blocks_another_send_even_if_the_session_moves_on() {
        val drafts = Drafts().edit(session, "go on").sending(wait)

        assertEquals("go on", drafts[session].text)
        assertTrue(drafts[session].sending)
        assertFalse(drafts.canSend(wait))
        assertFalse(drafts.canSend(message))
        assertFalse(drafts.canSend(PromptTarget(session, "first", 2uL)))
    }

    @Test
    fun delivery_clears_only_the_draft_for_the_machine_and_session_that_received_it() {
        val elsewhere = SessionKey("other machine", "a")
        val neighbor = SessionKey("machine", "b")
        val drafts = Drafts().edit(session, "go on").edit(elsewhere, "keep").edit(neighbor, "also keep")
            .sending(wait).settled(wait, Delivery.Sent)

        assertEquals("", drafts[session].text)
        assertFalse(drafts[session].sending)
        assertEquals("keep", drafts[elsewhere].text)
        assertEquals("also keep", drafts[neighbor].text)
        assertFalse(drafts.edit(session, "again").canSend(wait))
        assertTrue(drafts.edit(session, "again").canSend(PromptTarget(session, "first", 2uL)))
    }

    @Test
    fun a_prompt_that_did_not_reach_the_session_keeps_its_draft_to_send_again() {
        for (delivery in listOf(Delivery.NotSent("offline"), Delivery.Refused("moved on"))) {
            val drafts = Drafts().edit(session, "go on").sending(message).settled(message, delivery)

            assertEquals("go on", drafts[session].text)
            assertEquals(delivery, drafts.note(message))
            assertTrue(drafts.canSend(message))
        }
    }

    @Test
    fun an_unconfirmed_reply_is_held_for_the_same_wait_and_the_draft_moves_to_the_next_wait() {
        val next = PromptTarget(session, "first", 2uL)
        val drafts = Drafts().edit(session, "go on").sending(wait).settled(wait, Delivery.Unknown("lost"))

        assertFalse(drafts.canSend(wait))
        assertFalse(drafts.edit(session, "go on, please").canSend(wait))
        assertFalse(drafts.allowAnotherSend(session).canSend(wait))
        assertEquals("go on", drafts[session].text)
        assertNull(drafts.note(next))
        assertTrue(drafts.canSend(next))
    }

    @Test
    fun an_unknown_normal_send_needs_acknowledgment_even_if_a_new_wait_appears() {
        val drafts = Drafts().edit(session, "go on").sending(message).settled(message, Delivery.Unknown("lost"))

        assertFalse(drafts.canSend(message))
        assertFalse(drafts.canSend(wait))
        assertEquals("go on", drafts[session].text)
        assertTrue(drafts.allowAnotherSend(session).canSend(message))
    }

    @Test
    fun a_reused_wait_number_after_a_host_restart_is_a_different_wait() {
        val drafts = Drafts().edit(session, "go on").sending(wait).settled(wait, Delivery.Unknown("lost"))
        val restarted = PromptTarget(session, "restarted", 1uL)

        assertFalse(drafts.canSend(wait))
        assertTrue(drafts.canSend(restarted))
        assertEquals("go on", drafts[session].text)
    }

    @Test
    fun an_empty_message_is_not_sent() {
        assertFalse(Drafts().edit(session, "  ").canSend(message))
        assertTrue(Drafts().edit(session, "y").canSend(message))
    }
}
