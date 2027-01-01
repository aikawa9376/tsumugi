package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OverviewTrailTest {
    private val trail = OverviewTrail().left(WorkView.Sessions)

    @Test
    fun back_from_a_session_the_overview_opened_closes_it_and_returns_to_the_overview() {
        assertEquals(BackStep(WorkView.Overview, closeSession = true), trail.back(WorkView.Sessions, hasSession = true))
        assertEquals(BackStep(WorkView.Overview), trail.back(WorkView.Sessions, hasSession = false))
    }

    @Test
    fun issues_opened_from_the_overview_return_to_it_and_others_to_sessions() {
        assertEquals(BackStep(WorkView.Overview), OverviewTrail().left(WorkView.Projects).back(WorkView.Projects, false))
        assertEquals(BackStep(WorkView.Sessions), OverviewTrail().back(WorkView.Projects, false))
        assertEquals(BackStep(WorkView.Overview), OverviewTrail().left(WorkView.Issues).back(WorkView.Issues, false))
        assertEquals(BackStep(WorkView.Sessions), OverviewTrail().back(WorkView.Issues, false))
    }

    @Test
    fun a_screen_chosen_another_way_does_not_return_to_the_overview() {
        assertEquals(BackStep(WorkView.Sessions, closeSession = true), OverviewTrail().back(WorkView.Sessions, true))
        assertNull(OverviewTrail().back(WorkView.Sessions, false))
        assertEquals(BackStep(WorkView.Sessions), trail.back(WorkView.Issues, false))
        assertEquals(BackStep(WorkView.Overview), OverviewTrail().back(WorkView.CatchUp, false))
    }

    @Test
    fun a_panel_opens_the_issues_of_its_own_kind() {
        assertEquals(IssueFilter.Tasks, issueFilterOf(GroupKind.PROJECT))
        assertEquals(IssueFilter.Issues, issueFilterOf(GroupKind.DIRECTORY))
    }
}
