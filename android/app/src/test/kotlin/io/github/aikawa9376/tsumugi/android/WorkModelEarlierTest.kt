package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WorkModelEarlierTest {
    private val expanded = "session" to 1600u

    @Test
    fun reconnecting_to_the_open_session_keeps_its_earlier_messages() {
        assertEquals(expanded, nextEarlier(expanded, "session"))
        assertNull(nextEarlier(null, "session"))
    }

    @Test
    fun switching_or_closing_the_session_forgets_its_earlier_messages() {
        assertNull(nextEarlier(expanded, "other"))
        assertNull(nextEarlier(expanded, null))
    }

    @Test
    fun another_machine_starts_at_the_tail_even_for_the_same_session_id() {
        assertNull(nextEarlier(expanded, "session", machineChanged = true))
    }

    @Test
    fun only_the_current_watch_of_a_running_service_can_deliver_a_reply() {
        val token = Any()
        assertTrue(shouldDeliverWidgetReply(token, token, destroyed = false))
        assertFalse(shouldDeliverWidgetReply(Any(), token, destroyed = false))
        assertFalse(shouldDeliverWidgetReply(token, token, destroyed = true))
    }
}
