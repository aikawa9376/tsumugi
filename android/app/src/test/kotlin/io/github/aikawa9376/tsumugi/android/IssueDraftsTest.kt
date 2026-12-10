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

    private val edit = issueEditKey("machine", "issue-9")
    private val picture = DraftImage("image/jpeg", byteArrayOf(1))

    @Test
    fun an_edit_starts_from_the_words_of_the_issue_and_keeps_what_was_changed_until_it_is_saved() {
        val drafts = IssueDrafts().openedEdit(edit, "issue-9", "Old title", "Old words")
        assertEquals("issue-9", drafts[edit]?.id)
        assertEquals("Old title", drafts[edit]?.title)
        assertEquals("Old words", drafts[edit]?.body)

        val changed = drafts.edited(edit, title = "New title")
        assertEquals("New title", changed[edit]?.title)
        val reopened = changed.openedEdit(edit, "issue-9", "Old title", "Older words")
        assertEquals("what was changed stays", "New title", reopened[edit]?.title)
        assertEquals("Old words", reopened[edit]?.body)
        assertNull(reopened.settled(edit, IssueOutcome.Saved)[edit])
    }

    @Test
    fun an_edit_that_may_have_been_saved_is_asked_again_with_the_same_words() {
        val unsure = IssueDrafts().openedEdit(edit, "issue-9", "Title", "Words")
            .sending(edit).settled(edit, IssueOutcome.Unknown("lost"))
        assertEquals(unsure, unsure.edited(edit, title = "Other"))
        assertTrue(unsure.canSave(edit, GroupKind.DIRECTORY, 25))
        assertEquals("issue-9", unsure[edit]?.id)
    }

    @Test
    fun an_issue_takes_up_to_four_images_and_the_same_picture_only_once() {
        val images = (1..5).map { DraftImage("image/jpeg", byteArrayOf(it.toByte())) }
        val full = images.fold(written()) { drafts, image -> drafts.attach(key, image) }
        assertEquals(images.take(4), full[key]?.attachments?.images)
        assertFalse(full.canAttach(key))

        val once = written().attach(key, picture).preparingImage(key).attach(key, DraftImage("image/jpeg", byteArrayOf(1)))
        assertEquals(listOf(picture), once[key]?.attachments?.images)
        assertEquals("This image is already attached", once[key]?.attachments?.problem)
    }

    @Test
    fun an_issue_waits_for_the_image_being_prepared_before_it_is_saved() {
        val preparing = written().preparingImage(key)
        assertFalse(preparing.canSave(key, GroupKind.DIRECTORY, 25))
        assertTrue(preparing.attach(key, picture).canSave(key, GroupKind.DIRECTORY, 25))
        assertTrue(preparing.imageFailed(key, "no").canSave(key, GroupKind.DIRECTORY, 25))
        assertEquals("no", preparing.imageFailed(key, "no")[key]?.attachments?.problem)
    }

    @Test
    fun the_images_of_an_issue_are_locked_while_it_is_sent_or_may_already_be_saved_and_go_when_it_is_saved() {
        val ready = written().attach(key, picture)
        val sending = ready.sending(key)
        assertFalse(sending.canAttach(key))
        assertEquals(sending, sending.removeImage(key, picture))
        val unsure = sending.settled(key, IssueOutcome.Unknown("lost"))
        assertFalse(unsure.canAttach(key))
        assertEquals(listOf(picture), unsure.removeImage(key, picture)[key]?.attachments?.images)
        assertEquals(listOf(picture), sending.settled(key, IssueOutcome.NotSaved("offline"))[key]?.attachments?.images)
        assertTrue(ready.removeImage(key, picture)[key]?.attachments?.images?.isEmpty() == true)
        assertNull(sending.settled(key, IssueOutcome.Saved)[key])
    }

    @Test
    fun an_image_that_arrives_after_the_issue_was_sent_is_left_out() {
        val late = written().preparingImage(key).sending(key).attach(key, picture)
        assertTrue(late[key]?.attachments?.images?.isEmpty() == true)
        assertFalse(late[key]?.attachments?.preparing == true)
    }

    @Test
    fun an_issue_keeps_files_beside_its_images_and_takes_each_out_by_its_own_kind() {
        val file = DraftFile("spec.pdf", byteArrayOf(1))
        val drafts = written().attach(key, picture).attachFile(key, file)
        assertEquals(listOf(file), drafts[key]?.attachments?.files)
        assertEquals(listOf(picture), drafts[key]?.attachments?.images)
        assertEquals(listOf(picture), drafts.remove(key, file)[key]?.attachments?.images)
        assertTrue(drafts.remove(key, file)[key]?.attachments?.files?.isEmpty() == true)
        assertEquals(listOf(file), drafts.remove(key, picture)[key]?.attachments?.files)

        val twice = drafts.attachFile(key, DraftFile("spec.pdf", byteArrayOf(1)))
        assertEquals(listOf(file), twice[key]?.attachments?.files)
        assertEquals("spec.pdf is already attached", twice[key]?.attachments?.problem)
    }

    @Test
    fun the_files_of_an_issue_are_locked_while_it_is_sent_or_may_already_be_saved_and_stay_if_it_is_not_saved() {
        val file = DraftFile("log.txt", byteArrayOf(1))
        val ready = written().attachFile(key, file)
        val sending = ready.sending(key)
        assertFalse(sending.canChoose(key))
        assertEquals(sending, sending.remove(key, file))
        assertEquals(sending, sending.attachFile(key, DraftFile("b", byteArrayOf(2))))
        val unsure = sending.settled(key, IssueOutcome.Unknown("lost"))
        assertEquals(listOf(file), unsure.remove(key, file)[key]?.attachments?.files)
        assertEquals(
            listOf(file),
            sending.settled(key, IssueOutcome.NotSaved("Update the work machine to attach files"))[key]?.attachments?.files,
        )
        assertNull(sending.settled(key, IssueOutcome.Saved)[key])
        assertTrue(ready.canChoose(key))
    }

    @Test
    fun an_issue_waits_for_the_file_being_read_before_it_is_saved() {
        val preparing = written().preparingImage(key)
        assertFalse(preparing.canSave(key, GroupKind.DIRECTORY, 25))
        assertFalse(preparing.canChoose(key))
        val read = preparing.attachFile(key, DraftFile("a", byteArrayOf(1)))
        assertTrue(read.canSave(key, GroupKind.DIRECTORY, 25))
        assertEquals("Too big", preparing.imageFailed(key, "Too big")[key]?.attachments?.problem)
        assertTrue(preparing.imageFailed(key, "Too big")[key]?.attachments?.files?.isEmpty() == true)
    }
}
