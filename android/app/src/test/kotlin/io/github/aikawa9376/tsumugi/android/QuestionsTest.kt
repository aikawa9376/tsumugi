package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Choice
import io.github.aikawa9376.tsumugi.core.ConversationQuestion
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.QuestionOption
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QuestionsTest {
    private val options = listOf(QuestionOption("Fast", "quick"), QuestionOption("Slow", ""))
    private val pending = PendingQuestion("Way", "Which way?", options)

    @Test
    fun an_option_is_chosen_by_the_number_the_dialog_draws_for_it() {
        assertEquals(Choice.Option(1u), optionChoice(pending, 0))
        assertEquals(Choice.Option(2u), optionChoice(pending, 1))
        assertNull(optionChoice(pending, 2))
    }

    @Test
    fun the_users_own_words_go_under_the_number_after_the_options() {
        assertEquals(Choice.Own(3u, "neither"), writeOwn(pending, "  neither "))
        assertNull(writeOwn(pending, "  "))
    }

    @Test
    fun an_answer_that_did_not_go_as_chosen_is_told_and_one_that_did_is_not() {
        assertNull(choiceNote(ReplyOutcome.Sent))
        assertEquals("Not sent. offline", choiceNote(ReplyOutcome.NotSent("offline")))
        assertEquals("Refused. moved on", choiceNote(ReplyOutcome.Refused("moved on")))
        assertEquals("Not confirmed. lost", choiceNote(ReplyOutcome.Unknown("lost")))
        assertEquals("already sent", choiceNote(ReplyOutcome.Held("already sent")))
    }

    @Test
    fun an_answered_question_marks_the_options_picked_or_keeps_the_words_written() {
        fun asked(answer: String?, multiple: Boolean = false) =
            ConversationQuestion("Way", "Which way?", options, multiple, answer, dismissed = false)
        assertEquals(setOf("Fast"), pickedOptions(asked("Fast")))
        assertEquals(setOf("Fast", "Slow"), pickedOptions(asked("Fast, Slow", multiple = true)))
        assertEquals(emptySet<String>(), pickedOptions(asked(null)))
        assertNull(ownAnswer(asked("Fast")))
        assertEquals("Neither", ownAnswer(asked("Neither")))
        assertNull(ownAnswer(asked(null)))
    }
}
