package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class VoiceInputTest {
    @Test
    fun dictation_appends_the_first_usable_result_and_preserves_the_existing_draft() {
        assertEquals("Run the tests", appendDictation("Run", listOf(" ", " the tests ", "a test")))
        assertEquals("テストを実行", appendDictation("", listOf("テストを実行")))
    }

    @Test
    fun dictation_respects_existing_whitespace_and_leaves_a_draft_alone_without_a_result() {
        val draft = "Next steps:\n  "
        assertEquals("${draft}Run the tests", appendDictation(draft, listOf("Run the tests")))
        assertEquals(draft, appendDictation(draft, null))
        assertEquals(draft, appendDictation(draft, emptyList()))
        assertEquals(draft, appendDictation(draft, listOf(null, "", " \n")))
    }
}
