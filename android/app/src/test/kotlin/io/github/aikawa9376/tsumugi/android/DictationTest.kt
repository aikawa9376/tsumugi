package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DictationTest {
    /** A recognizer that hears nothing by itself, a clock that moves when told and the timers set by it. */
    private class Bench(last: String? = null, live: LiveVoiceRefiner? = null) : SpeechEngine {
        val calls = mutableListOf<String>()
        var now = 0L
        private val timers = mutableListOf<Pair<Long, () -> Unit>>()
        val ends = mutableListOf<Pair<List<String>, Boolean>>()
        val dictation = Dictation(
            this, { now },
            { ms, action ->
                val timer = now + ms to action
                timers += timer
                val cancel: () -> Unit = { timers.remove(timer) }
                cancel
            },
            { it.lastOrNull() == last },
            live = live,
        ) { heard, refine -> ends += heard to refine }

        val waiting get() = timers.size

        override fun start() { calls += "start" }
        override fun stop() { calls += "stop" }
        override fun cancel() { calls += "cancel" }

        val starts get() = calls.count { it == "start" }

        /** Let [ms] pass, running what falls due in order. */
        fun pass(ms: Long) {
            val until = now + ms
            while (true) {
                val next = timers.filter { it.first <= until }.minByOrNull { it.first } ?: break
                timers.remove(next)
                now = maxOf(now, next.first)
                next.second()
            }
            now = until
        }

        /** One stretch that hears [words], or fails, and what follows at once. */
        fun stretch(words: String? = null, failure: SpeechFailure? = null) {
            dictation.ready()
            dictation.ended(words, failure)
            pass(0)
        }
    }

    private fun listening() = Bench().apply { dictation.listen() }

    @Test
    fun segments_join_without_a_space_in_japanese_and_with_one_between_other_words() {
        assertEquals("ワークツリーを作って", joinSpoken("ワークツリーを", " 作って "))
        assertEquals("サーバーが落ちた", joinSpoken("サーバー", "が落ちた"))
        assertEquals("worktreeを", joinSpoken("worktree", "を"))
        assertEquals("終わり。Run", joinSpoken("終わり。", "Run"))
        assertEquals("Run the tests", joinSpoken("Run", "the tests"))
        assertEquals("Next:\n  go", joinSpoken("Next:\n  ", "go"))
        assertEquals("go", joinSpoken("", "go"))
        assertEquals("draft", joinSpoken("draft", " \n"))
    }

    @Test
    fun a_result_and_silence_start_the_recognizer_again_and_keep_what_was_heard() {
        val bench = listening()
        bench.stretch("一つ目")
        bench.pass(5_000)
        bench.stretch(failure = SpeechFailure.Silence)
        bench.stretch("二つ目")
        assertEquals(4, bench.starts)
        assertEquals(listOf("一つ目", "二つ目"), bench.dictation.segments)
        assertEquals(DictationPhase.Listening, bench.dictation.phase)
        assertTrue(bench.ends.isEmpty())
    }

    @Test
    fun words_that_end_it_finish_it_as_done_does_and_others_do_not() {
        val bench = Bench(last = "送信して").apply { dictation.listen() }
        bench.stretch("テストを直して")
        assertTrue(bench.ends.isEmpty())
        bench.stretch("送信して")
        assertEquals(listOf(listOf("テストを直して", "送信して") to true), bench.ends)
        assertEquals(DictationPhase.Over, bench.dictation.phase)
        assertEquals(2, bench.starts)
    }

    @Test
    fun two_minutes_of_speech_cut_every_few_seconds_are_all_kept() {
        val bench = listening()
        repeat(30) {
            bench.pass(4_000)
            bench.stretch("$it")
            bench.pass(1_000)
            bench.stretch(failure = SpeechFailure.Silence)
        }
        bench.dictation.finish()
        bench.dictation.ended("last")
        assertEquals(List(30) { "$it" } + "last" to true, bench.ends.single())
    }

    @Test
    fun the_words_of_a_stretch_that_ended_in_an_error_are_kept() {
        val bench = listening()
        bench.dictation.ready()
        bench.dictation.heard("途中まで")
        assertEquals("途中まで", bench.dictation.partial)
        bench.stretch(failure = SpeechFailure.Passing)
        assertEquals(listOf("途中まで"), bench.dictation.segments)
        assertEquals("", bench.dictation.partial)
    }

    @Test
    fun a_second_end_of_the_same_stretch_starts_the_recognizer_only_once() {
        val bench = listening()
        bench.stretch("words")
        bench.dictation.ended(null, SpeechFailure.Silence)
        bench.pass(0)
        assertEquals(2, bench.starts)
        // Told before the start that follows, it is dropped as well.
        bench.dictation.ready()
        bench.dictation.ended("more")
        bench.dictation.ended(null, SpeechFailure.Passing)
        bench.pass(0)
        assertEquals(3, bench.starts)
        assertEquals(listOf("words", "more"), bench.dictation.segments)
    }

    @Test
    fun a_busy_recognizer_is_tried_again_after_growing_waits_and_then_given_up() {
        val bench = listening()
        var wait = Dictation.FIRST_RETRY_MS
        for (tried in 1 until Dictation.MAX_FAILURES) {
            bench.dictation.ended(null, SpeechFailure.Passing)
            bench.pass(wait - 1)
            assertEquals(tried, bench.starts)
            bench.pass(1)
            assertEquals(tried + 1, bench.starts)
            wait *= 2
        }
        bench.dictation.ended(null, SpeechFailure.Passing)
        assertEquals(DictationPhase.Paused, bench.dictation.phase)
        assertNotNull(bench.dictation.note)
        bench.pass(60_000)
        assertEquals(Dictation.MAX_FAILURES, bench.starts)
    }

    @Test
    fun a_stretch_that_works_forgets_the_failures_before_it() {
        val bench = listening()
        repeat(4) {
            repeat(Dictation.MAX_FAILURES - 1) {
                bench.dictation.ended(null, SpeechFailure.Passing)
                bench.pass(10_000)
            }
            bench.stretch("ok")
        }
        assertEquals(DictationPhase.Listening, bench.dictation.phase)
    }

    @Test
    fun an_error_that_cannot_pass_stops_listening_at_once_and_keeps_the_words() {
        val bench = listening()
        bench.stretch("kept")
        bench.stretch(failure = SpeechFailure.Lasting("not allowed"))
        assertEquals(DictationPhase.Paused, bench.dictation.phase)
        assertEquals("not allowed", bench.dictation.note)
        assertEquals(2, bench.starts)
        bench.dictation.finish()
        assertEquals(listOf("kept") to true, bench.ends.single())
    }

    @Test
    fun two_quiet_minutes_stop_listening_and_resuming_goes_on_with_the_same_words_and_time() {
        val bench = listening()
        bench.pass(1_000)
        bench.stretch("before")
        while (bench.now < Dictation.QUIET_MS) {
            assertEquals(DictationPhase.Listening, bench.dictation.phase)
            bench.pass(10_000)
            bench.stretch(failure = SpeechFailure.Silence)
        }
        assertEquals(DictationPhase.Paused, bench.dictation.phase)
        assertNotNull(bench.dictation.note)
        val spent = bench.dictation.elapsedMs()
        bench.pass(500_000)
        assertEquals(spent, bench.dictation.elapsedMs())
        bench.dictation.listen()
        assertNull(bench.dictation.note)
        bench.pass(3_000)
        bench.stretch("after")
        assertEquals(spent + 3_000, bench.dictation.elapsedMs())
        assertEquals(listOf("before", "after"), bench.dictation.segments)
    }

    @Test
    fun a_recognizer_that_tells_nothing_is_not_left_listening() {
        val bench = listening()
        bench.pass(60_000)
        bench.dictation.heard("still here")
        bench.pass(Dictation.QUIET_MS - 1)
        assertEquals(DictationPhase.Listening, bench.dictation.phase)
        bench.pass(1)
        assertEquals(DictationPhase.Paused, bench.dictation.phase)
        assertEquals("cancel", bench.calls.last())
        assertEquals(listOf("still here"), bench.dictation.segments)
    }

    @Test
    fun done_waits_for_the_last_words_but_not_for_long() {
        val told = listening()
        told.dictation.heard("last wor")
        told.dictation.finish()
        assertEquals("stop", told.calls.last())
        assertTrue(told.ends.isEmpty())
        told.dictation.ended("last words")
        assertEquals(listOf("last words") to true, told.ends.single())

        val silent = listening()
        silent.dictation.heard("last wor")
        silent.dictation.finish()
        silent.pass(Dictation.LAST_WORDS_MS)
        silent.dictation.ended("too late")
        silent.dictation.finish()
        assertEquals(listOf("last wor") to true, silent.ends.single())
    }

    @Test
    fun done_between_two_stretches_ends_at_once_and_starts_no_other() {
        val bench = listening()
        bench.dictation.ended("words")
        bench.dictation.finish()
        bench.pass(10_000)
        assertEquals(1, bench.starts)
        assertEquals(listOf("words") to true, bench.ends.single())
    }

    @Test
    fun cancel_drops_the_words_and_what_the_recognizer_still_tells() {
        val bench = listening()
        bench.stretch("one")
        bench.dictation.heard("two")
        bench.dictation.cancel()
        bench.dictation.ended("two")
        bench.pass(10_000)
        assertEquals(emptyList<String>() to false, bench.ends.single())
        assertEquals("cancel", bench.calls.last())
    }

    @Test
    fun leaving_hands_over_the_words_as_heard_and_stops_the_recognizer() {
        val bench = listening()
        bench.stretch("one")
        bench.dictation.heard("two")
        bench.dictation.leave()
        bench.dictation.leave()
        assertEquals("cancel", bench.calls.last())
        assertEquals(listOf("one", "two") to false, bench.ends.single())
    }

    @Test
    fun the_background_pauses_it_with_its_words_and_ends_one_that_was_finishing() {
        val bench = listening()
        bench.dictation.heard("one")
        bench.dictation.background()
        assertEquals("cancel", bench.calls.last())
        assertEquals(DictationPhase.Paused, bench.dictation.phase)
        bench.pass(300_000)
        assertEquals(1, bench.starts)
        bench.dictation.listen()
        bench.dictation.finish()
        bench.dictation.background()
        assertEquals(listOf("one") to true, bench.ends.single())
    }

    @Test
    fun a_dictation_that_is_over_or_paused_leaves_no_timer_waiting() {
        val cancelled = listening()
        cancelled.stretch("one")
        cancelled.dictation.cancel()
        assertEquals(0, cancelled.waiting)

        val away = listening()
        away.stretch("one")
        away.dictation.background()
        assertEquals(0, away.waiting)

        val done = listening()
        done.dictation.heard("last wor")
        done.dictation.finish()
        assertEquals(1, done.waiting)
        done.dictation.ended("last words")
        assertEquals(0, done.waiting)

        val left = listening()
        left.dictation.leave()
        assertEquals(0, left.waiting)
    }

    @Test
    fun a_correction_takes_the_place_of_the_words_of_the_sheet_or_says_why_not() {
        val asked = SheetDraft(text = "heard").correcting()
        assertEquals(SheetDraft(text = "right"), asked.corrected(VoiceInputOutcome.Refined("right")))
        assertEquals("Kept as heard. offline", asked.corrected(VoiceInputOutcome.Kept("offline")).note)
        assertEquals("Kept as heard. The work machine is out of reach", asked.corrected(null).note)
        assertEquals(SheetDraft(text = "heard"), asked.uncorrected())
    }

    @Test
    fun a_correction_that_arrives_after_an_edit_or_a_send_changes_nothing() {
        val asked = SheetDraft(text = "heard").correcting()
        val edited = asked.edited("mine")
        val sent = asked.sending().copy(note = "It may have been sent.")
        for (late in listOf(VoiceInputOutcome.Refined("right"), VoiceInputOutcome.Kept("offline"), null)) {
            assertEquals(edited, edited.corrected(late))
            assertEquals(sent, sent.corrected(late))
        }
        assertEquals("mine", edited.text)
        assertEquals(false, edited.correcting)
        assertEquals(false, sent.correcting)
    }

    @Test
    fun the_time_spoken_is_told_in_minutes_and_seconds() {
        assertEquals("0:00", spokenTime(999))
        assertEquals("1:05", spokenTime(65_400))
        assertEquals("12:00", spokenTime(720_000))
    }

    @Test
    fun pause_preserves_progress_and_cancel_or_leave_stops_the_request() = runTest {
        for (leave in listOf(false, true)) {
            var cancelled = false
            val live = LiveVoiceRefiner(this, "") { raw, _ ->
                if (raw == "one") VoiceInputOutcome.Refined("ONE")
                else try {
                    awaitCancellation()
                } finally {
                    cancelled = true
                }
            }
            val bench = Bench(live = live)
            val d = bench.dictation
            d.listen()
            bench.stretch("one")
            d.background()
            testScheduler.runCurrent()
            assertEquals("ONE", live.refinedText)
            d.listen()
            bench.stretch("two")
            testScheduler.runCurrent()
            if (leave) d.leave() else d.cancel()
            testScheduler.runCurrent()
            assertTrue(cancelled)
            assertEquals(if (leave) listOf("one", "two") else emptyList<String>(), bench.ends.single().first)
        }
    }
}
