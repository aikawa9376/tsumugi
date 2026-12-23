package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.CatchUpEvent
import io.github.aikawa9376.tsumugi.core.CatchUpEventKind
import io.github.aikawa9376.tsumugi.core.CatchUpGroup
import io.github.aikawa9376.tsumugi.core.CatchUpQuestion
import io.github.aikawa9376.tsumugi.core.CatchUpSnapshot
import io.github.aikawa9376.tsumugi.core.CatchUpTrigger
import io.github.aikawa9376.tsumugi.core.LessonEdit
import io.github.aikawa9376.tsumugi.core.LessonEntry
import io.github.aikawa9376.tsumugi.core.LessonOutcome
import io.github.aikawa9376.tsumugi.core.LessonPlace
import io.github.aikawa9376.tsumugi.core.LessonPlaceChoice
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ReportEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CatchUpTest {
    private val source = CatchUpSource("machine", 1, "connection")
    private val event = CatchUpEvent(
        7uL, 20uL, CatchUpEventKind.TASK_FAILED, "#206 Catch Up", "Failed",
        MobileStatusTone.ERROR, "Done", MobileStatusTone.DONE, "hidden-issue", null, null, null, null,
    )
    private val question = CatchUpQuestion("session-id", "Question", "waiting for input")
    private val report = ReportEntry(4uL, 6uL, "Morning brief", "Planner", 20uL, true, "abcd", null)
    private val snapshot = CatchUpSnapshot(
        2uL, 7uL, 1uL, 2uL, 20uL, null, null,
        listOf(CatchUpGroup(null, "Other work", listOf(question), listOf(report), listOf(event))),
    )
    private val ready = CatchUpState().beginRead(source).read(snapshot, 100)

    @Test fun confirmationUsesOnlyTheDisplayedBoundaryAndPreservesQuestions() {
        val pending = ready.beginAck(source, 7uL)
        assertEquals(7uL, pending.ackBoundary(source))
        val finished = pending.acknowledged(7uL, 8uL)
        assertEquals(CatchUpStatus.Confirmed(more = true), finished.status)
        val group = requireNotNull(finished.snapshot).groups.single()
        assertEquals(emptyList<CatchUpEvent>(), group.events)
        assertEquals(emptyList<ReportEntry>(), group.reports)
        assertEquals(listOf(question), group.questions)
    }

    private fun lesson(id: ULong) = LessonEntry(
        id, "Run tests through xtask", "Bare cargo test reaches the live socket.", LessonPlace.OBSIDIAN,
        "#318 Lessons · Task report", 30uL,
        listOf(LessonPlaceChoice(LessonPlace.OBSIDIAN, "Obsidian"), LessonPlaceChoice(LessonPlace.PROJECT_RESOURCE, "Project memo")),
    )

    @Test fun lessonsSettleFromCatchUpAndLeaveTheList() {
        val taught = snapshot.copy(groups = snapshot.groups.map { it.copy(lessons = listOf(lesson(1uL), lesson(2uL))) })
        val shown = CatchUpState().beginRead(source).read(taught, 100)
        // Saving as recommended asks with the words and place the work host chose.
        assertEquals(
            LessonEdit("Run tests through xtask", "Bare cargo test reaches the live socket.", LessonPlace.OBSIDIAN),
            lesson(1uL).asRecommended(),
        )
        val settled = shown.lessonSettled(1uL)
        assertEquals(listOf(2uL), requireNotNull(settled.snapshot).groups.single().lessons.map { it.id })
        assertEquals(CatchUpStatus.Ready, settled.status)
        // An acknowledgment lets reports and events go, and the pending lessons stay.
        val acknowledged = settled.beginAck(source, 7uL).acknowledged(7uL, 7uL)
        assertEquals(listOf(2uL), requireNotNull(acknowledged.snapshot).groups.single().lessons.map { it.id })
        assertNull(LessonOutcome.Settled.problem())
        assertEquals("No vault", LessonOutcome.Refused("No vault").problem())
        assertEquals("Update Tsumugi on the work machine to save lessons.", LessonOutcome.Unsupported.problem())
    }

    @Test fun disconnectionRetainsTheSnapshotAndRequiresRefreshBeforeAnotherAcknowledgment() {
        val pending = ready.beginAck(source, 7uL)
        val disconnected = pending.connection(null)
        assertEquals(snapshot, disconnected.snapshot)
        assertEquals(100L, disconnected.lastFetchMs)
        assertEquals(CatchUpStatus.Failed("The connection changed before acknowledgment was confirmed."), disconnected.status)
        assertNull(disconnected.ackBoundary(source))
        assertEquals(disconnected, disconnected.acknowledged(7uL, 7uL))
        assertNull(disconnected.ackBoundary(source.copy(generation = "replacement")))
        assertNull(pending.ackBoundary(source.copy(machine = "other machine")))
    }

    @Test fun anEarlierRenderedBoundaryCannotConfirmANewerSnapshot() {
        val refreshed = ready.beginRead(source).read(snapshot.copy(through = 8uL), 200)
        assertNull(refreshed.beginAck(source, 7uL).ackBoundary(source))
        assertEquals(8uL, refreshed.beginAck(source, 8uL).ackBoundary(source))
    }

    @Test fun unsupportedEmptyAndFailedReadsStayDistinct() {
        assertEquals(CatchUpStatus.Initial, CatchUpState().status)
        val asking = CatchUpState().beginRead(source)
        assertEquals(CatchUpStatus.Loading, asking.status)
        assertEquals(CatchUpStatus.Unsupported, asking.read(null, 100).status)
        val empty = asking.read(snapshot.copy(through = 2uL, groups = emptyList()), 100)
        assertEquals(CatchUpStatus.Ready, empty.status)
        assertNull(empty.confirmation(source))
        val failed = empty.beginRead(source).failed("Read failed")
        assertEquals(CatchUpStatus.Failed("Read failed"), failed.status)
        assertEquals(100L, failed.lastFetchMs)
    }

    @Test fun routesAnIssueByIdAndAQuestionToTheConversationPage() {
        assertEquals(CatchUpDestination.Issue("hidden-issue"), event.destination(emptyList()))
        val destination = question.destination(source.machine)
        assertEquals(SessionKey("machine", "session-id"), destination.session)
        assertEquals(DetailPage.Conversation, destination.page)
        assertEquals(CatchUpDestination.Pull("https://example.org/pull/2"), event.copy(
            issue = null, url = "https://example.org/pull/2",
        ).destination(emptyList()))
    }

    @Test fun routesASessionThatEndedToItsSummary() {
        val failed = event.copy(issue = null, session = "gone", sessionCode = "f9vu")
        val listed = testSession("gone", code = "f9vu")
        assertEquals(CatchUpDestination.Session("gone"), failed.destination(listOf(listed)))
        assertEquals(CatchUpDestination.Ended("f9vu"), failed.destination(listOf(testSession("other", code = "j2sd"))))
        assertEquals(CatchUpDestination.Session("again"), failed.destination(listOf(testSession("again", code = "f9vu"))))
        assertNull(failed.copy(sessionCode = null).destination(emptyList()))
    }

    @Test fun aReportOpensItsPageByItsId() {
        assertEquals(CatchUpDestination.Report(4uL), report.destination())
    }

    @Test fun aTaskAnEventStartedOpensItselfAndItsPullRequestSeparately() {
        assertNull(event.trigger)
        val trigger = CatchUpTrigger("Failed check · o/r#2 · build", "https://example.org/pull/2", "Investigate only", "A missing import")
        assertEquals(CatchUpDestination.Issue("hidden-issue"), event.copy(trigger = trigger).destination(emptyList()))
        assertEquals(CatchUpDestination.Pull("https://example.org/pull/2"), trigger.destination())
    }
}
