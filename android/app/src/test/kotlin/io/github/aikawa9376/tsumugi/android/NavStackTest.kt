package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NavStackTest {
    private val sessions = NavEntry.Sessions
    private val overview = NavEntry.Overview
    private val projects = NavEntry.Projects
    private val catchUp = NavEntry.CatchUp
    private val issues = NavEntry.Issues()
    private val project = NavEntry.Project("p")
    private val a = NavEntry.Session("a")
    private val b = NavEntry.Session("b")
    private val c = NavEntry.Session("c")
    private val home = NavEntry.Settings()
    private val general = NavEntry.Settings(SettingsRoute.General)

    private fun stack(vararg entries: NavEntry) = NavStack(entries.toList())

    private fun readiness(path: String, issue: String? = null) = NavEntry.Readiness(ReadinessPlace(path, path, issue))

    /** What is shown after each step back, until there is none. */
    private fun NavStack.wayBack(): List<NavEntry> =
        generateSequence(this) { if (it.canGoBack()) it.back() else null }.drop(1).map { it.current }.toList()

    @Test
    fun back_returns_through_the_screens_a_session_was_opened_from() {
        assertEquals(listOf(catchUp, overview, sessions), stack(sessions, overview).push(catchUp).push(a).wayBack())
        assertEquals(listOf(project, projects), stack(projects).push(project).push(a).wayBack())
        assertEquals(listOf(NavEntry.Report(1), catchUp), stack(catchUp).push(NavEntry.Report(1)).push(a).wayBack())
        assertEquals(
            listOf(readiness("/t"), issues),
            stack(issues).push(readiness("/t")).push(a.copy(page = DetailPage.Review)).wayBack(),
        )
        assertEquals(listOf(a, sessions), stack(sessions, a).push(b).wayBack())
        assertEquals(listOf(catchUp), stack(catchUp).push(b).wayBack())
    }

    @Test
    fun opening_the_screen_just_before_goes_back_to_it() {
        assertEquals(stack(sessions, a), stack(sessions, a, b).push(a))
        assertEquals(stack(sessions), stack(sessions, overview).push(sessions))
        assertEquals(stack(sessions, a), stack(sessions, a).push(a))
    }

    @Test
    fun a_screen_opened_again_is_in_the_history_once() {
        assertEquals(stack(sessions, b, c, a), stack(sessions, a, b, c).push(a))
    }

    @Test
    fun a_page_asked_of_a_session_is_opened_once_and_not_when_it_is_come_back_to() {
        val review = a.copy(page = DetailPage.Review)
        assertEquals(stack(sessions, review), stack(sessions, a).push(review))
        assertEquals(stack(sessions, review), stack(sessions, review).push(a))
        assertEquals(stack(sessions, review), stack(sessions, a, b).push(review))
        assertEquals(stack(sessions, a), stack(sessions, review).pageOpened())
        assertEquals(stack(sessions, a, b), stack(sessions, review).push(b))
    }

    @Test
    fun the_drawer_keeps_one_visit_of_each_screen() {
        val visited = listOf(overview, projects, issues, overview).fold(NavStack()) { at, to -> at.switchTopLevel(to) }
        assertEquals(stack(sessions, projects, NavEntry.Issues(), overview), visited)
        assertEquals(listOf(issues, projects, sessions), visited.wayBack())
    }

    @Test
    fun the_drawer_does_nothing_on_the_screen_that_is_shown() {
        val tasks = NavEntry.Issues(IssueFilter.Tasks)
        for (at in listOf(sessions, overview, projects, tasks, home)) {
            assertEquals(stack(at), stack(at).switchTopLevel(if (at == tasks) issues else at))
        }
        assertEquals(stack(sessions, a), stack(sessions, a).switchTopLevel(sessions))
    }

    @Test
    fun projects_in_the_drawer_lists_them_and_leaves_no_open_project_behind() {
        assertEquals(stack(projects), stack(projects, project).switchTopLevel(projects))
        assertEquals(stack(issues, projects), stack(projects, project, issues).switchTopLevel(projects))
        assertEquals(listOf(project, projects), stack(projects, project).switchTopLevel(issues).wayBack())
    }

    @Test
    fun the_filter_of_the_issues_is_no_step_and_the_drawer_returns_to_it() {
        val tasks = NavEntry.Issues(IssueFilter.Tasks)
        val filtered = stack(sessions, issues).filter(IssueFilter.Tasks)
        assertEquals(stack(sessions, tasks), filtered)
        val away = filtered.switchTopLevel(overview)
        assertEquals(stack(sessions, overview, tasks), away.switchTopLevel(away.issues))
        assertEquals(issues, NavStack().issues)
        assertEquals(stack(overview), stack(overview).filter(IssueFilter.Tasks))
    }

    @Test
    fun settings_go_one_page_at_a_time_and_back_to_a_page_they_came_through() {
        val mcp = NavEntry.Settings(SettingsRoute.Mcp)
        val form = NavEntry.Settings(SettingsRoute.McpForm(McpFrom.List))
        val opened = stack(sessions).switchTopLevel(home).settings(SettingsRoute.Mcp)
            .settings(SettingsRoute.McpForm(McpFrom.List)).settings(SettingsRoute.McpReview(McpFrom.List))
        assertEquals(listOf(form, mcp, home, sessions), opened.wayBack())
        assertEquals(stack(sessions, home, mcp), opened.settings(SettingsRoute.Mcp))
        assertEquals(stack(sessions, home), opened.switchTopLevel(home))
        assertEquals(listOf(a, sessions), stack(sessions, a).settings(SettingsRoute.General).wayBack())
        assertEquals(stack(sessions, a, general), stack(general, sessions, a).settings(SettingsRoute.General))
    }

    @Test
    fun the_history_keeps_the_last_twenty_screens() {
        val deep = (1..30).fold(NavStack()) { at, id -> at.push(NavEntry.Session("$id")) }
        assertEquals(MAX_NAV_DEPTH, deep.entries.size)
        assertEquals(NavEntry.Session("11"), deep.entries.first())
        assertEquals(NavEntry.Session("30"), deep.current)
    }

    @Test
    fun a_screen_of_the_drawer_is_the_end_and_a_page_left_alone_goes_to_its_list() {
        for (top in listOf(sessions, overview, projects, issues, catchUp)) {
            assertFalse(stack(top).canGoBack())
            assertEquals(stack(top), stack(top).back())
        }
        assertEquals(listOf(sessions), stack(a).wayBack())
        assertEquals(listOf(projects), stack(project).wayBack())
    }

    @Test
    fun the_list_beside_a_session_replaces_it_and_what_the_session_opens_is_a_step() {
        val chosen = NavStack().choose("a").choose("b").choose("c")
        assertEquals(stack(sessions, c), chosen)
        assertEquals(listOf(sessions), chosen.wayBack())
        assertEquals(stack(sessions, c, a), chosen.push(a))
        assertEquals(stack(sessions, c, b), chosen.push(a).choose("b"))
        assertEquals(stack(sessions, c), chosen.push(a).choose("c"))
        assertEquals(stack(overview, b), stack(overview, a).choose("b"))
    }

    @Test
    fun a_session_being_opened_becomes_the_one_its_own_answer_names() {
        val waiting = stack(overview).push(NavEntry.Session(null, request = 1))
        assertNull(waiting.session)
        assertTrue(waiting.waitsFor(1))
        assertEquals(stack(overview, a), waiting.resolved(1, "a"))
        assertEquals(stack(overview), waiting.resolved(1, null))
        assertEquals(waiting, waiting.resolved(2, "a"))
        assertEquals(stack(overview), waiting.back().resolved(1, "a"))
        assertEquals(stack(sessions), stack(NavEntry.Session(null, request = 1)).resolved(1, null))
    }

    @Test
    fun an_answer_leaves_the_screens_opened_since_as_they_are() {
        val moved = stack(sessions, NavEntry.Session(null, request = 1), issues)
        assertEquals(stack(sessions, a, issues), moved.resolved(1, "a"))
        assertEquals(stack(sessions, issues), moved.resolved(1, null))
        val two = stack(sessions, NavEntry.Session(null, request = 1), NavEntry.Session(null, request = 2))
        assertEquals(stack(sessions, NavEntry.Session(null, request = 2)), two.resolved(1, null))
    }

    @Test
    fun an_answer_that_names_a_session_in_the_history_leaves_it_there_once() {
        val waiting = NavEntry.Session(null, request = 1)
        assertEquals(stack(sessions, a), stack(sessions, a, waiting).resolved(1, "a"))
        assertEquals(stack(sessions, b, a), stack(sessions, a, b, waiting).resolved(1, "a"))
        assertEquals(stack(sessions, a), stack(sessions, waiting, a).resolved(1, "a"))
    }

    @Test
    fun what_is_gone_is_passed_over_while_the_machine_tells_what_it_has() {
        val live = { entry: NavEntry -> navStands(entry, setOf("b"), setOf("q")) }
        assertEquals(stack(sessions), stack(sessions, a, b).back(live))
        assertEquals(stack(sessions, b), stack(sessions, b, a, project, c).back(live))
        assertEquals(stack(sessions), stack(a, b).back(live))
        assertEquals(stack(projects), stack(project, b).back(live))
        assertTrue(live(NavEntry.Session(null, request = 1)))
        assertTrue(live(NavEntry.Project("q")))
        assertFalse("only the list itself is behind it", stack(a, sessions).canGoBack(live))
    }

    @Test
    fun nothing_is_passed_over_while_disconnected() {
        val away = { entry: NavEntry -> navStands(entry, null, null) }
        assertEquals(stack(sessions, a), stack(sessions, a, b).back(away))
        assertEquals(stack(projects, project), stack(projects, project, b).back(away))
    }

    @Test
    fun a_notification_and_a_widget_have_a_screen_behind_what_they_open() {
        assertEquals(stack(sessions, a), NavStack.ofSession("a"))
        assertEquals(stack(overview, catchUp), NavStack.ofHeldStart())
        assertEquals(stack(sessions, overview), NavStack.ofPullFeedback())
        val asked = NavStack.ofRequest(NavEntry.Session(null, request = 1))
        assertEquals(stack(sessions, a), asked.resolved(1, "a"))
        assertEquals(stack(sessions), asked.resolved(1, null))
    }

    @Test
    fun leaving_readiness_shows_again_the_task_it_was_opened_from() {
        val task = readiness("/tasks/1", "id1")
        val inWorktree = stack(issues, task).push(readiness("/tasks/1/api"))
        assertEquals(inWorktree, inWorktree.push(readiness("/tasks/1/api")))
        assertNull(inWorktree.taskLeftFor(inWorktree.back()))
        val atTask = inWorktree.back()
        assertEquals("id1", atTask.taskLeftFor(atTask.back()))
        assertNull(stack(issues, a).taskLeftFor(stack(issues)))
    }

    @Test
    fun the_drawer_marks_the_screen_a_page_belongs_to() {
        assertEquals(WorkView.Sessions, stack(overview, a).view)
        assertEquals(WorkView.Projects, stack(overview, project).view)
        assertEquals(WorkView.CatchUp, stack(overview, catchUp, NavEntry.Report(1)).view)
        assertEquals(WorkView.Settings, stack(sessions, home, general).view)
    }

    @Test
    fun the_list_keeps_its_place_while_a_session_is_in_the_history() {
        assertEquals(setOf("sessions", "session/a", "overview"), stack(overview, a).stateKeys)
        assertEquals(setOf("issues"), stack(NavEntry.Issues(IssueFilter.Tasks)).stateKeys)
    }

    @Test
    fun the_history_survives_being_saved() {
        val all = stack(
            sessions, overview, projects, NavEntry.Issues(IssueFilter.Tasks), catchUp,
            NavEntry.Session("s;1,2 %"), NavEntry.Project("計画"), NavEntry.Report(7), readiness("/a b/c;d", "id,1"),
            readiness("/plain"), home, general,
            NavEntry.Settings(SettingsRoute.AgentProfile("x,y")), NavEntry.Settings(SettingsRoute.SkillText("here", "a;b")),
        )
        assertEquals(all, NavStack.decoded(all.encoded()))
    }

    @Test
    fun what_lives_only_while_the_app_does_is_not_saved() {
        val mcp = NavEntry.Settings(SettingsRoute.Mcp)
        val form = NavEntry.Settings(SettingsRoute.McpForm(McpFrom.List))
        assertEquals(stack(mcp), NavStack.decoded(stack(mcp, form).encoded()))
        assertEquals(stack(sessions), NavStack.decoded(stack(sessions, NavEntry.Session(null, request = 1)).encoded()))
        assertEquals(stack(sessions), NavStack.decoded(stack(NavEntry.Session(null, request = 1)).encoded()))
        assertEquals(stack(a), NavStack.decoded(stack(a.copy(page = DetailPage.Review)).encoded()))
    }

    @Test
    fun saved_text_that_cannot_be_read_is_the_session_list() {
        for (broken in listOf(
            null, "", "nav1", "nav1;", "nav0;overview", "nav1;elsewhere", "nav1;session", "nav1;session,", "nav1;session,%",
            "nav1;issues,None", "nav1;report,x", "nav1;readiness,x", "nav1;settings,none", "nav1;overview;project",
        )) assertEquals(broken, NavStack(), NavStack.decoded(broken))
    }

    @Test
    fun the_session_asked_of_the_machine_is_the_one_the_history_shows() {
        val shown = Screen().navigate(stack(sessions, a))
        assertEquals("a", shown.session)
        assertEquals("b", shown.navigate(shown.nav.push(b)).session)
        assertNull(shown.navigate(shown.nav.push(catchUp)).session)
        assertNull(shown.navigate(shown.nav.push(NavEntry.Session(null, request = 1))).session)
        assertEquals("the same session is not read anew", shown, shown.navigate(shown.nav))
    }
}
