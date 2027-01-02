package io.github.aikawa9376.tsumugi.android

import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class PickedFilesTest {
    private val limit = 750 * 1024

    @Test
    fun pictures_are_told_from_other_files_by_their_mime() {
        for (mime in listOf("image/png", "image/jpeg", "image/gif", "image/webp", "IMAGE/PNG", "image/png; charset=binary")) {
            assertTrue(mime, isPromptImageMime(mime))
        }
        for (mime in listOf("application/pdf", "text/plain", "image/svg+xml", "image/heic", "", null)) {
            assertFalse(mime.toString(), isPromptImageMime(mime))
        }
    }

    @Test
    fun a_video_is_told_by_its_mime_or_by_its_name_when_the_mime_says_nothing() {
        for (mime in listOf("video/mp4", "VIDEO/quicktime", "video/webm; codecs=vp9")) {
            assertTrue(mime, isVideo(mime, null))
        }
        for (name in listOf("a.mp4", "b.MOV", "c.webm", "d.mkv", "e.3gp", "f.m4v")) {
            assertTrue(name, isVideo(null, name))
            assertTrue(name, isVideo("application/octet-stream", name))
        }
        assertFalse(isVideo(null, "notes.md"))
        assertFalse(isVideo(null, null))
        assertFalse(isVideo("image/png", "a.mp4"))
        assertFalse(isVideo("application/pdf", "a.mp4"))
    }

    @Test
    fun a_file_is_read_whole_under_the_name_it_was_picked_with() {
        val file = readPickedFile("notes.md", 5, limit) { ByteArrayInputStream("hello".toByteArray()) }
        assertEquals("notes.md", file.name)
        assertArrayEquals("hello".toByteArray(), file.bytes)
    }

    @Test
    fun a_file_with_no_name_is_called_file() {
        assertEquals("file", readPickedFile(null, null, limit) { ByteArrayInputStream(byteArrayOf(1)) }.name)
        assertEquals("file", readPickedFile("  ", null, limit) { ByteArrayInputStream(byteArrayOf(1)) }.name)
    }

    @Test
    fun a_file_of_exactly_the_limit_is_taken() {
        val bytes = ByteArray(limit) { 7 }
        assertEquals(limit, readPickedFile("big.bin", limit.toLong(), limit) { ByteArrayInputStream(bytes) }.bytes.size)
        assertEquals(limit, readPickedFile("big.bin", null, limit) { ByteArrayInputStream(bytes) }.bytes.size)
    }

    @Test
    fun a_file_over_the_limit_is_refused_by_its_size_without_opening_it() {
        var opened = false
        val error = assertThrows(PickedFileTooLarge::class.java) {
            readPickedFile("huge.zip", limit + 1L, limit) { opened = true; ByteArrayInputStream(ByteArray(0)) }
        }
        assertFalse(opened)
        assertEquals("huge.zip is larger than the 750 KiB limit for attached files", error.message)
    }

    @Test
    fun a_file_whose_size_is_not_told_is_refused_as_it_is_seen_to_be_too_large() {
        var served = 0
        val endless = object : InputStream() {
            override fun read(): Int = 1.also { served++ }
            override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                served += length
                return length
            }
        }
        assertThrows(PickedFileTooLarge::class.java) { readPickedFile("stream", null, limit) { endless } }
        // Nothing past the limit and one buffer is read into memory.
        assertTrue(served <= limit + 16 * 1024)
    }

    @Test
    fun a_file_that_cannot_be_opened_is_an_error_not_an_empty_file() {
        assertThrows(IOException::class.java) { readPickedFile("gone.txt", 1, limit) { null } }
    }

    @Test
    fun the_limit_is_told_in_whole_kibibytes() {
        assertEquals("a.pdf is larger than the 750 KiB limit for attached files", fileTooLarge("a.pdf", limit))
    }
}
