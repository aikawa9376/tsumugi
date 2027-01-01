package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.WorkView

/**
 * The work views one watch tells, each made to share with the one before what did not change.
 *
 * Each received row is a new object, and Compose skips a row only when it is
 * given the very object it drew before. Sharing also makes comparing two screens cheap.
 * Called on the core's thread, one view at a time.
 */
internal class KeptView {
    private var last: WorkView? = null
    private var board: Board? = null
    private var detail: SessionDetail? = null

    fun next(view: WorkView): WorkView {
        val before = last?.takeIf {
            it.generation == view.generation && it.workGeneration == view.workGeneration
        }
        if (before == null) {
            detail = null
            board = null
        }
        // Told with every view, though the core sends it only when it changed: a view the app drops loses no board.
        view.board?.let { incoming -> board = board?.let { incoming.keeping(it) } ?: incoming }
        val shown = view.detail?.keeping(detail)
        if (shown != null) detail = shown
        val kept = if (before == null) view.copy(detail = shown, board = board) else view.copy(
            sessions = keptList(before.sessions, view.sessions) { it.session },
            terminals = view.terminals ?: before.terminals,
            projects = keptList(before.projects, view.projects) { it.id },
            detail = shown,
            systemResources = kept(before.systemResources, view.systemResources),
            board = board,
            machinePorts = kept(before.machinePorts, view.machinePorts),
            usage = kept(before.usage, view.usage),
            heldStarts = keptList(before.heldStarts, view.heldStarts) { it.id },
            sessionAccount = kept(before.sessionAccount, view.sessionAccount),
        )
        last = kept
        return kept
    }
}

internal fun <T> kept(before: T, now: T): T = if (before == now) before else now

/** [now] with each item that did not change taken from [before], and [before] itself when none did. */
internal fun <T, Key> keptList(before: List<T>, now: List<T>, key: (T) -> Key): List<T> {
    if (before === now) return before
    val known = HashMap<Key, T>(before.size * 2)
    for (item in before) known[key(item)] = item
    var same = before.size == now.size
    val items = now.mapIndexed { index, item ->
        val old = known[key(item)]
        val chosen = if (old != null && old == item) old else item
        if (same && chosen !== before[index]) same = false
        chosen
    }
    return if (same) before else items
}

private fun SessionDetail.keeping(before: SessionDetail?): SessionDetail {
    if (before == null || before.session != session) return this
    val said = conversation
    val old = before.conversation
    val next = copy(
        ports = kept(before.ports, ports),
        conversation = if (said == null || old == null || old.id != said.id) said else {
            val parts = keptList(old.parts, said.parts, ::partKey)
            if (parts === old.parts) old else said.copy(parts = parts)
        },
        timeline = timeline?.let { now ->
            before.timeline?.let { old ->
                kept(old, now.copy(
                    active = keptList(old.active, now.active) { it.top.id },
                    completed = keptList(old.completed, now.completed) { it.top.id },
                ))
            } ?: now
        },
        rollup = kept(before.rollup, rollup),
        queued = kept(before.queued, queued),
        suggestions = kept(before.suggestions, suggestions),
        commands = kept(before.commands, commands),
    )
    return kept(before, next)
}

private fun Board.keeping(before: Board): Board = kept(before, copy(
    groups = keptGroups(before.groups, groups),
    hiddenGroups = keptGroups(before.hiddenGroups, hiddenGroups),
    overview = kept(before.overview, overview.copy(
        needsYou = kept(before.overview.needsYou, overview.needsYou),
        projects = keptList(before.overview.projects, overview.projects) { it.id },
        archivedProjects = keptList(before.overview.archivedProjects, overview.archivedProjects) { it.id },
        awaitingReview = kept(before.overview.awaitingReview, overview.awaitingReview),
    )),
    pullFeedback = kept(before.pullFeedback, pullFeedback),
))

private fun keptGroups(before: List<IssueGroup>, now: List<IssueGroup>): List<IssueGroup> {
    val old = before.associateBy { it.kind to it.key }
    return keptList(before, now.map { group ->
        old[group.kind to group.key]?.let { group.copy(issues = keptList(it.issues, group.issues) { issue -> issue.id }) }
            ?: group
    }) { it.kind to it.key }
}
