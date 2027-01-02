package io.github.aikawa9376.tsumugi.android

import java.net.URLDecoder
import java.net.URLEncoder

/** How many screens the history keeps; the oldest is dropped for a newer one. */
internal const val MAX_NAV_DEPTH = 20

/** One screen of the history that going back follows. */
internal sealed interface NavEntry {
    /** Which screen it is, whatever it carries besides; the history holds each once. */
    val identity: String

    /** What its scroll positions and other kept state are filed under. */
    val stateKey: String get() = identity

    /** The drawer's row it belongs to; none for a page that belongs to the screen it was opened from. */
    val view: WorkView? get() = null

    /** A screen of its own, with the drawer's button, where the history may begin. */
    sealed interface Top : NavEntry

    data object Sessions : Top {
        override val identity get() = "sessions"
        override val view get() = WorkView.Sessions
    }

    data object Overview : Top {
        override val identity get() = "overview"
        override val view get() = WorkView.Overview
    }

    data object Projects : Top {
        override val identity get() = "projects"
        override val view get() = WorkView.Projects
    }

    data class Issues(val filter: IssueFilter = IssueFilter.All) : Top {
        override val identity get() = "issues/$filter"
        override val stateKey get() = "issues"
        override val view get() = WorkView.Issues
    }

    data object CatchUp : Top {
        override val identity get() = "catchup"
        override val view get() = WorkView.CatchUp
    }

    /**
     * A session, which [page] of it is to be shown once it can be. Without an [id] it is still being
     * opened, and only the answer to [request] says which it is.
     */
    data class Session(val id: String?, val page: DetailPage? = null, val request: Long = 0) : NavEntry {
        override val identity get() = if (id != null) "session/$id" else "request/$request"
        override val view get() = WorkView.Sessions
    }

    data class Project(val id: String) : NavEntry {
        override val identity get() = "project/$id"
        override val view get() = WorkView.Projects
    }

    data class Report(val id: Long) : NavEntry {
        override val identity get() = "report/$id"
    }

    data class Readiness(val place: ReadinessPlace) : NavEntry {
        override val identity get() = "readiness/${place.path}"
    }

    data class Settings(val route: SettingsRoute = SettingsRoute.Home) : NavEntry {
        override val identity get() = "settings/$route"
        override val view get() = WorkView.Settings
    }
}

/** The screens visited, the one shown last. It is never empty, and it alone says what is shown. */
internal data class NavStack(val entries: List<NavEntry> = listOf(NavEntry.Sessions)) {
    val current: NavEntry get() = entries.last()

    /** The session shown; none on any other screen and while it is being opened. */
    val session: String? get() = (current as? NavEntry.Session)?.id

    /** The drawer's row that is marked. */
    val view: WorkView get() = entries.asReversed().firstNotNullOfOrNull { it.view } ?: WorkView.Sessions

    /** The state kept for the screens in the history. The session list stands beside an open session too. */
    val stateKeys: Set<String>
        get() = entries.mapTo(mutableSetOf()) { it.stateKey }.also { keys ->
            if (entries.any { it is NavEntry.Session }) keys += NavEntry.Sessions.stateKey
        }

    /** Opens [entry] from the screen shown. The screen just before is gone back to, so two never alternate. */
    fun push(entry: NavEntry): NavStack {
        val before = entries.getOrNull(entries.lastIndex - 1)
        return when {
            current.identity == entry.identity -> of(entries.dropLast(1) + again(current, entry))
            before != null && before.identity == entry.identity -> of(entries.dropLast(2) + again(before, entry))
            else -> of(entries.filter { it.identity != entry.identity } + entry)
        }
    }

    /** Shows [entry] in place of the screen shown, which is no step of its own. */
    fun replaceTop(entry: NavEntry): NavStack =
        of(entries.dropLast(1).filter { it.identity != entry.identity } + entry)

    /** Opens a session from the list: beside one that is open it takes its place. */
    fun choose(session: String): NavStack {
        val entry = NavEntry.Session(session)
        return when {
            current.identity == entry.identity -> this
            current is NavEntry.Session -> replaceTop(entry)
            else -> push(entry)
        }
    }

    /** The issues as they were last listed, for the drawer to return to. */
    val issues: NavEntry.Issues
        get() = entries.filterIsInstance<NavEntry.Issues>().lastOrNull() ?: NavEntry.Issues()

    fun filter(filter: IssueFilter): NavStack =
        if (current is NavEntry.Issues) replaceTop(NavEntry.Issues(filter)) else this

    /**
     * Goes to a screen of the drawer, leaving its older visit out. Projects leaves out the open projects
     * too: its list is what was asked for, not the project that was in front of it.
     */
    fun switchTopLevel(to: NavEntry): NavStack {
        val there = when (to) {
            // The list is beside the session, or the drawer could not have been opened.
            NavEntry.Sessions -> current is NavEntry.Sessions || current is NavEntry.Session
            is NavEntry.Issues -> current is NavEntry.Issues
            else -> current == to
        }
        if (there) return this
        return of(
            entries.filterNot {
                it::class == to::class || (to == NavEntry.Projects && it is NavEntry.Project)
            } + to,
        )
    }

    /** Goes to a page of Settings: back to it where the pages shown came through it, else a step further. */
    fun settings(route: SettingsRoute): NavStack {
        val entry = NavEntry.Settings(route)
        val first = entries.indexOfLast { it !is NavEntry.Settings } + 1
        val at = (first..entries.lastIndex).firstOrNull { entries[it] == entry } ?: return push(entry)
        return of(entries.take(at + 1))
    }

    /**
     * One step back, past what no longer [stands]. When nothing is left the list of what was there is shown,
     * as it is from a page that has nothing behind it; only a screen of the drawer is the end.
     */
    fun back(stands: (NavEntry) -> Boolean = { true }): NavStack {
        if (entries.size == 1 && current is NavEntry.Top) return this
        val rest = entries.dropLast(1).dropLastWhile { !stands(it) }
        if (rest.isNotEmpty()) return NavStack(rest)
        return NavStack(listOf(if (entries.first() is NavEntry.Project) NavEntry.Projects else NavEntry.Sessions))
    }

    /** Whether [back] shows another screen; where it does not, Back leaves the app. */
    fun canGoBack(stands: (NavEntry) -> Boolean = { true }): Boolean = back(stands).current.identity != current.identity

    /** The task whose details the readiness shown was opened from, once [next] leaves readiness for good. */
    fun taskLeftFor(next: NavStack): String? =
        (current as? NavEntry.Readiness)?.place?.issue?.takeIf { next.current !is NavEntry.Readiness }

    fun waitsFor(request: Long): Boolean = entries.any { it.answers(request) }

    /**
     * The answer to [request]: its entry, wherever it is by now, becomes that session or, without one,
     * goes. No other entry is touched, and an answer nobody waits for any more changes nothing.
     */
    fun resolved(request: Long, session: String?): NavStack {
        val at = entries.indexOfFirst { it.answers(request) }
        if (at < 0) return this
        val rest = entries.filterIndexed { index, _ -> index != at }
        val entry = session?.let { NavEntry.Session(it) }
        if (entry == null || rest.drop(at).any { it.identity == entry.identity }) {
            return if (rest.isEmpty()) NavStack() else of(rest)
        }
        return of(
            entries.mapIndexedNotNull { index, old ->
                if (index == at) entry else old.takeIf { it.identity != entry.identity }
            },
        )
    }

    /** The page asked of the session shown was opened, or will not be. */
    fun pageOpened(): NavStack {
        val session = current as? NavEntry.Session ?: return this
        return if (session.page == null) this else NavStack(entries.dropLast(1) + session.copy(page = null))
    }

    /** The history as text. What only lives while the app does, a request or an unsaved form, is left out. */
    fun encoded(): String = (listOf(FORMAT) + entries.mapNotNull(::encode)).joinToString(";")

    companion object {
        private const val FORMAT = "nav1"

        /** The history [encoded]; text it cannot read, as of another version, is the session list. */
        fun decoded(text: String?): NavStack = runCatching {
            val parts = text.orEmpty().split(";")
            require(parts.first() == FORMAT && parts.size > 1)
            of(parts.drop(1).map(::decode))
        }.getOrDefault(NavStack())

        fun ofSession(id: String) = NavStack(listOf(NavEntry.Sessions, NavEntry.Session(id)))

        fun ofRequest(pending: NavEntry.Session) = NavStack(listOf(NavEntry.Sessions, pending))

        fun ofHeldStart() = NavStack(listOf(NavEntry.Overview, NavEntry.CatchUp))

        fun ofPullFeedback() = NavStack(listOf(NavEntry.Sessions, NavEntry.Overview))

        // A page asked of a session is for when it is shown now, not for when it is come back to.
        private fun of(entries: List<NavEntry>): NavStack {
            val kept = entries.takeLast(MAX_NAV_DEPTH)
            return NavStack(
                kept.mapIndexed { index, entry ->
                    if (index < kept.lastIndex && entry is NavEntry.Session && entry.page != null) entry.copy(page = null)
                    else entry
                },
            )
        }

        private fun again(old: NavEntry, new: NavEntry): NavEntry =
            if (new is NavEntry.Session && new.page != null) new else old
    }
}

private fun NavEntry.answers(request: Long): Boolean =
    this is NavEntry.Session && id == null && this.request == request

/**
 * Whether [entry] can still be shown, by the [sessions] and [projects] the machine lists. Without a list,
 * as while disconnected, nothing is known to be gone.
 */
internal fun navStands(entry: NavEntry, sessions: Set<String>?, projects: Set<String>?): Boolean = when (entry) {
    is NavEntry.Session -> entry.id == null || sessions == null || entry.id in sessions
    is NavEntry.Project -> projects == null || entry.id in projects
    else -> true
}

private val plainRoutes: Map<String, SettingsRoute> = mapOf(
    "home" to SettingsRoute.Home,
    "suggestions" to SettingsRoute.Suggestions,
    "agents" to SettingsRoute.Agents,
    "presets" to SettingsRoute.Presets,
    "general" to SettingsRoute.General,
    "programs" to SettingsRoute.Programs,
    "skills" to SettingsRoute.Skills,
    "skill-add" to SettingsRoute.SkillAdd,
    "mcp" to SettingsRoute.Mcp,
    "mcp-search" to SettingsRoute.McpSearch,
    "mcp-found" to SettingsRoute.McpFound,
    "notifications" to SettingsRoute.Notifications,
    "machines" to SettingsRoute.Machines,
)

private fun fields(vararg fields: String): String = fields.joinToString(",") { URLEncoder.encode(it, "UTF-8") }

private fun encode(entry: NavEntry): String? = when (entry) {
    NavEntry.Sessions -> "sessions"
    NavEntry.Overview -> "overview"
    NavEntry.Projects -> "projects"
    NavEntry.CatchUp -> "catchup"
    is NavEntry.Issues -> fields("issues", entry.filter.name)
    is NavEntry.Session -> entry.id?.let { fields("session", it) }
    is NavEntry.Project -> fields("project", entry.id)
    is NavEntry.Report -> fields("report", entry.id.toString())
    is NavEntry.Readiness -> fields("readiness", entry.place.encoded())
    is NavEntry.Settings -> when (val route = entry.route) {
        is SettingsRoute.AgentProfile -> fields("agent", route.id)
        is SettingsRoute.SkillText -> fields("skill", route.place, route.name)
        // These show what was typed or checked, which is not kept.
        is SettingsRoute.McpForm, is SettingsRoute.McpReview,
        SettingsRoute.SkillConfirm, is SettingsRoute.SkillUpdate,
        -> null
        else -> plainRoutes.entries.firstOrNull { it.value == route }?.let { fields("settings", it.key) }
    }
}

private fun decode(text: String): NavEntry {
    val fields = text.split(",").map { URLDecoder.decode(it, "UTF-8") }
    fun field(index: Int): String = fields[index].also { require(it.isNotEmpty()) }
    return when (fields[0]) {
        "sessions" -> NavEntry.Sessions
        "overview" -> NavEntry.Overview
        "projects" -> NavEntry.Projects
        "catchup" -> NavEntry.CatchUp
        "issues" -> NavEntry.Issues(IssueFilter.valueOf(field(1)))
        "session" -> NavEntry.Session(field(1))
        "project" -> NavEntry.Project(field(1))
        "report" -> NavEntry.Report(field(1).toLong())
        "readiness" -> NavEntry.Readiness(requireNotNull(ReadinessPlace.decoded(field(1))))
        "agent" -> NavEntry.Settings(SettingsRoute.AgentProfile(field(1)))
        "skill" -> NavEntry.Settings(SettingsRoute.SkillText(field(1), field(2)))
        "settings" -> NavEntry.Settings(plainRoutes.getValue(field(1)))
        else -> error("unknown screen")
    }
}
