package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeechTextTest {
    private fun spoken(markdown: String) = speechText(markdown, code = "code block", link = "link")

    @Test
    fun a_fenced_block_is_named_and_not_read() {
        assertEquals("Run this:\ncode block\nThen go.", spoken("Run this:\n```sh\nrm -rf build\n```\nThen go."))
        assertEquals("code block", spoken("~~~\nx\n~~~"))
        assertEquals("Open:\ncode block", spoken("Open:\n```\nnever closed"))
    }

    @Test
    fun shorter_fences_and_lines_with_info_do_not_end_a_code_block() {
        val reply = "~~~~markdown\n~~~\nprivate\n~~~~example\nstill code\n~~~~~  \nNext."
        assertEquals("code block\nNext.", spoken(reply))
    }

    @Test
    fun markdown_marks_are_left_out() {
        assertEquals(
            "Title\nsee bold and this\nquoted\nfirst\na b",
            spoken("## Title\n\nsee **bold** and `this`\n> quoted\n- first\n| a | b |\n|---|---|\n---"),
        )
        assertEquals("the docs and a picture", spoken("the [docs](https://x.dev/a) and ![a picture](y.png)"))
        assertEquals("snake_case stays", spoken("*snake_case* stays"))
    }

    @Test
    fun an_address_without_a_path_does_not_read_out_its_query_or_fragment() {
        assertEquals("see example.com link.", spoken("see https://example.com?token=private."))
        assertEquals("example.com link", spoken("https://example.com#section"))
    }

    @Test
    fun long_addresses_and_paths_are_shortened() {
        assertEquals("see github.com link.", spoken("see https://github.com/a/b/pull/1?x=2."))
        assertEquals("in WorkModel.kt:12", spoken("in android/app/src/main/WorkModel.kt:12"))
        assertEquals("and/or", spoken("and/or"))
    }

    @Test
    fun nothing_is_read_from_nothing() {
        assertEquals("", spoken(""))
        assertEquals("", spoken("\n---\n  "))
    }

    @Test
    fun long_text_is_cut_into_pieces_the_engine_takes_without_losing_any() {
        val text = "One sentence. ".repeat(20).trim()
        val pieces = speechPieces(text, 40)
        assertTrue(pieces.all { it.length <= 40 })
        assertEquals(text.replace(" ", ""), pieces.joinToString("").replace(" ", ""))
        assertTrue(speechPieces("", 40).isEmpty())
    }
}
