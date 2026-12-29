package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

/**
 * Whether the session waits on the user. A worker's turn ending is reported to
 * the session that opened it; only its question or permission dialog is the
 * user's to answer.
 */
internal fun needsUser(session: SessionEntry): Boolean = when (session.prompt) {
    is Prompt.Question, is Prompt.AtWindow, is Prompt.Permission -> true
    // A task's leader answers to the user as the session the user started does; the host has
    // already left a turn that only reported out of Reply.
    is Prompt.Reply -> session.homeChat != null || session.parent == null || session.requestedBy != null
    else -> false
}

/** The sessions as they open one another, which the list folds and the detail names. */
internal class SessionTree(sessions: List<SessionEntry>) {
    private val all = sessions
    private val byId = sessions.associateBy { it.session }
    private val byOpener by lazy { all.groupBy { opener(it)?.session } }

    // Rust supplies only the current consultation as a Home Chat's display parent.
    private fun parentOf(session: SessionEntry): SessionEntry? {
        if (session.homeChat != null && sessionStatus(session).tone != StatusTone.Working) return null
        return session.parent?.let(byId::get)
    }

    /**
     * The listed session that opened [session], unless that would make it its own opener. A bot's
     * Home Chat outlives what it was asked and is the user's to talk to, so it has an opener only
     * while it works.
     */
    fun opener(session: SessionEntry): SessionEntry? {
        val opener = parentOf(session) ?: return null
        var next: SessionEntry? = opener
        val seen = mutableSetOf(session.session)
        while (next != null) {
            if (!seen.add(next.session)) return null
            next = parentOf(next)
        }
        return opener
    }

    /** Where going back from [session] leads: the session that opened it, or the list when it has none. */
    fun backTarget(session: SessionEntry): String? = opener(session)?.session

    /** The sessions that opened [session], from the first to the last. */
    fun path(session: SessionEntry): List<SessionEntry> {
        val path = ArrayDeque<SessionEntry>()
        var next = opener(session)
        while (next != null) {
            path.addFirst(next)
            next = opener(next)
        }
        return path.toList()
    }

    /** The sessions [session] opened, in the order of the list. */
    fun workers(session: SessionEntry): List<SessionEntry> =
        byOpener[session.session].orEmpty().filter { it.session != session.session }

    /** The workers the row of [session] folds: those that wait on the user have rows of their own. */
    fun folded(session: SessionEntry): List<SessionEntry> = workers(session).filterNot(::needsUser)

    /** The sessions that opened none, and so are the rows of the list. */
    fun roots(): List<SessionEntry> = byOpener[null].orEmpty()
}

/**
 * What a row says of where its session came from: the leader of a task names its requester, whether
 * the session that holds its reports is the row it folds into or none is listed, and any other
 * session names the sessions that opened it.
 */
internal fun caption(tree: SessionTree, session: SessionEntry): String? =
    session.requestedBy?.let { "Requested by $it" }
        ?: tree.path(session).takeIf { it.isNotEmpty() }?.let(::lineage)

/** The sessions waiting on the user, then the rest of the rows the list shows. */
internal fun sessionSections(
    sessions: List<SessionEntry>,
    tree: SessionTree = SessionTree(sessions),
): Pair<List<SessionEntry>, List<SessionEntry>> {
    return sessions.filter(::needsUser) to tree.roots().filterNot(::needsUser)
}

/** The sessions that opened one, as the words after its `↳`; a long line keeps its last names. */
internal fun lineage(path: List<SessionEntry>): String {
    val kept = path.takeLast(MOST_NAMES).map { it.name }
    return (if (path.size > MOST_NAMES) listOf("…") + kept else kept).joinToString(" › ")
}

private const val MOST_NAMES = 2

internal data class SessionGroup(val key: String, val title: String, val roots: List<SessionEntry>)

internal data class SessionPage(
    val tree: SessionTree,
    val filters: Map<String, String>,
    val selected: String?,
    val waiting: List<SessionEntry>,
    val groups: List<SessionGroup>,
)

// Null selects all sessions. The empty key selects those without a project.
internal fun sessionPage(sessions: List<SessionEntry>, requested: String?): SessionPage {
    val projects = sessions.groupBy { it.projectId.orEmpty() }
    val working = projects.filterValues { rows -> rows.any { sessionStatus(it).tone == StatusTone.Working } }.keys
    val order = projects.keys.sortedWith(
        compareBy<String> { it.isEmpty() }
            .thenByDescending { it in working },
    )
    val titles = order.associateWith { projects.getValue(it).first().projectLabel ?: "Other" }
    val filters = if (titles.size > 1) titles else emptyMap()
    val selected = requested?.takeIf { it in filters }
    // Filtering before folding gives a task its own row when its holder belongs to another project.
    val visible = selected?.let(projects::getValue) ?: sessions
    val tree = SessionTree(visible)
    val (waiting, roots) = sessionSections(visible, tree)
    val byProject = roots.groupBy { it.projectId.orEmpty() }
    val groups = titles.mapNotNull { (key, title) ->
        val rows = byProject[key] ?: return@mapNotNull null
        SessionGroup(key, title, rows.sortedByDescending { sessionStatus(it).tone == StatusTone.Working })
    }
    return SessionPage(tree, filters, selected, waiting, groups)
}
