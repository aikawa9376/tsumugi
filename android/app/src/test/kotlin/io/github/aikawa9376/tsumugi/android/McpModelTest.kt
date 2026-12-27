package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.McpAgentView
import io.github.aikawa9376.tsumugi.core.McpCandidateView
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
import io.github.aikawa9376.tsumugi.core.McpReviewEntryView
import io.github.aikawa9376.tsumugi.core.McpReviewRef
import io.github.aikawa9376.tsumugi.core.McpReviewView
import io.github.aikawa9376.tsumugi.core.McpSaveOutcome
import io.github.aikawa9376.tsumugi.core.McpServerRow
import io.github.aikawa9376.tsumugi.core.McpStanding
import io.github.aikawa9376.tsumugi.core.McpTone
import io.github.aikawa9376.tsumugi.core.McpTransportInput
import io.github.aikawa9376.tsumugi.core.McpTransportView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

internal val mcpHere = SettingsSource("m1", 1L, "g1")
internal val mcpHereAgain = SettingsSource("m1", 1L, "g2")
internal val mcpElsewhere = SettingsSource("m2", 2L, "g3")

/** The words a test types as a secret; no screen, state or print may hold them once the form is done. */
internal const val TYPED_SECRET = "s3cr3t-token-value"

internal fun mcpDefinition(
    id: String = "id-a",
    name: String = "alpha",
    enabled: Boolean = true,
    headers: List<McpEntryInput> = emptyList(),
) = McpDefinitionInput(
    id = id,
    name = name,
    enabled = enabled,
    agents = emptyList(),
    origin = McpOriginInput.Custom,
    transport = McpTransportInput.Remote("https://example.com/mcp", headers),
)

internal fun mcpRow(
    id: String = "id-a",
    name: String = "alpha",
    enabled: Boolean = true,
    standing: McpStanding = McpStanding.ON,
    canCheck: Boolean = true,
    headers: List<McpEntryView> = emptyList(),
) = McpServerRow(
    id = id,
    name = name,
    enabled = enabled,
    standing = standing,
    standingLabel = standing.name,
    agents = emptyList(),
    originLabel = "Custom",
    transport = McpTransportView.Remote("https://example.com/mcp", headers),
    summary = "https://example.com/mcp",
    secretsMissing = emptyList(),
    canCheck = canCheck,
    form = mcpDefinition(
        id,
        name,
        enabled,
        headers.map { McpEntryInput(it.name, it.how, if (it.how == McpEntryHow.PLAIN) it.plainValue.orEmpty() else "") },
    ),
)

internal fun mcpPage(revision: String = "r1", servers: List<McpServerRow> = listOf(mcpRow())) = McpListPage(
    revision = revision,
    servers = servers,
    reserved = listOf("tsumugi"),
    agents = listOf(McpAgentView("claude", "Claude"), McpAgentView("codex", "Codex")),
    agentsNote = "New sessions of Claude and Codex are given these servers.",
)

internal fun mcpReview(id: String = "id-a", name: String = "alpha") = McpReviewView(
    id = id,
    name = name,
    fingerprint = "fp-$id",
    isNew = true,
    provider = "Registry",
    targetLabel = "Connects to",
    target = "https://example.com/mcp",
    entries = listOf(McpReviewEntryView("Authorization", McpEntryHow.SECRET, null, "Authorization: secret")),
    secretsKept = null,
)

internal fun mcpConfirmation(reviews: List<McpReviewView> = listOf(mcpReview())) = McpConfirmation(
    question = "Confirm what this server runs?",
    reviews = reviews,
    refs = reviews.map { McpReviewRef(it.id, it.fingerprint) },
)

internal fun mcpReady(page: McpListPage = mcpPage(), source: SettingsSource = mcpHere): McpState =
    McpState().connection(source).beginRead().readFinished(source, McpReadOutcome.Loaded(page))

/** A form of a new server with a secret typed in. */
internal fun typedForm(): McpDraft = McpDraft.blank("new-id").copy(
    name = "alpha",
    url = "https://example.com/mcp",
    headers = listOf(McpEntryDraft("Authorization", McpEntryHow.SECRET, TYPED_SECRET)),
)

private val savedAsk = McpAsk(null, "Saved alpha.")

class McpModelTest {
    // ------------------------------------------------------------------ routes

    @Test
    fun back_leaves_each_screen_of_the_page_one_at_a_time() {
        assertEquals(SettingsRoute.Home, settingsBack(SettingsRoute.Mcp))
        assertEquals(SettingsRoute.Mcp, settingsBack(SettingsRoute.McpSearch))
        assertEquals(SettingsRoute.Mcp, settingsBack(SettingsRoute.McpFound))
        assertEquals(SettingsRoute.Mcp, settingsBack(SettingsRoute.McpForm(McpFrom.List)))
        assertEquals(SettingsRoute.McpSearch, settingsBack(SettingsRoute.McpForm(McpFrom.Search)))
        assertEquals(SettingsRoute.McpFound, settingsBack(SettingsRoute.McpForm(McpFrom.Found)))
        assertEquals(SettingsRoute.McpForm(McpFrom.Search), settingsBack(SettingsRoute.McpReview(McpFrom.Search)))
        assertEquals(SettingsRoute.Mcp, settingsBack(SettingsRoute.McpReview(null)))
    }

    @Test
    fun every_screen_is_a_work_machine_and_managing_page_with_a_title() {
        val routes = listOf(
            SettingsRoute.Mcp,
            SettingsRoute.McpForm(McpFrom.List),
            SettingsRoute.McpReview(null),
            SettingsRoute.McpSearch,
            SettingsRoute.McpFound,
        )
        for (route in routes) {
            assertTrue("$route", isWorkMachineRoute(route))
            assertTrue("$route", isManagePage(route))
            assertTrue(settingsTitle(route, emptyList()).isNotBlank())
        }
        assertEquals("MCP servers", settingsTitle(SettingsRoute.Mcp, emptyList()))
        assertEquals("Registry", settingsTitle(SettingsRoute.McpSearch, emptyList()))
        assertEquals("Other tools", settingsTitle(SettingsRoute.McpFound, emptyList()))
    }

    @Test
    fun a_step_leads_to_the_screen_of_the_route_it_was_taken_from() {
        val form = SettingsRoute.McpForm(McpFrom.Search)
        assertEquals(SettingsRoute.McpReview(McpFrom.Search), mcpDestination(McpStep.ToReview, form))
        assertEquals(SettingsRoute.McpReview(null), mcpDestination(McpStep.ToReview, SettingsRoute.Mcp))
        assertEquals(form, mcpDestination(McpStep.ToForm, SettingsRoute.McpReview(McpFrom.Search)))
        assertNull("a review of the list has no form to go back to", mcpDestination(McpStep.ToForm, SettingsRoute.McpReview(null)))
        assertEquals(SettingsRoute.Mcp, mcpDestination(McpStep.ToList, form))
        assertNull(mcpDestination(McpStep.Stay, form))
    }

    // ---------------------------------------------------------------- availability

    @Test
    fun nothing_is_offered_before_the_list_is_read_or_when_the_connection_is_not_the_one_it_was_read_for() {
        val fresh = McpState().connection(mcpHere)
        assertFalse(fresh.available(mcpHere))
        assertFalse(fresh.mayChange(mcpHere))
        val ready = mcpReady()
        assertTrue(ready.mayChange(mcpHere))
        assertFalse(ready.mayChange(null))
        assertFalse(ready.mayChange(mcpHereAgain))
    }

    @Test
    fun a_page_that_is_unsupported_or_offline_says_why_and_offers_nothing() {
        val old = McpState().connection(mcpHere).beginRead()
            .readFinished(mcpHere, McpReadOutcome.Unsupported("update the work machine"))
        assertEquals("update the work machine", old.unavailable("Desk", mcpHere))
        assertFalse(old.mayChange(mcpHere))
        assertEquals("Offline — reconnect to Desk to manage this.", mcpReady().unavailable("Desk", null))
        assertNull(mcpReady().unavailable("Desk", mcpHere))
    }

    @Test
    fun a_change_on_its_way_holds_every_other_change_and_the_check_of_a_row() {
        val busy = mcpReady().beginChange("Turning off alpha")
        val row = mcpRow()
        assertFalse(busy.mayChange(mcpHere))
        assertFalse(busy.maySave(mcpHere))
        assertFalse(busy.mayCheck(mcpHere, row))
        assertFalse(busy.mayReview(mcpHere, mcpRow(standing = McpStanding.WAITING)))
        assertFalse(busy.mayOpenForm(mcpHere))
    }

    @Test
    fun check_is_for_a_server_the_host_can_start_and_review_for_one_that_waits() {
        val ready = mcpReady()
        assertTrue(ready.mayCheck(mcpHere, mcpRow(canCheck = true)))
        assertFalse(ready.mayCheck(mcpHere, mcpRow(canCheck = false, enabled = false, standing = McpStanding.OFF)))
        assertTrue(ready.mayReview(mcpHere, mcpRow(standing = McpStanding.WAITING)))
        assertFalse(ready.mayReview(mcpHere, mcpRow(standing = McpStanding.ON)))
        assertFalse("one check at a time", ready.beginProbe("id-a").mayCheck(mcpHere, mcpRow(id = "id-b")))
    }

    // ------------------------------------------------------------------ connection

    @Test
    fun a_new_generation_drops_what_the_old_connection_held_including_the_form() {
        val state = mcpReady().openForm(typedForm()).beginProbe("id-a")
        val again = state.connection(mcpHereAgain)
        assertNull(again.draft)
        assertNull(again.review)
        assertNull(again.probing)
        assertEquals(McpLoad.Idle, again.load)
        assertNotNull("the list stays to be drawn while it is read again", again.page)
        assertFalse(again.available(mcpHereAgain))
    }

    @Test
    fun another_machine_drops_the_list_as_well() {
        val other = mcpReady().connection(mcpElsewhere)
        assertNull(other.page)
        assertEquals("m2", other.machine)
    }

    @Test
    fun a_change_on_its_way_when_the_connection_changes_is_never_said_to_be_done() {
        val state = mcpReady().beginChange("Saving alpha").connection(mcpHereAgain)
        assertNull(state.change)
        assertTrue(state.stale)
        assertEquals(ManageNotice.Unknown(CONNECTION_CHANGED_DURING_CHANGE), state.notice)
        val late = state.saveFinished(mcpHere, savedAsk, McpSaveOutcome.Saved(mcpPage("r9")))
        assertEquals("an answer of the old connection is dropped", state, late)
    }

    @Test
    fun an_answer_of_a_replaced_connection_or_with_no_change_on_its_way_is_dropped() {
        val ready = mcpReady()
        assertEquals(ready, ready.saveFinished(mcpHere, savedAsk, McpSaveOutcome.Saved(mcpPage("r2"))))
        val busy = ready.beginChange("x")
        assertEquals(busy, busy.saveFinished(mcpHereAgain, savedAsk, McpSaveOutcome.Saved(mcpPage("r2"))))
        val reading = McpState().connection(mcpHere).beginRead()
        assertEquals(reading, reading.readFinished(mcpHereAgain, McpReadOutcome.Loaded(mcpPage())))
    }

    @Test
    fun leaving_the_page_reads_again_next_time_and_drops_the_form_the_results_and_the_scan() {
        val state = mcpReady()
            .openForm(typedForm())
            .typeQuery("files").beginSearch()
            .beginScan()
            .left()
        assertEquals(McpLoad.Idle, state.load)
        assertNull(state.draft)
        assertEquals(McpSearchState(), state.search)
        assertEquals(McpScanState(), state.scan)
        assertNull(state.notice)
        val old = McpState().connection(mcpHere).beginRead().readFinished(mcpHere, McpReadOutcome.Unsupported("old")).left()
        assertEquals(McpLoad.Unsupported("old"), old.load)
    }

    @Test
    fun a_change_on_its_way_when_the_page_is_left_finishes_and_is_kept() {
        val state = mcpReady().beginChange("Deleting alpha").left()
        assertEquals("Deleting alpha", state.change)
        val done = state.saveFinished(mcpHere, McpAsk(McpChange.Delete("id-a"), "alpha is deleted."), McpSaveOutcome.Saved(mcpPage("r2", emptyList())))
        assertNull(done.change)
        assertTrue(done.page!!.servers.isEmpty())
    }

    // ----------------------------------------------------------------------- form

    @Test
    fun the_form_is_kept_only_by_the_form_and_its_review() {
        val state = mcpReady().openForm(typedForm())
        assertNotNull(state.entered(SettingsRoute.McpForm(McpFrom.List)).draft)
        assertNotNull(state.entered(SettingsRoute.McpReview(McpFrom.List)).draft)
        for (route in listOf(SettingsRoute.Mcp, SettingsRoute.McpSearch, SettingsRoute.McpFound)) {
            assertNull("$route", state.entered(route).draft)
        }
    }

    @Test
    fun an_edit_drops_what_the_host_found_wrong_and_a_review_of_what_is_no_longer_typed() {
        val reviewed = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertNotNull(reviewed.review)
        val edited = reviewed.editDraft { it.copy(url = "https://other.example/mcp") }
        assertNull(edited.review)
        val invalid = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Invalid(listOf(McpProblemView("new-id", listOf("A name"))), mcpPage()))
        assertEquals(listOf("A name"), invalid.problems.single().messages)
        assertTrue(invalid.editDraft { it.copy(name = "beta") }.problems.isEmpty())
    }

    @Test
    fun a_server_of_the_list_opens_as_a_form_with_its_secrets_shown_as_set_and_no_value() {
        val row = mcpRow(
            headers = listOf(
                McpEntryView("Authorization", McpEntryHow.SECRET, null, secretSet = true),
                McpEntryView("X-Plain", McpEntryHow.PLAIN, "visible", secretSet = false),
            ),
        )
        val draft = McpDraft.of(row.form, row.heldEntries()) { "unused" }
        assertFalse(draft.isNew)
        assertEquals("id-a", draft.id)
        val secret = draft.headers.first { it.name == "Authorization" }
        assertTrue(secret.secretSet)
        assertEquals("", secret.value)
        assertEquals("visible", draft.headers.first { it.name == "X-Plain" }.value)
        val sent = (draft.input().transport as McpTransportInput.Remote).headers.first { it.name == "Authorization" }
        assertEquals("a secret left empty keeps the one held", "", sent.value)
    }

    @Test
    fun a_template_gets_an_id_of_the_phone_and_a_new_one_keeps_it_for_the_confirmation() {
        val draft = McpDraft.of(mcpDefinition(id = ""), emptyList()) { "made-by-phone" }
        assertTrue(draft.isNew)
        assertEquals("made-by-phone", draft.id)
        assertEquals("the same id goes to the save and to its confirmation", draft.input().id, draft.input().id)
        assertEquals("made-by-phone", draft.input().id)
        assertTrue(newMcpServerId().matches(Regex("[0-9a-f]{32}")))
    }

    @Test
    fun changing_how_an_entry_is_given_drops_what_was_typed_so_a_secret_never_turns_plain() {
        val secret = McpEntryDraft("Authorization", McpEntryHow.SECRET, TYPED_SECRET)
        val plain = secret.withHow(McpEntryHow.PLAIN)
        assertEquals("", plain.value)
        assertEquals(McpEntryHow.SECRET, secret.withHow(McpEntryHow.SECRET).how)
        assertEquals("", McpEntryDraft("A", McpEntryHow.INHERIT, "x").input().value)
    }

    @Test
    fun a_command_server_sends_its_arguments_a_line_each_and_only_its_own_kind() {
        val draft = McpDraft.blank("i").copy(
            name = "files",
            kind = McpKind.Stdio,
            command = "npx",
            args = "-y\n\n@acme/files\n",
            env = listOf(McpEntryDraft("TOKEN", McpEntryHow.SECRET, TYPED_SECRET)),
            url = "https://ignored.example",
            headers = listOf(McpEntryDraft("Ignored", McpEntryHow.PLAIN, "x")),
        )
        val transport = draft.input().transport as McpTransportInput.Stdio
        assertEquals("npx", transport.command)
        assertEquals(listOf("-y", "@acme/files"), transport.args)
        assertEquals(listOf("TOKEN"), transport.env.map { it.name })
    }

    @Test
    fun entries_are_added_edited_and_removed_for_the_kind_being_typed() {
        val draft = McpDraft.blank("i").addEntry().addEntry()
            .editEntry(0) { it.copy(name = "A") }
            .editEntry(1) { it.copy(name = "B") }
            .removeEntry(0)
        assertEquals(listOf("B"), draft.headers.map { it.name })
        val stdio = McpDraft.blank("i").copy(kind = McpKind.Stdio).addEntry()
        assertEquals(1, stdio.env.size)
        assertTrue(stdio.headers.isEmpty())
    }

    @Test
    fun agents_are_limited_by_what_is_checked_and_none_is_every_agent() {
        val draft = McpDraft.blank("i")
        assertTrue(draft.input().agents.isEmpty())
        val limited = draft.toggleAgent("codex", true).toggleAgent("claude", true).toggleAgent("codex", false)
        assertEquals(listOf("claude"), limited.input().agents)
        val row = mcpRow()
        assertEquals("Every agent that takes servers", mcpAgentsLine(row, mcpPage()))
        assertEquals("Claude, other", mcpAgentsLine(row.copy(agents = listOf("claude", "other")), mcpPage()))
    }

    // ------------------------------------------------------------------- secrets

    @Test
    fun a_typed_secret_is_in_no_print_of_the_draft_the_state_or_the_entry() {
        val draft = typedForm()
        assertFalse(draft.toString().contains(TYPED_SECRET))
        assertFalse(draft.headers.single().toString().contains(TYPED_SECRET))
        val state = mcpReady().openForm(draft).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertNotNull(state.draft)
        assertFalse(state.toString().contains(TYPED_SECRET))
    }

    @Test
    fun the_secret_is_kept_while_the_review_is_shown_and_after_a_refusal_so_it_is_not_retyped() {
        val base = mcpReady().openForm(typedForm())
        val reviewed = base.beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertEquals(TYPED_SECRET, reviewed.draft!!.headers.single().value)
        val conflict = base.beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Conflict("The servers changed elsewhere; nothing was saved", mcpPage("r2")))
        assertEquals(TYPED_SECRET, conflict.draft!!.headers.single().value)
        val invalid = base.beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Invalid(listOf(McpProblemView("new-id", listOf("A name"))), mcpPage()))
        assertEquals(TYPED_SECRET, invalid.draft!!.headers.single().value)
        val failed = base.beginChange("Saving alpha").saveFinished(mcpHere, savedAsk, McpSaveOutcome.Failed("no route"))
        assertEquals(TYPED_SECRET, failed.draft!!.headers.single().value)
    }

    @Test
    fun the_secret_is_dropped_when_the_save_is_done_or_may_have_been_and_when_the_form_is_left() {
        val base = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
        assertNull(base.saveFinished(mcpHere, savedAsk, McpSaveOutcome.Saved(mcpPage("r2"))).draft)
        assertNull(base.saveFinished(mcpHere, savedAsk, McpSaveOutcome.Unknown("no answer")).draft)
        assertNull(base.saveFinished(mcpHere, savedAsk, McpSaveOutcome.Unsupported("old")).draft)
        assertNull(mcpReady().openForm(typedForm()).closeForm().draft)
        assertNull(mcpReady().openForm(typedForm()).entered(SettingsRoute.Mcp).draft)
    }

    // ---------------------------------------------------------------- save outcomes

    @Test
    fun a_saved_list_replaces_the_page_and_says_the_change_applies_to_new_sessions() {
        val state = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Saved(mcpPage("r2")))
        assertEquals("r2", state.page!!.revision)
        assertEquals(
            ManageNotice.Done(listOf(ManageLine("Saved alpha."), ManageLine(MCP_APPLIES_LATER))),
            state.notice,
        )
        assertNull(state.change)
        assertFalse(state.stale)
    }

    @Test
    fun a_stale_save_keeps_the_form_shows_the_fresh_list_and_says_the_list_changed() {
        val state = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Conflict("The servers changed elsewhere; nothing was saved", mcpPage("r2")))
        assertEquals("r2", state.page!!.revision)
        assertNotNull(state.draft)
        val notice = state.notice as ManageNotice.Failed
        assertTrue(notice.why.contains("changed elsewhere"))
        assertEquals(McpStep.ToForm, state.stepAfter(savedAsk, McpSaveOutcome.Conflict("x", mcpPage())))
        val direct = McpAsk(McpChange.Delete("id-a"), "x")
        assertEquals(McpStep.ToList, state.stepAfter(direct, McpSaveOutcome.Conflict("x", mcpPage())))
    }

    @Test
    fun a_change_that_may_have_been_made_is_never_said_to_be_done_and_the_list_is_to_be_read_again() {
        val state = mcpReady().beginChange("Turning off alpha")
            .saveFinished(mcpHere, McpAsk(McpChange.Switch("id-a", false), "alpha is off."), McpSaveOutcome.Unknown("no answer"))
        assertEquals(ManageNotice.Unknown("no answer"), state.notice)
        assertTrue(state.stale)
        val failed = mcpReady().beginChange("Turning off alpha")
            .saveFinished(mcpHere, McpAsk(McpChange.Switch("id-a", false), "x"), McpSaveOutcome.Failed("no route"))
        assertEquals(ManageNotice.Failed("no route"), failed.notice)
        assertFalse(failed.stale)
    }

    @Test
    fun a_work_host_that_does_not_speak_the_page_makes_it_unavailable_and_drops_the_form() {
        val state = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.Unsupported("update the work machine"))
        assertEquals(McpLoad.Unsupported("update the work machine"), state.load)
        assertNull(state.draft)
        assertFalse(state.mayChange(mcpHere))
    }

    @Test
    fun a_refusal_of_a_switch_says_what_is_wrong_in_the_notice() {
        val state = mcpReady().beginChange("Turning on alpha").saveFinished(
            mcpHere,
            McpAsk(McpChange.Switch("id-a", true), "x"),
            McpSaveOutcome.Invalid(listOf(McpProblemView("id-a", listOf("An address is needed", "A name"))), mcpPage()),
        )
        assertEquals(ManageNotice.Failed("An address is needed A name"), state.notice)
    }

    // ----------------------------------------------------------------------- review

    @Test
    fun a_review_is_held_with_the_change_to_send_again_and_cancelling_leaves_the_form() {
        val ask = McpAsk(McpChange.Switch("id-a", true), "alpha is on.")
        val direct = mcpReady().beginChange("Turning on alpha")
            .saveFinished(mcpHere, ask, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertEquals(McpChange.Switch("id-a", true), direct.review!!.change)
        assertEquals(McpStep.ToReview, direct.stepAfter(ask, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage())))
        assertTrue(direct.mayConfirm(mcpHere))
        assertNull(direct.cancelReview().review)

        val form = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertNull("the form's own change is made from the draft", form.review!!.change)
        assertTrue(form.mayConfirm(mcpHere))
        val cancelled = form.cancelReview()
        assertNull(cancelled.review)
        assertEquals(typedForm(), cancelled.draft)
        assertFalse(cancelled.mayConfirm(mcpHere))
    }

    @Test
    fun a_review_of_a_form_that_is_gone_is_not_held() {
        val state = mcpReady().beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertNull(state.review)
    }

    @Test
    fun confirm_is_offered_only_while_nothing_else_is_on_its_way() {
        val state = mcpReady().openForm(typedForm()).beginChange("Saving alpha")
            .saveFinished(mcpHere, savedAsk, McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage()))
        assertTrue(state.mayConfirm(mcpHere))
        assertFalse(state.beginChange("Saving alpha").mayConfirm(mcpHere))
        assertFalse(state.mayConfirm(null))
    }

    // ------------------------------------------------------------------------- check

    @Test
    fun a_check_shows_its_tone_and_text_and_a_failed_one_is_bad() {
        val probing = mcpReady().beginProbe("id-a")
        val good = probing.probeFinished(mcpHere, "id-a", McpProbeOutcome.Done(McpTone.GOOD, "Answers in 120 ms"))
        assertEquals(McpProbeResult(McpTone.GOOD, "Answers in 120 ms"), good.probes["id-a"])
        assertNull(good.probing)
        val bad = probing.probeFinished(mcpHere, "id-a", McpProbeOutcome.Failed("no route"))
        assertEquals(McpProbeResult(McpTone.BAD, "no route"), bad.probes["id-a"])
        assertEquals("an answer for another server is dropped", probing, probing.probeFinished(mcpHere, "id-b", McpProbeOutcome.Failed("x")))
        assertEquals("an answer of another connection is dropped", probing, probing.probeFinished(mcpHereAgain, "id-a", McpProbeOutcome.Failed("x")))
    }

    // --------------------------------------------------------------------- registry

    private fun candidate(name: String) = McpCandidateView(name, name, "does $name", "1.0", null, emptyList())

    @Test
    fun a_query_under_three_characters_is_not_due_and_the_hint_is_shown() {
        val short = mcpReady().typeQuery("fi")
        assertFalse(short.searchDue(mcpHere))
        assertEquals(MCP_SEARCH_HINT, short.tooShort().search.hint)
        assertTrue(mcpReady().typeQuery(" fil ").searchDue(mcpHere))
        assertFalse("blank is not a query", mcpReady().typeQuery("    ").searchDue(mcpHere))
    }

    @Test
    fun registry_search_counts_an_emoji_as_one_code_point() {
        assertFalse(mcpReady().typeQuery(" 😀a ").searchDue(mcpHere))
        assertTrue(mcpReady().typeQuery(" 😀ab ").searchDue(mcpHere))
    }

    @Test
    fun a_query_already_asked_is_not_due_again() {
        val running = mcpReady().typeQuery("files").beginSearch()
        assertFalse(running.searchDue(mcpHere))
        val done = running.searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), null))
        assertFalse(done.searchDue(mcpHere))
        assertTrue(done.typeQuery("filesystem").searchDue(mcpHere))
    }

    @Test
    fun an_answer_for_a_query_typed_over_is_dropped() {
        val asked = mcpReady().typeQuery("files").beginSearch()
        val typedOver = asked.typeQuery("filesystem")
        assertNull(typedOver.search.asked)
        val late = typedOver.searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), null))
        assertNull(late.search.candidates)
        assertEquals(typedOver, late)
        val again = typedOver.beginSearch()
        val old = again.searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), null))
        assertEquals("the answer of the query before is not the one asked", again, old)
        val new = again.searchFinished(mcpHere, "filesystem", null, McpRegistryOutcome.Found("filesystem", listOf(candidate("b")), "c1"))
        assertEquals(listOf("b"), new.search.candidates!!.map { it.name })
        assertEquals("c1", new.search.next)
    }

    @Test
    fun typing_the_same_words_again_with_spaces_keeps_what_was_found() {
        val done = mcpReady().typeQuery("files").beginSearch()
            .searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), null))
        val kept = done.typeQuery("files ")
        assertEquals(1, kept.search.candidates!!.size)
    }

    @Test
    fun more_replaces_the_list_with_the_core_s_so_far_and_follows_the_next_cursor() {
        val first = mcpReady().typeQuery("files").beginSearch()
            .searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), "c1"))
        assertTrue(first.mayMore(mcpHere))
        val loading = first.beginMore()
        assertFalse("one page at a time", loading.mayMore(mcpHere))
        val second = loading.searchFinished(
            mcpHere, "files", "c1",
            McpRegistryOutcome.Found("files", listOf(candidate("a"), candidate("b")), null),
        )
        assertEquals(listOf("a", "b"), second.search.candidates!!.map { it.name })
        assertNull(second.search.next)
        assertFalse(second.mayMore(mcpHere))
    }

    @Test
    fun a_failed_more_keeps_what_was_found_and_says_why() {
        val first = mcpReady().typeQuery("files").beginSearch()
            .searchFinished(mcpHere, "files", null, McpRegistryOutcome.Found("files", listOf(candidate("a")), "c1"))
        val failed = first.beginMore().searchFinished(mcpHere, "files", "c1", McpRegistryOutcome.RegistryFailed("registry is down"))
        assertEquals(1, failed.search.candidates!!.size)
        assertEquals("registry is down", failed.search.error)
        assertTrue("it can be asked again", failed.mayMore(mcpHere))
    }

    @Test
    fun a_registry_that_answers_too_short_shows_the_cores_hint() {
        val state = mcpReady().typeQuery("fi").beginSearch()
        val short = state.searchFinished(mcpHere, "fi", null, McpRegistryOutcome.TooShort(3u, "Type at least 3"))
        assertEquals("Type at least 3", short.search.hint)
        assertFalse(short.search.running)
    }

    // -------------------------------------------------------------------- other tools

    @Test
    fun the_other_tools_are_listed_only_after_the_scan_and_found_servers_keep_their_template() {
        val ready = mcpReady()
        assertNull(ready.scan.groups)
        val scanning = ready.beginScan()
        assertFalse(scanning.mayScan(mcpHere))
        val found = scanning.scanFinished(
            mcpHere,
            McpDiscoverOutcome.Found(listOf(McpFoundGroup("Claude", "/home/.claude.json", emptyList(), "Unreadable")), "Not every place was looked in"),
        )
        assertEquals("Unreadable", found.scan.groups!!.single().problem)
        assertEquals("Not every place was looked in", found.scan.truncatedNote)
        assertEquals(scanning, scanning.scanFinished(mcpHereAgain, McpDiscoverOutcome.Failed("x")))
        assertEquals("no route", scanning.scanFinished(mcpHere, McpDiscoverOutcome.Failed("no route")).scan.error)
    }

    @Test
    fun the_agents_and_the_entries_of_a_row_are_said_without_a_value_that_is_not_plain() {
        assertEquals("Authorization: secret, set", mcpEntryLine(McpEntryView("Authorization", McpEntryHow.SECRET, null, true)))
        assertEquals("Authorization: secret, not set", mcpEntryLine(McpEntryView("Authorization", McpEntryHow.SECRET, null, false)))
        assertEquals("X = 1", mcpEntryLine(McpEntryView("X", McpEntryHow.PLAIN, "1", false)))
        assertTrue(mcpEntryLine(McpEntryView("HOME", McpEntryHow.INHERIT, null, false)).startsWith("HOME:"))
    }

    @Test
    fun a_form_keeps_the_scope_it_was_given_and_says_none_where_none_was_chosen() {
        val kept = mcpDefinition(id = "s").copy(botsOnly = true)
        assertEquals(true, McpDraft.of(kept, emptyList()) { "unused" }.input().botsOnly)
        val blank = McpDraft.blank("new")
        assertNull(blank.input().botsOnly)
        assertEquals(false, blank.copy(botsOnly = false).input().botsOnly)
    }
}
