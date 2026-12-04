package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class IssueDraftsTest {
    private val key = issueDraftKey("machine", GroupKind.PROJECT, "api")

    private fun written(id: String = "id-1") = IssueDrafts()
        .opened(key) { id }
        .edited(key, title = "Fix it", body = "Details")

    @Test
    fun a_written_issue_stays_with_its_group_and_keeps_its_id() {
        val drafts = written("id-1").opened(key) { error("a draft that exists is not given another id") }
        assertEquals("id-1", drafts[key]?.id)
        assertEquals("Fix it", drafts[key]?.title)
        assertNull(drafts[issueDraftKey("machine", GroupKind.PROJECT, "web")])
        assertNull(drafts[issueDraftKey("other", GroupKind.PROJECT, "api")])
    }

    @Test
    fun a_saved_issue_clears_its_draft() {
        val drafts = written().sending(key).settled(key, IssueOutcome.Saved)
        assertNull(drafts[key])
    }

    @Test
    fun a_draft_can_be_dropped_unless_it_is_being_sent() {
        assertNull(written().discarded(key)[key])
        assertNotNull(written().sending(key).discarded(key)[key])
    }

    @Test
    fun an_issue_that_was_not_saved_or_was_refused_keeps_its_text_and_id_and_can_be_changed() {
        for (outcome in listOf(IssueOutcome.NotSaved("offline"), IssueOutcome.Refused("no"))) {
            val failed = written("id-1").sending(key).settled(key, outcome)
            assertEquals("id-1", failed[key]?.id)
            assertFalse(failed[key]!!.sending)
            assertNotNull(failed[key]?.note)
            val changed = failed.edited(key, title = "Fix it now")
            assertEquals("Fix it now", changed[key]?.title)
            assertNull(changed[key]?.note)
            assertEquals("id-1", changed[key]?.id)
        }
    }

    @Test
    fun an_issue_that_may_have_been_saved_is_locked_until_it_is_asked_again_or_saved_as_a_new_one() {
        val unsure = written("id-1").sending(key).settled(key, IssueOutcome.Unknown("lost"))
        assertEquals(unsure, unsure.edited(key, title = "Other"))
        assertTrue(unsure.canSave(key, GroupKind.PROJECT, 25))
        assertEquals("id-1", unsure[key]?.id)

        val fresh = unsure.savedAsNew(key) { "id-2" }
        assertEquals("id-2", fresh[key]?.id)
        assertEquals("Fix it", fresh[key]?.title)
        assertNull(fresh[key]?.note)
        assertEquals("Other", fresh.edited(key, title = "Other")[key]?.title)
    }

    @Test
    fun only_an_issue_that_may_have_been_saved_is_saved_as_a_new_one() {
        val drafts = written("id-1")
        assertEquals("id-1", drafts.savedAsNew(key) { "id-2" }[key]?.id)
    }

    @Test
    fun an_issue_being_sent_cannot_be_changed_or_sent_again() {
        val sending = written().sending(key)
        assertEquals(sending, sending.edited(key, title = "Other"))
        assertFalse(sending.canSave(key, GroupKind.PROJECT, 25))
    }

    @Test
    fun a_task_title_is_counted_against_the_most_a_task_takes_and_an_empty_title_cannot_be_saved() {
        assertEquals(25, titleLeft("", GroupKind.PROJECT, 25))
        assertEquals(20, titleLeft("  hello  ", GroupKind.PROJECT, 25))
        assertEquals(-1, titleLeft("a".repeat(26), GroupKind.PROJECT, 25))
        assertNull(titleLeft("a".repeat(300), GroupKind.DIRECTORY, 25))

        fun can(title: String, kind: GroupKind = GroupKind.PROJECT) = IssueDrafts()
            .opened(key) { "id" }.edited(key, title = title).canSave(key, kind, 25)
        assertFalse(can(""))
        assertFalse(can("   "))
        assertTrue(can("Fix it"))
        assertFalse(can("a".repeat(26)))
        assertTrue(can("a".repeat(26), GroupKind.DIRECTORY))
        assertFalse(IssueDrafts().canSave(key, GroupKind.PROJECT, 25))
    }
}
