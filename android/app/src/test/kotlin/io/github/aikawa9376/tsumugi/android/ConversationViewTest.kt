package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.CallKind
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.IncomingKind
import io.github.aikawa9376.tsumugi.core.PlanStep
import io.github.aikawa9376.tsumugi.core.StepState
import io.github.aikawa9376.tsumugi.core.Token
import io.github.aikawa9376.tsumugi.core.TokenKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ConversationViewTest {
    @Test
    fun only_new_turns_get_the_larger_gap() {
        val user = ConversationPart.Said(1u, true, "go", null, emptyList(), emptyMap())
        val agent = ConversationPart.Said(2u, false, "ok", null, emptyList(), emptyMap())
        assertEquals(0.dp, user.spaceBefore(0))
        assertEquals(16.dp, user.spaceBefore(1))
        assertEquals(10.dp, agent.spaceBefore(2))
    }

    @Test
    fun incomingCardsKeepTheirExpansionByMessage() {
        val card = ConversationPart.Incoming(
            8u, "Alex", "9tyv", null, IncomingKind.MESSAGE, "Alex: Hi", "Hi", null, true, null,
        )
        assertEquals(16.dp, card.spaceBefore(1))
        assertEquals(8L, partKey(card))
    }

    @Test
    fun assistantRepliesKeepMarkdownAndPictures() {
        val text = "[Image #7] ![chart](plot.png)"
        val reply = ConversationPart.Said(1u, false, text, null, listOf("/plot.png"), emptyMap())
        val drawn = mutableListOf<String>()
        reply.drawReply({ drawn.add(it) }, { drawn.addAll(it) })
        assertEquals(listOf(text, "/plot.png"), drawn)
    }

    @Test
    fun a_turn_error_keeps_its_message_key() {
        assertEquals(9L, partKey(ConversationPart.TurnError(9u, "bad…", "bad\nbody")))
    }

    @Test
    fun a_part_is_kept_by_the_message_it_begins_at_so_a_longer_conversation_keeps_what_is_open() {
        val said = ConversationPart.Said(4u, true, "x", null, emptyList(), emptyMap())
        val work = ConversationPart.Work(5u, null, emptyList(), emptyList(), emptyMap())
        assertEquals(listOf(4L, 5L), listOf(said, work).map(::partKey))
    }

    @Test
    fun a_summary_of_progress_is_kept_by_its_message_beside_the_parts_it_divides() {
        val progress = ConversationPart.Progress(6u, "Reading the module", null)
        val work = ConversationPart.Work(5u, null, emptyList(), emptyList(), emptyMap())
        assertEquals(listOf(5L, 6L, 7L), listOf(work, progress, ConversationPart.Work(7u, null, emptyList(), emptyList(), emptyMap())).map(::partKey))
    }

    @Test
    fun a_run_cut_at_the_start_keeps_its_key_when_what_precedes_it_is_read() {
        fun said(at: Int) = ConversationPart.Said(at.toUInt(), true, "x", null, emptyList(), emptyMap())
        fun work(at: Int) = ConversationPart.Work(at.toUInt(), null, emptyList(), emptyList(), emptyMap())
        val keys = PartKeys()
        assertEquals(listOf(300L, 500L, 501L), keys.of(listOf(work(300), said(500), work(501))))
        assertEquals(listOf(300L, 500L, 501L), keys.of(listOf(work(100), said(500), work(501))))
        assertEquals(
            listOf(0L, 40L, 90L, 300L, 500L, 501L),
            keys.of(listOf(said(0), work(40), said(90), work(91), said(500), work(501))),
        )
    }

    @Test
    fun a_plan_counts_the_steps_done() {
        val steps = listOf(
            PlanStep(StepState.DONE, "a"),
            PlanStep(StepState.DOING, "b"),
            PlanStep(StepState.PENDING, "c"),
        )
        assertEquals("1 of 3", planProgress(steps))
        assertEquals("0 of 0", planProgress(emptyList()))
    }

    @Test
    fun an_edit_tells_the_lines_it_added_and_removed_and_a_call_that_edited_none_tells_nothing() {
        assertEquals("+12" to "−3", editCounts(12u, 3u))
        assertEquals("+0" to "−4", editCounts(0u, 4u))
        assertNull(editCounts(0u, 0u))
    }

    @Test
    fun every_kind_of_work_has_an_icon_and_a_colour_of_its_own_in_both_themes() {
        assertEquals(CallKind.entries.size, CallKind.entries.map(::callIcon).toSet().size)
        for (colors in listOf(lightConversationColors, darkConversationColors)) {
            val other = androidx.compose.ui.graphics.Color.Gray
            val kinds = CallKind.entries.filter { it != CallKind.LIST && it != CallKind.OTHER }
            assertEquals(kinds.size, kinds.map { colors.of(it, other) }.toSet().size)
            assertEquals(colors.of(CallKind.SEARCH, other), colors.of(CallKind.LIST, other))
            assertEquals(other, colors.of(CallKind.OTHER, other))
            assertNotEquals(colors.added, colors.removed)
            assertNotEquals(colors.success, colors.danger)
        }
    }

    @Test
    fun every_coloured_word_of_code_has_a_colour_of_its_own_and_plain_text_has_none() {
        for (colors in listOf(lightConversationColors, darkConversationColors)) {
            assertNull(colors.of(TokenKind.PLAIN))
            val coloured = TokenKind.entries.filter { it != TokenKind.PLAIN }.map { colors.of(it) }
            assertTrue(coloured.none { it == null })
            assertEquals(5, coloured.take(5).toSet().size)
        }
    }

    @Test
    fun code_keeps_its_text_whatever_it_is_coloured_by() {
        val tokens = listOf(
            Token(TokenKind.KEYWORD, "let"),
            Token(TokenKind.PLAIN, " x = "),
            Token(TokenKind.NUMBER, "1"),
        )
        val code = codeString(tokens, lightConversationColors)
        assertEquals("let x = 1", code.text)
        assertEquals(listOf(0 to 3, 8 to 9), code.spanStyles.map { it.start to it.end })
        assertEquals(lightConversationColors.keyword, code.spanStyles[0].item.color)
    }

    @Test
    fun only_a_web_or_mail_address_is_opened_when_tapped() {
        assertTrue(isOpenable("https://example.com/a?b=1"))
        assertTrue(isOpenable("HTTP://example.com"))
        assertTrue(isOpenable("mailto:a@example.com"))
        assertEquals(false, isOpenable("src/main.rs"))
        assertEquals(false, isOpenable("file:///etc/passwd"))
        assertEquals(false, isOpenable("intent://x#Intent;end"))
        assertEquals(false, isOpenable(""))
    }
}
