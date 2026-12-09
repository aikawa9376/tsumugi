package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Test

class SuggestionsTest {
    private val suggested = listOf("Run the tests", " Commit it ", "Run the tests", " ")

    @Test
    fun an_empty_draft_is_offered_each_suggestion_once_in_the_order_given() {
        assertEquals(listOf("Run the tests", "Commit it"), offeredSuggestions(suggested, Draft()))
    }

    @Test
    fun nothing_is_offered_once_the_user_types_or_while_a_send_is_going() {
        assertEquals(emptyList<String>(), offeredSuggestions(suggested, Draft(text = "go")))
        assertEquals(emptyList<String>(), offeredSuggestions(suggested, Draft(sending = true)))
    }

    @Test
    fun a_draft_of_blank_text_is_offered_them_too() {
        assertEquals(listOf("Run the tests", "Commit it"), offeredSuggestions(suggested, Draft(text = "  ")))
    }
}
