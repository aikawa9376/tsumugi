package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueCounts
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ProjectDetail
import io.github.aikawa9376.tsumugi.core.ProjectRow
import io.github.aikawa9376.tsumugi.core.ProjectSection
import io.github.aikawa9376.tsumugi.core.ProjectStatus
import io.github.aikawa9376.tsumugi.core.ReportEntry
import io.github.aikawa9376.tsumugi.core.ReportOutcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ReportTest {
    private val report = ReportEntry(4uL, 6uL, "Morning brief", "Planner", 20uL, true, "abcd", "issue")
    private val words = ReportOutcome.Read(report, "# Today")
    private val time = { at: Long -> "at $at" }

    @Test fun aPageShowsOnlyTheAnswerToTheReportItLastAskedFor() {
        val first = ReportAsk(4uL, "one")
        val second = ReportAsk(5uL, "one")
        val page = ReportPage().ask(first).ask(second)
        assertNull(page.answered(first, words).outcome)
        val other = ReportOutcome.Read(report.copy(id = 5uL), "Other")
        assertEquals(other, page.answered(second, other).read)
    }

    @Test fun aReportReadStaysThroughAReconnectionAndAFailedOneIsReadAgain() {
        val first = ReportAsk(4uL, "one")
        val again = ReportAsk(4uL, "two")
        val read = ReportPage().ask(first).answered(first, words)
        assertEquals(words, read.ask(again).answered(again, ReportOutcome.Failed("gone")).read)
        val failed = ReportPage().ask(first).answered(first, ReportOutcome.Failed("lost"))
        assertNull(failed.ask(again).outcome)
        assertEquals(words, failed.ask(again).answered(again, words).read)
    }

    @Test fun aReportLeadsToItsListedSessionAndElseToItsIssue() {
        val issue = IssueEntry(
            1uL, "issue", "Brief", "", "done", "done", "Done", MobileStatusTone.DONE, "normal",
            emptyList(), emptyList(), emptyList(), null, null, null, emptyList(), null, emptyList(), false, null,
        )
        val groups = listOf(IssueGroup(GroupKind.PROJECT, "p", "p", "p", null, false, true, listOf(issue)))
        val writer = testSession("writer", code = "abcd")
        assertEquals(CatchUpDestination.Session("writer"), report.source(listOf(testSession("other"), writer), groups))
        assertEquals(CatchUpDestination.Issue("issue"), report.source(listOf(testSession("other")), groups))
        assertNull(report.source(emptyList(), emptyList()))
        assertNull(report.copy(sessionCode = null, issue = null).source(listOf(testSession("other")), groups))
    }

    @Test fun aProjectWithoutReportsHasNoSectionAndAFoldedOneNamesTheNewest() {
        assertNull(reportsSummary(emptyList(), time))
        assertEquals("1 report · 1 unread · Morning brief (at 20)", reportsSummary(listOf(report), time))
        val read = report.copy(unread = false)
        assertEquals(
            "2 reports · Morning brief (at 20)",
            reportsSummary(listOf(read, read.copy(id = 3uL, title = "Older")), time),
        )
        assertEquals("Planner · at 20", report.said(time))
        assertEquals("at 20", read.copy(bot = null).said(time))
    }

    @Test fun aReportIsDrawnAsTheOneBotOfItsNameThatItsProjectHas() {
        val none = ProjectSection("", emptyList())
        fun project(id: String, vararg bots: Pair<String, String>) = ProjectStatus(
            ProjectDetail("", "", none, none, emptyList(), none,
                ProjectSection("", bots.map { (bot, name) -> ProjectRow(bot, name, "", MobileStatusTone.IDLE) }), emptyList()),
            id, id, false, IssueCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u), 0u, emptyList(),
        )
        val projects = listOf(project("p", "one" to "Planner"), project("q", "two" to "Planner"))
        assertEquals("one", report.writer(projects, "p"))
        assertEquals("two", report.writer(projects, "q"))
        // Two bots of one name: the picture of the wrong one would mislead.
        assertNull(report.writer(projects, null))
        assertNull(report.copy(bot = null).writer(projects, "p"))
        assertNull(report.copy(bot = "Gone").writer(projects, "p"))
    }
}
