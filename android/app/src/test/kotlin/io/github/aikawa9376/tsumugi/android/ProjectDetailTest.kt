package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.ProjectDetail
import io.github.aikawa9376.tsumugi.core.ProjectRow
import io.github.aikawa9376.tsumugi.core.ProjectSection
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectDetailTest {
    private val empty = ProjectSection("0 repositories", emptyList())

    private fun detail(repositories: ProjectSection) = ProjectDetail(
        description = "",
        status = "",
        sessions = empty,
        tasks = empty,
        reports = emptyList(),
        repositories = repositories,
        bots = empty,
        resources = emptyList(),
    )

    @Test
    fun aProjectWithoutRepositoriesHasNoRepositoriesSectionUntilItHasOne() {
        val api = ProjectRow("api", "api", "", MobileStatusTone.entries.first())
        assertFalse(showsRepositories(detail(empty)))
        assertTrue(showsRepositories(detail(ProjectSection("1 repository", listOf(api)))))
    }
}
