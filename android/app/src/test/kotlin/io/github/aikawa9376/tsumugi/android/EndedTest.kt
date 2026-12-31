package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AiSummaryOutcome
import io.github.aikawa9376.tsumugi.core.EndedOutcome
import io.github.aikawa9376.tsumugi.core.EndedSummary
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ResumeOutcome
import io.github.aikawa9376.tsumugi.core.SessionCodes
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.Span
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EndedTest {
    private val summary = EndedSummary(
        "f9vu", "Fix", "Completed", MobileStatusTone.DONE, "Claude Code", "/r", 1uL, 9uL,
        null, emptyList(), null, emptyList(), null, null, false,
    )
    private val words = EndedOutcome.Read(summary)
    private val ask = EndedAsk("f9vu", "one")

    @Test fun aSheetShowsOnlyTheAnswerToWhatItLastAskedFor() {
        val other = EndedAsk("j2sd", "one")
        val page = EndedPage().ask(ask).ask(other)
        assertNull(page.answered(ask, words).outcome)
        assertEquals("j2sd", page.answered(other, EndedOutcome.Read(summary.copy(code = "j2sd"))).read?.code)
    }

    @Test fun aSummaryReadStaysThroughAReconnectionAndAFailedOneIsReadAgain() {
        val again = ask.copy(generation = "two")
        val read = EndedPage().ask(ask).answered(ask, words)
        assertEquals(summary, read.ask(again).answered(again, EndedOutcome.Failed("gone")).read)
        val failed = EndedPage().ask(ask).answered(ask, EndedOutcome.Failed("lost"))
        assertNull(failed.ask(again).outcome)
        assertEquals(summary, failed.ask(again).answered(again, words).read)
    }

    @Test fun aSessionThatCannotBeResumedOffersNoButton() {
        val page = EndedPage().ask(ask)
        assertFalse(page.offersResume)
        assertTrue(page.answered(ask, words).offersResume)
        val refused = page.answered(ask, EndedOutcome.Read(summary.copy(refused = "Its directory is gone")))
        assertFalse(refused.offersResume)
        assertFalse(refused.resume().resuming)
    }

    @Test fun aResumeThatFailedSaysWhyAndCanBeTriedAgain() {
        val resuming = EndedPage().ask(ask).answered(ask, words).resume()
        assertTrue(resuming.resuming)
        val failed = resuming.resumed(ResumeOutcome.Failed("No such folder"))
        assertEquals("No such folder", failed.problem)
        assertNull(failed.resume().problem)
        assertEquals("It may have been resumed: Lost", resuming.resumed(ResumeOutcome.Unknown("Lost")).problem)
    }

    @Test fun aSummaryWrittenByAiIsOfferedOnlyByAMachineThatCanWriteIt() {
        assertFalse(EndedPage().ask(ask).answered(ask, words).offersSummary)
        assertFalse(EndedPage().ask(ask).offersSummary)
        val page = EndedPage().ask(ask).answered(ask, EndedOutcome.Read(summary.copy(summarizes = true)))
        assertTrue(page.offersSummary)
        assertFalse(EndedPage().ask(ask).answered(ask, words).summarize().summarizing)
    }

    @Test fun aSummaryShowsWhileItIsAskedForAndAFailureLeavesTheRecordAndCanBeTriedAgain() {
        val page = EndedPage().ask(ask).answered(ask, EndedOutcome.Read(summary.copy(summarizes = true)))
        val summarizing = page.summarize()
        assertTrue(summarizing.summarizing)
        assertEquals(summarizing, summarizing.summarize())
        val failed = summarizing.summarized(AiSummaryOutcome.Failed("slow"))
        assertFalse(failed.summarizing)
        assertEquals("f9vu", failed.read?.code)
        assertTrue(failed.offersSummary)
        val again = failed.summarize()
        assertTrue(again.summarizing && again.ai == null)
        val written = again.summarized(AiSummaryOutcome.Written("要約"))
        assertEquals(AiSummaryOutcome.Written("要約"), written.ai)
        assertFalse(written.offersSummary)
    }

    @Test fun aSessionThatEndsTurnsItsLinkFromRunningToEnded() {
        val writer = testSession("writer", code = "f9vu")
        val detail = SessionDetail(
            ports = emptyList(), session = "a", conversation = null, timeline = null, rollup = null,
            queued = emptyList(), editableIds = emptyList(), queuedIds = emptyList(), offersSideChat = false, model = null, effort = null, consumption = null, suggestions = emptyList(),
            commands = emptyList(), endedCodes = listOf("f9vu", "j2sd"),
        )
        assertEquals(SessionCodes(listOf("f9vu"), listOf("j2sd")), sessionCodes(listOf(writer), detail))
        assertEquals(SessionCodes(emptyList(), listOf("f9vu", "j2sd")), sessionCodes(emptyList(), detail))
        assertEquals(SessionCodes(emptyList(), emptyList()), sessionCodes(listOf(testSession("other")), null))
    }

    @Test fun textWithoutAKnownCodeIsNotLookedThrough() {
        val codes = SessionCodes(listOf("f9vu"), listOf("j2sd"))
        fun spans(text: String) = listOf(Span(text, false, false, false, false, null, null))
        assertFalse(mayLink(spans("nothing here"), codes))
        assertTrue(mayLink(spans("ask f9vu"), codes))
        assertTrue(mayLink(spans("j2sd"), codes))
    }

    @Test fun whenASessionRanLeavesOutAnEndThatIsNotKnown() {
        val time = { at: Long -> "at $at" }
        assertEquals("at 1 – at 9", summary.ran(time))
        assertEquals("at 1", summary.copy(endedMs = null).ran(time))
    }
}
