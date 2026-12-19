package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.RemoteAuthRequest
import io.github.aikawa9376.tsumugi.core.RemoteAuthResult
import io.github.aikawa9376.tsumugi.core.McpChange
import io.github.aikawa9376.tsumugi.core.McpDefinitionInput
import io.github.aikawa9376.tsumugi.core.McpDiscoverOutcome
import io.github.aikawa9376.tsumugi.core.McpProbeOutcome
import io.github.aikawa9376.tsumugi.core.McpReadOutcome
import io.github.aikawa9376.tsumugi.core.McpRegistryOutcome
import io.github.aikawa9376.tsumugi.core.McpReviewRef
import io.github.aikawa9376.tsumugi.core.McpSaveOutcome
import io.github.aikawa9376.tsumugi.core.McpServerRow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * The asks of the MCP servers page, each bound to the connection it was begun on. A gateway answers `Failed`
 * for a read and `Unknown` for a change when the connection changed under it; it never raises for the work host.
 * A change carries a typed secret only for as long as the ask is on its way.
 */
internal class McpGateway(
    val read: suspend (SettingsSource) -> McpReadOutcome,
    val save: suspend (SettingsSource, McpChange) -> McpSaveOutcome,
    val confirm: suspend (SettingsSource, McpChange, List<McpReviewRef>) -> McpSaveOutcome,
    val search: suspend (SettingsSource, query: String, cursor: String?) -> McpRegistryOutcome,
    val probe: suspend (SettingsSource, id: String) -> McpProbeOutcome,
    val discover: suspend (SettingsSource) -> McpDiscoverOutcome,
    val auth: suspend (SettingsSource, String, RemoteAuthRequest) -> RemoteAuthResult = { _, _, _ -> RemoteAuthResult.Failed("Unavailable") },
)

private const val NO_ANSWER = "The work machine did not answer."
private const val NO_CONFIRMATION = "The work machine did not confirm it."

/**
 * The MCP servers page's state and the asks that move it. It lives with the work model, so what was read
 * survives the page being left for a form or a review; the screens call [opened] when the page comes in front
 * and [left] when it goes, and nothing is read in between or on its own. The form's draft, and any secret in
 * it, is dropped as the screens that hold it are left.
 */
internal class McpController(
    private val scope: CoroutineScope,
    private val gateway: McpGateway,
    private val newId: () -> String = ::newMcpServerId,
) {
    suspend fun auth(source: SettingsSource, id: String, request: RemoteAuthRequest) = gateway.auth(source, id, request)

    private val shown = MutableStateFlow(McpState())
    val state: StateFlow<McpState> = shown.asStateFlow()

    /** Set the state only if [allowed] holds of the one it replaces; true when it was set. */
    private fun begin(allowed: (McpState) -> Boolean, next: (McpState) -> McpState): Boolean {
        while (true) {
            val before = shown.value
            if (!allowed(before)) return false
            if (shown.compareAndSet(before, next(before))) return true
        }
    }

    fun connection(current: SettingsSource?) = shown.update { it.connection(current) }

    /** The page came in front on `current`: read once for this visit and this connection. */
    fun opened(current: SettingsSource?) {
        connection(current)
        if (current != null && shown.value.load == McpLoad.Idle) read(current)
    }

    /** The page went out of front. */
    fun left() = shown.update { it.left() }

    /** A screen of the page came in front. */
    fun entered(route: SettingsRoute) = shown.update { it.entered(route) }

    /** The user asked for the list again. */
    fun reload(current: SettingsSource?) {
        connection(current)
        if (current != null) read(current)
    }

    private fun read(current: SettingsSource) {
        val began = begin({ it.source == current && it.load != McpLoad.Loading && it.change == null }) { it.beginRead() }
        if (!began) return
        scope.launch {
            val outcome = runCatching { gateway.read(current) }.getOrElse { McpReadOutcome.Failed(it.message ?: NO_ANSWER) }
            shown.update { it.readFinished(current, outcome) }
        }
    }

    /** After a change: when the list is out of date and the page is in front, read it again. */
    private fun readAgainIfStale(begun: SettingsSource) {
        val now = shown.value
        if (now.stale && now.source == begun && now.load != McpLoad.Idle) read(begun)
    }

    fun dismissNotice() = shown.update { it.dismissNotice() }

    // ------------------------------------------------------------------ the form

    /** A blank form for a new server; true when it was opened. */
    fun openNew(current: SettingsSource?): Boolean =
        current != null && begin({ it.mayOpenForm(current) }) { it.openForm(McpDraft.blank(newId())) }

    /** The form of a server of the list, with the secrets it holds shown as set. */
    fun openEdit(current: SettingsSource?, row: McpServerRow): Boolean =
        current != null && begin({ it.mayOpenForm(current) && it.row(row.id) != null }) {
            it.openForm(McpDraft.of(row.form, row.heldEntries(), newId))
        }

    /** The form of a template of the registry or another tool: its names, and no values. */
    fun openTemplate(current: SettingsSource?, template: McpDefinitionInput): Boolean =
        current != null && begin({ it.mayOpenForm(current) }) { it.openForm(McpDraft.of(template, emptyList(), newId)) }

    fun editDraft(edit: (McpDraft) -> McpDraft) = shown.update { it.editDraft(edit) }

    /** The user cancelled the review. The form is as it was typed. */
    fun cancelReview() = shown.update { it.cancelReview() }

    // -------------------------------------------------------------------- changes

    /**
     * Send one change and follow its answer. [make] is the ask; the state it left is what the screen follows
     * with the [McpStep] it returns.
     */
    private suspend fun send(
        current: SettingsSource?,
        label: String,
        ask: McpAsk,
        allowed: (McpState) -> Boolean,
        make: suspend (SettingsSource) -> McpSaveOutcome,
    ): McpStep {
        if (current == null || !begin(allowed) { it.beginChange(label) }) return McpStep.Stay
        return scope.async {
            val outcome = runCatching { make(current) }.getOrElse { McpSaveOutcome.Unknown(it.message ?: NO_CONFIRMATION) }
            shown.update { it.saveFinished(current, ask, outcome) }
            val step = shown.value.stepAfter(ask, outcome)
            readAgainIfStale(current)
            step
        }.await()
    }

    /** Turn a server on or off, as one change of the list. */
    suspend fun switch(current: SettingsSource?, row: McpServerRow, enabled: Boolean): McpStep {
        val change = McpChange.Switch(row.id, enabled)
        return send(
            current,
            "${if (enabled) "Turning on" else "Turning off"} ${row.name}",
            McpAsk(change, "${row.name} is ${if (enabled) "on" else "off"}."),
            { it.mayChange(current) && it.row(row.id) != null },
        ) { gateway.save(it, change) }
    }

    /** Delete a server of the list, once the user confirmed it. */
    suspend fun delete(current: SettingsSource?, row: McpServerRow): McpStep {
        val change = McpChange.Delete(row.id)
        return send(
            current,
            "Deleting ${row.name}",
            McpAsk(change, "${row.name} is deleted."),
            { it.mayChange(current) && it.row(row.id) != null },
        ) { gateway.save(it, change) }
    }

    /** Ask the work host what a server waiting for confirmation is, to review it. */
    suspend fun reviewWaiting(current: SettingsSource?, row: McpServerRow): McpStep {
        val change = McpChange.Confirm
        return send(
            current,
            "Asking what to confirm of ${row.name}",
            McpAsk(change, "Confirmed."),
            { it.mayReview(current, row) },
        ) { gateway.save(it, change) }
    }

    /** Save the form. The work host may ask for its confirmation first; nothing is confirmed here. */
    suspend fun save(current: SettingsSource?): McpStep {
        val draft = shown.value.draft ?: return McpStep.Stay
        val change = McpChange.Save(draft.input())
        return send(
            current,
            "Saving ${draft.name.ifBlank { "the server" }}",
            McpAsk(null, "Saved ${draft.name.ifBlank { "the server" }}."),
            { it.maySave(current) },
        ) { gateway.save(it, change) }
    }

    /**
     * Send the change again with what the user saw of the work host's review. Only the review screen's own
     * Confirm calls this: it sends the very change that was reviewed (the form's, with the secrets typed) and
     * exactly the references the review showed.
     */
    suspend fun confirm(current: SettingsSource?): McpStep {
        val now = shown.value
        val review = now.review ?: return McpStep.Stay
        val change = review.change ?: now.draft?.let { McpChange.Save(it.input()) } ?: return McpStep.Stay
        val name = review.confirmation.reviews.firstOrNull()?.name
        return send(
            current,
            "Saving ${name ?: "the servers"}",
            McpAsk(review.change, "Saved ${name ?: "the servers"}."),
            { it.review == review && it.mayConfirm(current) },
        ) { gateway.confirm(it, change, review.confirmation.refs) }
    }

    // -------------------------------------------------------------------- checking

    /** Ask whether a server answers, when the user pressed Check. */
    fun probe(current: SettingsSource?, row: McpServerRow) {
        if (current == null || !begin({ it.mayCheck(current, row) && it.row(row.id) != null }) { it.beginProbe(row.id) }) return
        scope.launch {
            val outcome = runCatching { gateway.probe(current, row.id) }.getOrElse { McpProbeOutcome.Failed(it.message ?: NO_ANSWER) }
            shown.update { it.probeFinished(current, row.id, outcome) }
        }
    }

    // -------------------------------------------------------------------- registry

    fun query(text: String) = shown.update { it.typeQuery(text) }

    /** Search the registry for what is typed; one that is too short says so and asks nothing. */
    fun search(current: SettingsSource?) {
        if (current == null) return
        if (shown.value.search.query.trim().length < MCP_SEARCH_MIN) {
            shown.update { it.tooShort() }
            return
        }
        if (!begin({ it.maySearch(current) }) { it.beginSearch() }) return
        val asked = shown.value.search.asked ?: return
        scope.launch {
            val outcome = runCatching { gateway.search(current, asked, null) }
                .getOrElse { McpRegistryOutcome.Failed(it.message ?: NO_ANSWER) }
            shown.update { it.searchFinished(current, asked, null, outcome) }
        }
    }

    /** The user stopped typing: search, if what is typed is long enough and was not asked yet. */
    fun searchIfDue(current: SettingsSource?) {
        if (shown.value.searchDue(current)) search(current)
    }

    /** The next page of the query shown. */
    fun more(current: SettingsSource?) {
        if (current == null || !begin({ it.mayMore(current) }) { it.beginMore() }) return
        val asked = shown.value.search.asked ?: return
        val cursor = shown.value.search.next ?: return
        scope.launch {
            val outcome = runCatching { gateway.search(current, asked, cursor) }
                .getOrElse { McpRegistryOutcome.Failed(it.message ?: NO_ANSWER) }
            shown.update { it.searchFinished(current, asked, cursor, outcome) }
        }
    }

    // ----------------------------------------------------------------- other tools

    /** Look in the other tools' files, when the user pressed Scan. */
    fun scan(current: SettingsSource?) {
        if (current == null || !begin({ it.mayScan(current) }) { it.beginScan() }) return
        scope.launch {
            val outcome = runCatching { gateway.discover(current) }.getOrElse { McpDiscoverOutcome.Failed(it.message ?: NO_ANSWER) }
            shown.update { it.scanFinished(current, outcome) }
        }
    }
}
