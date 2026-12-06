package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QueuedMessagesTest {
    @Test
    fun a_queued_message_is_one_line_cut_to_what_fits() {
        assertEquals("fix the build", queuedLine("fix   the\n  build "))
        assertEquals("a".repeat(59) + "…", queuedLine("a".repeat(80)))
        assertEquals("a".repeat(60), queuedLine("a".repeat(60)))
        assertEquals("…", queuedLine("   "))
    }

    @Test
    fun picture_chips_in_a_message_give_way_to_its_thumbnails() {
        assertEquals("look", withoutPictureChips("[Image #6] [Image #7]look", hasPictures = true))
        assertEquals("[Image #6] look", withoutPictureChips("[Image #6] look", hasPictures = false))
        assertEquals("", withoutPictureChips("[Image #12]", hasPictures = true))
        assertEquals("a\nb", withoutPictureChips("a\n[Image #1]b", hasPictures = true).replace(" ", ""))
    }

    @Test
    fun the_queue_is_sent_only_while_the_connection_is_live_and_once_at_a_time() {
        val queue = QueueSends()
        val session = SessionKey("machine", "a")
        assertTrue(queue.canSend(session, listOf("one"), live = true))
        assertFalse(queue.canSend(session, emptyList(), live = true))
        assertFalse(queue.canSend(session, listOf("one"), live = false))

        val sending = queue.sending(session)
        assertFalse(sending.canSend(session, listOf("one"), live = true))
        assertTrue(sending[session].sending)
        assertTrue(sending.canSend(SessionKey("machine", "b"), listOf("one"), live = true))

        val failed = sending.settled(session, "Not sent. offline")
        assertEquals("Not sent. offline", failed[session].note)
        assertTrue(failed.canSend(session, listOf("one"), live = true))
        assertNull(failed.settled(session, null)[session].note)
    }
}
