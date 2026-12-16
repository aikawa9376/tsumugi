package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ExternalSkillForm
import io.github.aikawa9376.tsumugi.core.ExternalSkillOutcome
import io.github.aikawa9376.tsumugi.core.LeftCopyView
import io.github.aikawa9376.tsumugi.core.ShippedChangeOutcome
import io.github.aikawa9376.tsumugi.core.ShippedStandingView
import io.github.aikawa9376.tsumugi.core.SkillCandidateView
import io.github.aikawa9376.tsumugi.core.SkillDeleteOutcome
import io.github.aikawa9376.tsumugi.core.SkillEntryView
import io.github.aikawa9376.tsumugi.core.SkillHitView
import io.github.aikawa9376.tsumugi.core.SkillInstallOutcome
import io.github.aikawa9376.tsumugi.core.SkillOriginKind
import io.github.aikawa9376.tsumugi.core.SkillPlaceView
import io.github.aikawa9376.tsumugi.core.SkillPreviewOutcome
import io.github.aikawa9376.tsumugi.core.SkillProposalView
import io.github.aikawa9376.tsumugi.core.SkillSearchOutcome
import io.github.aikawa9376.tsumugi.core.SkillsPage
import io.github.aikawa9376.tsumugi.core.SkillsReadOutcome

/*
 * The state of the Skills page. The phone's core derives every verdict (what may be installed, what a
 * confirmation says, whether the list is stale); this file only keeps what the screens draw, which asks may be
 * sent now, and drops what belongs to a connection that is gone. It calls no native code, so a test can drive it.
 */

internal sealed interface SkillsLoad {
    /** Nothing was read on this visit to the page. */
    data object Idle : SkillsLoad

    data object Loading : SkillsLoad

    data object Ready : SkillsLoad

    /** The work host does not advertise skills management; `why` is the core's words. */
    data class Unsupported(val why: String) : SkillsLoad

    data class Failed(val why: String) : SkillsLoad
}

/** The words, origin and place the list is narrowed by. */
internal data class SkillsFilter(
    val words: String = "",
    val origin: SkillOriginKind? = null,
    val place: String? = null,
) {
    val active: Boolean get() = words.isNotBlank() || origin != null || place != null
}

/** What is typed to get a skill. It survives going to the confirmation and back. */
internal data class SkillsForm(
    val query: String = "",
    val source: String = "",
    val skill: String = "",
    val reference: String = "",
    val name: String = "",
    /** The place's id; none until the list says where an added skill goes. */
    val target: String? = null,
    /** Incremented only when the app fills or clears the form, never for user typing. */
    val externalRevision: Long = 0L,
)

internal data class SkillsSearch(
    /** The query last sent; a result for another one is not shown. */
    val asked: String = "",
    val running: Boolean = false,
    val hits: List<SkillHitView>? = null,
    val error: String? = null,
)

internal sealed interface PreviewLoad {
    data object Loading : PreviewLoad

    data class Text(val text: String, val truncated: Boolean, val bytes: ULong, val notice: String?) : PreviewLoad

    data class Failed(val why: String) : PreviewLoad
}

internal data class SkillPreview(val place: String, val name: String, val load: PreviewLoad)

/** The question the core asked before replacing the copies it left alone, and which copies. */
internal data class ReplacePrompt(val question: String, val copies: List<LeftCopyView>)

/** The skills of a repository that holds several, to choose from. */
internal data class SkillChoice(val repository: String, val commit: String, val candidates: List<SkillCandidateView>)

internal data class SkillGroup(val place: SkillPlaceView, val entries: List<SkillEntryView>)

internal data class SkillsState(
    /** The machine the page was last read for; what was read for another machine is dropped. */
    val machine: String? = null,
    /** The connection the state belongs to. A result of another one is dropped. */
    val source: SettingsSource? = null,
    val load: SkillsLoad = SkillsLoad.Idle,
    val page: SkillsPage? = null,
    /** The list has to be read again: something was changed, or may have been. */
    val stale: Boolean = false,
    /** What a change on its way is called; none when nothing is being changed. */
    val change: String? = null,
    val notice: ManageNotice? = null,
    val replace: ReplacePrompt? = null,
    val filter: SkillsFilter = SkillsFilter(),
    val form: SkillsForm = SkillsForm(),
    val search: SkillsSearch = SkillsSearch(),
    val checking: Boolean = false,
    val checkError: String? = null,
    val choice: SkillChoice? = null,
    val proposal: SkillProposalView? = null,
    val preview: SkillPreview? = null,
) {
    // ------------------------------------------------------- what may be sent

    /** The page was read for the connection it is in front of, and may be acted on. */
    fun available(current: SettingsSource?): Boolean =
        current != null && current == source && load == SkillsLoad.Ready && page != null

    /** A read of one skill's text: allowed once the list is, and not on a host that does not speak it. */
    fun mayRead(current: SettingsSource?): Boolean =
        current != null && current == source && load != SkillsLoad.Idle && load !is SkillsLoad.Unsupported

    /** One change at a time: nothing that changes the machine is offered while one is on its way. */
    fun mayChange(current: SettingsSource?): Boolean = available(current) && change == null && !checking

    fun mayInstallShipped(current: SettingsSource?, standing: ShippedStandingView): Boolean =
        mayChange(current) && standing.canInstall

    fun mayUpdateShipped(current: SettingsSource?, standing: ShippedStandingView): Boolean =
        mayChange(current) && standing.canUpdate

    fun mayUpdateAll(current: SettingsSource?): Boolean = mayChange(current) && page?.canUpdateAll == true

    fun mayDelete(current: SettingsSource?): Boolean = mayChange(current)

    fun maySearch(current: SettingsSource?): Boolean =
        available(current) && form.query.isNotBlank() && !search.running

    fun mayCheck(current: SettingsSource?): Boolean =
        mayChange(current) && form.source.isNotBlank() && form.target != null

    /** Whether the confirmation's Install may be tapped: the core's word on the proposal it holds, nothing more. */
    fun mayInstallProposal(current: SettingsSource?): Boolean =
        mayChange(current) && proposal?.canInstall == true

    /** The skill the list holds under this place and name, if it does. */
    fun entry(place: String, name: String): SkillEntryView? =
        page?.entries?.firstOrNull { it.place == place && it.name == name }

    /** The list was read and no longer holds this skill: its text screen has nothing to show. */
    fun gone(place: String, name: String): Boolean = load == SkillsLoad.Ready && page != null && entry(place, name) == null

    /** How the list says a shipped skill stands in a place. */
    fun standing(skill: String, place: String): ShippedStandingView? =
        page?.shipped?.firstOrNull { it.name == skill }?.places?.firstOrNull { it.place == place }

    /** Why the whole page is unavailable, or null. */
    fun unavailable(machineName: String, current: SettingsSource?): String? =
        manageUnavailable(machineName, current != null, (load as? SkillsLoad.Unsupported)?.why)

    // -------------------------------------------------------------- connection

    /**
     * The state as the connection `current` finds it. What a connection of another generation read or held
     * is dropped; a change that was on its way is never said to be done; what was typed stays while the
     * machine does, and goes with it.
     */
    fun connection(current: SettingsSource?): SkillsState {
        if (current == source) return this
        if (current != null && machine != null && current.machine != machine) {
            return SkillsState(machine = current.machine, source = current)
        }
        val lost = change != null
        return copy(
            machine = current?.machine ?: machine,
            source = current,
            load = SkillsLoad.Idle,
            stale = stale || lost,
            change = null,
            notice = if (lost) ManageNotice.Unknown(CONNECTION_CHANGED_DURING_CHANGE) else notice,
            replace = null,
            search = search.copy(running = false),
            checking = false,
            choice = null,
            proposal = null,
            preview = preview?.takeIf { it.load is PreviewLoad.Text },
        )
    }

    /**
     * The page went out of front: the next visit reads again, and what was said of the last change is old. A
     * change still on its way finishes and is kept; nothing is read for a page that is not in front.
     */
    fun left(): SkillsState = copy(
        load = if (load is SkillsLoad.Unsupported) load else SkillsLoad.Idle,
        notice = null,
        replace = null,
    )

    // ------------------------------------------------------------------- reading

    fun beginRead(): SkillsState = copy(load = SkillsLoad.Loading, stale = false)

    fun readFinished(begun: SettingsSource, outcome: SkillsReadOutcome): SkillsState {
        if (source != begun || load != SkillsLoad.Loading) return this
        return when (outcome) {
            is SkillsReadOutcome.Loaded -> copy(
                load = SkillsLoad.Ready,
                page = outcome.page,
                // The core forgets what it held of proposals when the list is read.
                proposal = null,
                choice = null,
                form = form.withTargetIn(outcome.page),
                filter = filter.within(outcome.page),
            )
            is SkillsReadOutcome.Unsupported -> copy(load = SkillsLoad.Unsupported(outcome.why))
            is SkillsReadOutcome.Failed -> copy(load = SkillsLoad.Failed(outcome.why))
        }
    }

    fun beginPreview(place: String, name: String): SkillsState =
        copy(preview = SkillPreview(place, name, PreviewLoad.Loading))

    fun previewFinished(begun: SettingsSource, place: String, name: String, outcome: SkillPreviewOutcome): SkillsState {
        val shown = preview
        if (source != begun || shown == null || shown.place != place || shown.name != name) return this
        return when (outcome) {
            is SkillPreviewOutcome.Loaded ->
                copy(preview = shown.copy(load = PreviewLoad.Text(outcome.text, outcome.truncated, outcome.bytes, outcome.notice)))
            is SkillPreviewOutcome.Unsupported -> copy(preview = null, load = SkillsLoad.Unsupported(outcome.why))
            is SkillPreviewOutcome.Failed -> copy(preview = shown.copy(load = PreviewLoad.Failed(outcome.why)))
        }
    }

    fun closePreview(): SkillsState = if (preview == null) this else copy(preview = null)

    // ------------------------------------------------------------------ changing

    fun beginChange(label: String): SkillsState = copy(change = label, notice = null, replace = null)

    /** The answer of installing, updating or replacing shipped skills. */
    fun shippedFinished(begun: SettingsSource, outcome: ShippedChangeOutcome): SkillsState {
        if (source != begun || change == null) return this
        val idle = copy(change = null)
        return when (outcome) {
            is ShippedChangeOutcome.Done -> idle.copy(
                notice = ManageNotice.Done(outcome.results.map { ManageLine(it.line, it.failed) }),
                replace = outcome.replaceQuestion?.let { ReplacePrompt(it, outcome.left) },
                stale = outcome.listStale,
            )
            is ShippedChangeOutcome.Unsupported -> idle.copy(load = SkillsLoad.Unsupported(outcome.why))
            is ShippedChangeOutcome.Failed -> idle.copy(notice = ManageNotice.Failed(outcome.why))
            is ShippedChangeOutcome.Unknown -> idle.copy(notice = ManageNotice.Unknown(outcome.why), stale = true)
        }
    }

    fun deleteFinished(begun: SettingsSource, outcome: SkillDeleteOutcome): SkillsState {
        if (source != begun || change == null) return this
        val idle = copy(change = null)
        return when (outcome) {
            is SkillDeleteOutcome.Done -> idle.copy(
                notice = ManageNotice.Done(
                    listOfNotNull(
                        ManageLine(outcome.notice),
                        outcome.backup?.let { ManageLine("Backup: $it") },
                    ),
                ),
                stale = outcome.listStale,
            )
            is SkillDeleteOutcome.Unsupported -> idle.copy(load = SkillsLoad.Unsupported(outcome.why))
            is SkillDeleteOutcome.Failed -> idle.copy(notice = ManageNotice.Failed(outcome.why))
            is SkillDeleteOutcome.Unknown -> idle.copy(notice = ManageNotice.Unknown(outcome.why), stale = true)
        }
    }

    // ------------------------------------------------------------ getting a skill

    fun editForm(edit: (SkillsForm) -> SkillsForm): SkillsState = copy(form = edit(form))

    fun editFilter(edit: (SkillsFilter) -> SkillsFilter): SkillsState = copy(filter = edit(filter))

    /** Taking a search hit fills the source, and the skill's name among those of the repository. */
    fun pickHit(hit: SkillHitView): SkillsState =
        if (!hit.fetchable) this
        else copy(
            form = form.copy(source = hit.source, skill = hit.name, name = "", externalRevision = form.externalRevision + 1),
            checkError = null,
        )

    fun beginSearch(): SkillsState =
        copy(search = SkillsSearch(asked = form.query.trim(), running = true, hits = search.hits.takeIf { search.asked == form.query.trim() }))

    fun searchFinished(begun: SettingsSource, asked: String, outcome: SkillSearchOutcome): SkillsState {
        if (source != begun || search.asked != asked) return this
        return when (outcome) {
            is SkillSearchOutcome.Found -> copy(search = search.copy(running = false, hits = outcome.hits, error = null))
            is SkillSearchOutcome.Unsupported -> copy(search = search.copy(running = false), load = SkillsLoad.Unsupported(outcome.why))
            is SkillSearchOutcome.Failed -> copy(search = search.copy(running = false, error = outcome.why))
        }
    }

    /** What the core is asked to read, or none while the form cannot name a skill. [pick] is a candidate chosen from several. */
    fun externalForm(pick: String? = null): ExternalSkillForm? {
        val target = form.target ?: return null
        if (form.source.isBlank()) return null
        return ExternalSkillForm(
            source = form.source.trim(),
            skill = (pick ?: form.skill).trim().ifEmpty { null },
            reference = form.reference.trim().ifEmpty { null },
            name = form.name.trim(),
            target = target,
        )
    }

    fun beginCheck(pick: String? = null): SkillsState = copy(
        checking = true,
        checkError = null,
        choice = null,
        proposal = null,
        form = if (pick != null) form.copy(skill = pick, externalRevision = form.externalRevision + 1) else form,
    )

    fun checkFinished(begun: SettingsSource, outcome: ExternalSkillOutcome): SkillsState {
        if (source != begun || !checking) return this
        val idle = copy(checking = false)
        return when (outcome) {
            is ExternalSkillOutcome.Proposal -> idle.copy(proposal = outcome.proposal, choice = null)
            is ExternalSkillOutcome.Choose ->
                idle.copy(choice = SkillChoice(outcome.repository, outcome.commit, outcome.candidates), proposal = null)
            is ExternalSkillOutcome.Unsupported -> idle.copy(load = SkillsLoad.Unsupported(outcome.why))
            is ExternalSkillOutcome.Failed -> idle.copy(checkError = outcome.why)
        }
    }

    fun installFinished(begun: SettingsSource, outcome: SkillInstallOutcome): SkillsState {
        if (source != begun || change == null) return this
        val idle = copy(change = null)
        return when (outcome) {
            is SkillInstallOutcome.Done -> idle.copy(
                notice = ManageNotice.Done(listOf(ManageLine(outcome.notice))),
                proposal = null,
                choice = null,
                form = form.copy(
                    source = "",
                    skill = "",
                    reference = "",
                    name = "",
                    externalRevision = form.externalRevision + 1,
                ),
                stale = outcome.listStale,
            )
            is SkillInstallOutcome.Unsupported -> idle.copy(load = SkillsLoad.Unsupported(outcome.why))
            is SkillInstallOutcome.Failed -> idle.copy(notice = ManageNotice.Failed(outcome.why))
            is SkillInstallOutcome.Unknown ->
                idle.copy(notice = ManageNotice.Unknown(outcome.why), proposal = null, choice = null, stale = true)
        }
    }

    fun dismissNotice(): SkillsState = copy(notice = null)

    fun declineReplace(): SkillsState = copy(replace = null)
}

private fun SkillsForm.withTargetIn(page: SkillsPage): SkillsForm =
    if (target != null && page.places.any { it.id == target }) this else copy(target = page.defaultTarget)

private fun SkillsFilter.within(page: SkillsPage): SkillsFilter =
    if (place != null && page.places.none { it.id == place }) copy(place = null) else this

/**
 * The list by place, in the order the core gave the places, narrowed by [filter]. A place with nothing in it
 * stays while nothing narrows the list, so that it can say it is empty; a skill of a place the list did not
 * name is shown under that place's id rather than hidden.
 */
internal fun skillGroups(page: SkillsPage, filter: SkillsFilter): List<SkillGroup> {
    val words = filter.words.trim().lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
    fun matches(entry: SkillEntryView): Boolean {
        if (filter.origin != null && entry.origin != filter.origin) return false
        val haystack = listOfNotNull(
            entry.name, entry.description, entry.originLabel, entry.originDetail, entry.repository,
        ).joinToString(" ").lowercase()
        return words.all { it in haystack }
    }
    val known = page.places.map { it.id }.toSet()
    val strays = page.entries.filter { it.place !in known }.map { it.place }.distinct().map {
        SkillPlaceView(id = it, kind = io.github.aikawa9376.tsumugi.core.SkillPlaceKind.REPOSITORY, label = it, title = it, folder = "", exists = true)
    }
    return (page.places + strays)
        .filter { filter.place == null || it.id == filter.place }
        .map { place -> SkillGroup(place, page.entries.filter { it.place == place.id && matches(it) }) }
        .filter { it.entries.isNotEmpty() || !filter.active }
}

/** A line under a skill's name saying where it came from, as the core words it. */
internal fun skillOriginLine(entry: SkillEntryView): String =
    listOfNotNull(entry.originLabel, entry.originDetail).joinToString(" · ")

/** The place a result or a skill names, as the list titles it. */
internal fun SkillsPage.placeTitle(id: String): String = places.firstOrNull { it.id == id }?.title ?: id
