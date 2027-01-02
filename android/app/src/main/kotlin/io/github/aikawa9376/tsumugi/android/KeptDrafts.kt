package io.github.aikawa9376.tsumugi.android

import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.WeakHashMap

/** The live words of a message draft and where its cursor or selection was. */
internal data class KeptWords(val text: String, val selectionStart: Int, val selectionEnd: Int)

internal data class KeptMessage(val draft: Draft, val selectionStart: Int, val selectionEnd: Int)

/** The message and issue drafts worth keeping when the process ends; nothing else of the screen. */
internal data class KeptDrafts(
    val messages: Map<SessionKey, KeptMessage> = emptyMap(),
    val issues: Map<String, IssueDraft> = emptyMap(),
) {
    /** The drafts as a new process takes them up: nothing on its way any more, and nothing being prepared. */
    fun restored(): KeptDrafts = KeptDrafts(
        messages.mapValues { (key, kept) ->
            val draft = kept.draft.let { draft ->
                val target = draft.deliveryTarget
                if (!draft.sending) draft
                else if (target == null) draft.copy(sending = false, delivery = Delivery.Unknown(Interrupted))
                else Drafts(mapOf(key to draft)).settled(target, Delivery.Unknown(Interrupted))[key]
            }.copy(preparingImage = false, preparingVideo = false, imageProblem = null)
            val length = draft.text.length
            KeptMessage(draft, kept.selectionStart.coerceIn(0, length), kept.selectionEnd.coerceIn(0, length))
        },
        issues.mapValues { (_, issue) ->
            val attachments = issue.attachments.copy(preparing = false, preparingVideo = false, problem = null)
            if (issue.sending) issue.copy(sending = false, note = IssueNote.Unknown(Interrupted), attachments = attachments)
            else issue.copy(attachments = attachments)
        },
    )

    /** The message drafts as [Screen] holds them: the words live in [DraftFields]. */
    fun drafts(): Drafts = Drafts(messages.mapValues { it.value.draft.copy(text = "", externalRevision = 0) })

    fun words(): Map<SessionKey, KeptWords> =
        messages.mapValues { (_, kept) -> KeptWords(kept.draft.text, kept.selectionStart, kept.selectionEnd) }

    fun issueDrafts(): IssueDrafts = IssueDrafts(issues)
}

private const val Interrupted = "The app was closed while this was being sent"

internal fun keptDrafts(screen: Screen, words: Map<SessionKey, KeptWords>): KeptDrafts {
    val messages = (screen.drafts.entries.keys + words.keys).mapNotNull { key ->
        val typed = words[key]
        val draft = screen.drafts[key].copy(text = typed?.text ?: "")
        val worth = draft.text.isNotEmpty() || draft.images.isNotEmpty() || draft.files.isNotEmpty() ||
            draft.followingText.isNotEmpty() || draft.sending || (draft.delivery != null && draft.delivery != Delivery.Sent)
        if (!worth) null
        else key to KeptMessage(draft, typed?.selectionStart ?: draft.text.length, typed?.selectionEnd ?: draft.text.length)
    }.toMap()
    // An issue just opened is kept too: the camera may be the first thing used on it.
    return KeptDrafts(messages, screen.issueDrafts.entries)
}

/**
 * Drafts kept in an app-private directory: an index of the words, and each attachment in a file named by
 * its contents. Writing removes every file no draft holds, so sent and discarded attachments do not stay.
 * The index is replaced whole, so a process ended while writing leaves the previous one.
 */
internal class DraftStore(private val dir: File) {
    /** Attachments already written, by the identity of their bytes, so that typing does not hash pictures again. */
    private val written = WeakHashMap<ByteArray, String>()

    fun read(): KeptDrafts = try {
        DataInputStream(dir.resolve(Index).inputStream().buffered()).use { it.drafts() }
    } catch (_: IOException) {
        KeptDrafts()
    }

    fun write(kept: KeptDrafts) {
        dir.mkdirs()
        val held = mutableSetOf<String>()
        val keep = { bytes: ByteArray ->
            val name = written[bytes] ?: blobName(bytes)
            val file = dir.resolve(name)
            if (!file.exists()) {
                val partial = dir.resolve("$name.partial")
                partial.writeBytes(bytes)
                if (!partial.renameTo(file)) throw IOException("Could not keep an attachment")
            }
            written[bytes] = name
            held += name
            name
        }
        val partial = dir.resolve("$Index.partial")
        DataOutputStream(partial.outputStream().buffered()).use { it.drafts(kept, keep) }
        if (!partial.renameTo(dir.resolve(Index))) throw IOException("Could not keep the drafts")
        dir.listFiles().orEmpty().filter { it.name != Index && it.name !in held }.forEach { it.delete() }
    }

    private fun DataOutputStream.drafts(kept: KeptDrafts, blob: (ByteArray) -> String) {
        writeInt(Version)
        writeInt(kept.messages.size)
        kept.messages.forEach { (key, message) ->
            val draft = message.draft
            string(key.machine)
            string(key.session)
            string(draft.text)
            writeInt(message.selectionStart)
            writeInt(message.selectionEnd)
            string(draft.followingText)
            writeBoolean(draft.sending)
            note(draft.delivery?.let { delivery ->
                when (delivery) {
                    Delivery.Sent -> 1 to ""
                    is Delivery.NotSent -> 2 to delivery.why
                    is Delivery.Refused -> 3 to delivery.why
                    is Delivery.Unknown -> 4 to delivery.why
                    is Delivery.Held -> 5 to delivery.why
                }
            })
            val target = draft.deliveryTarget
            writeBoolean(target != null)
            if (target != null) {
                string(target.generation)
                writeBoolean(target.wait != null)
                target.wait?.let { writeLong(it.toLong()) }
            }
            attachments(draft.images, draft.files, blob)
        }
        writeInt(kept.issues.size)
        kept.issues.forEach { (key, issue) ->
            string(key)
            string(issue.id)
            string(issue.title)
            string(issue.body)
            writeBoolean(issue.touched)
            writeBoolean(issue.sending)
            note(issue.note?.let { note ->
                when (note) {
                    is IssueNote.NotSaved -> 2 to note.why
                    is IssueNote.Refused -> 3 to note.why
                    is IssueNote.Unknown -> 4 to note.why
                }
            })
            attachments(issue.attachments.images, issue.attachments.files, blob)
        }
    }

    private fun DataInputStream.drafts(): KeptDrafts {
        if (readInt() != Version) return KeptDrafts()
        val messages = List(count()) {
            val key = SessionKey(string(), string())
            val text = string()
            val selectionStart = readInt()
            val selectionEnd = readInt()
            val following = string()
            val sending = readBoolean()
            val delivery = note()?.let { (kind, why) ->
                when (kind) {
                    1 -> Delivery.Sent
                    2 -> Delivery.NotSent(why)
                    3 -> Delivery.Refused(why)
                    4 -> Delivery.Unknown(why)
                    5 -> Delivery.Held(why)
                    else -> throw IOException("Unknown delivery")
                }
            }
            val target = if (readBoolean()) PromptTarget(key, string(), if (readBoolean()) readLong().toULong() else null) else null
            val (images, files) = attachments()
            key to KeptMessage(
                Draft(
                    text = text, sending = sending, delivery = delivery, deliveryTarget = target,
                    images = images, files = files, followingText = following,
                ),
                selectionStart, selectionEnd,
            )
        }.toMap()
        val issues = List(count()) {
            val key = string()
            val id = string()
            val title = string()
            val body = string()
            val touched = readBoolean()
            val sending = readBoolean()
            val note = note()?.let { (kind, why) ->
                when (kind) {
                    2 -> IssueNote.NotSaved(why)
                    3 -> IssueNote.Refused(why)
                    4 -> IssueNote.Unknown(why)
                    else -> throw IOException("Unknown issue note")
                }
            }
            val (images, files) = attachments()
            key to IssueDraft(id, title, body, Attachments(images = images, files = files), sending, note, touched)
        }.toMap()
        return KeptDrafts(messages, issues)
    }

    private fun DataOutputStream.attachments(images: List<DraftImage>, files: List<DraftFile>, blob: (ByteArray) -> String) {
        writeInt(images.size)
        images.forEach {
            string(it.mime)
            string(blob(it.bytes))
        }
        writeInt(files.size)
        files.forEach {
            string(it.name)
            string(blob(it.bytes))
        }
    }

    /** What the index names; an attachment whose file is gone is left out rather than losing the draft. */
    private fun DataInputStream.attachments(): Pair<List<DraftImage>, List<DraftFile>> {
        // Annotations are not kept: the flattened image comes back without its editable marks.
        val images = List(count()) { string() to string() }.mapNotNull { (mime, name) ->
            blob(name)?.let { DraftImage(mime, it) }
        }
        val files = List(count()) { string() to string() }.mapNotNull { (name, stored) ->
            blob(stored)?.let { DraftFile(name, it) }
        }
        return images to files
    }

    private fun blob(name: String): ByteArray? {
        val file = dir.resolve(name)
        if (file.parentFile != dir || !file.isFile) return null
        return file.readBytes().also { written[it] = name }
    }

    private fun DataOutputStream.note(note: Pair<Int, String>?) {
        writeByte(note?.first ?: 0)
        if (note != null) string(note.second)
    }

    private fun DataInputStream.note(): Pair<Int, String>? {
        val kind = readByte().toInt()
        return if (kind == 0) null else kind to string()
    }

    private fun DataOutputStream.string(value: String) {
        val bytes = value.toByteArray(Charsets.UTF_8)
        writeInt(bytes.size)
        write(bytes)
    }

    private fun DataInputStream.string(): String {
        val size = readInt()
        if (size < 0 || size > MaxString) throw IOException("Damaged drafts")
        return ByteArray(size).also { readFully(it) }.toString(Charsets.UTF_8)
    }

    private fun DataInputStream.count(): Int = readInt().also { if (it < 0 || it > MaxCount) throw IOException("Damaged drafts") }

    companion object {
        const val Index = "drafts"
        private const val Version = 1
        private const val MaxString = 16 * 1024 * 1024
        private const val MaxCount = 100_000
    }
}

private fun blobName(bytes: ByteArray): String =
    MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
