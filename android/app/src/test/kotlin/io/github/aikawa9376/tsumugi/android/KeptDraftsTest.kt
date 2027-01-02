package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.GroupKind
import java.io.File
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

class KeptDraftsTest {
    private val dir: File = Files.createTempDirectory("drafts").toFile()
    private val key = SessionKey("machine", "a")
    private val target = PromptTarget(key, "gen")
    private val issue = "issue:machine:project:p"

    @After
    fun removeDir() {
        dir.deleteRecursively()
    }

    /** What a process started after Android ended the last one finds. */
    private fun afterProcessDeath(kept: KeptDrafts): KeptDrafts {
        DraftStore(dir).write(kept)
        return DraftStore(dir).read().restored()
    }

    private fun blobs() = dir.listFiles().orEmpty().filter { it.name != DraftStore.Index }

    @Test
    fun words_selection_and_attachments_come_back_after_the_process_dies() {
        val image = DraftImage("image/png", byteArrayOf(1, 2, 3))
        val file = DraftFile("notes.txt", "hello".toByteArray())
        val drafts = Drafts().attach(key, image).attachFile(key, file)
        val issues = IssueDrafts().opened(issue) { "id-1" }.edited(issue, "Title", "Body")
            .attach(issue, DraftImage("image/jpeg", byteArrayOf(9)))
        val screen = Screen(drafts = drafts, issueDrafts = issues)

        val back = afterProcessDeath(keptDrafts(screen, mapOf(key to KeptWords("half a thought", 2, 6))))

        assertEquals(KeptWords("half a thought", 2, 6), back.words()[key])
        val message = back.drafts()[key]
        assertEquals("", message.text)
        assertArrayEquals(byteArrayOf(1, 2, 3), message.images.single().bytes)
        assertEquals("image/png", message.images.single().mime)
        assertEquals("notes.txt", message.files.single().name)
        assertArrayEquals("hello".toByteArray(), message.files.single().bytes)
        val written = back.issueDrafts()[issue]!!
        assertEquals("id-1", written.id)
        assertEquals("Title", written.title)
        assertEquals("Body", written.body)
        assertArrayEquals(byteArrayOf(9), written.attachments.images.single().bytes)
    }

    @Test
    fun a_photo_taken_while_the_process_was_gone_is_attached_to_the_restored_issue() {
        val issues = IssueDrafts().opened(issue) { "id-1" }.edited(issue, "With a photo")
        val back = afterProcessDeath(keptDrafts(Screen(issueDrafts = issues), emptyMap()))
        val photo = DraftImage("image/jpeg", byteArrayOf(4, 5))

        val restored = Screen(issueDrafts = back.issueDrafts())
        assertTrue(restored.canAttach(ImageTarget.Issue(issue)))
        val attached = restored.attached(ImageTarget.Issue(issue), photo).issueDrafts[issue]!!
        assertEquals("With a photo", attached.title)
        assertSame(photo, attached.attachments.images.single())
    }

    @Test
    fun an_image_being_prepared_when_the_process_died_is_no_longer_awaited() {
        val drafts = Drafts().preparingImage(key)
        val issues = IssueDrafts().opened(issue) { "id-1" }.edited(issue, "T").preparingImage(issue)
        val back = afterProcessDeath(keptDrafts(Screen(drafts = drafts, issueDrafts = issues), mapOf(key to KeptWords("x", 1, 1))))

        assertFalse(back.drafts()[key].preparingImage)
        assertTrue(back.drafts().canAttach(key))
        assertTrue(back.issueDrafts().canAttach(issue))
    }

    @Test
    fun a_message_on_its_way_comes_back_unconfirmed_and_is_not_sent_again() {
        val drafts = Drafts().sending(target)
        val back = afterProcessDeath(keptDrafts(Screen(drafts = drafts), mapOf(key to KeptWords("go", 2, 2))))

        val message = back.drafts()[key]
        assertFalse(message.sending)
        assertTrue(message.delivery is Delivery.Unknown)
        assertEquals(target, message.deliveryTarget)
        assertFalse(back.drafts().canSend(target, "go"))
        assertEquals("go", back.words()[key]!!.text)
    }

    @Test
    fun a_reply_on_its_way_comes_back_unconfirmed_for_the_same_wait() {
        val reply = PromptTarget(key, "gen", wait = 7uL)
        val back = afterProcessDeath(keptDrafts(Screen(drafts = Drafts().sending(reply)), mapOf(key to KeptWords("yes", 3, 3))))

        assertEquals(reply, back.drafts()[key].deliveryTarget)
        assertFalse(back.drafts().canSend(reply, "yes"))
        assertFalse(back.drafts()[key].canAllowAnotherSend)
    }

    @Test
    fun an_issue_on_its_way_comes_back_as_maybe_saved_and_stays_locked() {
        val issues = IssueDrafts().opened(issue) { "id-1" }.edited(issue, "T").sending(issue)
        val back = afterProcessDeath(keptDrafts(Screen(issueDrafts = issues), emptyMap()))

        val written = back.issueDrafts()[issue]!!
        assertFalse(written.sending)
        assertTrue(written.note is IssueNote.Unknown)
        assertTrue(written.locked)
        assertEquals("id-1", written.id)
    }

    @Test
    fun the_words_added_while_a_message_was_on_its_way_follow_it_back() {
        val drafts = Drafts().sending(target).append(key, "later")
        val back = afterProcessDeath(keptDrafts(Screen(drafts = drafts), mapOf(key to KeptWords("first", 5, 5))))

        assertEquals("first\n\nlater", back.words()[key]!!.text)
        assertEquals("", back.drafts()[key].followingText)
    }

    @Test
    fun empty_messages_and_sent_ones_are_not_kept() {
        val drafts = Drafts().sending(target).settled(target, Delivery.Sent)
        val other = SessionKey("machine", "b")
        val kept = keptDrafts(Screen(drafts = drafts), mapOf(key to KeptWords("", 0, 0), other to KeptWords("", 0, 0)))

        assertTrue(kept.messages.isEmpty())
    }

    @Test
    fun an_issue_opened_only_to_take_a_photo_still_takes_it_after_the_process_dies() {
        val issues = IssueDrafts().opened(issue) { "id-1" }
        val back = afterProcessDeath(keptDrafts(Screen(issueDrafts = issues), emptyMap()))

        assertTrue(back.issueDrafts().canAttach(issue))
    }

    @Test
    fun an_edit_left_as_it_was_opened_starts_again_from_the_issue_and_a_changed_one_goes_on() {
        val edit = issueEditKey("machine", "issue-9")
        val opened = IssueDrafts().openedEdit(edit, "issue-9", "Old title", "Old words")
        fun later(drafts: IssueDrafts) = afterProcessDeath(keptDrafts(Screen(issueDrafts = drafts), emptyMap()))
            .issueDrafts().openedEdit(edit, "issue-9", "New title", "New words")[edit]!!

        assertEquals("New words", later(opened).body)
        assertEquals("My words", later(opened.edited(edit, body = "My words")).body)
    }

    @Test
    fun the_drafts_of_a_forgotten_machine_go_and_the_others_stay() {
        val other = SessionKey("machine-2", "a")
        val picture = DraftImage("image/png", byteArrayOf(1))
        val drafts = Drafts().attach(key, picture).attach(other, picture).without("machine")
        assertEquals(setOf(other), drafts.entries.keys)

        val edit = issueEditKey("machine", "issue-9")
        val kept = issueDraftKey("machine-2", GroupKind.PROJECT, "p")
        val issues = IssueDrafts().openedEdit(edit, "issue-9", "T", "B")
            .opened(issueDraftKey("machine", GroupKind.PROJECT, "p")) { "id-1" }
            .opened(kept) { "id-2" }
        assertEquals(setOf(kept), issues.without("machine").entries.keys)
    }

    @Test
    fun attachments_of_sent_and_discarded_drafts_leave_the_disk() {
        val image = DraftImage("image/png", byteArrayOf(1))
        val issues = IssueDrafts().opened(issue) { "id-1" }.edited(issue, "T").attach(issue, DraftImage("image/png", byteArrayOf(2)))
        val store = DraftStore(dir)
        store.write(keptDrafts(Screen(drafts = Drafts().attach(key, image), issueDrafts = issues), emptyMap()))
        assertEquals(2, blobs().size)

        val sent = Drafts().attach(key, image).sending(target).settled(target, Delivery.Sent)
        store.write(keptDrafts(Screen(drafts = sent, issueDrafts = issues.discarded(issue)), emptyMap()))

        assertTrue(blobs().isEmpty())
        assertTrue(store.read().messages.isEmpty())
    }

    @Test
    fun the_same_picture_in_two_drafts_is_one_file_kept_while_either_holds_it() {
        val other = SessionKey("machine", "b")
        val picture = byteArrayOf(3, 3)
        val drafts = Drafts().attach(key, DraftImage("image/png", picture)).attach(other, DraftImage("image/png", picture))
        val store = DraftStore(dir)
        store.write(keptDrafts(Screen(drafts = drafts), emptyMap()))
        assertEquals(1, blobs().size)

        store.write(keptDrafts(Screen(drafts = Drafts().attach(other, DraftImage("image/png", picture))), emptyMap()))
        assertEquals(1, blobs().size)
        assertArrayEquals(picture, store.read().drafts()[other].images.single().bytes)
    }

    @Test
    fun files_left_by_no_draft_are_removed_at_start() {
        dir.resolve("left-behind").writeBytes(byteArrayOf(1))
        val store = DraftStore(dir)

        store.write(store.read().restored())

        assertTrue(blobs().isEmpty())
    }

    @Test
    fun at_start_only_the_photo_the_camera_has_yet_to_return_stays() {
        dir.resolve("capture-1.jpg").writeBytes(byteArrayOf(1))
        dir.resolve("capture-2.jpg").writeBytes(byteArrayOf(2))

        removeLeftCaptures(dir, "capture-2.jpg")

        assertEquals(listOf("capture-2.jpg"), dir.listFiles().orEmpty().map { it.name })
        removeLeftCaptures(dir, null)
        assertTrue(dir.listFiles().orEmpty().isEmpty())
    }

    @Test
    fun at_start_a_recording_left_behind_is_removed_and_the_awaited_one_stays() {
        dir.resolve("capture-1.mp4").writeBytes(byteArrayOf(1))
        dir.resolve("capture-2.mp4").writeBytes(byteArrayOf(2))

        removeLeftCaptures(dir, "capture-2.mp4")

        assertEquals(listOf("capture-2.mp4"), dir.listFiles().orEmpty().map { it.name })
    }

    @Test
    fun a_damaged_index_restores_nothing_instead_of_failing() {
        dir.resolve(DraftStore.Index).writeBytes(byteArrayOf(0, 1, 2))
        assertTrue(DraftStore(dir).read().messages.isEmpty())
    }

    @Test
    fun an_attachment_whose_file_is_gone_is_left_out() {
        val store = DraftStore(dir)
        store.write(keptDrafts(Screen(drafts = Drafts().attach(key, DraftImage("image/png", byteArrayOf(8)))), mapOf(key to KeptWords("w", 1, 1))))
        blobs().forEach { it.delete() }

        val back = store.read().restored()
        assertTrue(back.drafts()[key].images.isEmpty())
        assertEquals("w", back.words()[key]!!.text)
    }

    @Test
    fun nothing_but_drafts_reaches_the_disk() {
        val secret = "sk-live-0123456789"
        val screen = Screen(
            problem = secret,
            loginAttempts = emptyMap(),
            drafts = Drafts().attach(key, DraftImage("image/png", byteArrayOf(1))),
        )
        DraftStore(dir).write(keptDrafts(screen, mapOf(key to KeptWords("plain words", 0, 0))))

        val written = dir.listFiles().orEmpty().joinToString("") { String(it.readBytes(), Charsets.ISO_8859_1) }
        assertFalse(written.contains(secret))
        assertTrue(written.contains("plain words"))
    }

    @Test
    fun what_is_typed_into_secret_fields_is_never_saved() {
        // The secret, key and login fields hold their words in remembered state alone; none is saveable.
        val sources = File("src/main/kotlin/io/github/aikawa9376/tsumugi/android")
        listOf("ProjectSecrets.kt", "AgentLogin.kt", "ConnectorSignInDialog.kt", "RemoteAuth.kt").forEach { name ->
            val text = sources.resolve(name).readText()
            assertFalse("$name saves state", text.contains("rememberSaveable"))
            assertFalse("$name keeps a draft", text.contains("DraftStore") || text.contains("keptDrafts"))
        }
    }
}
