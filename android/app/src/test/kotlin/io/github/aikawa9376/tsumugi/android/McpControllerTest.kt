package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.McpCandidateView
import io.github.aikawa9376.tsumugi.core.McpChange
import io.github.aikawa9376.tsumugi.core.McpDiscoverOutcome
import io.github.aikawa9376.tsumugi.core.McpEntryHow
import io.github.aikawa9376.tsumugi.core.McpEntryInput
import io.github.aikawa9376.tsumugi.core.McpProbeOutcome
import io.github.aikawa9376.tsumugi.core.McpReadOutcome
import io.github.aikawa9376.tsumugi.core.McpRegistryOutcome
import io.github.aikawa9376.tsumugi.core.McpReviewRef
import io.github.aikawa9376.tsumugi.core.McpSaveOutcome
import io.github.aikawa9376.tsumugi.core.McpStanding
import io.github.aikawa9376.tsumugi.core.McpTone
import io.github.aikawa9376.tsumugi.core.McpTransportInput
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

private class McpCalls {
    val reads = mutableListOf<SettingsSource>()
    val saves = mutableListOf<McpChange>()
    val confirms = mutableListOf<Pair<McpChange, List<McpReviewRef>>>()
    val searches = mutableListOf<Pair<String, String?>>()
    val probes = mutableListOf<String>()
    var discovers = 0

    var read: suspend () -> McpReadOutcome = { McpReadOutcome.Loaded(mcpPage()) }
    var save: suspend (McpChange) -> McpSaveOutcome = { McpSaveOutcome.Saved(mcpPage("r2")) }
    var confirm: suspend (McpChange, List<McpReviewRef>) -> McpSaveOutcome = { _, _ -> McpSaveOutcome.Saved(mcpPage("r2")) }
    var search: suspend (String, String?) -> McpRegistryOutcome =
        { q, _ -> McpRegistryOutcome.Found(q, listOf(McpCandidateView("a", "a", "does a", "1.0", null, emptyList())), null) }
    var probe: suspend (String) -> McpProbeOutcome = { McpProbeOutcome.Done(McpTone.GOOD, "Answers") }
    var discover: suspend () -> McpDiscoverOutcome = { McpDiscoverOutcome.Found(emptyList(), null) }

    val gateway = McpGateway(
        read = { reads += it; read() },
        save = { _, change -> saves += change; save(change) },
        confirm = { _, change, shown -> confirms += change to shown; confirm(change, shown) },
        search = { _, query, cursor -> searches += query to cursor; search(query, cursor) },
        probe = { _, id -> probes += id; probe(id) },
        discover = { discovers += 1; discover() },
    )

    fun controller() = McpController(CoroutineScope(Dispatchers.Unconfined), gateway) { "new-id" }
}

private fun waitingConfirmation(change: McpChange? = null) =
    McpSaveOutcome.NeedsConfirmation(mcpConfirmation(), mcpPage())

class McpControllerTest {
    private fun McpController.typedForm(): McpController {
        assertTrue(openNew(mcpHere))
        editDraft {
            it.copy(
                name = "alpha",
                url = "https://example.com/mcp",
                headers = listOf(McpEntryDraft("Authorization", McpEntryHow.SECRET, TYPED_SECRET)),
            )
        }
        return this
    }

    private fun sentSecret(change: McpChange): String =
        ((change as McpChange.Save).definition.transport as McpTransportInput.Remote).headers.single().value

    // ------------------------------------------------------------------ reading

    @Test
    fun the_page_reads_once_when_it_comes_in_front_and_again_on_the_next_visit() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.opened(mcpHere)
        assertEquals(1, calls.reads.size)
        assertEquals(McpLoad.Ready, controller.state.value.load)
        controller.left()
        controller.opened(mcpHere)
        assertEquals(2, calls.reads.size)
    }

    @Test
    fun nothing_is_read_while_disconnected_or_for_a_page_that_is_not_in_front() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(null)
        controller.reload(null)
        assertTrue(calls.reads.isEmpty())
        controller.opened(mcpHere)
        controller.left()
        assertEquals("leaving reads nothing", 1, calls.reads.size)
    }

    @Test
    fun a_work_host_that_does_not_speak_the_page_is_asked_nothing_more() = runBlocking {
        val calls = McpCalls()
        calls.read = { McpReadOutcome.Unsupported("update the work machine") }
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpLoad.Unsupported("update the work machine"), controller.state.value.load)
        assertFalse(controller.openNew(mcpHere))
        assertEquals(McpStep.Stay, controller.switch(mcpHere, mcpRow(), false))
        assertTrue(calls.saves.isEmpty())
    }

    @Test
    fun a_read_that_raises_says_it_failed_and_a_retry_reads_again() {
        val calls = McpCalls()
        calls.read = { error("the route broke") }
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpLoad.Failed("the route broke"), controller.state.value.load)
        calls.read = { McpReadOutcome.Loaded(mcpPage()) }
        controller.reload(mcpHere)
        assertEquals(McpLoad.Ready, controller.state.value.load)
    }

    @Test
    fun an_answer_after_the_connection_changed_is_dropped() = runBlocking {
        val calls = McpCalls()
        val gate = CompletableDeferred<McpReadOutcome>()
        calls.read = { gate.await() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.connection(mcpHereAgain)
        gate.complete(McpReadOutcome.Loaded(mcpPage("old")))
        assertNull(controller.state.value.page)
        assertEquals(McpLoad.Idle, controller.state.value.load)
    }

    // ------------------------------------------------------------------ changes

    @Test
    fun a_switch_sends_one_change_and_says_it_applies_to_new_sessions() = runBlocking {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpStep.ToList, controller.switch(mcpHere, mcpRow(), false))
        assertEquals(listOf<McpChange>(McpChange.Switch("id-a", false)), calls.saves)
        val notice = controller.state.value.notice as ManageNotice.Done
        assertTrue(notice.lines.any { it.text == MCP_APPLIES_LATER })
        assertEquals("r2", controller.state.value.page!!.revision)
    }

    @Test
    fun a_switch_the_host_asks_to_confirm_shows_its_review_and_sends_nothing_again() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpStep.ToReview, controller.switch(mcpHere, mcpRow(enabled = false), true))
        assertEquals(1, calls.saves.size)
        assertTrue("nothing is confirmed on the user's behalf", calls.confirms.isEmpty())
        assertNotNull(controller.state.value.review)
    }

    @Test
    fun the_confirmation_sends_the_same_change_with_exactly_the_references_the_review_showed() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.switch(mcpHere, mcpRow(enabled = false), true)
        val refs = controller.state.value.review!!.confirmation.refs
        assertEquals(McpStep.ToList, controller.confirm(mcpHere))
        assertEquals(listOf(McpChange.Switch("id-a", true) to refs), calls.confirms)
        assertNull(controller.state.value.review)
        assertEquals(1, calls.saves.size)
    }

    @Test
    fun a_server_waiting_for_confirmation_is_reviewed_with_a_confirm_change_and_confirmed_with_it() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        val waiting = mcpRow(standing = McpStanding.WAITING)
        calls.read = { McpReadOutcome.Loaded(mcpPage(servers = listOf(waiting))) }
        controller.opened(mcpHere)
        assertEquals(McpStep.ToReview, controller.reviewWaiting(mcpHere, waiting))
        assertEquals(listOf<McpChange>(McpChange.Confirm), calls.saves)
        assertEquals(McpStep.ToList, controller.confirm(mcpHere))
        assertEquals(McpChange.Confirm, calls.confirms.single().first)
    }

    @Test
    fun a_server_that_is_not_waiting_is_not_reviewed() = runBlocking {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpStep.Stay, controller.reviewWaiting(mcpHere, mcpRow(standing = McpStanding.ON)))
        assertTrue(calls.saves.isEmpty())
    }

    @Test
    fun a_form_is_reviewed_and_confirmed_with_the_same_definition_the_same_id_and_the_typed_secret() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()

        assertEquals(McpStep.ToReview, controller.save(mcpHere))
        assertTrue("saving never confirms", calls.confirms.isEmpty())
        val saved = calls.saves.single()
        assertEquals("new-id", (saved as McpChange.Save).definition.id)
        assertEquals(TYPED_SECRET, sentSecret(saved))

        val refs = controller.state.value.review!!.confirmation.refs
        assertEquals(McpStep.ToList, controller.confirm(mcpHere))
        val (confirmed, shown) = calls.confirms.single()
        assertEquals("the very change that was reviewed", saved, confirmed)
        assertEquals(TYPED_SECRET, sentSecret(confirmed))
        assertEquals(refs, shown)
        assertNull("the secret is gone once it is saved", controller.state.value.draft)
        assertFalse(controller.state.value.toString().contains(TYPED_SECRET))
    }

    @Test
    fun cancelling_the_review_leaves_the_form_as_typed_and_sends_nothing() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        controller.save(mcpHere)
        controller.cancelReview()
        assertNull(controller.state.value.review)
        assertEquals(TYPED_SECRET, controller.state.value.draft!!.headers.single().value)
        assertTrue(calls.confirms.isEmpty())
        assertEquals(McpStep.Stay, controller.confirm(mcpHere))
        assertTrue("nothing is confirmed without a review", calls.confirms.isEmpty())
    }

    @Test
    fun an_edit_after_the_review_was_shown_means_it_cannot_be_confirmed() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        controller.save(mcpHere)
        controller.editDraft { it.copy(url = "https://changed.example/mcp") }
        assertEquals(McpStep.Stay, controller.confirm(mcpHere))
        assertTrue(calls.confirms.isEmpty())
    }

    @Test
    fun the_confirmation_of_a_review_that_came_after_the_connection_changed_is_not_sent() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        controller.save(mcpHere)
        controller.connection(mcpHereAgain)
        assertEquals(McpStep.Stay, controller.confirm(mcpHereAgain))
        assertEquals(McpStep.Stay, controller.confirm(mcpHere))
        assertTrue(calls.confirms.isEmpty())
        assertNull("the secret went with the connection", controller.state.value.draft)
    }

    @Test
    fun a_stale_form_keeps_what_was_typed_with_the_fresh_list_and_can_be_saved_again() = runBlocking {
        val calls = McpCalls()
        calls.save = { McpSaveOutcome.Conflict("The servers changed elsewhere; nothing was saved", mcpPage("r2")) }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        assertEquals(McpStep.ToForm, controller.save(mcpHere))
        val state = controller.state.value
        assertEquals("r2", state.page!!.revision)
        assertEquals(TYPED_SECRET, state.draft!!.headers.single().value)
        assertTrue((state.notice as ManageNotice.Failed).why.contains("changed elsewhere"))
        calls.save = { McpSaveOutcome.Saved(mcpPage("r3")) }
        assertEquals(McpStep.ToList, controller.save(mcpHere))
        assertEquals(2, calls.saves.size)
        assertNull(controller.state.value.draft)
    }

    @Test
    fun what_the_host_finds_wrong_is_shown_beside_the_form_and_the_form_is_kept() = runBlocking {
        val calls = McpCalls()
        calls.save = { McpSaveOutcome.Invalid(listOf(io.github.aikawa9376.tsumugi.core.McpProblemView("new-id", listOf("A name has 1 to 64 characters"))), mcpPage()) }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        assertEquals(McpStep.ToForm, controller.save(mcpHere))
        assertEquals("A name has 1 to 64 characters", controller.state.value.problems.single().messages.single())
        assertNotNull(controller.state.value.draft)
    }

    @Test
    fun a_change_that_may_have_been_made_is_not_shown_as_done_drops_the_secret_and_reads_again() = runBlocking {
        val calls = McpCalls()
        calls.save = { McpSaveOutcome.Unknown("no answer") }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        assertEquals(McpStep.ToList, controller.save(mcpHere))
        assertEquals(ManageNotice.Unknown("no answer"), controller.state.value.notice)
        assertNull(controller.state.value.draft)
        assertEquals("the list is read again", 2, calls.reads.size)

        calls.save = { error("the route broke") }
        controller.switch(mcpHere, mcpRow(), false)
        assertTrue(controller.state.value.notice is ManageNotice.Unknown)
    }

    @Test
    fun a_failed_change_says_so_keeps_the_form_and_is_not_read_again() = runBlocking {
        val calls = McpCalls()
        calls.save = { McpSaveOutcome.Failed("The work machine refused") }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        assertEquals(McpStep.ToForm, controller.save(mcpHere))
        assertEquals(ManageNotice.Failed("The work machine refused"), controller.state.value.notice)
        assertNotNull(controller.state.value.draft)
        assertEquals(1, calls.reads.size)
    }

    @Test
    fun a_second_tap_while_a_change_is_on_its_way_is_held() = runBlocking {
        val calls = McpCalls()
        val gate = CompletableDeferred<McpSaveOutcome>()
        calls.save = { gate.await() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        val first = async(Dispatchers.Unconfined) {controller.switch(mcpHere, mcpRow(), false) }
        assertEquals(McpStep.Stay, controller.switch(mcpHere, mcpRow(), false))
        assertEquals(McpStep.Stay, controller.delete(mcpHere, mcpRow()))
        assertFalse(controller.openNew(mcpHere))
        gate.complete(McpSaveOutcome.Saved(mcpPage("r2")))
        assertEquals(McpStep.ToList, first.await())
        assertEquals(1, calls.saves.size)
    }

    @Test
    fun a_change_is_not_sent_for_a_connection_that_is_gone_or_a_server_the_list_does_not_hold() = runBlocking {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpStep.Stay, controller.switch(null, mcpRow(), false))
        assertEquals(McpStep.Stay, controller.switch(mcpHereAgain, mcpRow(), false))
        assertEquals(McpStep.Stay, controller.delete(mcpHere, mcpRow(id = "gone")))
        assertTrue(calls.saves.isEmpty())
    }

    @Test
    fun a_connection_that_changes_under_a_change_is_never_said_to_be_done() = runBlocking {
        val calls = McpCalls()
        val gate = CompletableDeferred<McpSaveOutcome>()
        calls.save = { gate.await() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        val first = async(Dispatchers.Unconfined) {controller.delete(mcpHere, mcpRow()) }
        controller.connection(mcpHereAgain)
        assertEquals(ManageNotice.Unknown(CONNECTION_CHANGED_DURING_CHANGE), controller.state.value.notice)
        gate.complete(McpSaveOutcome.Saved(mcpPage("r9", emptyList())))
        first.await()
        assertTrue("the answer of the old connection is dropped", controller.state.value.notice is ManageNotice.Unknown)
        assertEquals("r1", controller.state.value.page!!.revision)
    }

    @Test
    fun a_delete_sends_the_delete_change() = runBlocking {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertEquals(McpStep.ToList, controller.delete(mcpHere, mcpRow()))
        assertEquals(listOf<McpChange>(McpChange.Delete("id-a")), calls.saves)
    }

    // ------------------------------------------------------------------ the form

    @Test
    fun opening_a_server_for_edit_holds_no_secret_value_and_a_template_gets_the_phone_s_id() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertTrue(controller.openEdit(mcpHere, mcpRow()))
        assertFalse(controller.state.value.draft!!.isNew)
        assertTrue(controller.openTemplate(mcpHere, mcpDefinition(id = "", headers = listOf(McpEntryInput("Authorization", McpEntryHow.SECRET, "")))))
        assertEquals("new-id", controller.state.value.draft!!.id)
        assertTrue(controller.state.value.draft!!.isNew)
        assertFalse(controller.openEdit(mcpHere, mcpRow(id = "gone")))
    }

    @Test
    fun leaving_the_form_drops_the_secret_but_the_review_screen_keeps_it() = runBlocking {
        val calls = McpCalls()
        calls.save = { waitingConfirmation() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        controller.save(mcpHere)
        controller.entered(SettingsRoute.McpReview(McpFrom.List))
        assertNotNull(controller.state.value.draft)
        controller.entered(SettingsRoute.McpForm(McpFrom.List))
        assertNotNull(controller.state.value.draft)
        controller.entered(SettingsRoute.Mcp)
        assertNull(controller.state.value.draft)
        assertNull(controller.state.value.review)
    }

    @Test
    fun the_page_going_out_of_front_drops_the_secret() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.typedForm()
        controller.left()
        assertNull(controller.state.value.draft)
    }

    // ------------------------------------------------------------------- checking

    @Test
    fun a_server_is_checked_only_when_asked_and_one_at_a_time() {
        val calls = McpCalls()
        val gate = CompletableDeferred<McpProbeOutcome>()
        calls.probe = { gate.await() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        assertTrue("reading never checks", calls.probes.isEmpty())
        controller.probe(mcpHere, mcpRow())
        controller.probe(mcpHere, mcpRow())
        assertEquals(listOf("id-a"), calls.probes)
        gate.complete(McpProbeOutcome.Done(McpTone.WARN, "Slow"))
        assertEquals(McpProbeResult(McpTone.WARN, "Slow"), controller.state.value.probes["id-a"])
    }

    @Test
    fun a_server_the_host_cannot_start_is_not_checked() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.probe(mcpHere, mcpRow(canCheck = false))
        assertTrue(calls.probes.isEmpty())
    }

    // -------------------------------------------------------------------- registry

    @Test
    fun a_query_under_three_characters_asks_nothing_and_shows_the_hint() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.query("fi")
        controller.search(mcpHere)
        controller.searchIfDue(mcpHere)
        assertTrue(calls.searches.isEmpty())
        assertEquals(MCP_SEARCH_HINT, controller.state.value.search.hint)
    }

    @Test
    fun the_registry_is_asked_with_the_trimmed_query_once_and_the_answer_is_shown() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.query(" files ")
        controller.searchIfDue(mcpHere)
        controller.searchIfDue(mcpHere)
        assertEquals(listOf("files" to null), calls.searches)
        assertEquals(listOf("a"), controller.state.value.search.candidates!!.map { it.name })
    }

    @Test
    fun an_answer_for_a_query_typed_over_is_not_shown() = runBlocking {
        val calls = McpCalls()
        val gate = CompletableDeferred<McpRegistryOutcome>()
        calls.search = { _, _ -> gate.await() }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.query("files")
        controller.search(mcpHere)
        controller.query("filesystem")
        gate.complete(McpRegistryOutcome.Found("files", listOf(McpCandidateView("old", "old", "", "1", null, emptyList())), null))
        assertNull(controller.state.value.search.candidates)
        assertFalse(controller.state.value.search.running)
    }

    @Test
    fun more_asks_with_the_cursor_of_the_query_shown_and_nothing_without_one() {
        val calls = McpCalls()
        calls.search = { q, cursor ->
            McpRegistryOutcome.Found(q, listOf(McpCandidateView(if (cursor == null) "a" else "b", "", "", "1", null, emptyList())), if (cursor == null) "c1" else null)
        }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.more(mcpHere)
        assertTrue("nothing to continue", calls.searches.isEmpty())
        controller.query("files")
        controller.search(mcpHere)
        controller.more(mcpHere)
        assertEquals(listOf("files" to null, "files" to "c1"), calls.searches)
        assertNull(controller.state.value.search.next)
        controller.more(mcpHere)
        assertEquals(2, calls.searches.size)
    }

    @Test
    fun a_registry_that_fails_says_why_and_a_new_query_asks_again() {
        val calls = McpCalls()
        calls.search = { _, _ -> McpRegistryOutcome.RegistryFailed("registry is down") }
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.query("files")
        controller.search(mcpHere)
        assertEquals("registry is down", controller.state.value.search.error)
        controller.query("filesystem")
        controller.search(mcpHere)
        assertEquals(2, calls.searches.size)
    }

    // ----------------------------------------------------------------- other tools

    @Test
    fun the_other_tools_are_looked_in_only_when_asked() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.opened(mcpHere)
        controller.entered(SettingsRoute.McpFound)
        assertEquals(0, calls.discovers)
        controller.scan(mcpHere)
        assertEquals(1, calls.discovers)
        assertNotNull(controller.state.value.scan.groups)
        controller.left()
        assertNull(controller.state.value.scan.groups)
    }

    @Test
    fun a_scan_that_cannot_run_is_not_sent() {
        val calls = McpCalls()
        val controller = calls.controller()
        controller.scan(mcpHere)
        controller.opened(null)
        controller.scan(null)
        assertEquals(0, calls.discovers)
    }
}
