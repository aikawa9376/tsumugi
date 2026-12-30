package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class LiveVoiceRefinerTest {
    @Test
    fun settled_stretches_queue_behind_one_request_and_share_the_corrected_context() = runTest {
        val calls = mutableListOf<Pair<String, String>>()
        val first = CompletableDeferred<Unit>()
        val live = LiveVoiceRefiner(this, "draft") { raw, before ->
            calls += raw to before
            first.await()
            VoiceInputOutcome.Refined(raw.uppercase())
        }
        val words = listOf("one", "two", "three")
        live.settle(words.take(1))
        runCurrent()
        live.settle(words.take(2))
        live.settle(words)
        runCurrent()
        assertEquals(listOf("one" to "draft"), calls)
        first.complete(Unit)
        runCurrent()
        assertEquals("two\nthree" to "draft ONE", calls.last())
        assertEquals("ONE TWO\nTHREE", live.finish(words).text)
        assertEquals(2, calls.size)
    }

    @Test
    fun a_failed_stretch_waits_for_new_words_or_done_before_retrying() = runTest {
        val calls = mutableListOf<String>()
        val live = LiveVoiceRefiner(this, "") { raw, _ ->
            calls += raw
            VoiceInputOutcome.Kept("offline")
        }
        val words = listOf("one", "two")
        live.settle(words.take(1))
        runCurrent()
        live.settle(words.take(1))
        runCurrent()
        assertEquals(1, calls.size)
        live.settle(words)
        runCurrent()
        assertEquals(2, calls.size)
        val result = live.finish(words)
        assertEquals("offline", result.why)
        assertEquals("one two", result.text)
        assertEquals(listOf("one", "one\ntwo", "one\ntwo"), calls)
    }

    @Test
    fun a_spoken_trigger_reuses_corrections_unless_it_cuts_into_corrected_speech() = runTest {
        for (prefix in listOf("say", "say more send")) {
            val calls = mutableListOf<Pair<String, String>>()
            val live = LiveVoiceRefiner(this, "") { raw, before ->
                calls += raw to before
                VoiceInputOutcome.Refined(raw.uppercase())
            }
            live.settle(listOf(prefix))
            runCurrent()
            val words = listOf(prefix, if (prefix == "say") "more send now" else "now")
            assertEquals("SAY MORE", live.finish(words, spokenTrigger(words, "send now")).text)
            assertEquals(if (prefix == "say") "more" to "SAY" else "say more" to "", calls.last())
            assertEquals(2, calls.size)
        }
    }

    @Test
    fun the_sheet_remembers_the_chat_and_retries_a_failed_lookup_only_on_done() = runTest {
        for (missing in listOf(false, true)) {
            var reads = 0
            val chat = VoiceChat {
                reads++
                if (missing && reads == 1) null else "id"
            }
            repeat(2) { chat.session(false) }
            assertEquals(1, reads)
            assertEquals("id", chat.session(true))
            assertEquals(if (missing) 2 else 1, reads)
        }
    }
}
