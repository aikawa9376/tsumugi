package io.github.aikawa9376.tsumugi.android

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream

/** The kinds of picture the image pipeline prepares; a document of any of them is attached as an image. */
private val PromptImageMimes = setOf("image/png", "image/jpeg", "image/gif", "image/webp")

internal fun isPromptImageMime(mime: String?): Boolean =
    mime != null && mime.substringBefore(';').trim().lowercase() in PromptImageMimes

private val VideoExtensions = setOf("mp4", "mov", "webm", "mkv", "3gp", "m4v")

/** Whether a picked file is a video: by its type, or by its name where the type says nothing. */
internal fun isVideo(mime: String?, name: String?): Boolean {
    val kind = mime?.substringBefore(';')?.trim()?.lowercase()
    if (!kind.isNullOrEmpty() && kind != "application/octet-stream") return kind.startsWith("video/")
    return name?.substringAfterLast('.', "")?.lowercase() in VideoExtensions
}

/** A picked file larger than the work machine takes in one upload. */
internal class PickedFileTooLarge(name: String, limit: Int) : IOException(fileTooLarge(name, limit))

internal fun fileTooLarge(name: String, limit: Int): String =
    "$name is larger than the ${limit / 1024} KiB limit for attached files"

/**
 * The file `open` reads, named `name` or else `file`, refused at once when `declaredSize` is known and over
 * `limit`, and otherwise as soon as it is seen to be: nothing past `limit` bytes is read into memory.
 */
internal fun readPickedFile(name: String?, declaredSize: Long?, limit: Int, open: () -> InputStream?): DraftFile {
    val shown = name?.trim().orEmpty().ifEmpty { "file" }
    if (declaredSize != null && declaredSize > limit) throw PickedFileTooLarge(shown, limit)
    val stream = open() ?: throw IOException("Could not open $shown")
    val bytes = stream.use { input ->
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(16 * 1024)
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            if (out.size() + read > limit) throw PickedFileTooLarge(shown, limit)
            out.write(buffer, 0, read)
        }
        out.toByteArray()
    }
    return DraftFile(shown, bytes)
}
