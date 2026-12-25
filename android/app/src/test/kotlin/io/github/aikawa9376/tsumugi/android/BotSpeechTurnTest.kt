package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BotSpeechTurnTest {
    @Test
    fun only_the_last_piece_completes_a_reading_normally() {
        val turn = BotSpeechTurn(4, lastIndex = 2)
        assertFalse(turn.ends(4, SpeechEvent.Done, "4:1"))
        assertFalse(turn.ends(4, SpeechEvent.Done, null))
        assertFalse(turn.ends(4, SpeechEvent.Done, "3:2"))
        assertFalse(turn.ends(5, SpeechEvent.Done, "4:2"))
        assertTrue(turn.ends(4, SpeechEvent.Done, "4:2"))
    }

    @Test
    fun an_error_or_interruption_ends_only_the_current_reading() {
        val turn = BotSpeechTurn(4, lastIndex = 2)
        for (event in listOf(SpeechEvent.Error, SpeechEvent.Stop)) {
            assertTrue(turn.ends(4, event, "4:0"))
            assertTrue(turn.ends(4, event, null))
            assertFalse(turn.ends(5, event, "4:0"))
        }
    }
}
