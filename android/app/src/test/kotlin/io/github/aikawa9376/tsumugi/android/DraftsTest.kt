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
    fun words_given_by_the_app_fill_only_a_draft_with_nothing_in_it() {
        val drafts = Drafts().prefilled(session, "issue #12 を進めて")
        assertEquals("issue #12 を進めて", drafts[session].text)
        assertEquals("mine", drafts.edit(session, "mine").prefilled(session, "issue #12 を進めて")[session].text)
        assertEquals("", Drafts().sending(message).prefilled(session, "x")[session].text)
    }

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

    @Test
    fun images_alone_can_be_sent_as_messages_or_replies_and_removed_from_the_draft() {
        val image = DraftImage("image/jpeg", byteArrayOf(1))
        val drafts = Drafts().attach(session, image)

        assertTrue(drafts.canSend(message))
        assertTrue(drafts.canSend(wait))
        assertFalse(drafts.removeImage(session, image).canSend(message))
    }

    @Test
    fun attachments_stay_with_their_draft_until_delivery_is_confirmed() {
        val image = DraftImage("image/jpeg", byteArrayOf(1))
        val elsewhere = SessionKey("other machine", "a")
        val drafts = Drafts().attach(elsewhere, image).attach(session, image).edit(session, "look").sending(wait)

        for (failure in listOf(Delivery.NotSent("upload failed"), Delivery.Refused("moved on"), Delivery.Unknown("lost"))) {
            val retained = drafts.settled(wait, failure)
            assertEquals(listOf(image), retained[session].images)
            assertEquals("look", retained[session].text)
        }
        val sent = drafts.settled(wait, Delivery.Sent)
        assertTrue(sent[session].images.isEmpty())
        assertEquals(listOf(image), sent[elsewhere].images)
    }

    @Test
    fun the_draft_allows_up_to_four_images_and_locks_them_during_a_send() {
        val images = (1..5).map { DraftImage("image/jpeg", byteArrayOf(it.toByte())) }
        val full = images.fold(Drafts()) { drafts, image -> drafts.attach(session, image) }
        assertEquals(images.take(4), full[session].images)
        assertFalse(full.canAttach(session))

        val ready = Drafts().attach(session, images[0]).sending(message)
        assertFalse(ready.canAttach(session))
        assertEquals(listOf(images[0]), ready.removeImage(session, images[0]).attach(session, images[1])[session].images)
    }

    @Test
    fun a_prompt_waits_for_the_image_being_prepared_and_the_same_picture_is_not_attached_twice() {
        val drafts = Drafts().edit(session, "look").preparingImage(session)
        assertFalse(drafts.canSend(message))
        assertFalse(drafts.canAttach(session))

        val first = DraftImage("image/jpeg", byteArrayOf(1, 2))
        val attached = drafts.attach(session, first)
        assertTrue(attached.canSend(message))
        // A second pick of the same picture adds nothing, and says so.
        val again = attached.preparingImage(session).attach(session, DraftImage("image/jpeg", byteArrayOf(1, 2)))
        assertEquals(listOf(first), again[session].images)
        assertEquals("This image is already attached", again[session].imageProblem)
        assertTrue(again.canSend(message))
        // Another picture is its own attachment.
        val other = DraftImage("image/jpeg", byteArrayOf(3))
        assertEquals(listOf(first, other), again.preparingImage(session).attach(session, other)[session].images)
    }

    @Test
    fun an_image_that_arrives_after_the_send_began_is_left_out_and_blocks_nothing_after() {
        val failed = Drafts().edit(session, "look").preparingImage(session).sending(message)
            .attach(session, DraftImage("image/jpeg", byteArrayOf(1)))
            .settled(message, Delivery.NotSent("offline"))
        assertTrue(failed[session].images.isEmpty())
        assertFalse(failed[session].preparingImage)
        assertTrue(failed.canSend(message))
    }
}
