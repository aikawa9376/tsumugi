package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.ProfileUsage
import io.github.aikawa9376.tsumugi.core.UsageState

/** Where Back goes from a screen, and whether it first closes the session open on it. */
internal data class BackStep(val view: WorkView, val closeSession: Boolean = false)

/**
 * The screen the Overview sent the user to, so that Back returns to the Overview.
 * It only holds while that screen stays in front: any other way of changing the screen leaves it behind.
 */
internal data class OverviewTrail(val target: WorkView? = null) {
    /** The trail after the Overview opened `view`. */
    fun left(view: WorkView): OverviewTrail = OverviewTrail(view)

    /** What Back does on `view`; none where Settings or the drawer handle it. */
    fun back(view: WorkView, hasSession: Boolean): BackStep? {
        val fromOverview = target == view
        return when (view) {
            WorkView.Settings -> null
            WorkView.CatchUp -> BackStep(WorkView.Overview)
            WorkView.Sessions -> when {
                hasSession -> BackStep(if (fromOverview) WorkView.Overview else WorkView.Sessions, closeSession = true)
                fromOverview -> BackStep(WorkView.Overview)
                else -> null
            }
            WorkView.Projects, WorkView.Issues -> BackStep(if (fromOverview) WorkView.Overview else WorkView.Sessions)
            WorkView.Overview -> BackStep(WorkView.Sessions)
        }
    }
}

/** The Issues filter that shows the group an Overview panel counts: a project's tasks, or repository issues. */
internal fun issueFilterOf(kind: GroupKind): IssueFilter = when (kind) {
    GroupKind.PROJECT -> IssueFilter.Tasks
    GroupKind.DIRECTORY -> IssueFilter.Issues
}

/** Only a login that is signed out is offered to sign in again from the Overview. */
internal fun ProfileUsage.signsIn(): Boolean = state == UsageState.NOT_SIGNED_IN
