package io.github.aikawa9376.tsumugi.android

import androidx.compose.material3.SwipeToDismissBoxValue
import io.github.aikawa9376.tsumugi.core.Conversation
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.PromptCommand
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.Standing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ComposerPickerTest {
    @Test
    fun a_swipe_signals_the_threshold_only_once_even_after_reversing() {
        val swipe = ReplySwipeFeedback()
        assertEquals(false, swipe.crossed(55f, 56f))
        assertEquals(true, swipe.crossed(56f, 56f))
        assertEquals(false, swipe.crossed(10f, 56f))
        assertEquals(false, swipe.crossed(60f, 56f))
        assertEquals(true, ReplySwipeFeedback().crossed(60f, 56f))
    }

    @Test
    fun composer_and_left_swipe_only_dismiss_a_reply() {
        val called = mutableListOf<String>()
        val actions = ReplyDismissals(setOf("reply")) { called.add(it) }
        assertNull(actions.action("permission"))
        assertNull(actions.action("question"))
        assertNull(ReplyDismissals(emptySet()) {}.action("reply"))
        val dismiss = requireNotNull(actions.action("reply"))
        dismiss()
        actions.swipe("question", SwipeToDismissBoxValue.EndToStart)
        actions.swipe("reply", SwipeToDismissBoxValue.StartToEnd)
        assertEquals(listOf("reply"), called)
        actions.swipe("reply", SwipeToDismissBoxValue.EndToStart)
        assertEquals(listOf("reply", "reply"), called)
    }

    @Test
    fun attachment_only_drafts_offer_side_chat_but_empty_or_starting_drafts_do_not() {
        assertEquals(true, offersComposerSideChat(offered = true, sendEnabled = true))
        assertEquals(false, offersComposerSideChat(offered = true, sendEnabled = false))
        assertEquals(false, offersComposerSideChat(offered = false, sendEnabled = true))
    }

    private val session = SessionKey("machine", "a")
    private val review = PromptCommand("review", "Check the change", "[file]")
    private val compact = PromptCommand("compact", "Compress notes", "")
    private val skill = PromptCommand("\$study", "Review prompts", "")

    @Test
    fun a_command_keeps_its_skill_prefix_and_is_inserted_with_one_space() {
        assertEquals("/review", review.invocation)
        assertEquals("/review ", review.draftText)
        assertEquals("\$study", skill.invocation)
        assertEquals("\$study ", skill.draftText)
    }

    @Test
    fun commands_search_names_and_descriptions_with_recents_first_only_for_an_empty_search() {
        val alias = review.copy(name = "/review", description = "Check the diff")
        val offered = listOf(review, compact, skill, alias, skill)
        val recent = listOf("missing", "\$study", "compact", "\$study")
        assertEquals(CommandMatches(listOf(skill, compact), listOf(review)), matchingCommands(offered, recent, "  "))
        assertEquals(CommandMatches(emptyList(), listOf(review, skill)), matchingCommands(offered, recent, "ReViEw"))
        assertEquals(CommandMatches(emptyList(), listOf(review)), matchingCommands(offered, recent, "/REVIEW"))
        assertEquals(CommandMatches(emptyList(), listOf(alias)), matchingCommands(offered, recent, "diff"))
        assertEquals(CommandMatches(emptyList(), listOf(skill)), matchingCommands(offered, recent, "\$study"))
    }

    @Test
    fun recent_picks_survive_reopening_with_the_latest_five_distinct_names() {
        var saved = emptyList<String>()
        fun store() = RecentCommands({ saved.getOrNull(it) }, { saved = it })
        for (name in listOf("a", "b", "c", "d", "e", "f", "c")) store().used(name)
        assertEquals(listOf("c", "f", "e", "d", "b"), store().read())
    }

    @Test
    fun only_an_empty_host_history_can_fall_back_to_the_same_sessions_sent_user_text() {
        val original = "first\n second "
        val detail = SessionDetail(
            ports = emptyList(),
            session = "a",
            conversation = Conversation("conversation", listOf(
                ConversationPart.Said(0u, true, original, null, emptyList(), emptyMap()),
                ConversationPart.Said(1u, false, "assistant reply", null, emptyList(), emptyMap()),
                ConversationPart.Work(2u, null, emptyList(), emptyList(), emptyMap()),
                ConversationPart.Said(3u, true, "next", null, emptyList(), emptyMap()),
                ConversationPart.Said(4u, true, original, null, emptyList(), emptyMap()),
            )),
            timeline = null,
            rollup = null,
            queued = listOf("still queued"), editableIds = emptyList(), queuedIds = listOf(null), offersSideChat = false,
            model = null, effort = null,
            consumption = null,
            suggestions = emptyList(),
            commands = emptyList(),
        )
        assertEquals(listOf(original, "next"), historyEntries(emptyList(), detail, session))
        assertEquals(emptyList<String>(), historyEntries(emptyList(), detail, session.copy(session = "b")))
        assertEquals(listOf("host"), historyEntries(listOf("host"), detail, session))
        assertEquals(listOf(original), matchingHistory(listOf(original, "next"), " SeCoNd "))
    }

    @Test
    fun picking_preserves_the_exact_text_and_images_and_respects_the_send_lock() {
        val text = "line one\nline two "
        val image = DraftImage("image/png", byteArrayOf(1))
        val drafts = Drafts().attach(session, image)
        val picked = drafts.insertPicked(session, text)[session]
        assertEquals(text, picked.text)
        assertEquals(listOf(image), picked.images)
        assertEquals(" ", drafts.edit(session, " ").insertPicked(session, text)[session].text)
        val locked = drafts.sending(PromptTarget(session, "host"))
        assertEquals(locked[session], locked.insertPicked(session, text)[session])
    }

    @Test
    fun a_picker_cannot_fill_a_draft_after_selection_or_connection_changes() {
        val screen = Screen(
            machine = session.machine,
            session = session.session,
            standing = Standing.Live,
            sessions = listOf(testSession("a", cwd = "/work"), testSession("b")),
            generation = "host:terminal",
        )
        val source = checkNotNull(screen.promptPickerSource())
        assertEquals("picked", screen.pickedPrompt(source, "picked")[session].text)
        for (changed in listOf(
            screen.copy(session = "b"),
            screen.copy(watchId = 1),
            screen.copy(promptPickerRevision = 1),
            screen.copy(generation = "other:terminal"),
            screen.copy(standing = Standing.Connecting),
            screen.copy(sessions = listOf(testSession("a", cwd = "/other"))),
        )) {
            assertEquals("", changed.pickedPrompt(source, "picked")[session].text)
        }
    }

    @Test
    fun an_open_history_keeps_its_selection_scope_but_gets_a_fresh_source_on_reconnect() {
        val screen = Screen(
            machine = session.machine,
            session = session.session,
            standing = Standing.Live,
            sessions = listOf(testSession("a"), testSession("b")),
            generation = "host:terminal",
        )
        val original = checkNotNull(screen.promptPickerSource())
        val disconnected = screen.copy(standing = Standing.Connecting, promptPickerRevision = 1)
        val offline = checkNotNull(disconnected.promptPickerSource())
        val reconnected = disconnected.copy(standing = Standing.Live, promptPickerRevision = 2)
        val refreshed = checkNotNull(reconnected.promptPickerSource())

        assertEquals(original.selection, offline.selection)
        assertEquals(original.selection, refreshed.selection)
        assertNull(offline.generation)
        assertEquals(original.generation, refreshed.generation)
        assertEquals("", reconnected.pickedPrompt(original, "old result")[session].text)
        assertEquals("new result", reconnected.pickedPrompt(refreshed, "new result")[session].text)

        val switchedAwayAndBack = reconnected.showSession("b").showSession("a")
        val reselected = checkNotNull(switchedAwayAndBack.promptPickerSource())
        assertNotEquals(original.selection, reselected.selection)
    }

    @Test
    fun history_keys_are_unique_for_repeated_messages_and_stay_when_the_list_is_filtered() {
        val all = listOf("fix it", "other", "fix it", "fix it")
        val keys = historyKeys(all)
        assertEquals(all.size, keys.toSet().size)
        assertEquals(keys, historyKeys(all))
        // Filtering away another message leaves the keys of the repeats where they were.
        val filtered = historyKeys(matchingHistory(all, "fix"))
        assertEquals(listOf(keys[0], keys[2], keys[3]), filtered)
        assertEquals(emptyList<String>(), historyKeys(emptyList()))
    }
}
