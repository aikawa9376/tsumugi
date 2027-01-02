package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.*
import org.junit.Assert.assertEquals
import org.junit.Test

class ProjectsTest {
    private val section = ProjectSection("", emptyList())
    private val detail = ProjectDetail("", "", section, section, emptyList(), section, section, emptyList())
    private fun project(
        name: String, replies: UInt = 0u, running: UInt = 0u, archived: Boolean = false,
        queued: UInt = 0u, active: List<IssueEntry> = emptyList(),
    ) = ProjectStatus(
        detail, name, name, archived, IssueCounts(0u, queued, running, 0u, 0u, 0u, 0u, 0u), replies, active,
    )

    @Test
    fun replies_then_running_tasks_break_ties_and_quiet_rows_keep_host_order_without_status() {
        val rows = projectRows(listOf(
            project("z"), project("a"), project("run", running = 3u), project("ask", 1u),
            project("both", 1u, 2u, true), project("first", 2u), project("old", archived = true, queued = 1u),
        ))
        assertEquals(listOf("first", "both", "ask", "run", "z", "a"), rows.map { it.id })
        assertEquals(listOf(true, true, true, true, false, false), rows.map { it.hasActivity })
    }

    @Test
    fun missing_empty_and_archived_only_are_distinct() {
        assertEquals(ProjectListState.Missing, projectListState(null, 0))
        assertEquals(ProjectListState.Empty, projectListState(0, 0))
        assertEquals(ProjectListState.ArchivedOnly, projectListState(0, 1))
    }

    @Test
    fun overview_skips_session_only_work_and_keeps_queued_archives() {
        val queued = project("queue", archived = true, queued = 1u)
        assertEquals(listOf(queued), overviewProjects(listOf(project("session", 1u), queued)))
    }

    @Test
    fun four_tasks_fit_and_a_fifth_reserves_the_last_row_for_overflow() {
        val tasks = listOf(StatusTone.Idle, StatusTone.Working, StatusTone.Working, StatusTone.Idle, StatusTone.Attention)
        assertEquals(4, taskPreview(tasks.take(4)) { it }.size)
        assertEquals(listOf(StatusTone.Attention, StatusTone.Working, StatusTone.Working), taskPreview(tasks) { it })
    }
}
