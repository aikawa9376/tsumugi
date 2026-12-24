package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ConversationQuestion
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.QuestionOption
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QuestionsTest {
    private val options = listOf(QuestionOption("Fast", "quick"), QuestionOption("Slow", ""))
    private val pending = PendingQuestion("Way", "Which way?", options, multiple = false, allowsOwn = true, secrets = emptyList())
    private val extras = PendingQuestion(
        "Extras", "Which extras?",
        listOf(QuestionOption("A", ""), QuestionOption("B", ""), QuestionOption("C", "")),
        multiple = true,
        allowsOwn = true, secrets = emptyList(),
    )

    @Test
    fun secret_values_stay_only_until_sent_or_discarded_and_notifications_only_open() {
        val question = pending.copy(secrets = listOf("TOKEN"))
        assertEquals(QuestionNotificationActions(emptyList(), false), questionNotificationActions(listOf(question)))
        val draft = SecretAnswer(question.secrets) { _, values -> values.single() == "accepted" }
        draft.edit(0, "other")
        assertFalse(draft.ready())
        draft.edit(0, "accepted")
        assertTrue(draft.ready())
        draft.finish(false)
        assertTrue(draft.ready())
        draft.finish(true)
        assertEquals(listOf(""), draft.values)
        draft.edit(0, "again")
        draft.clear()
        assertEquals(listOf(""), draft.values)
    }

    @Test
    fun an_option_is_chosen_by_the_number_the_dialog_draws_for_it() {
        assertEquals(QuestionChoice(listOf(1u), null), choiceOf(pending, ticked(pending, QuestionDraft(), 0)))
        assertEquals(QuestionChoice(listOf(2u), null), choiceOf(pending, ticked(pending, QuestionDraft(), 1)))
        // An option the question does not draw is not ticked.
        assertEquals(QuestionDraft(), ticked(pending, QuestionDraft(), 2))
        // A question that takes one option keeps the last one chosen.
        assertEquals(setOf(1), ticked(pending, ticked(pending, QuestionDraft(), 0), 1).picked)
    }

    @Test
    fun a_question_that_takes_several_options_is_answered_by_ticking_options() {
        val ticked = ticked(extras, ticked(extras, ticked(extras, QuestionDraft(), 2), 0), 1)
        assertEquals(QuestionChoice(listOf(1u, 2u, 3u), null), choiceOf(extras, ticked))
        val unticked = ticked(extras, ticked, 1)
        assertEquals(QuestionChoice(listOf(1u, 3u), null), choiceOf(extras, unticked))
    }

    @Test
    fun the_users_own_words_replace_the_one_option_and_join_the_several() {
        val one = worded(pending, ticked(pending, QuestionDraft(), 0), "  neither ")
        assertEquals(QuestionChoice(emptyList(), "neither"), choiceOf(pending, one))
        // Choosing an option again drops the words.
        assertEquals(QuestionChoice(listOf(2u), null), choiceOf(pending, ticked(pending, one, 1)))
        val several = worded(extras, ticked(extras, QuestionDraft(), 1), "teal")
        assertEquals(QuestionChoice(listOf(2u), "teal"), choiceOf(extras, several))
    }

    @Test
    fun a_question_left_unanswered_or_answered_with_nothing_is_not_sent() {
        assertNull(choiceOf(pending, QuestionDraft()))
        assertNull(choiceOf(pending, worded(pending, QuestionDraft(), "  ")))
        assertNull(choiceOf(extras, ticked(extras, ticked(extras, QuestionDraft(), 1), 1)))
        assertNull(choicesOf(listOf(pending, extras), listOf(ticked(pending, QuestionDraft(), 0))))
        assertNull(choicesOf(listOf(pending, extras), listOf(ticked(pending, QuestionDraft(), 0), QuestionDraft())))
    }

    @Test
    fun a_calls_questions_are_answered_in_turn_and_sent_once_the_last_is_chosen() {
        val first = ticked(pending, QuestionDraft(), 1)
        val second = ticked(extras, QuestionDraft(), 0)
        assertEquals(
            listOf(QuestionChoice(listOf(2u), null), QuestionChoice(listOf(1u), null)),
            choicesOf(listOf(pending, extras), listOf(first, second)),
        )
        // A lone question that takes one option is sent by choosing it; any other waits for the user to go on.
        assertTrue(sentByChoosing(listOf(pending)))
        assertFalse(sentByChoosing(listOf(extras)))
        assertFalse(sentByChoosing(listOf(pending, pending)))
    }

    @Test
    fun a_single_choice_notification_offers_an_action_for_each_of_up_to_three_options() {
        val three = pending.copy(options = options + QuestionOption("Other", ""), allowsOwn = false)
        assertEquals(
            QuestionNotificationActions(listOf("Fast", "Slow", "Other"), reply = false),
            questionNotificationActions(listOf(three)),
        )
    }

    @Test
    fun several_questions_multiple_choice_and_many_options_offer_no_option_buttons() {
        val many = pending.copy(options = options + options)
        assertEquals(QuestionNotificationActions(emptyList(), reply = true), questionNotificationActions(listOf(many)))
        assertEquals(QuestionNotificationActions(emptyList(), reply = true), questionNotificationActions(listOf(extras)))
        assertEquals(QuestionNotificationActions(emptyList(), reply = false), questionNotificationActions(listOf(pending, extras)))
    }

    @Test
    fun a_single_question_can_offer_a_reply_action_alongside_options() {
        assertEquals(
            QuestionNotificationActions(listOf("Fast", "Slow"), reply = true),
            questionNotificationActions(listOf(pending)),
        )
    }

    @Test
    fun three_option_buttons_keep_all_the_choices_and_leave_words_to_the_app() {
        val three = pending.copy(options = options + QuestionOption("Other", ""))
        assertEquals(
            QuestionNotificationActions(listOf("Fast", "Slow", "Other"), reply = false),
            questionNotificationActions(listOf(three)),
        )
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
    fun an_answered_question_keeps_the_words_written_alone_or_beside_the_options_picked() {
        fun asked(answer: String?, picked: List<String>, own: String?) =
            ConversationQuestion(
                "Way", "Which way?", options, multiple = true, answer = answer, picked = picked, own = own,
                dismissed = false,
            )
        assertNull(ownAnswer(asked(null, emptyList(), null)))
        assertNull(ownAnswer(asked("Fast, Slow", listOf("Fast", "Slow"), null)))
        assertEquals("Answered: Neither", ownAnswer(asked("Neither", emptyList(), "Neither")))
        assertEquals(
            "Answered: not now,\nlater",
            ownAnswer(asked("Fast, not now,\nlater", listOf("Fast"), "not now,\nlater")),
        )
    }
}

class ChoiceOnlyQuestionTest {
    @Test
    fun sending_one_answer_does_not_hold_the_next_questions_controls() {
        val status = ChoiceStatus(4uL, sending = true)
        assertTrue(status.sendingFor(4uL))
        assertFalse(status.sendingFor(5uL))
        assertFalse(ChoiceStatus(5uL, sending = false).sendingFor(5uL))
    }

    @Test
    fun a_choice_only_question_shows_only_choice_controls_and_discards_stale_free_text() {
        val question = PendingQuestion(
            "Rate limit", "Switch?",
            listOf(QuestionOption("Keep", ""), QuestionOption("Switch", "")),
            multiple = false,
            allowsOwn = false, secrets = emptyList(),
        )
        val draft = QuestionDraft(own = "stale text")
        assertFalse(showsAnswerField(question))
        assertFalse(showsContinueButton(question))
        assertNull(choiceOf(question, draft))
        assertEquals(QuestionChoice(listOf(1u), null), choiceOf(question, ticked(question, draft, 0)))
    }
}
