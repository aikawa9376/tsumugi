package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class AttachmentReplacementTest {
    private val old = DraftImage("image/jpeg", byteArrayOf(1))
    private val marks = listOf(AnnotationShape.Pin(ImagePoint(.5f, .5f), AnnotationColor.Red, "here"))
    private val annotated = DraftImage("image/png", byteArrayOf(2), ImageAnnotations(old.mime, old.bytes, marks))

    @Test
    fun replacement_preserves_position_and_other_attachments_in_a_full_draft() {
        val first = DraftImage("image/jpeg", byteArrayOf(3))
        val third = DraftImage("image/jpeg", byteArrayOf(4))
        val last = DraftImage("image/jpeg", byteArrayOf(5))
        val files = listOf(DraftFile("notes", byteArrayOf(1)))
        val attachments = Attachments(listOf(first, old, third, last), files = files)
        val replaced = attachments.replace(old, annotated, locked = false)
        assertEquals(listOf(first, annotated, third, last), replaced.images)
        assertSame(files, replaced.files)
        assertSame(old.bytes, replaced.images[1].annotations?.originalBytes)
        assertEquals(marks, replaced.images[1].annotations?.shapes)
        assertEquals(listOf(first, third, last), replaced.remove(annotated, locked = false).images)
    }

    @Test
    fun locked_and_stale_replacements_leave_the_current_draft_alone() {
        val attachments = Attachments(listOf(old), preparing = true, problem = "Another attachment is being prepared")
        assertSame(attachments, attachments.replace(old, annotated, locked = true))
        val sameBytes = DraftImage(old.mime, old.bytes.copyOf())
        assertSame(attachments, attachments.replace(sameBytes, annotated, locked = false))
        assertTrue(attachments.replace(old, annotated, locked = false).preparing)
    }

    @Test
    fun the_original_and_flattened_bytes_both_count_as_already_attached() {
        val attachments = Attachments(listOf(annotated))
        for (duplicate in listOf(old, DraftImage(annotated.mime, annotated.bytes.copyOf()))) {
            val attempted = attachments.attach(duplicate, locked = false)
            assertEquals(listOf(annotated), attempted.images)
            assertEquals("This image is already attached", attempted.problem)
        }
        val draft = Attachments(listOf(old, DraftImage(annotated.mime, annotated.bytes.copyOf())))
        val attempted = draft.replace(old, annotated, locked = false)
        assertEquals(draft.images, attempted.images)
        assertEquals("This image is already attached", attempted.problem)
    }

    @Test
    fun the_prompt_and_issue_routes_only_replace_the_target_attachment() {
        val session = SessionKey("machine", "session")
        val issue = "issue"
        val promptTarget = ImageTarget.Prompt(session)
        val issueTarget = ImageTarget.Issue(issue)
        val screen = Screen(issueDrafts = IssueDrafts().opened(issue) { "new-id" })
            .attached(promptTarget, old)
            .attached(issueTarget, old)

        val promptSaved = screen.replaceImage(promptTarget, old, annotated)
        assertSame(annotated, promptSaved.drafts[session].images.single())
        assertSame(old, promptSaved.issueDrafts[issue]?.attachments?.images?.single())

        val issueSaved = screen.replaceImage(issueTarget, old, annotated)
        assertSame(old, issueSaved.drafts[session].images.single())
        assertSame(annotated, issueSaved.issueDrafts[issue]?.attachments?.images?.single())
    }

    @Test
    fun the_draft_says_what_it_is_preparing_until_it_is_done_or_fails() {
        val empty = Attachments()
        assertEquals(null, empty.preparingNote)
        assertEquals("Preparing attachment…", empty.prepare().preparingNote)
        val video = empty.prepare(video = true)
        assertEquals("Extracting frames from video…", video.preparingNote)
        assertEquals(Attachments(listOf(old)), video.attach(old, locked = false))
        assertEquals(Attachments(problem = "Could not read frames from this video"), video.failed("Could not read frames from this video"))
        assertEquals(Attachments(), video.attach(old, locked = true))
    }
}
