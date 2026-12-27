package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.McpChange
import io.github.aikawa9376.tsumugi.core.McpConfirmation
import io.github.aikawa9376.tsumugi.core.McpDefinitionInput
import io.github.aikawa9376.tsumugi.core.McpDiscoverOutcome
import io.github.aikawa9376.tsumugi.core.McpEntryHow
import io.github.aikawa9376.tsumugi.core.McpEntryInput
import io.github.aikawa9376.tsumugi.core.McpEntryView
import io.github.aikawa9376.tsumugi.core.McpFoundGroup
import io.github.aikawa9376.tsumugi.core.McpListPage
import io.github.aikawa9376.tsumugi.core.McpOriginInput
import io.github.aikawa9376.tsumugi.core.McpProbeOutcome
import io.github.aikawa9376.tsumugi.core.McpProblemView
import io.github.aikawa9376.tsumugi.core.McpReadOutcome
import io.github.aikawa9376.tsumugi.core.McpRegistryOutcome
import io.github.aikawa9376.tsumugi.core.McpSaveOutcome
import io.github.aikawa9376.tsumugi.core.McpServerRow
import io.github.aikawa9376.tsumugi.core.McpStanding
import io.github.aikawa9376.tsumugi.core.McpCandidateView
import io.github.aikawa9376.tsumugi.core.McpTone
import io.github.aikawa9376.tsumugi.core.McpTransportInput
import io.github.aikawa9376.tsumugi.core.McpTransportView
import java.util.UUID

/*
 * The state of the MCP servers page. The phone's core derives every verdict (what a review says, whether a
 * list is stale, what a registry option can be added as); this file keeps what the screens draw, which asks may
 * be sent now, and drops what belongs to a connection that is gone. A secret typed into the form is held here
 * and nowhere else, and only while the form or its review is in front. It calls no native code, so a test can
 * drive it.
 */

/** The shortest query the registry is asked; the core refuses less, and the screen does not ask. */
private const val MCP_SEARCH_MIN: Int = 3

internal fun mcpQueryTooShort(query: String): Boolean {
    val text = query.trim()
    return Character.codePointCount(text, 0, text.length) < MCP_SEARCH_MIN
}

internal const val MCP_SEARCH_HINT: String = "Type at least 3 characters to search the official registry"

internal const val MCP_APPLIES_LATER: String = "A change applies to sessions started afterwards."

/** What the page says of who is given servers, when the core has not said it (before the list is read). */
internal const val MCP_AGENTS_NOTE: String =
    "Servers go to new sessions of Claude, Codex, OpenCode, Pi and Antigravity only. Cursor and agents run as " +
        "commands are not given any: they take servers only from files that Tsumugi never writes."

internal const val MCP_BOT_NOTE: String =
    "A bot's Google and Slack connectors are set up in the bot's sheet, not here."

internal sealed interface McpLoad {
    /** Nothing was read on this visit to the page. */
    data object Idle : McpLoad

    data object Loading : McpLoad

    data object Ready : McpLoad

    /** The work host does not advertise MCP server management; `why` is the core's words. */
    data class Unsupported(val why: String) : McpLoad

    data class Failed(val why: String) : McpLoad
}

internal enum class McpKind { Remote, Stdio }

/**
 * A header or variable being typed. [value] is the plain value, or for a secret what was typed now (empty keeps
 * the one the work host holds); it is never printed.
 */
internal data class McpEntryDraft(
    val name: String = "",
    val how: McpEntryHow = McpEntryHow.PLAIN,
    val value: String = "",
    /** For a secret: the work host holds a value, as the list said. */
    val secretSet: Boolean = false,
) {
    /** A change of how it is given drops what was typed, so that a secret never becomes a plain value. */
    fun withHow(next: McpEntryHow): McpEntryDraft = if (next == how) this else copy(how = next, value = "")

    fun input(): McpEntryInput = McpEntryInput(
        name = name,
        how = how,
        value = if (how == McpEntryHow.INHERIT) "" else value,
    )

    override fun toString(): String =
        "McpEntryDraft(name=$name, how=$how, value=${if (how == McpEntryHow.SECRET) "<secret>" else value})"
}

/** The form of one server as typed. It lives only while the form or its review is in front. */
internal data class McpDraft(
    val id: String,
    val isNew: Boolean,
    val name: String = "",
    val enabled: Boolean = true,
    /** Agent keys; none is every agent that takes servers. */
    val agents: Set<String> = emptySet(),
    val origin: McpOriginInput = McpOriginInput.Custom,
    val kind: McpKind = McpKind.Remote,
    val url: String = "",
    val headers: List<McpEntryDraft> = emptyList(),
    val command: String = "",
    /** One argument to a line. */
    val args: String = "",
    val env: List<McpEntryDraft> = emptyList(),
    /** Whether only selected bots are given it; null while the form has not said, which keeps what is held. */
    val botsOnly: Boolean? = null,
    /** Incremented when entries are structurally shifted, never on user typing. */
    val externalRevision: Long = 0L,
) {
    /** The header or variable lines of the kind of server being typed. */
    val entries: List<McpEntryDraft> get() = if (kind == McpKind.Remote) headers else env

    fun withEntries(next: List<McpEntryDraft>): McpDraft =
        if (kind == McpKind.Remote) copy(headers = next) else copy(env = next)

    fun editEntry(index: Int, edit: (McpEntryDraft) -> McpEntryDraft): McpDraft =
        withEntries(entries.mapIndexed { i, e -> if (i == index) edit(e) else e })

    fun addEntry(): McpDraft = withEntries(entries + McpEntryDraft())

    fun removeEntry(index: Int): McpDraft =
        withEntries(entries.filterIndexed { i, _ -> i != index }).copy(externalRevision = externalRevision + 1)

    fun toggleAgent(key: String, given: Boolean): McpDraft =
        copy(agents = if (given) agents + key else agents - key)

    /** What the core is sent. Only the kind being typed goes. */
    fun input(): McpDefinitionInput = McpDefinitionInput(
        id = id,
        name = name,
        enabled = enabled,
        agents = agents.sorted(),
        botsOnly = botsOnly,
        origin = origin,
        transport = when (kind) {
            McpKind.Remote -> McpTransportInput.Remote(url, headers.map { it.input() })
            McpKind.Stdio -> McpTransportInput.Stdio(
                command,
                args.lines().filter { it.isNotEmpty() },
                env.map { it.input() },
            )
        },
    )

    companion object {
        /** A blank form for a new server, which has its id from the start so that a confirmation is of it. */
        fun blank(id: String): McpDraft = McpDraft(id = id, isNew = true)

        /**
         * The form of a server to start from: one of the list (with the secrets it holds shown as set, never a
         * value), or a template from the registry or another tool (which has names and no values).
         */
        fun of(definition: McpDefinitionInput, held: List<McpEntryView>, newId: () -> String): McpDraft {
            val isNew = definition.id.isEmpty()
            val set = held.filter { it.how == McpEntryHow.SECRET && it.secretSet }.map { it.name }.toSet()
            fun lines(entries: List<McpEntryInput>) =
                entries.map { McpEntryDraft(it.name, it.how, if (it.how == McpEntryHow.SECRET) "" else it.value, it.name in set) }
            val base = McpDraft(
                id = if (isNew) newId() else definition.id,
                isNew = isNew,
                name = definition.name,
                enabled = definition.enabled,
                agents = definition.agents.toSet(),
                botsOnly = definition.botsOnly,
                origin = definition.origin,
            )
            return when (val transport = definition.transport) {
                is McpTransportInput.Remote ->
                    base.copy(kind = McpKind.Remote, url = transport.url, headers = lines(transport.headers))
                is McpTransportInput.Stdio -> base.copy(
                    kind = McpKind.Stdio,
                    command = transport.command,
                    args = transport.args.joinToString("\n"),
                    env = lines(transport.env),
                )
            }
        }
    }
}

/** A fresh id for a server the phone adds: letters and digits the host accepts. */
internal fun newMcpServerId(): String = UUID.randomUUID().toString().replace("-", "")

/** The entries a row holds, from where the list shows them. */
internal fun McpServerRow.heldEntries(): List<McpEntryView> = when (val t = transport) {
    is McpTransportView.Remote -> t.headers
    is McpTransportView.Stdio -> t.env
}

/** What the core was asked to save: a change of the list, or the form (none). */
internal data class McpAsk(val change: McpChange?, val done: String)

/** What the work host asked the user to confirm, and the change to send again once the user has. */
internal data class McpPendingReview(
    val confirmation: McpConfirmation,
    /** The change that was asked; none for the form's save, which is made from the draft. */
    val change: McpChange?,
)

/** Where a screen goes after a change came to something. */
internal enum class McpStep { Stay, ToList, ToReview, ToForm }

internal data class McpProbeResult(val tone: McpTone, val text: String)

internal data class McpSearchState(
    /** What is typed. */
    val query: String = "",
    /** The query last sent; an answer for another one is not shown. */
    val asked: String? = null,
    val running: Boolean = false,
    val more: Boolean = false,
    val candidates: List<McpCandidateView>? = null,
    val next: String? = null,
    val hint: String? = null,
    val error: String? = null,
)

internal data class McpScanState(
    val running: Boolean = false,
    /** Nothing until the user asks. */
    val groups: List<McpFoundGroup>? = null,
    val truncatedNote: String? = null,
    val error: String? = null,
)

internal data class McpState(
    /** The machine the page was last read for; what was read for another machine is dropped. */
    val machine: String? = null,
    /** The connection the state belongs to. A result of another one is dropped. */
    val source: SettingsSource? = null,
    val load: McpLoad = McpLoad.Idle,
    val page: McpListPage? = null,
    /** The list has to be read again: something was changed, or may have been. */
    val stale: Boolean = false,
    /** What a change on its way is called; none when nothing is being changed. */
    val change: String? = null,
    val notice: ManageNotice? = null,
    val draft: McpDraft? = null,
    /** What the work host found wrong with the form, by entry. */
    val problems: List<McpProblemView> = emptyList(),
    val review: McpPendingReview? = null,
    /** The server a check is on its way for. */
    val probing: String? = null,
    val probes: Map<String, McpProbeResult> = emptyMap(),
    val search: McpSearchState = McpSearchState(),
    val scan: McpScanState = McpScanState(),
) {
    // ------------------------------------------------------- what may be sent

    /** The page was read for the connection it is in front of, and may be acted on. */
    fun available(current: SettingsSource?): Boolean =
        current != null && current == source && load == McpLoad.Ready && page != null

    /** One change at a time: nothing that changes the machine is offered while one is on its way. */
    fun mayChange(current: SettingsSource?): Boolean = available(current) && change == null

    fun mayOpenForm(current: SettingsSource?): Boolean = mayChange(current)

    fun maySave(current: SettingsSource?): Boolean = mayChange(current) && draft != null

    /** Whether the review's Confirm may be tapped: only for a review the core holds, with what it sends again. */
    fun mayConfirm(current: SettingsSource?): Boolean =
        mayChange(current) && review != null && (review.change != null || draft != null)

    fun mayReview(current: SettingsSource?, row: McpServerRow): Boolean =
        mayChange(current) && row.standing == McpStanding.WAITING

    fun mayCheck(current: SettingsSource?, row: McpServerRow): Boolean =
        mayChange(current) && probing == null && row.canCheck

    fun maySearch(current: SettingsSource?): Boolean =
        available(current) && !search.running && !search.more

    fun mayMore(current: SettingsSource?): Boolean =
        available(current) && search.asked != null && search.next != null && !search.running && !search.more

    fun mayScan(current: SettingsSource?): Boolean = available(current) && !scan.running

    /** Whether typing has stopped on a query that has not been asked yet and is long enough to ask. */
    fun searchDue(current: SettingsSource?): Boolean =
        maySearch(current) && !mcpQueryTooShort(search.query) && search.asked != search.query.trim()

    fun row(id: String): McpServerRow? = page?.servers?.firstOrNull { it.id == id }

    /** Why the whole page is unavailable, or null. */
    fun unavailable(machineName: String, current: SettingsSource?): String? =
        manageUnavailable(machineName, current != null, (load as? McpLoad.Unsupported)?.why)

    // -------------------------------------------------------------- connection

    /**
     * The state as the connection `current` finds it. What a connection of another generation read or held is
     * dropped; a change that was on its way is never said to be done; and the form goes with the connection,
     * for the core forgets the review it held and a secret has no business outliving it.
     */
    fun connection(current: SettingsSource?): McpState {
        if (current == source) return this
        if (current != null && machine != null && current.machine != machine) {
            return McpState(machine = current.machine, source = current)
        }
        val lost = change != null
        return copy(
            machine = current?.machine ?: machine,
            source = current,
            load = McpLoad.Idle,
            stale = stale || lost,
            change = null,
            notice = if (lost) ManageNotice.Unknown(CONNECTION_CHANGED_DURING_CHANGE) else notice,
            draft = null,
            problems = emptyList(),
            review = null,
            probing = null,
            probes = emptyMap(),
            search = McpSearchState(),
            scan = McpScanState(),
        )
    }

    /**
     * The page went out of front: the next visit reads again, what was said of the last change is old, and the
     * form with every secret typed in it, the results asked for and the other tools' servers are dropped. A
     * change still on its way finishes and is kept.
     */
    fun left(): McpState = copy(
        load = if (load is McpLoad.Unsupported) load else McpLoad.Idle,
        notice = null,
        draft = null,
        problems = emptyList(),
        review = null,
        probing = null,
        probes = emptyMap(),
        search = McpSearchState(),
        scan = McpScanState(),
    )

    /** A screen of the page came in front: nothing outside the form and its review keeps the form. */
    fun entered(route: SettingsRoute): McpState =
        if (holdsMcpDraft(route) || (draft == null && review == null && problems.isEmpty())) this
        else copy(draft = null, problems = emptyList(), review = null)

    // ------------------------------------------------------------------- reading

    fun beginRead(): McpState = copy(load = McpLoad.Loading, stale = false)

    fun readFinished(begun: SettingsSource, outcome: McpReadOutcome): McpState {
        if (source != begun || load != McpLoad.Loading) return this
        return when (outcome) {
            is McpReadOutcome.Loaded -> copy(load = McpLoad.Ready, page = outcome.page, probes = emptyMap())
            is McpReadOutcome.Unsupported -> copy(load = McpLoad.Unsupported(outcome.why))
            is McpReadOutcome.Failed -> copy(load = McpLoad.Failed(outcome.why))
        }
    }

    // ----------------------------------------------------------------- the form

    fun openForm(draft: McpDraft): McpState = copy(draft = draft, problems = emptyList(), review = null)

    /** Any edit drops what the work host found wrong, and a review of what is no longer typed. */
    fun editDraft(edit: (McpDraft) -> McpDraft): McpState {
        val now = draft ?: return this
        return copy(draft = edit(now), problems = emptyList(), review = null)
    }

    fun closeForm(): McpState = copy(draft = null, problems = emptyList(), review = null)

    /** The user cancelled the review: the form stays as it was typed. */
    fun cancelReview(): McpState = copy(review = null)

    // ------------------------------------------------------------------ changing

    fun beginChange(label: String): McpState = copy(change = label, notice = null, problems = emptyList())

    fun saveFinished(begun: SettingsSource, ask: McpAsk, outcome: McpSaveOutcome): McpState {
        if (source != begun || change == null) return this
        val idle = copy(change = null)
        val fromForm = ask.change == null
        return when (outcome) {
            is McpSaveOutcome.Saved -> idle.copy(
                load = McpLoad.Ready,
                page = outcome.page,
                stale = false,
                notice = ManageNotice.Done(listOf(ManageLine(ask.done), ManageLine(MCP_APPLIES_LATER))),
                draft = null,
                problems = emptyList(),
                review = null,
                probes = emptyMap(),
            )
            is McpSaveOutcome.NeedsConfirmation -> idle.copy(
                page = outcome.page,
                // Without the form there is nothing to send again.
                review = if (fromForm && draft == null) null else McpPendingReview(outcome.confirmation, ask.change),
            )
            is McpSaveOutcome.Conflict -> idle.copy(
                page = outcome.page,
                probes = emptyMap(),
                review = null,
                notice = ManageNotice.Failed(
                    if (fromForm) "${outcome.why}. The list is read as it is now; your form is kept as you typed it."
                    else outcome.why,
                ),
            )
            is McpSaveOutcome.Invalid -> idle.copy(
                page = outcome.page,
                review = null,
                problems = outcome.problems,
                notice = if (fromForm) null else ManageNotice.Failed(outcome.problems.flatMap { it.messages }.joinToString(" ")),
            )
            is McpSaveOutcome.Unsupported -> idle.copy(load = McpLoad.Unsupported(outcome.why), draft = null, review = null)
            is McpSaveOutcome.Failed -> idle.copy(notice = ManageNotice.Failed(outcome.why), review = null)
            // It may have been saved: the form with its secrets is dropped, and what the list holds is read again.
            is McpSaveOutcome.Unknown -> idle.copy(
                notice = ManageNotice.Unknown(outcome.why),
                stale = true,
                draft = null,
                problems = emptyList(),
                review = null,
            )
        }
    }

    /** Where the screen that sent [ask] goes once it came to [outcome], with the state [after] it. */
    fun stepAfter(ask: McpAsk, outcome: McpSaveOutcome): McpStep {
        val fromForm = ask.change == null
        return when (outcome) {
            is McpSaveOutcome.Saved -> McpStep.ToList
            is McpSaveOutcome.NeedsConfirmation -> if (review != null) McpStep.ToReview else McpStep.Stay
            is McpSaveOutcome.Conflict, is McpSaveOutcome.Invalid, is McpSaveOutcome.Failed ->
                if (fromForm && draft != null) McpStep.ToForm else McpStep.ToList
            is McpSaveOutcome.Unsupported, is McpSaveOutcome.Unknown -> McpStep.ToList
        }
    }

    // ------------------------------------------------------------------- checking

    fun beginProbe(id: String): McpState = copy(probing = id, probes = probes - id)

    fun probeFinished(begun: SettingsSource, id: String, outcome: McpProbeOutcome): McpState {
        if (source != begun || probing != id) return this
        val idle = copy(probing = null)
        return when (outcome) {
            is McpProbeOutcome.Done -> idle.copy(probes = probes + (id to McpProbeResult(outcome.tone, outcome.text)))
            is McpProbeOutcome.Failed -> idle.copy(probes = probes + (id to McpProbeResult(McpTone.BAD, outcome.why)))
            is McpProbeOutcome.Unsupported -> idle.copy(load = McpLoad.Unsupported(outcome.why))
        }
    }

    // ------------------------------------------------------------------ registry

    /** Typing over the query drops what was asked for the one before, and the answer still on its way. */
    fun typeQuery(text: String): McpState {
        val kept = search.asked != null && search.asked == text.trim()
        return copy(search = if (kept) search.copy(query = text) else McpSearchState(query = text))
    }

    /** A query too short to ask says so and asks nothing. */
    fun tooShort(): McpState = copy(search = McpSearchState(query = search.query, hint = MCP_SEARCH_HINT))

    fun beginSearch(): McpState {
        val asked = search.query.trim()
        return copy(search = McpSearchState(query = search.query, asked = asked, running = true))
    }

    fun beginMore(): McpState = copy(search = search.copy(more = true, error = null))

    /** [cursor] is the page asked for after the first. */
    fun searchFinished(begun: SettingsSource, asked: String, cursor: String?, outcome: McpRegistryOutcome): McpState {
        if (source != begun || search.asked != asked) return this
        if (if (cursor == null) !search.running else !search.more) return this
        val idle = search.copy(running = false, more = false)
        return when (outcome) {
            is McpRegistryOutcome.Found -> {
                if (outcome.query != asked) return this
                copy(search = idle.copy(candidates = outcome.candidates, next = outcome.nextCursor, hint = null, error = null))
            }
            is McpRegistryOutcome.TooShort -> copy(search = McpSearchState(query = search.query, hint = outcome.hint))
            is McpRegistryOutcome.RegistryFailed -> copy(search = idle.copy(error = outcome.why))
            is McpRegistryOutcome.Failed -> copy(search = idle.copy(error = outcome.why))
            is McpRegistryOutcome.Unsupported -> copy(search = idle, load = McpLoad.Unsupported(outcome.why))
        }
    }

    // --------------------------------------------------------------- other tools

    fun beginScan(): McpState = copy(scan = McpScanState(running = true))

    fun scanFinished(begun: SettingsSource, outcome: McpDiscoverOutcome): McpState {
        if (source != begun || !scan.running) return this
        return when (outcome) {
            is McpDiscoverOutcome.Found ->
                copy(scan = McpScanState(groups = outcome.groups, truncatedNote = outcome.truncatedNote))
            is McpDiscoverOutcome.Unsupported -> copy(scan = McpScanState(), load = McpLoad.Unsupported(outcome.why))
            is McpDiscoverOutcome.Failed -> copy(scan = McpScanState(error = outcome.why))
        }
    }

    fun dismissNotice(): McpState = copy(notice = null)
}

/** The route a step leads to from [route], or none to stay. */
internal fun mcpDestination(step: McpStep, route: SettingsRoute): SettingsRoute? {
    val from: McpFrom? = when (route) {
        is SettingsRoute.McpForm -> route.from
        is SettingsRoute.McpReview -> route.form
        else -> null
    }
    return when (step) {
        McpStep.Stay -> null
        McpStep.ToList -> SettingsRoute.Mcp
        McpStep.ToReview -> SettingsRoute.McpReview(from)
        McpStep.ToForm -> from?.let { SettingsRoute.McpForm(it) }
    }
}

/** The line a server's row says of the agents it is given to. */
internal fun mcpAgentsLine(row: McpServerRow, page: McpListPage): String {
    if (row.agents.isEmpty()) return "Every agent that takes servers"
    return row.agents.joinToString(", ") { key -> page.agents.firstOrNull { it.key == key }?.label ?: key }
}

/** One header or variable of a kept server as the list says it: its name and how it is given, never a value that is not plain. */
internal fun mcpEntryLine(entry: McpEntryView): String = when (entry.how) {
    McpEntryHow.PLAIN -> "${entry.name} = ${entry.plainValue.orEmpty()}"
    McpEntryHow.SECRET -> "${entry.name}: secret, ${if (entry.secretSet) "set" else "not set"}"
    McpEntryHow.INHERIT -> "${entry.name}: from the work machine's environment"
}
