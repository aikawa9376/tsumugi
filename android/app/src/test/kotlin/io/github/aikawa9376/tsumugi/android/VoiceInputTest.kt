package io.github.aikawa9376.tsumugi.android

import android.speech.SpeechRecognizer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceInputTest {
    @Test
    fun silence_goes_on_a_language_not_offered_stops_and_anything_else_is_tried_again() {
        assertEquals(SpeechFailure.Silence, speechFailure(SpeechRecognizer.ERROR_NO_MATCH))
        assertEquals(SpeechFailure.Silence, speechFailure(SpeechRecognizer.ERROR_SPEECH_TIMEOUT))
        for (code in listOf(
            SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS,
            SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED,
            SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE,
        )) assertTrue("$code", speechFailure(code) is SpeechFailure.Lasting)
        for (code in listOf(
            SpeechRecognizer.ERROR_RECOGNIZER_BUSY, SpeechRecognizer.ERROR_CLIENT,
            SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_SERVER_DISCONNECTED, 99,
        )) assertEquals("$code", SpeechFailure.Passing, speechFailure(code))
    }

    @Test
    fun the_dictation_button_shows_only_on_an_empty_field_beside_no_pause_button() {
        assertTrue(micInField(typed = false, button = ComposerButton.Send))
        assertFalse(micInField(typed = true, button = ComposerButton.Send))
        assertFalse(micInField(typed = false, button = ComposerButton.Pause))
    }
}
