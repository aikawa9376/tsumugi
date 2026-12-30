package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ExternalSkillForm
import io.github.aikawa9376.tsumugi.core.ExternalSkillOutcome
import io.github.aikawa9376.tsumugi.core.LeftCopyRef
import io.github.aikawa9376.tsumugi.core.ShippedChange
import io.github.aikawa9376.tsumugi.core.ShippedChangeOutcome
import io.github.aikawa9376.tsumugi.core.SkillDeleteOutcome
import io.github.aikawa9376.tsumugi.core.SkillEntryView
import io.github.aikawa9376.tsumugi.core.SkillInstallOutcome
import io.github.aikawa9376.tsumugi.core.SkillPreviewOutcome
import io.github.aikawa9376.tsumugi.core.SkillSearchOutcome
import io.github.aikawa9376.tsumugi.core.SkillsReadOutcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * The asks of the Skills page, each bound to the connection it was begun on. A gateway answers `Failed` for a
 * read and `Unknown` for a change when the connection changed under it; it never raises for the work host.
 */
internal class SkillsGateway(
    val read: suspend (SettingsSource) -> SkillsReadOutcome,
    val preview: suspend (SettingsSource, place: String, name: String) -> SkillPreviewOutcome,
    val changeShipped: suspend (SettingsSource, ShippedChange) -> ShippedChangeOutcome,
    val replaceLeft: suspend (SettingsSource, List<LeftCopyRef>) -> ShippedChangeOutcome,
    val search: suspend (SettingsSource, query: String) -> SkillSearchOutcome,
    val checkUpdate: suspend (SettingsSource, place: String, name: String) -> ExternalSkillOutcome,
    val resolve: suspend (SettingsSource, ExternalSkillForm) -> ExternalSkillOutcome,
    val install: suspend (SettingsSource, proposalId: String, confirmed: Boolean) -> SkillInstallOutcome,
    val delete: suspend (SettingsSource, place: String, name: String, confirmed: Boolean) -> SkillDeleteOutcome,
)

/** What a check of a skill to get came to, for the screen to follow. */
internal enum class Checked { Proposal, Choose, Nothing }

/**
 * The Skills page's state and the asks that move it. It lives with the work model, so what was read and typed
 * survives the page being left for one skill's text or the confirmation; the screens call [opened] when the
 * page comes in front and [left] when it goes, and nothing is read in between or on its own.
 */
internal class SkillsController(
    private val scope: CoroutineScope,
    private val gateway: SkillsGateway,
) {
    private val shown = MutableStateFlow(SkillsState())
    val state: StateFlow<SkillsState> = shown.asStateFlow()

    /** Set the state only if [allowed] holds of the one it replaces; true when it was set. */
    private fun begin(allowed: (SkillsState) -> Boolean, next: (SkillsState) -> SkillsState): Boolean {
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
        if (current != null && shown.value.load == SkillsLoad.Idle) read(current)
    }

    /** The page went out of front. */
    fun left() = shown.update { it.left() }

    /** The user asked for the list again. */
    fun reload(current: SettingsSource?) {
        connection(current)
        if (current != null) read(current)
    }

    private fun read(current: SettingsSource) {
        val began = begin({ it.source == current && it.load != SkillsLoad.Loading && it.change == null && !it.checking }) {
            it.beginRead()
        }
        if (!began) return
        scope.launch {
            val outcome = runCatching { gateway.read(current) }
                .getOrElse { SkillsReadOutcome.Failed(it.message ?: "The work machine did not answer.") }
            shown.update { it.readFinished(current, outcome) }
        }
    }

    /** After a change: when the list is out of date and the page is in front, read it again. */
    private fun readAgainIfStale(begun: SettingsSource) {
        val now = shown.value
        if (now.stale && now.source == begun && now.load != SkillsLoad.Idle) read(begun)
    }

    fun filter(edit: (SkillsFilter) -> SkillsFilter) = shown.update { it.editFilter(edit) }

    fun form(edit: (SkillsForm) -> SkillsForm) = shown.update { it.editForm(edit) }

    fun dismissNotice() = shown.update { it.dismissNotice() }

    /** The user took a search hit: its source fills the form, when it can be fetched. */
    fun pickHit(hit: io.github.aikawa9376.tsumugi.core.SkillHitView) = shown.update { it.pickHit(hit) }

    // ------------------------------------------------------------ one skill's text

    /** The text of a skill, read when its screen is in front and not again while it is the one shown. */
    fun preview(current: SettingsSource?, place: String, name: String) {
        val began = begin({ s ->
            s.mayRead(current) &&
                (s.preview == null || s.preview.place != place || s.preview.name != name || s.preview.load is PreviewLoad.Failed)
        }) { it.beginPreview(place, name) }
        if (!began || current == null) return
        scope.launch {
            val outcome = runCatching { gateway.preview(current, place, name) }
                .getOrElse { SkillPreviewOutcome.Failed(it.message ?: "The work machine did not answer.") }
            shown.update { it.previewFinished(current, place, name, outcome) }
        }
    }

    fun closePreview() = shown.update { it.closePreview() }

    // ------------------------------------------------------ shipped skills

    fun installShipped(current: SettingsSource?, skill: String, place: String) =
        shipped(current, "Installing $skill", ShippedChange(listOf(skill), listOf(place), update = false)) {
            val standing = it.standing(skill, place)
            standing != null && it.mayInstallShipped(current, standing)
        }

    fun updateShipped(current: SettingsSource?, skill: String, place: String) =
        shipped(current, "Updating $skill", ShippedChange(listOf(skill), listOf(place), update = true)) {
            val standing = it.standing(skill, place)
            standing != null && it.mayUpdateShipped(current, standing)
        }

    fun updateAll(current: SettingsSource?) =
        shipped(current, "Updating shipped skills", ShippedChange(emptyList(), emptyList(), update = true)) {
            it.mayUpdateAll(current)
        }

    private fun shipped(
        current: SettingsSource?,
        label: String,
        change: ShippedChange,
        allowed: (SkillsState) -> Boolean,
    ) {
        if (current == null || !begin(allowed) { it.beginChange(label) }) return
        scope.launch {
            val outcome = runCatching { gateway.changeShipped(current, change) }
                .getOrElse { ShippedChangeOutcome.Unknown(it.message ?: "The work machine did not confirm it.", listStale = true) }
            shown.update { it.shippedFinished(current, outcome) }
            readAgainIfStale(current)
        }
    }

    /** The user answered yes to the question the core asked: replace the copies it left, each moved to a backup. */
    fun replaceLeft(current: SettingsSource?) {
        val copies = shown.value.replace?.copies?.map { LeftCopyRef(it.skill, it.place) } ?: return
        if (current == null || !begin({ it.replace != null && it.mayChange(current) }) { it.beginChange("Replacing changed copies") }) return
        scope.launch {
            val outcome = runCatching { gateway.replaceLeft(current, copies) }
                .getOrElse { ShippedChangeOutcome.Unknown(it.message ?: "The work machine did not confirm it.", listStale = true) }
            shown.update { it.shippedFinished(current, outcome) }
            readAgainIfStale(current)
        }
    }

    /** The user answered no: the copies stay as they are. */
    fun declineReplace() = shown.update { it.declineReplace() }

    // ------------------------------------------------------------- delete

    /** Delete one skill of the list, once the user confirmed the wording of its `delete`. */
    fun delete(current: SettingsSource?, entry: SkillEntryView) {
        if (current == null || !begin({ it.mayDelete(current) }) { it.beginChange("Deleting ${entry.name}") }) return
        scope.launch {
            val outcome = runCatching { gateway.delete(current, entry.place, entry.name, true) }
                .getOrElse { SkillDeleteOutcome.Unknown(it.message ?: "The work machine did not confirm it.", listStale = true) }
            shown.update { it.deleteFinished(current, outcome) }
            readAgainIfStale(current)
        }
    }

    // ------------------------------------------------------ getting a skill

    /** Search skills.sh; a blank query asks nothing. */
    fun search(current: SettingsSource?) {
        if (current == null || !begin({ it.maySearch(current) }) { it.beginSearch() }) return
        val asked = shown.value.search.asked
        scope.launch {
            val outcome = runCatching { gateway.search(current, asked) }
                .getOrElse { SkillSearchOutcome.Failed(it.message ?: "The work machine did not answer.") }
            shown.update { it.searchFinished(current, asked, outcome) }
        }
    }

    /**
     * Read the repository the form names into a proposal, which writes nothing, or the skills to choose from;
     * [pick] is the candidate chosen among them. The screen follows the answer.
     */
    suspend fun check(current: SettingsSource?, pick: String? = null): Checked {
        if (current == null) return Checked.Nothing
        val form = shown.value.externalForm(pick) ?: return Checked.Nothing
        if (!begin({ it.mayCheck(current) }) { it.beginCheck(pick) }) return Checked.Nothing
        return readProposal(current) { gateway.resolve(current, form) }
    }

    suspend fun checkUpdate(current: SettingsSource?, place: String, name: String): Checked {
        if (current == null) return Checked.Nothing
        if (!begin({ it.mayChange(current) && it.entry(place, name)?.updatable == true }) { it.beginCheck() }) {
            return Checked.Nothing
        }
        return readProposal(current) { gateway.checkUpdate(current, place, name) }
    }

    private suspend fun readProposal(current: SettingsSource, read: suspend () -> ExternalSkillOutcome): Checked {
        return scope.async {
            val outcome = runCatching { read() }
                .getOrElse { ExternalSkillOutcome.Failed(it.message ?: "The work machine did not answer.") }
            shown.update { it.checkFinished(current, outcome) }
            when (outcome) {
                is ExternalSkillOutcome.Proposal -> Checked.Proposal
                is ExternalSkillOutcome.Choose -> Checked.Choose
                else -> Checked.Nothing
            }
        }.await()
    }

    /**
     * Install the proposal the confirmation shows, from its own Install button and nowhere else. True when the
     * screen is to leave the confirmation: the skill was installed, or may have been.
     */
    suspend fun installProposal(current: SettingsSource?): Boolean {
        val proposal = shown.value.proposal ?: return false
        if (current == null) return false
        val allowed = { s: SkillsState -> s.proposal?.proposalId == proposal.proposalId && s.mayInstallProposal(current) }
        if (!begin(allowed) { it.beginChange("Installing ${proposal.name}") }) return false
        return scope.async {
            val outcome = runCatching { gateway.install(current, proposal.proposalId, true) }
                .getOrElse { SkillInstallOutcome.Unknown(it.message ?: "The work machine did not confirm it.", listStale = true) }
            shown.update { it.installFinished(current, outcome) }
            readAgainIfStale(current)
            outcome is SkillInstallOutcome.Done || outcome is SkillInstallOutcome.Unknown
        }.await()
    }
}
