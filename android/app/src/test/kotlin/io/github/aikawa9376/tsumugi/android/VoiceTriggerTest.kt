package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class VoiceTriggerTest {
    private fun fired(vararg heard: String, phrase: String = "送信して") = spokenTrigger(heard.toList(), phrase)

    @Test
    fun the_phrase_at_the_end_or_as_the_last_stretch_fires_and_is_taken_out() {
        assertEquals("テストを直して", fired("テストを直して送信して"))
        assertEquals("テストを直して", fired("テストを直して", "送信して"))
        assertEquals("テストを直して", fired("テストを直して、送信して。"))
        assertEquals("テストを直して。", fired("テストを直して。 送信 して"))
    }

    @Test
    fun the_phrase_inside_the_words_or_alone_does_not_fire() {
        assertNull(fired("送信してから確認して"))
        assertNull(fired("送信して"))
        assertNull(fired("、送信して。"))
        assertNull(fired(""))
        assertNull(fired("テストを直して"))
        assertNull(fired("hello go", phrase = " "))
    }

    @Test
    fun a_latin_phrase_ignores_case_and_punctuation_but_is_a_word_of_its_own() {
        assertEquals("fix the test", fired("fix the test, Send it!", phrase = "send it"))
        assertEquals("fix the test", fired("fix the test sendIT", phrase = "send it"))
        assertNull(fired("check the logo", phrase = "go"))
        assertNull(fired("Let's go now", phrase = "go"))
        assertEquals("ship it", fired("ship it GO", phrase = "go"))
    }
}
