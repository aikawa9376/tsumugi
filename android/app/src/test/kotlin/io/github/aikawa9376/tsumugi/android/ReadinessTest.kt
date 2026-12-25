package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.LastKnownWhy
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ReadinessCheck
import io.github.aikawa9376.tsumugi.core.ReadinessKind
import io.github.aikawa9376.tsumugi.core.ReadinessLine
import io.github.aikawa9376.tsumugi.core.ReadinessLink
import io.github.aikawa9376.tsumugi.core.ReadinessOutcome
import io.github.aikawa9376.tsumugi.core.ReadinessSnapshot
import io.github.aikawa9376.tsumugi.core.ReadinessSource
import io.github.aikawa9376.tsumugi.core.ReadinessTarget
import io.github.aikawa9376.tsumugi.core.ReadinessTone
import io.github.aikawa9376.tsumugi.core.ReadinessView
import io.github.aikawa9376.tsumugi.core.ReadinessWorktree
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadinessTest {
    private fun check(
        kind: ReadinessKind = ReadinessKind.GATE,
        tone: ReadinessTone? = ReadinessTone.OKAY,
        source: ReadinessSource = ReadinessSource.Read,
        links: List<ReadinessLink> = emptyList(),
        linksUnreadable: String? = null,
        logOnDesktop: Boolean = false,
    ) = ReadinessCheck(kind, "Label", "Words", tone, source, links, linksUnreadable, logOnDesktop)

    private fun snapshot(
        checks: List<ReadinessCheck> = emptyList(),
        path: String = "/work/a",
        worktrees: List<ReadinessWorktree> = emptyList(),
        readAtMs: ULong = 1_000uL,
        blockers: UInt = 0u,
        warnings: UInt = 0u,
        head: String? = "0123456789abcdef",
    ) = ReadinessSnapshot(
        path, ReadinessTarget.WORKTREE, head, readAtMs, blockers, warnings, null, false, checks, worktrees,
    )

    private fun line(text: String, tone: ReadinessTone?, confirmed: Boolean) = ReadinessLine(text, tone, confirmed)

    private fun current(snapshot: ReadinessSnapshot) = ReadinessView.Current(snapshot, refreshing = false)

    private fun lastKnown(snapshot: ReadinessSnapshot, why: LastKnownWhy = LastKnownWhy.Disconnected) =
        ReadinessView.LastKnown(snapshot, snapshot.readAtMs, why, refreshing = false)

    private fun issue(folder: String?) =
        IssueEntry(1uL, "id1", "Task", "", "open", "open", "Open", MobileStatusTone.IDLE, "normal", emptyList(), emptyList(), emptyList(), null, null, null, emptyList(), folder, emptyList(), false, null)

    // --- entry points

    @Test
    fun a_session_offers_readiness_for_its_working_directory_and_none_without_one() {
        assertEquals("/work/a", sessionReadinessPlace(testSession("s", cwd = "/work/a", name = "Fix"))?.path)
        assertEquals("Fix", sessionReadinessPlace(testSession("s", cwd = "/work/a", name = "Fix"))?.title)
        assertNull(sessionReadinessPlace(testSession("s", cwd = "")))
        assertNull(sessionReadinessPlace(testSession("s", cwd = "  ")))
        assertNull(sessionReadinessPlace(testSession("s", cwd = "/bots/b", offersReadiness = false)))
    }

    @Test
    fun a_project_task_offers_readiness_for_its_folder_and_returns_to_it() {
        val place = taskReadinessPlace(issue("/tasks/1"))!!
        assertEquals("/tasks/1", place.path)
        assertEquals("id1", place.issue)
        assertNull(taskReadinessPlace(issue(null)))
        assertNull(taskReadinessPlace(issue("")))
    }

    @Test
    fun a_place_survives_being_saved_with_its_text() {
        val place = ReadinessPlace("/tasks/1", "Fix: a title", "id1")
        assertEquals(place, ReadinessPlace.decoded(place.encoded()))
        val plain = ReadinessPlace("/work/a", "Name")
        assertEquals(plain, ReadinessPlace.decoded(plain.encoded()))
        assertNull(ReadinessPlace.decoded("nonsense"))
    }

    @Test
    fun back_leaves_a_worktree_for_its_task_and_the_task_for_its_details() {
        val task = ReadinessPlace("/tasks/1", "Task", "id1")
        val worktree = ReadinessPlace("/tasks/1/api", "api")
        val opened = readinessOpened(listOf(task), worktree)
        assertEquals(listOf(task, worktree), opened)
        assertEquals(opened, readinessOpened(opened, worktree))
        val (afterWorktree, shown) = readinessClosed(opened)
        assertEquals(listOf(task), afterWorktree)
        assertNull(shown)
        val (afterTask, details) = readinessClosed(afterWorktree)
        assertTrue(afterTask.isEmpty())
        assertEquals("id1", details)
    }

    @Test
    fun the_entry_says_the_counts_once_read_and_nothing_of_a_verdict_before() {
        val read = snapshot(blockers = 1u, warnings = 2u)
        val counts = line("1 blocker, 2 warnings", ReadinessTone.BLOCKER, true)
        assertEquals(
            ReadinessEntryNote("1 blocker, 2 warnings", ReadinessMark.Blocker),
            readinessEntryNote(current(read), counts),
        )
        assertEquals(
            ReadinessMark.Muted,
            readinessEntryNote(lastKnown(read), line("1 blocker when last read", ReadinessTone.BLOCKER, false))!!.mark,
        )
        assertNull(readinessEntryNote(ReadinessView.Loading, line("Reading merge readiness…", null, false)))
        assertNull(readinessEntryNote(ReadinessView.Failed("The work machine is disconnected"), line("x", null, false)))
    }

    @Test
    fun a_work_machine_that_needs_an_update_is_told_so_by_the_entry() {
        val note = readinessEntryNote(ReadinessView.Unsupported, line("Update Tsumugi on the work machine", null, false))!!
        assertEquals("Update Tsumugi on the work machine", note.text)
        assertEquals(ReadinessMark.Muted, note.mark)
    }

    // --- headline

    @Test
    fun the_headline_is_green_only_for_a_current_reading_with_nothing_to_attend_to() {
        val read = snapshot()
        val ready = line("Ready to merge", ReadinessTone.OKAY, true)
        assertEquals(ReadinessMark.Okay, readinessHeader(current(read), ready, 2_000L).mark)
        // The same words of a view that is not current are never green.
        assertEquals(ReadinessMark.Muted, readinessHeader(lastKnown(read), ready, 2_000L).mark)
        assertEquals(
            ReadinessMark.Muted,
            readinessHeader(current(read), line("Ready to merge", ReadinessTone.OKAY, false), 2_000L).mark,
        )
    }

    @Test
    fun a_current_headline_with_counts_is_red_for_blockers_and_amber_for_warnings() {
        val read = snapshot(blockers = 1u)
        assertEquals(
            ReadinessMark.Blocker,
            readinessHeader(current(read), line("1 blocker", ReadinessTone.BLOCKER, true), 2_000L).mark,
        )
        assertEquals(
            ReadinessMark.Warning,
            readinessHeader(current(read), line("2 warnings", ReadinessTone.WARNING, true), 2_000L).mark,
        )
    }

    @Test
    fun a_pending_check_and_headline_are_working_blue_and_never_green_or_amber_when_not_current() {
        val read = snapshot(warnings = 1u)
        assertEquals(
            ReadinessMark.Pending,
            readinessHeader(current(read), line("1 pending", ReadinessTone.PENDING, true), 2_000L).mark,
        )
        assertEquals(ReadinessMark.Muted, readinessMark(ReadinessTone.PENDING, false))
        val rows = readinessRows(snapshot(listOf(check(tone = ReadinessTone.PENDING))), true, emptyList(), true)
        assertEquals(listOf(ReadinessMark.Pending), rows.map { it.mark })
        assertEquals(listOf("Pending"), rows.map { it.status })
        val old = readinessRows(snapshot(listOf(check(tone = ReadinessTone.PENDING))), false, emptyList(), true)
        assertEquals(listOf(ReadinessMark.Pending), old.map { it.mark })
        assertEquals(listOf("Pending when last read"), old.map { it.status })
    }

    @Test
    fun a_last_known_headline_says_when_it_was_read_and_why_it_may_be_old_and_is_muted() {
        val read = snapshot(readAtMs = 1_000uL, blockers = 1u)
        val header = readinessHeader(
            lastKnown(read, LastKnownWhy.Away), line("1 blocker when last read", ReadinessTone.BLOCKER, false), 1_000L + 5 * 60_000L,
        )
        assertEquals(ReadinessMark.Muted, header.mark)
        assertEquals("As of 5 min ago · the app was left since it was read", header.caption)
        assertEquals("01234567", header.head)
        assertEquals("1 blocker when last read", header.text)
    }

    @Test
    fun a_current_headline_says_when_it_was_read_and_for_which_commit() {
        val header = readinessHeader(current(snapshot(readAtMs = 1_000uL)), line("Ready to merge", ReadinessTone.OKAY, true), 1_000L)
        assertEquals("Read just now", header.caption)
        assertEquals("01234567", header.head)
        assertNull(readinessHeader(current(snapshot(head = null)), line("x", null, true), 1_000L).head)
    }

    @Test
    fun a_loading_failed_or_unsupported_view_has_no_verdict_and_only_loading_refreshes() {
        val loading = readinessHeader(ReadinessView.Loading, line("Reading merge readiness…", null, false), 0L)
        assertTrue(loading.refreshing)
        assertEquals(ReadinessMark.Muted, loading.mark)
        val unsupported = readinessHeader(ReadinessView.Unsupported, line("Update Tsumugi on the work machine", null, false), 0L)
        assertFalse(unsupported.refreshing)
        assertEquals("Update Tsumugi on the work machine", unsupported.text)
        assertNull(unsupported.caption)
        assertEquals(ReadinessMark.Muted, readinessHeader(ReadinessView.Failed("no"), line("no", null, false), 0L).mark)
    }

    @Test
    fun every_reason_a_reading_is_old_has_words() {
        val reasons = listOf(
            LastKnownWhy.Disconnected, LastKnownWhy.Away, LastKnownWhy.Reconnected,
            LastKnownWhy.ReadFailed("timed out"), LastKnownWhy.HostUnsupported,
        ).map(::lastKnownReason)
        assertEquals(reasons.size, reasons.toSet().size)
        assertTrue(reasons.all { it.isNotBlank() })
        assertTrue(lastKnownReason(LastKnownWhy.ReadFailed("timed out")).contains("timed out"))
    }

    // --- rows

    @Test
    fun a_row_that_was_not_read_is_never_shown_as_passed_and_each_says_what_it_is() {
        val rows = readinessRows(
            snapshot(
                listOf(
                    check(tone = null, source = ReadinessSource.NotConfigured),
                    check(tone = null, source = ReadinessSource.NotApplicable),
                    check(tone = null, source = ReadinessSource.Unavailable("GitHub is unreachable")),
                ),
            ),
            confirmed = true, sessions = emptyList(), reviewSupported = true,
        )
        assertEquals(listOf("Not set up", "n/a", "Could not be read: GitHub is unreachable"), rows.map { it.status })
        assertTrue(rows.all { it.mark == ReadinessMark.Muted })
        assertTrue(rows.all { it.text == null })
        assertEquals(3, rows.map { it.status }.toSet().size)
    }

    @Test
    fun a_read_row_is_green_only_in_a_current_reading() {
        val checks = listOf(check(tone = ReadinessTone.OKAY))
        val confirmed = readinessRows(snapshot(checks), true, emptyList(), true).single()
        assertEquals(ReadinessMark.Okay, confirmed.mark)
        assertEquals("OK", confirmed.status)
        assertEquals("Words", confirmed.text)
        val old = readinessRows(snapshot(checks), false, emptyList(), true).single()
        assertEquals(ReadinessMark.Muted, old.mark)
        assertNotEquals("OK", old.status)
    }

    @Test
    fun a_row_keeps_a_blocker_or_a_warning_when_last_read_and_says_so() {
        val checks = listOf(check(tone = ReadinessTone.BLOCKER), check(tone = ReadinessTone.WARNING))
        val rows = readinessRows(snapshot(checks), false, emptyList(), true)
        assertEquals(listOf(ReadinessMark.Blocker, ReadinessMark.Warning), rows.map { it.mark })
        assertEquals(listOf("Blocker when last read", "Warning when last read"), rows.map { it.status })
        assertEquals(listOf("Blocker", "Warning"), readinessRows(snapshot(checks), true, emptyList(), true).map { it.status })
    }

    @Test
    fun rows_follow_the_order_of_the_host() {
        val rows = readinessRows(
            snapshot(listOf(check(ReadinessKind.GATE), check(ReadinessKind.CONFLICTS), check(ReadinessKind.BASE))),
            true, emptyList(), true,
        )
        assertEquals(listOf("GATE", "CONFLICTS", "BASE"), rows.map { it.key.substringBefore('/') })
    }

    @Test
    fun a_log_on_the_desktop_and_unreadable_links_are_said() {
        val row = readinessRows(
            snapshot(listOf(check(logOnDesktop = true, linksUnreadable = "rate limited"))), true, emptyList(), true,
        ).single()
        assertEquals(listOf("Log is on the desktop", "Links could not be read"), row.notes)
        assertTrue(readinessRows(snapshot(listOf(check())), true, emptyList(), true).single().notes.isEmpty())
    }

    // --- links

    @Test
    fun a_failed_check_opens_its_log_and_a_pull_request_and_review_threads_open_on_github() {
        val actions = readinessActions(
            check(
                links = listOf(
                    ReadinessLink.CheckLog("build", "https://github.com/o/r/actions/runs/1"),
                    ReadinessLink.PullRequest("https://github.com/o/r/pull/2"),
                    ReadinessLink.ReviewThreads("https://github.com/o/r/pull/2"),
                ),
            ),
            snapshot(), emptyList(), true,
        )
        assertEquals(
            listOf(
                ReadinessAction.OpenUrl("Log of build", "https://github.com/o/r/actions/runs/1"),
                ReadinessAction.OpenUrl("Pull request", "https://github.com/o/r/pull/2"),
                ReadinessAction.OpenUrl("Review threads", "https://github.com/o/r/pull/2"),
            ),
            actions,
        )
    }

    @Test
    fun an_address_that_is_not_a_web_address_is_not_opened() {
        val actions = readinessActions(
            check(
                links = listOf(
                    ReadinessLink.PullRequest("javascript:alert(1)"),
                    ReadinessLink.CheckLog("x", "intent://evil"),
                    ReadinessLink.ReviewThreads("file:///etc/passwd"),
                    ReadinessLink.PullRequest(""),
                ),
            ),
            snapshot(), emptyList(), true,
        )
        assertTrue(actions.isEmpty())
    }

    @Test
    fun the_local_review_opens_the_session_review_when_one_lists_the_worktree() {
        val sessions = listOf(testSession("other", cwd = "/work/b"), testSession("mine", cwd = "/work/a"))
        val link = check(kind = ReadinessKind.LOCAL_REVIEW, links = listOf(ReadinessLink.LocalReview(null)))
        assertEquals(
            listOf(ReadinessAction.OpenReview("Open review", "mine")),
            readinessActions(link, snapshot(path = "/work/a"), sessions, reviewSupported = true),
        )
    }

    @Test
    fun the_local_review_says_it_opens_at_the_desktop_when_no_session_or_no_review_is_there() {
        val link = check(kind = ReadinessKind.LOCAL_REVIEW, links = listOf(ReadinessLink.LocalReview(null)))
        val desktop = listOf(ReadinessAction.AtDesktop("Review opens at the desktop"))
        assertEquals(desktop, readinessActions(link, snapshot(path = "/work/a"), emptyList(), true))
        assertEquals(
            desktop,
            readinessActions(link, snapshot(path = "/work/a"), listOf(testSession("mine", cwd = "/work/a")), reviewSupported = false),
        )
    }

    @Test
    fun a_task_worktree_opens_its_own_readiness_named_by_repository_and_branch() {
        val worktree = ReadinessWorktree("/tasks/1/api", "/repos/api", "api", "task/1", 2u, true)
        val actions = readinessActions(
            check(kind = ReadinessKind.TASK_WORKTREES, links = listOf(ReadinessLink.TaskWorktree("/tasks/1/api"))),
            snapshot(worktrees = listOf(worktree)), emptyList(), true,
        )
        assertEquals(listOf(ReadinessAction.OpenWorktree("Open api · task/1", "/tasks/1/api")), actions)
        // A worktree the snapshot does not list is named by its path.
        assertEquals(
            listOf(ReadinessAction.OpenWorktree("Open /tasks/1/web", "/tasks/1/web")),
            readinessActions(
                check(links = listOf(ReadinessLink.TaskWorktree("/tasks/1/web"))), snapshot(), emptyList(), true,
            ),
        )
    }

    @Test
    fun a_task_folder_lists_each_worktree_told_apart_by_repository_branch_and_what_is_unmerged() {
        val rows = readinessWorktrees(
            snapshot(
                worktrees = listOf(
                    ReadinessWorktree("/t/api", "/r/api", "api", "task/1", 3u, true),
                    ReadinessWorktree("/t/web", "/r/web", "web", null, 0u, false),
                    ReadinessWorktree("/t/docs", "/r/docs", "docs", "task/1", null, true),
                ),
            ),
        )
        assertEquals(
            listOf(
                ReadinessWorktreeRow("/t/api", "api · task/1", "3 ahead · unmerged"),
                ReadinessWorktreeRow("/t/web", "web", "0 ahead · nothing unmerged"),
                ReadinessWorktreeRow("/t/docs", "docs · task/1", "ahead unknown · unmerged"),
            ),
            rows,
        )
    }

    // --- reading

    private class Model : ReadinessState {
        var tickets = 0uL
        var wants = true
        var finished = mutableListOf<Triple<ULong, String, ReadinessOutcome>>()
        var aways = 0

        override fun begin(): ULong = ++tickets
        override fun finish(ticket: ULong, generation: String, outcome: ReadinessOutcome): Boolean {
            finished += Triple(ticket, generation, outcome)
            return true
        }
        override fun away() {
            aways++
        }
        override fun wantsRead(live: String?): Boolean = live != null && wants
        var shown: ReadinessView = ReadinessView.Loading
        override fun view(live: String?): ReadinessView = shown
    }

    private fun controller(
        model: Model,
        changes: MutableList<Unit> = mutableListOf(),
        read: suspend (String) -> ReadinessOutcome = { ReadinessOutcome.Failed("none") },
    ) = ReadinessController(model, read, { changes += Unit })

    @Test
    fun a_read_is_begun_and_settled_by_its_own_ticket_over_the_connection_it_was_made_on() {
        val model = Model()
        val changes = mutableListOf<Unit>()
        val read = ReadinessOutcome.Read(snapshot())
        val controller = controller(model, changes) { read }
        assertTrue(runBlocking { controller.read("gen-1") })
        assertEquals(listOf(Triple(1uL, "gen-1", read as ReadinessOutcome)), model.finished)
        assertTrue(changes.size >= 2)
    }

    @Test
    fun nothing_is_read_without_a_live_connection() {
        val model = Model()
        val controller = controller(model)
        assertFalse(runBlocking { controller.read(null) })
        assertEquals(0uL, model.tickets)
    }

    @Test
    fun a_read_on_its_way_is_not_started_again() {
        val model = Model()
        lateinit var controller: ReadinessController
        var second = true
        controller = controller(model) {
            second = controller.read("gen-1")
            ReadinessOutcome.Failed("x")
        }
        assertTrue(runBlocking { controller.read("gen-1") })
        assertFalse(second)
        assertEquals(1uL, model.tickets)
    }

    @Test
    fun a_read_that_throws_is_settled_as_failed_so_the_screen_never_reads_for_ever() {
        val model = Model()
        val controller = controller(model) { throw IllegalStateException("socket closed") }
        runBlocking { controller.read("gen-1") }
        assertEquals(ReadinessOutcome.Failed("socket closed"), model.finished.single().third)
        // And a read can be made again afterwards.
        assertTrue(runBlocking { controller.read("gen-1") })
    }

    @Test
    fun a_cancelled_read_is_not_taken_for_a_failure() {
        val model = Model()
        val controller = controller(model) { throw CancellationException("gone") }
        try {
            runBlocking { controller.read("gen-1") }
        } catch (_: CancellationException) {
        }
        assertTrue(model.finished.isEmpty())
    }

    private class Stop : RuntimeException()

    private fun rounds(controller: ReadinessController, live: String?, visible: Boolean, count: Int): Pair<List<String>, List<Long>> {
        val started = mutableListOf<String>()
        val waits = mutableListOf<Long>()
        try {
            runBlocking {
                controller.keepFresh(live, visible, start = { launch { started += it } }, wait = {
                    waits += it
                    if (waits.size >= count) throw Stop()
                })
            }
        } catch (_: Stop) {
        }
        return started to waits
    }

    @Test
    fun readiness_is_read_on_opening_and_then_at_a_gentle_interval_while_visible_and_live() {
        val model = Model()
        val (started, waits) = rounds(controller(model), "gen-1", visible = true, count = 3)
        // Once when it is wanted, then once after each wait that was over.
        assertEquals(listOf("gen-1", "gen-1", "gen-1"), started)
        assertEquals(listOf(25_000L, 50_000L, 100_000L), waits)
    }

    @Test
    fun timestamps_do_not_reset_the_wait_but_new_results_and_pending_checks_do() {
        val model = Model()
        val pending = snapshot(listOf(check(tone = ReadinessTone.PENDING)), blockers = 1u)
        val readings = listOf(
            snapshot(), snapshot(readAtMs = 2_000uL), snapshot(), snapshot(),
            snapshot(head = "new"), pending, pending, pending.copy(attentionPending = true, checks = emptyList()),
            pending.copy(attentionPending = true, checks = emptyList()),
        ).iterator()
        val waits = mutableListOf<Long>()
        try {
            runBlocking {
                controller(model).keepFresh("gen", true, start = {
                    launch { model.shown = current(readings.next()) }
                }, wait = {
                    waits += it
                    if (!readings.hasNext()) throw Stop()
                })
            }
        } catch (_: Stop) {
        }
        assertEquals(listOf(25L, 50L, 100L, 100L, 25L, 25L, 25L, 25L, 25L), waits.map { it / 1000 })
    }

    @Test(timeout = 5_000L)
    fun a_manual_read_interrupts_a_long_wait_even_when_nothing_changed() {
        val model = Model()
        val controller = controller(model)
        val waits = mutableListOf<Long>()
        try {
            runBlocking {
                controller.keepFresh("gen", true, start = { launch { controller.read(it) } }, wait = {
                    waits += it
                    when (waits.size) {
                        3 -> {
                            launch { controller.read("gen") }
                            awaitCancellation()
                        }
                        4 -> throw Stop()
                    }
                })
            }
        } catch (_: Stop) {
        }
        assertEquals(listOf(25_000L, 50_000L, 100_000L, 25_000L), waits)
        controller.leftForeground()
        assertEquals(listOf(25_000L), rounds(controller, "gen", true, 1).second)
        assertEquals(listOf(25_000L), rounds(controller, "new", true, 1).second)
    }

    @Test
    fun a_reading_that_is_current_is_not_read_again_on_opening() {
        val model = Model().also { it.wants = false }
        val (started, _) = rounds(controller(model), "gen-1", visible = true, count = 1)
        assertTrue(started.isEmpty())
    }

    @Test
    fun nothing_is_read_while_hidden_or_disconnected() {
        val model = Model()
        assertEquals(emptyList<String>() to emptyList<Long>(), rounds(controller(model), "gen-1", visible = false, count = 1))
        assertEquals(emptyList<String>() to emptyList<Long>(), rounds(controller(model), null, visible = true, count = 1))
    }

    @Test
    fun a_work_machine_that_needs_an_update_is_not_read_again_by_the_interval() {
        val model = Model()
        val controller = controller(model) { ReadinessOutcome.Unsupported }
        runBlocking { controller.read("gen-1") }
        // The model itself does not want a read again on the connection that said so.
        model.wants = false
        val (started, waits) = rounds(controller, "gen-1", visible = true, count = 2)
        assertEquals(2, waits.size)
        // It is asked again when the connection is a new one, or by hand.
        assertTrue(started.isEmpty())
        model.wants = true
        val (afterReconnect, _) = rounds(controller, "gen-2", visible = true, count = 1)
        assertEquals(listOf("gen-2"), afterReconnect)
    }

    @Test
    fun leaving_the_foreground_tells_the_model_and_draws_the_screen_again() {
        val model = Model()
        val changes = mutableListOf<Unit>()
        controller(model, changes).leftForeground()
        assertEquals(1, model.aways)
        assertEquals(1, changes.size)
    }
}
