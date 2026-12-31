package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QueuedMessagesTest {
    @Test
    fun a_tap_on_a_shortened_line_finds_the_same_letter_in_the_whole_message() {
        val whole = "  直す\n\nthe  line"
        for ((short, at) in listOf(0 to 2, 1 to 3, 2 to 4, 3 to 6, 7 to 11, 11 to 15, 99 to 15)) {
            assertEquals(at, unshortened(whole, short))
        }
    }

    @Test
    fun leaving_a_queued_row_twice_saves_only_the_last_text_once() {
        val editor = QueueEditor()
        val saved = mutableListOf<String>()
        editor.item = 42uL
        editor.save = { saved.add(it) }
        editor.text = "new"
        editor.finish()
        editor.finish()
        assertEquals(listOf("new"), saved)
        assertNull(editor.item)
    }

    @Test
    fun editing_preserves_the_live_draft_and_its_images() {
        val key = SessionKey("machine", "a")
        val one = DraftImage("image/png", byteArrayOf(1))

        val drafts = Drafts().edit(key, "draft").attach(key, one).append(key, "next")
        assertEquals("draft\n\nnext", drafts[key].text)
        assertEquals(listOf(one), drafts[key].images)
    }

    @Test
    fun success_removes_the_entry_and_only_obsolete_failures_are_swept() {
        val key = SessionKey("machine", "a")
        val sending = QueueSends().sending(key)
        assertTrue(sending.settled(key, null).isEmpty)
        val failed = sending.settled(key, "offline")
        assertEquals("offline", failed.prune(setOf(key), null, false)[key].note)
        assertNull(failed.sending(key)[key].note)
        assertTrue(failed.prune(emptySet(), null, false).isEmpty)
        assertTrue(failed.prune(setOf(key), key, false).isEmpty)
        assertTrue(failed.prune(setOf(key), null, true).isEmpty)
        assertTrue(sending.prune(emptySet(), key, true)[key].sending)
    }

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
