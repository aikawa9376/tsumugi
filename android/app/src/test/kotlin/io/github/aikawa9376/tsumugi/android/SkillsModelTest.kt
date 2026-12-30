package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ExternalSkillOutcome
import io.github.aikawa9376.tsumugi.core.InstallConfirmation
import io.github.aikawa9376.tsumugi.core.LeftCopyRef
import io.github.aikawa9376.tsumugi.core.LeftCopyView
import io.github.aikawa9376.tsumugi.core.ProposedFileView
import io.github.aikawa9376.tsumugi.core.ShippedChange
import io.github.aikawa9376.tsumugi.core.ShippedChangeOutcome
import io.github.aikawa9376.tsumugi.core.ShippedResultView
import io.github.aikawa9376.tsumugi.core.ShippedSkillView
import io.github.aikawa9376.tsumugi.core.ShippedStandingView
import io.github.aikawa9376.tsumugi.core.ShippedStatus
import io.github.aikawa9376.tsumugi.core.SkillCandidateView
import io.github.aikawa9376.tsumugi.core.SkillConflictView
import io.github.aikawa9376.tsumugi.core.SkillDeleteKind
import io.github.aikawa9376.tsumugi.core.SkillDeleteOutcome
import io.github.aikawa9376.tsumugi.core.SkillDeleteView
import io.github.aikawa9376.tsumugi.core.SkillEntryView
import io.github.aikawa9376.tsumugi.core.SkillHitView
import io.github.aikawa9376.tsumugi.core.SkillInstallOutcome
import io.github.aikawa9376.tsumugi.core.SkillOriginKind
import io.github.aikawa9376.tsumugi.core.SkillPlaceKind
import io.github.aikawa9376.tsumugi.core.SkillPlaceView
import io.github.aikawa9376.tsumugi.core.SkillPreviewOutcome
import io.github.aikawa9376.tsumugi.core.SkillProposalView
import io.github.aikawa9376.tsumugi.core.SkillSearchOutcome
import io.github.aikawa9376.tsumugi.core.SkillStanding
import io.github.aikawa9376.tsumugi.core.SkillsPage
import io.github.aikawa9376.tsumugi.core.SkillsReadOutcome
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private val here = SettingsSource("m1", 1L, "g1")
private val hereAgain = SettingsSource("m1", 1L, "g2")
private val elsewhere = SettingsSource("m2", 2L, "g3")

private fun place(id: String, kind: SkillPlaceKind = SkillPlaceKind.PROFILE) =
    SkillPlaceView(id = id, kind = kind, label = id, title = "$id (profile)", folder = "/skills/$id", exists = true)

private fun entry(
    place: String,
    name: String,
    origin: SkillOriginKind = SkillOriginKind.LOCAL,
    description: String = "does $name",
) = SkillEntryView(
    place = place,
    name = name,
    description = description,
    path = "/skills/$place/$name",
    origin = origin,
    originLabel = origin.name,
    originDetail = null,
    repository = null,
    commit = null,
    linkTarget = null,
    updatable = false,
    note = null,
    delete = SkillDeleteView(SkillDeleteKind.BACKUP, "Delete $name?", "It is moved to a backup.", "Delete"),
)

private fun standing(place: String, canInstall: Boolean, canUpdate: Boolean) = ShippedStandingView(
    place = place,
    placeTitle = "$place (profile)",
    standing = SkillStanding.ABSENT,
    label = "not installed",
    canInstall = canInstall,
    canUpdate = canUpdate,
    leftAlone = false,
)

private fun page(
    places: List<SkillPlaceView> = listOf(place("claude"), place("codex")),
    entries: List<SkillEntryView> = emptyList(),
    shipped: List<ShippedSkillView> = emptyList(),
    defaultTarget: String? = "claude",
    canUpdateAll: Boolean = false,
) = SkillsPage(places, entries, shipped, defaultTarget, canUpdateAll)

private fun proposal(canInstall: Boolean = true, blocked: String? = null, id: String = "p1") = SkillProposalView(
    proposalId = id,
    updateSummary = null,
    confirmLabel = "Install",
    name = "pdf",
    description = "reads pdfs",
    skillMd = "# pdf",
    confirmation = InstallConfirmation(
        title = "Install pdf?",
        repository = "acme/skills",
        commit = "abc123",
        reference = null,
        destination = "claude (profile)",
        folder = "/skills/claude/pdf",
        files = listOf(ProposedFileView("SKILL.md", 5uL, "5 B", "SKILL.md · 5 B", executable = false, generated = false)),
        total = "5 B",
        conflicts = if (canInstall) emptyList() else listOf(SkillConflictView("Folder exists", "pdf is there", blocking = true)),
    ),
    canInstall = canInstall,
    blocked = blocked,
)

private fun ready(page: SkillsPage = page(), source: SettingsSource = here): SkillsState =
    SkillsState().connection(source).beginRead().readFinished(source, SkillsReadOutcome.Loaded(page))

private fun doneShipped(left: List<LeftCopyView> = emptyList(), question: String? = null, stale: Boolean = true) =
    ShippedChangeOutcome.Done(
        results = listOf(ShippedResultView("review", "claude", "claude (profile)", ShippedStatus.APPLIED, false, "review installed", null)),
        left = left,
        replaceQuestion = question,
        listStale = stale,
    )

class SkillsModelTest {
    // ------------------------------------------------------------- grouping

    @Test
    fun entries_are_grouped_by_place_in_the_order_of_the_places() {
        val groups = skillGroups(
            page(
                places = listOf(place("codex"), place("claude")),
                entries = listOf(entry("codex", "alpha"), entry("codex", "beta"), entry("claude", "gamma")),
            ),
            SkillsFilter(),
        )
        assertEquals(listOf("codex", "claude"), groups.map { it.place.id })
        assertEquals(listOf("alpha", "beta"), groups[0].entries.map { it.name })
    }

    @Test
    fun a_place_with_nothing_in_it_stays_until_the_list_is_narrowed() {
        val skills = page(entries = listOf(entry("claude", "alpha")))
        assertEquals(listOf("claude", "codex"), skillGroups(skills, SkillsFilter()).map { it.place.id })
        assertTrue(skillGroups(skills, SkillsFilter()).last().entries.isEmpty())
        assertEquals(listOf("claude"), skillGroups(skills, SkillsFilter(words = "alpha")).map { it.place.id })
    }

    @Test
    fun the_list_is_narrowed_by_origin_place_and_words() {
        val skills = page(
            entries = listOf(
                entry("claude", "pdf", SkillOriginKind.EXTERNAL, description = "reads PDF files"),
                entry("claude", "review", SkillOriginKind.SHIPPED),
                entry("codex", "review", SkillOriginKind.LOCAL),
            ),
        )
        assertEquals(listOf("pdf"), skillGroups(skills, SkillsFilter(words = "  pdf FILES ")).flatMap { g -> g.entries.map { it.name } })
        assertEquals(listOf("claude"), skillGroups(skills, SkillsFilter(origin = SkillOriginKind.SHIPPED)).map { it.place.id })
        assertEquals(listOf("codex"), skillGroups(skills, SkillsFilter(place = "codex")).map { it.place.id })
        assertTrue(skillGroups(skills, SkillsFilter(words = "nothing like it")).isEmpty())
    }

    @Test
    fun a_skill_of_a_place_the_list_did_not_name_is_not_hidden() {
        val groups = skillGroups(page(entries = listOf(entry("stray", "lost"))), SkillsFilter())
        assertEquals("stray", groups.last().place.id)
        assertEquals(listOf("lost"), groups.last().entries.map { it.name })
    }

    // ------------------------------------------------------ what may be sent

    @Test
    fun nothing_is_offered_while_disconnected_on_another_connection_or_unread() {
        val shipped = standing("claude", canInstall = true, canUpdate = true)
        val skills = ready(page(shipped = listOf(ShippedSkillView("review", "", listOf(shipped))), canUpdateAll = true))
        assertTrue(skills.mayInstallShipped(here, shipped))
        assertTrue(skills.mayUpdateAll(here))

        assertFalse(skills.mayInstallShipped(null, shipped))
        assertFalse(skills.mayUpdateAll(null))
        assertFalse(skills.mayInstallShipped(hereAgain, shipped))
        assertFalse(skills.mayDelete(hereAgain))
        assertFalse(SkillsState().mayDelete(here))
        assertFalse(skills.mayRead(null))
    }

    @Test
    fun buttons_follow_what_the_core_says_each_place_can_do() {
        val installable = standing("claude", canInstall = true, canUpdate = false)
        val updatable = standing("codex", canInstall = false, canUpdate = true)
        val skills = ready(page(shipped = listOf(ShippedSkillView("review", "", listOf(installable, updatable))), canUpdateAll = false))
        assertTrue(skills.mayInstallShipped(here, installable))
        assertFalse(skills.mayUpdateShipped(here, installable))
        assertFalse(skills.mayInstallShipped(here, updatable))
        assertTrue(skills.mayUpdateShipped(here, updatable))
        assertFalse("Update all is offered only when something is behind", skills.mayUpdateAll(here))
    }

    @Test
    fun an_old_host_offers_nothing_and_says_what_the_core_said() {
        val old = ready().copy(load = SkillsLoad.Unsupported("update Tsumugi there"))
        assertFalse(old.mayChange(here))
        assertFalse(old.mayRead(here))
        assertEquals("update Tsumugi there", old.unavailable("desk", here))
        assertEquals("Offline — reconnect to desk to manage this.", old.unavailable("desk", null))
        assertNull(ready().unavailable("desk", here))
    }

    @Test
    fun one_change_at_a_time() {
        val shipped = standing("claude", canInstall = true, canUpdate = true)
        val skills = ready(page(shipped = listOf(ShippedSkillView("review", "", listOf(shipped))), canUpdateAll = true))
        val busy = skills.beginChange("Installing review")
        assertFalse(busy.mayInstallShipped(here, shipped))
        assertFalse(busy.mayUpdateAll(here))
        assertFalse(busy.mayDelete(here))
        assertFalse(busy.copy(proposal = proposal()).mayInstallProposal(here))
        assertFalse(busy.copy(form = SkillsForm(source = "a/b", target = "claude")).mayCheck(here))
        assertTrue(skills.beginRead().readFinished(here, SkillsReadOutcome.Loaded(skills.page!!)).mayDelete(here))
    }

    @Test
    fun a_blocked_proposal_cannot_be_installed_and_the_core_decides() {
        val blocked = ready().copy(proposal = proposal(canInstall = false, blocked = "A folder is there"))
        assertFalse(blocked.mayInstallProposal(here))
        // A conflict that the core did not make blocking does not stop it: the phone does not judge.
        val allowed = ready().copy(proposal = proposal(canInstall = true).let {
            it.copy(confirmation = it.confirmation.copy(conflicts = listOf(SkillConflictView("Note", "n", blocking = true))))
        })
        assertTrue(allowed.mayInstallProposal(here))
    }

    @Test
    fun checking_needs_a_source_and_a_place_and_searching_needs_words() {
        val skills = ready()
        assertFalse(skills.mayCheck(here))
        assertTrue(skills.editForm { it.copy(source = "acme/skills") }.mayCheck(here))
        assertFalse(skills.copy(form = SkillsForm(source = "acme/skills", target = null)).mayCheck(here))
        assertFalse(skills.maySearch(here))
        assertTrue(skills.editForm { it.copy(query = "pdf") }.maySearch(here))
        assertFalse(skills.editForm { it.copy(query = "   ") }.maySearch(here))
    }

    @Test
    fun the_default_place_is_where_a_skill_goes_until_another_is_chosen() {
        val skills = ready(page(defaultTarget = "codex"))
        assertEquals("codex", skills.form.target)
        val chosen = skills.editForm { it.copy(target = "claude") }
        val again = chosen.beginRead().readFinished(here, SkillsReadOutcome.Loaded(page(defaultTarget = "codex")))
        assertEquals("claude", again.form.target)
        val gone = chosen.beginRead().readFinished(here, SkillsReadOutcome.Loaded(page(places = listOf(place("codex")), defaultTarget = "codex")))
        assertEquals("codex", gone.form.target)
    }

    // ------------------------------------------------------ stale and lost

    @Test
    fun a_result_that_arrives_after_the_connection_changed_is_dropped() {
        val loading = SkillsState().connection(here).beginRead()
        val moved = loading.connection(hereAgain)
        assertEquals(moved, moved.readFinished(here, SkillsReadOutcome.Loaded(page(entries = listOf(entry("claude", "old"))))))
        assertNull(moved.page)
        assertEquals(SkillsLoad.Idle, moved.load)

        val changing = ready().beginChange("Deleting x")
        val after = changing.connection(hereAgain)
        val late = after.shippedFinished(here, doneShipped())
        assertEquals(after, late)
        assertEquals(after, after.deleteFinished(here, SkillDeleteOutcome.Done("deleted", null, false, true)))
        assertEquals(after, after.installFinished(here, SkillInstallOutcome.Done("installed", "/f", 1u, 1uL, true)))
    }

    @Test
    fun a_late_read_answer_cannot_reopen_a_page_that_was_left() {
        val loading = SkillsState().connection(here).beginRead().left()
        assertEquals(loading, loading.readFinished(here, SkillsReadOutcome.Loaded(page())))
    }

    @Test
    fun a_change_cut_off_by_the_connection_is_never_said_to_be_done() {
        val cut = ready().beginChange("Installing review").connection(null)
        assertTrue(cut.notice is ManageNotice.Unknown)
        assertTrue(cut.stale)
        assertNull(cut.change)
        val back = cut.connection(hereAgain)
        assertTrue(back.notice is ManageNotice.Unknown)
        assertTrue(back.stale)
    }

    @Test
    fun an_outcome_that_may_have_been_applied_is_unknown_and_reads_again() {
        val sent = ready().beginChange("Deleting x")
        val unknown = sent.deleteFinished(here, SkillDeleteOutcome.Unknown("lost the answer", false))
        assertEquals(ManageNotice.Unknown("lost the answer"), unknown.notice)
        assertTrue(unknown.stale)

        val shipped = ready().beginChange("Updating").shippedFinished(here, ShippedChangeOutcome.Unknown("lost", false))
        assertEquals(ManageNotice.Unknown("lost"), shipped.notice)
        assertTrue(shipped.stale)

        val install = ready().copy(proposal = proposal()).beginChange("Installing pdf")
            .installFinished(here, SkillInstallOutcome.Unknown("lost", false))
        assertEquals(ManageNotice.Unknown("lost"), install.notice)
        assertTrue(install.stale)
        assertNull(install.proposal)
    }

    @Test
    fun a_failed_change_is_said_failed_and_a_done_one_gives_the_cores_lines() {
        val failed = ready().beginChange("Deleting x").deleteFinished(here, SkillDeleteOutcome.Failed("not listed"))
        assertEquals(ManageNotice.Failed("not listed"), failed.notice)
        assertFalse(failed.stale)

        val done = ready().beginChange("Installing review").shippedFinished(here, doneShipped())
        assertEquals(ManageNotice.Done(listOf(ManageLine("review installed", failed = false))), done.notice)
        assertTrue(done.stale)

        val deleted = ready().beginChange("Deleting x")
            .deleteFinished(here, SkillDeleteOutcome.Done("Moved x to a backup", "/backup/x", false, true))
        assertEquals(
            ManageNotice.Done(listOf(ManageLine("Moved x to a backup"), ManageLine("Backup: /backup/x"))),
            deleted.notice,
        )
    }

    @Test
    fun a_host_that_turns_out_old_marks_the_page_unsupported() {
        val unsupported = ready().beginChange("Deleting x").deleteFinished(here, SkillDeleteOutcome.Unsupported("update there"))
        assertEquals(SkillsLoad.Unsupported("update there"), unsupported.load)
        assertFalse(unsupported.mayChange(here))
    }

    // ------------------------------------------------------- typed drafts

    @Test
    fun what_was_typed_to_get_a_skill_survives_a_reconnect_but_not_another_machine() {
        val typed = ready().editForm { it.copy(query = "pdf", source = "acme/skills", name = "mypdf") }
        val reconnected = typed.connection(hereAgain)
        assertEquals("acme/skills", reconnected.form.source)
        assertEquals("mypdf", reconnected.form.name)
        assertEquals("pdf", reconnected.form.query)
        val offline = typed.connection(null).connection(hereAgain)
        assertEquals("acme/skills", offline.form.source)

        val other = typed.connection(elsewhere)
        assertEquals(SkillsForm(), other.form)
        assertNull(other.page)
        assertEquals(elsewhere, other.source)
    }

    @Test
    fun a_proposal_is_dropped_with_the_connection_that_held_it() {
        val held = ready().copy(proposal = proposal())
        assertNull(held.connection(hereAgain).proposal)
        assertNull(held.beginRead().readFinished(here, SkillsReadOutcome.Loaded(page())).proposal)
    }

    @Test
    fun taking_a_search_hit_fills_the_form_only_for_one_that_can_be_fetched() {
        val skills = ready().editForm { it.copy(name = "other") }
        val hit = SkillHitView("pdf", "acme/skills", 12uL, fetchable = true, unfetchable = null)
        val taken = skills.pickHit(hit)
        assertEquals("acme/skills", taken.form.source)
        assertEquals("pdf", taken.form.skill)
        assertEquals("", taken.form.name)
        val refused = skills.pickHit(hit.copy(fetchable = false, unfetchable = "not on GitHub"))
        assertEquals(skills, refused)
    }

    @Test
    fun the_form_to_read_trims_what_was_typed_and_drops_what_is_blank() {
        val skills = ready().editForm { it.copy(source = "  acme/skills ", skill = " ", reference = " main ", name = " ") }
        val form = skills.externalForm()!!
        assertEquals("acme/skills", form.source)
        assertNull(form.skill)
        assertEquals("main", form.reference)
        assertEquals("", form.name)
        assertEquals("claude", form.target)
        assertEquals("pdf", skills.externalForm(pick = "pdf")!!.skill)
        assertNull(ready().externalForm())
    }

    @Test
    fun a_search_answer_for_an_older_query_is_not_shown() {
        val first = ready().editForm { it.copy(query = "pdf") }.beginSearch()
        val second = first.editForm { it.copy(query = "docx") }.beginSearch()
        val hits = SkillSearchOutcome.Found(listOf(SkillHitView("pdf", "a/b", null, true, null)))
        assertEquals(second, second.searchFinished(here, "pdf", hits))
        assertEquals(1, first.searchFinished(here, "pdf", hits).search.hits?.size)
    }

    @Test
    fun a_text_that_is_not_the_one_asked_for_is_not_shown() {
        val asked = ready().beginPreview("claude", "review")
        val other = asked.beginPreview("claude", "other")
        val text = SkillPreviewOutcome.Loaded("# review", truncated = true, bytes = 300000uL, notice = "cut at 256 KiB")
        assertEquals(other, other.previewFinished(here, "claude", "review", text))
        val shown = asked.previewFinished(here, "claude", "review", text)
        assertEquals(PreviewLoad.Text("# review", true, 300000uL, "cut at 256 KiB"), shown.preview?.load)
    }

    @Test
    fun a_choice_of_several_skills_is_listed_and_a_failed_check_says_why() {
        val skills = ready().editForm { it.copy(source = "acme/skills") }
        val choose = skills.beginCheck().checkFinished(
            here,
            ExternalSkillOutcome.Choose("acme/skills", "abc", listOf(SkillCandidateView("pdf", "skills/pdf", "pdf"))),
        )
        assertEquals(listOf("pdf"), choose.choice?.candidates?.map { it.pick })
        assertNull(choose.proposal)
        assertFalse(choose.checking)
        val failed = skills.beginCheck().checkFinished(here, ExternalSkillOutcome.Failed("no such repository"))
        assertEquals("no such repository", failed.checkError)
        assertEquals("acme/skills", failed.form.source)
        assertEquals("pdf", skills.beginCheck(pick = "pdf").form.skill)
    }
}

// ------------------------------------------------------------------ the controller

private class SkillCalls {
    val reads = mutableListOf<SettingsSource>()
    val previews = mutableListOf<Pair<String, String>>()
    val shipped = mutableListOf<ShippedChange>()
    val replaced = mutableListOf<List<LeftCopyRef>>()
    val searches = mutableListOf<String>()
    val resolved = mutableListOf<io.github.aikawa9376.tsumugi.core.ExternalSkillForm>()
    val installs = mutableListOf<Pair<String, Boolean>>()
    val deletes = mutableListOf<Triple<String, String, Boolean>>()

    var read: suspend () -> SkillsReadOutcome = { SkillsReadOutcome.Loaded(page()) }
    var changeShipped: suspend () -> ShippedChangeOutcome = { doneShipped() }
    var resolve: suspend () -> ExternalSkillOutcome = { ExternalSkillOutcome.Proposal(proposal()) }
    var install: suspend () -> SkillInstallOutcome = { SkillInstallOutcome.Done("pdf installed", "/skills/claude/pdf", 1u, 5uL, true) }
    var delete: suspend () -> SkillDeleteOutcome = { SkillDeleteOutcome.Done("deleted", null, false, true) }

    val gateway = SkillsGateway(
        read = { reads += it; read() },
        preview = { _, place, name -> previews += place to name; SkillPreviewOutcome.Loaded("# $name", false, 3uL, null) },
        changeShipped = { _, change -> shipped += change; changeShipped() },
        replaceLeft = { _, copies -> replaced += copies; doneShipped(stale = true) },
        search = { _, query -> searches += query; SkillSearchOutcome.Found(emptyList()) },
        checkUpdate = { _, _, _ -> resolve() },
        resolve = { _, form -> resolved += form; resolve() },
        install = { _, id, confirmed -> installs += id to confirmed; install() },
        delete = { _, place, name, confirmed -> deletes += Triple(place, name, confirmed); delete() },
    )

    fun controller() = SkillsController(CoroutineScope(Dispatchers.Unconfined), gateway)
}

class SkillsControllerTest {
    @Test
    fun the_page_reads_once_per_visit_and_not_while_disconnected() {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(null)
        assertTrue(calls.reads.isEmpty())

        controller.opened(here)
        controller.opened(here)
        assertEquals(listOf(here), calls.reads)
        assertEquals(SkillsLoad.Ready, controller.state.value.load)

        controller.left()
        controller.opened(here)
        assertEquals(listOf(here, here), calls.reads)

        controller.opened(hereAgain)
        assertEquals(listOf(here, here, hereAgain), calls.reads)
    }

    @Test
    fun nothing_is_read_unless_the_page_is_opened_or_asked() {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.connection(here)
        controller.filter { it.copy(words = "x") }
        controller.form { it.copy(query = "x") }
        controller.preview(here, "claude", "review")
        assertEquals(1, calls.reads.size)
        controller.reload(here)
        assertEquals(2, calls.reads.size)
    }

    @Test
    fun a_read_answered_after_the_connection_changed_is_dropped() = runBlocking {
        val calls = SkillCalls()
        val gate = CompletableDeferred<SkillsReadOutcome>()
        calls.read = { gate.await() }
        val controller = calls.controller()
        controller.opened(here)
        controller.connection(hereAgain)
        gate.complete(SkillsReadOutcome.Loaded(page(entries = listOf(entry("claude", "stale")))))
        assertNull(controller.state.value.page)
        assertEquals(SkillsLoad.Idle, controller.state.value.load)
    }

    @Test
    fun an_old_host_is_sent_nothing_more_and_says_why() {
        val calls = SkillCalls()
        calls.read = { SkillsReadOutcome.Unsupported("update Tsumugi there") }
        val controller = calls.controller()
        controller.opened(here)
        assertEquals(SkillsLoad.Unsupported("update Tsumugi there"), controller.state.value.load)
        controller.installShipped(here, "review", "claude")
        controller.updateAll(here)
        controller.preview(here, "claude", "review")
        controller.search(here)
        assertTrue(calls.shipped.isEmpty() && calls.previews.isEmpty() && calls.searches.isEmpty())
        controller.opened(here)
        assertEquals("a host that said unsupported is not asked again", 1, calls.reads.size)
    }

    @Test
    fun installing_follows_the_core_and_one_change_is_sent_at_a_time() = runBlocking {
        val calls = SkillCalls()
        val gate = CompletableDeferred<ShippedChangeOutcome>()
        calls.read = {
            SkillsReadOutcome.Loaded(
                page(shipped = listOf(ShippedSkillView("review", "", listOf(standing("claude", true, false), standing("codex", false, false))))),
            )
        }
        calls.changeShipped = { gate.await() }
        val controller = calls.controller()
        controller.opened(here)

        controller.installShipped(here, "review", "codex")
        assertTrue("the core says it cannot be installed there", calls.shipped.isEmpty())
        controller.installShipped(here, "review", "claude")
        controller.installShipped(here, "review", "claude")
        assertEquals(listOf(ShippedChange(listOf("review"), listOf("claude"), update = false)), calls.shipped)
        assertNotNull(controller.state.value.change)

        gate.complete(doneShipped(stale = true))
        assertNull(controller.state.value.change)
        assertEquals("a stale list is read again", 2, calls.reads.size)
        assertEquals(ManageNotice.Done(listOf(ManageLine("review installed"))), controller.state.value.notice)
    }

    @Test
    fun a_changed_copy_is_replaced_only_after_a_yes() {
        val calls = SkillCalls()
        val left = listOf(LeftCopyView("review", "claude", "claude (profile)", "you changed it"))
        calls.read = { SkillsReadOutcome.Loaded(page(shipped = listOf(ShippedSkillView("review", "", listOf(standing("claude", false, true)))))) }
        calls.changeShipped = { doneShipped(left, "Replace the copy you changed? It is moved to a backup first.", stale = false) }
        val controller = calls.controller()
        controller.opened(here)
        controller.updateShipped(here, "review", "claude")
        val prompt = controller.state.value.replace
        assertEquals("Replace the copy you changed? It is moved to a backup first.", prompt?.question)
        assertTrue("nothing is replaced before the answer", calls.replaced.isEmpty())

        controller.declineReplace()
        assertNull(controller.state.value.replace)
        controller.replaceLeft(here)
        assertTrue("no yes, no replace", calls.replaced.isEmpty())

        controller.updateShipped(here, "review", "claude")
        controller.replaceLeft(here)
        assertEquals(listOf(listOf(LeftCopyRef("review", "claude"))), calls.replaced)
        assertNull(controller.state.value.replace)
    }

    @Test
    fun a_change_that_may_have_been_made_is_not_shown_as_done_and_reads_again() {
        val calls = SkillCalls()
        calls.read = { SkillsReadOutcome.Loaded(page(entries = listOf(entry("claude", "x")))) }
        calls.delete = { SkillDeleteOutcome.Unknown("no answer", false) }
        val controller = calls.controller()
        controller.opened(here)
        controller.delete(here, entry("claude", "x"))
        assertEquals(listOf(Triple("claude", "x", true)), calls.deletes)
        assertEquals(ManageNotice.Unknown("no answer"), controller.state.value.notice)
        assertEquals(2, calls.reads.size)

        calls.delete = { error("the route broke") }
        controller.delete(here, entry("claude", "x"))
        assertTrue(controller.state.value.notice is ManageNotice.Unknown)
    }

    @Test
    fun a_change_is_not_sent_for_a_connection_that_is_gone() {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.delete(null, entry("claude", "x"))
        controller.delete(hereAgain, entry("claude", "x"))
        assertTrue(calls.deletes.isEmpty())
    }

    @Test
    fun a_blank_search_asks_nothing() {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(query = "   ") }
        controller.search(here)
        assertTrue(calls.searches.isEmpty())
        controller.form { it.copy(query = " pdf ") }
        controller.search(here)
        assertEquals(listOf("pdf"), calls.searches)
    }

    @Test
    fun checking_a_skill_writes_nothing_and_an_install_is_sent_only_from_the_confirmation() = runBlocking {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/skills") }

        assertEquals(Checked.Proposal, controller.check(here))
        assertTrue("checking never installs", calls.installs.isEmpty())
        assertEquals("p1", controller.state.value.proposal?.proposalId)
        assertEquals("claude", calls.resolved.single().target)

        assertTrue(controller.installProposal(here))
        assertEquals(listOf("p1" to true), calls.installs)
        assertNull(controller.state.value.proposal)
        assertEquals(ManageNotice.Done(listOf(ManageLine("pdf installed"))), controller.state.value.notice)
        assertEquals("the list is read again after an install", 2, calls.reads.size)
        assertEquals("what was typed to get it is cleared once it is in", "", controller.state.value.form.source)
    }

    @Test
    fun nothing_is_installed_without_a_proposal_or_for_a_blocked_one() = runBlocking {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        assertFalse(controller.installProposal(here))

        calls.resolve = { ExternalSkillOutcome.Proposal(proposal(canInstall = false, blocked = "A folder is there")) }
        controller.form { it.copy(source = "acme/skills") }
        assertEquals(Checked.Proposal, controller.check(here))
        assertFalse(controller.installProposal(here))
        assertTrue(calls.installs.isEmpty())
    }

    @Test
    fun a_second_tap_on_install_while_it_is_sent_is_held() = runBlocking {
        val calls = SkillCalls()
        val gate = CompletableDeferred<SkillInstallOutcome>()
        calls.install = { gate.await() }
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/skills") }
        controller.check(here)

        val first = async(Dispatchers.Unconfined) { controller.installProposal(here) }
        assertFalse(controller.installProposal(here))
        gate.complete(SkillInstallOutcome.Done("installed", "/f", 1u, 1uL, false))
        assertTrue(first.await())
        assertEquals(1, calls.installs.size)
    }

    @Test
    fun an_install_that_may_have_been_made_leaves_the_confirmation_and_says_so() = runBlocking {
        val calls = SkillCalls()
        calls.install = { SkillInstallOutcome.Unknown("no answer", true) }
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/skills") }
        controller.check(here)
        assertTrue(controller.installProposal(here))
        assertEquals(ManageNotice.Unknown("no answer"), controller.state.value.notice)
        assertEquals(2, calls.reads.size)
    }

    @Test
    fun a_failed_install_stays_on_the_confirmation() = runBlocking {
        val calls = SkillCalls()
        calls.install = { SkillInstallOutcome.Failed("the commit moved") }
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/skills") }
        controller.check(here)
        assertFalse(controller.installProposal(here))
        assertEquals(ManageNotice.Failed("the commit moved"), controller.state.value.notice)
        assertNotNull(controller.state.value.proposal)
    }

    @Test
    fun what_was_typed_is_kept_across_the_confirmation_and_back() = runBlocking {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(query = "pdf", source = "acme/skills", reference = "main", name = "mypdf", target = "codex") }
        controller.check(here)
        controller.left()
        controller.opened(here)
        val form = controller.state.value.form
        assertEquals(SkillsForm(query = "pdf", source = "acme/skills", skill = "", reference = "main", name = "mypdf", target = "codex"), form)
    }

    @Test
    fun a_repository_of_several_skills_is_listed_and_one_is_picked() = runBlocking {
        val calls = SkillCalls()
        calls.resolve = {
            ExternalSkillOutcome.Choose("acme/skills", "abc", listOf(SkillCandidateView("pdf", "skills/pdf", "pdf"), SkillCandidateView("doc", "skills/doc", "doc")))
        }
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/skills") }
        assertEquals(Checked.Choose, controller.check(here))
        assertEquals(2, controller.state.value.choice?.candidates?.size)

        calls.resolve = { ExternalSkillOutcome.Proposal(proposal()) }
        assertEquals(Checked.Proposal, controller.check(here, pick = "doc"))
        assertEquals("doc", calls.resolved.last().skill)
        assertNull(controller.state.value.choice)
    }

    @Test
    fun a_failed_check_leaves_the_form_and_says_why() = runBlocking {
        val calls = SkillCalls()
        calls.resolve = { ExternalSkillOutcome.Failed("no such repository") }
        val controller = calls.controller()
        controller.opened(here)
        controller.form { it.copy(source = "acme/nothing") }
        assertEquals(Checked.Nothing, controller.check(here))
        assertEquals("no such repository", controller.state.value.checkError)
        assertEquals("acme/nothing", controller.state.value.form.source)
        assertEquals(Checked.Nothing, controller.check(null))
    }

    @Test
    fun a_text_is_read_once_while_shown_and_again_after_a_failure() {
        val calls = SkillCalls()
        val controller = calls.controller()
        controller.opened(here)
        controller.preview(here, "claude", "review")
        controller.preview(here, "claude", "review")
        assertEquals(1, calls.previews.size)
        controller.preview(here, "claude", "other")
        assertEquals(2, calls.previews.size)
        assertTrue(controller.state.value.preview?.load is PreviewLoad.Text)
        controller.closePreview()
        assertNull(controller.state.value.preview)
    }
}
