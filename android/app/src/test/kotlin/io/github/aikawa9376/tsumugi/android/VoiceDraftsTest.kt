package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class VoiceDraftsTest {
    private val key = SessionKey("machine", "a")
    private val scope = TestScope(UnconfinedTestDispatcher())
    private val fields = DraftFields(scope, MutableStateFlow(Screen()))
    private var sending = false

    /** What was asked, each with the answer it waits for. */
    private val asked = mutableListOf<Pair<List<String>, CompletableDeferred<VoiceInputOutcome>>>()
    private val drafts = VoiceDrafts(scope, fields, { sending }) { session, heard, before ->
        val answer = CompletableDeferred<VoiceInputOutcome>()
        asked += listOf(session.session, heard, before) to answer
        answer.await()
    }

    private val text get() = fields[key].text.toString()
    private fun type(text: String) = fields[key].setTextAndPlaceCursorAtEnd(text)
    private fun refined(text: String) = VoiceInputOutcome.Refined(text)

    @Test
    fun words_go_in_as_heard_after_the_draft_and_the_corrected_ones_take_their_place() {
        type("まず")
        drafts.take(key, listOf("ワークツリーを", "作って"), refine = true)
        assertEquals("まずワークツリーを作って", text)
        assertEquals(listOf("a", "ワークツリーを\n作って", "まず"), asked.single().first)
        assertTrue(drafts.note(key) is VoiceNote.Correcting)
        asked.single().second.complete(refined("worktree を作って"))
        assertEquals("まずworktree を作って", text)
        assertTrue(drafts.note(key) is VoiceNote.Corrected)
    }

    @Test
    fun the_original_and_the_corrected_words_can_be_swapped_until_the_draft_is_edited_or_sent() {
        drafts.take(key, listOf("heard"), refine = true)
        asked.single().second.complete(refined("corrected"))
        drafts.swap(key)
        assertEquals("heard", text)
        drafts.swap(key)
        assertEquals("corrected", text)
        sending = true
        drafts.swap(key)
        assertEquals("corrected", text)
        sending = false
        type("corrected and edited")
        assertNull(drafts.note(key))
        drafts.swap(key)
        assertEquals("corrected and edited", text)
    }

    @Test
    fun a_draft_edited_or_being_sent_meanwhile_is_left_as_it_is() {
        drafts.take(key, listOf("heard"), refine = true)
        type("heard and edited")
        asked.last().second.complete(refined("corrected"))
        assertEquals("heard and edited", text)
        type("heard")
        assertNull(drafts.note(key))

        type("")
        drafts.take(key, listOf("sent"), refine = true)
        sending = true
        asked.last().second.complete(refined("corrected"))
        assertEquals("sent", text)
        assertNull(drafts.note(key))
    }

    @Test
    fun a_failed_correction_leaves_the_words_heard_and_says_why() {
        drafts.take(key, listOf("heard"), refine = true)
        asked.single().second.complete(VoiceInputOutcome.Kept("offline"))
        assertEquals("heard", text)
        assertEquals(VoiceNote.Kept("heard", "offline"), drafts.note(key))
        type("")
        assertNull(drafts.note(key))
    }

    @Test
    fun an_answer_to_an_earlier_dictation_does_not_touch_a_later_one() {
        drafts.take(key, listOf("one"), refine = true)
        drafts.take(key, listOf("two"), refine = true)
        assertEquals("one two", text)
        asked[0].second.complete(refined("ONE"))
        assertEquals("one two", text)
        asked[1].second.complete(refined("TWO"))
        assertEquals("one TWO", text)
    }

    @Test
    fun nothing_heard_changes_nothing_and_words_left_behind_are_not_corrected() {
        type("draft")
        drafts.take(key, emptyList(), refine = true)
        assertEquals("draft", text)
        drafts.take(key, listOf("left"), refine = false)
        assertEquals("draft left", text)
        assertTrue(asked.isEmpty())
        assertNull(drafts.note(key))
    }

    @Test
    fun words_corrected_to_themselves_say_nothing() {
        drafts.take(key, listOf("heard"), refine = true)
        asked.single().second.complete(refined("heard"))
        assertEquals("heard", text)
        assertNull(drafts.note(key))
    }

    @Test
    fun done_reuses_finished_corrections_and_restores_the_whole_original() {
        type("draft")
        val live = drafts.start(key)
        val words = listOf("one", "two")
        live.settle(words)
        asked.single().second.complete(refined("both"))
        assertEquals("draft", text)
        drafts.take(key, words, true, live)
        assertEquals("draft both", text)
        assertEquals(1, asked.size)
        drafts.swap(key)
        assertEquals("draft one two", text)
    }

    @Test
    fun done_waits_for_the_running_batch_and_preserves_its_result_when_the_tail_fails() {
        val live = drafts.start(key)
        live.settle(listOf("one"))
        drafts.take(key, listOf("one", "two"), true, live)
        assertEquals("one two", text)
        asked.single().second.complete(refined("ONE"))
        assertEquals(listOf("a", "two", "ONE"), asked.last().first)
        asked.last().second.complete(VoiceInputOutcome.Kept("too long"))
        assertEquals("ONE two", text)
        assertEquals("too long", (drafts.note(key) as VoiceNote.Corrected).why)
        drafts.swap(key)
        assertEquals("one two", text)
    }

    @Test
    fun switching_sessions_leaves_only_the_words_heard_in_the_first() {
        val live = drafts.start(key)
        live.settle(listOf("first"))
        drafts.take(key, listOf("first"), false, live)
        val other = SessionKey("machine", "b")
        drafts.take(other, listOf("second"), true)
        asked.first().second.complete(refined("late"))
        asked.last().second.complete(refined("SECOND"))
        assertEquals("first", text)
        assertNull(drafts.note(key))
        assertEquals("SECOND", fields[other].text.toString())
    }
}
