package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.PullFeedbackSelection
import io.github.aikawa9376.tsumugi.core.PullFeedbackSummary
import io.github.aikawa9376.tsumugi.core.PullRequest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PullFeedbackTest {
    private fun pull(number: ULong, repository: String = "org/repo") =
        PullRequest(repository, number, "Fix startup", "https://github.com/$repository/pull/$number", "Open", MobileStatusTone.IDLE)

    @Test
    fun overview_adds_only_pending_or_draft_pulls_without_a_handoff_row() {
        val inbox = listOf(
            PullFeedbackSummary(emptyList(), pull(1uL), 2uL, false),
            PullFeedbackSummary(emptyList(), pull(2uL), 0uL, true),
            PullFeedbackSummary(emptyList(), pull(3uL), 0uL, false),
            PullFeedbackSummary(emptyList(), pull(4uL), 1uL, false),
        )
        assertEquals(listOf(pull(2uL), pull(4uL)),
            extraFeedbackPulls(listOf(pull(1uL, "Org/Repo")), inbox))
        assertTrue(extraFeedbackPulls(emptyList(), null).isEmpty())
    }

    @Test
    fun only_unchanged_selected_revisions_are_kept_when_comments_are_reloaded() {
        val read = PullFeedbackSelection("still", "1")
        val changed = PullFeedbackSelection("changed", "1")
        val gone = PullFeedbackSelection("gone", "1")
        assertEquals(setOf(read), keepFeedbackSelection(setOf(read, changed, gone), listOf(
            read, changed.copy(revision = "2"), PullFeedbackSelection("new", "1"),
        )))
    }

    @Test
    fun the_bot_prompt_is_editable_and_names_the_pull_while_keeping_the_previous_draft() {
        val target = SessionKey("machine", "bot")
        val original = "Read my work"
        val prompt = pullFeedbackPrompt(pull(1uL))
        assertTrue(prompt.contains("https://github.com/org/repo/pull/1"))
        val drafts = Drafts().edit(target, original).append(target, prompt)
        assertEquals("$original\n\n$prompt", drafts[target].text)
        assertTrue(drafts.canSend(PromptTarget(target, "connection")))
    }

    @Test
    fun a_bot_prompt_added_during_a_send_waits_in_the_composer() {
        val session = SessionKey("machine", "bot")
        val target = PromptTarget(session, "connection")
        val draft = Drafts().edit(session, "Current").sending(target).append(session, "Next")
        assertEquals("Current", draft[session].text)
        assertEquals("Next", draft.settled(target, Delivery.Sent)[session].text)
        assertEquals("Current\n\nNext", draft.settled(target, Delivery.NotSent("Offline"))[session].text)
    }
}
