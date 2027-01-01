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
import io.github.aikawa9376.tsumugi.core.HeldStartEntry
import io.github.aikawa9376.tsumugi.core.PendingQuestion
import io.github.aikawa9376.tsumugi.core.PreviousReply
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.PullFeedbackSummary
import io.github.aikawa9376.tsumugi.core.PullRequest
import java.time.Instant
import java.time.ZoneId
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
        listOf(CatchUpGroup(null, "Other work", listOf(question), listOf(report), emptyList(), listOf(event))),
    )
    private val ready = CatchUpState().beginRead(source).read(snapshot, 100)

    private val now = Instant.parse("2026-12-25T22:36:00Z")
    private val zone = ZoneId.of("Asia/Tokyo")
    private val times = CatchUpTimes(now, zone, use24Hour = true)

    @Test fun shortTimesUseLocalDayAndYearBoundaries() {
        assertEquals("7:36", times.format(now.toEpochMilli()))
        assertEquals("12/25 23:59", times.format(Instant.parse("2026-12-25T14:59:00Z").toEpochMilli()))
        assertEquals("2025/12/31 23:59", times.format(Instant.parse("2025-12-31T14:59:00Z").toEpochMilli()))
        assertEquals("7:36 AM", CatchUpTimes(now, zone, use24Hour = false).format(now.toEpochMilli()))
    }

    @Test fun summaryShowsCoverageOrConfirmationAndPrefersSnapshotTime() {
        val period = snapshot.copy(
            coverageStartedAtMs = now.minusSeconds(1200).toEpochMilli().toULong(),
            acknowledgedAtMs = now.minusSeconds(600).toEpochMilli().toULong(),
            snapshotAtMs = now.toEpochMilli().toULong(),
        )
        assertEquals("Since 7:26 · Updated 7:36", times.summary(period, 0L))
        assertEquals("Since 7:16 · Updated 7:36", times.summary(period.copy(checkpoint = 0uL), null))
        val undated = period.copy(acknowledgedAtMs = null, snapshotAtMs = null)
        assertEquals("Since confirmation #2 · Updated 7:36", times.summary(undated, now.toEpochMilli()))
        assertEquals("Since confirmation #2", times.summary(undated, null))
    }

    @Test fun acknowledgmentIsVisibleOnlyWithABoundaryOrWhileConfirming() {
        val empty = ready.beginRead(source).read(snapshot.copy(through = 2uL, groups = emptyList()), 100)
        val pending = ready.beginAck(source, 7uL)
        assertEquals(false, empty.showAcknowledgment(empty.confirmation(source)))
        assertEquals(true, ready.showAcknowledgment(ready.confirmation(source)))
        assertEquals(true, pending.showAcknowledgment(pending.confirmation(source)))
    }

    @Test fun previousRepliesAloneKeepTheGroupAndCountQuietlyUntilAcknowledged() {
        val old = PreviousReply("Planner", 15uL, "**Done**", "Before the tidy", "f9vu")
        val group = CatchUpGroup("p", "Project", emptyList(), emptyList(), listOf(old), emptyList())
        val review = ready.copy(snapshot = snapshot.copy(groups = listOf(group)))
        val shown = review.items(source, Screen(), emptyList())
        assertEquals(listOf(group), shown.groups)
        assertEquals(1, shown.previousReplies)
        assertEquals(0, shown.reports)
        assertEquals(CatchUpBadge(1, false), shown.badge)
        assertEquals(CatchUpDestination.Ended("f9vu"), old.destination())
        val after = review.beginAck(source, 7uL).acknowledged(7uL, 8uL).items(source, Screen(), emptyList())
        assertEquals(emptyList<CatchUpGroup>(), after.groups)
        assertNull(after.badge)
    }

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

    @Test fun botPicturesFollowListedQuestionsAndResumedSessionsOnly() {
        val bot = testSession(question.session, code = "f9vu").copy(botId = "bot")
        val sessions = mapOf(bot.session to bot)
        val resumed = event.copy(issue = null, session = "gone", sessionCode = "f9vu")
        assertEquals("bot", question.destination("machine").botId(sessions))
        assertEquals("bot", resumed.destination(listOf(bot)).botId(sessions))
        assertNull(question.destination("machine").botId(mapOf(bot.session to bot.copy(botId = null))))
        assertNull(resumed.destination(emptyList()).botId(sessions))
        assertNull(event.destination(listOf(bot)).botId(sessions))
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

    @Test fun badgeCountsOnlyTheItemsStillShown() {
        val group = snapshot.groups.single().copy(lessons = listOf(lesson(1uL)))
        val review = ready.copy(snapshot = snapshot.copy(groups = listOf(group)))
        val held = HeldStartEntry(
            id = "held", name = "Build", profile = "Main", agentKey = "claude",
            reading = "Low", resetsMs = 100uL, paused = false, noConfiguredFallbacks = false, issue = null, opener = null,
            wait = 1uL, questions = listOf(PendingQuestion("", "Wait?", emptyList(), false, true, secrets = emptyList())),
        )
        val pull = PullRequest("org/repo", 1uL, "Build", "url", "Open", MobileStatusTone.IDLE)
        val failed = PullFeedbackSummary(listOf("a", "b"), pull, 0uL, false)
        val screen = Screen(
            sessions = listOf(testSession(question.session, prompt = Prompt.Question(1uL, emptyList()))),
            heldStarts = listOf(held, held.copy(paused = true)),
        )
        val inbox = listOf(failed, failed.copy(failedChecks = emptyList()))
        assertEquals(CatchUpBadge(6, true), review.items(source, screen, inbox).badge)
        assertEquals(CatchUpBadge(4, true), review.items(null, screen, inbox).badge)
        assertEquals(CatchUpBadge(1, true), CatchUpState().items(source, screen, emptyList()).badge)
        assertEquals(CatchUpBadge(1, true), CatchUpState().items(source, Screen(), inbox).badge)
        assertEquals(CatchUpBadge(3, true), review.items(source, Screen(), emptyList()).badge)
        val ack = review.beginAck(source, 7uL).acknowledged(7uL, 7uL)
        assertEquals(CatchUpBadge(1, false), ack.items(source, Screen(), emptyList()).badge)
        val settled = ack.lessonSettled(1uL)
        assertNull(settled.items(source, Screen(), emptyList()).badge)
        assertEquals(CatchUpBadge(1, true), settled.items(source, screen.copy(heldStarts = emptyList()), emptyList()).badge)
    }

    @Test fun onlyTheVisibleLabelIsCapped() {
        assertNull(CatchUpState().items(source, Screen(), emptyList()).badge)
        for (count in listOf(1, 99, 100, 101)) {
            val group = snapshot.groups.single().copy(events = List(count - 1) { event.copy(kind = CatchUpEventKind.TASK_COMPLETED) })
            val badge = ready.copy(snapshot = snapshot.copy(groups = listOf(group))).items(source, Screen(), emptyList()).badge
            assertEquals(CatchUpBadge(count, false), badge)
            assertEquals(if (count > 99) "99+" else count.toString(), badge?.label)
        }
    }

    @Test fun automaticReadsRespectFreshnessAndAcknowledgment() {
        assertEquals(true, CatchUpState().shouldRead(source, 0, overview = true))
        assertEquals(false, ready.shouldRead(null, 60100, overview = true))
        assertEquals(false, ready.shouldRead(source, 60099, overview = true))
        assertEquals(true, ready.shouldRead(source, 60100, overview = true))
        assertEquals(false, ready.shouldRead(source, 30099, overview = false))
        assertEquals(true, ready.shouldRead(source, 30100, overview = false))
        for (status in listOf(CatchUpStatus.Loading, CatchUpStatus.Unsupported, CatchUpStatus.Confirming, CatchUpStatus.Confirmed(true))) {
            val review = ready.copy(status = status)
            assertEquals(false, review.shouldRead(source, 60100, overview = false))
            assertEquals(status is CatchUpStatus.Confirmed, review.shouldRead(source, 60100, overview = true))
        }
    }
}
