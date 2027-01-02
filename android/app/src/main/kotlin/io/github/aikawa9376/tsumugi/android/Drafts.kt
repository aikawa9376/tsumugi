package io.github.aikawa9376.tsumugi.android

data class SessionKey(val machine: String, val session: String)

data class PromptTarget(val session: SessionKey, val generation: String, val wait: ULong? = null)

/** Something written into a message or an issue that can be taken out again. */
sealed interface DraftAttachment

class DraftImage internal constructor(
    val mime: String,
    val bytes: ByteArray,
    internal val annotations: ImageAnnotations?,
) : DraftAttachment {
    constructor(mime: String, bytes: ByteArray) : this(mime, bytes, null)

    private fun hasBytes(mime: String, bytes: ByteArray): Boolean =
        (this.mime == mime && this.bytes.contentEquals(bytes)) ||
            (annotations?.let { it.originalMime == mime && it.originalBytes.contentEquals(bytes) } == true)

    internal fun duplicates(other: DraftImage): Boolean =
        hasBytes(other.mime, other.bytes) ||
            (other.annotations?.let { hasBytes(it.originalMime, it.originalBytes) } == true)
}

/** A file of any other kind: it is uploaded when the message is sent or the issue saved. */
class DraftFile(val name: String, val bytes: ByteArray) : DraftAttachment

/** The pictures and files written into a message or an issue, the one being prepared, and why one was left out. */
data class Attachments(
    val images: List<DraftImage> = emptyList(),
    val preparing: Boolean = false,
    val problem: String? = null,
    val files: List<DraftFile> = emptyList(),
    /** Whether what is being prepared is a video. */
    val preparingVideo: Boolean = false,
) {
    /** What is said while something is being prepared; null while nothing is. */
    val preparingNote: String?
        get() = when {
            !preparing -> null
            preparingVideo -> "Extracting frames from video…"
            else -> "Preparing attachment…"
        }

    fun canAttach(locked: Boolean): Boolean = !locked && !preparing && images.size < MaxPromptImages

    /** Whether the file chooser may open: a picked image or a picked file has room. */
    fun canChoose(locked: Boolean): Boolean =
        !locked && !preparing && (images.size < MaxPromptImages || files.size < MaxPromptFiles)

    fun prepare(video: Boolean = false) = copy(preparing = true, preparingVideo = video, problem = null)

    /** `image` taken in, unless what it is attached to is already on its way, is full or holds it. */
    fun attach(image: DraftImage, locked: Boolean): Attachments = when {
        locked -> copy(preparing = false, preparingVideo = false)
        images.size >= MaxPromptImages -> copy(preparing = false, preparingVideo = false, problem = TooManyImages)
        images.any { it.duplicates(image) } ->
            copy(preparing = false, preparingVideo = false, problem = "This image is already attached")
        else -> copy(images = images + image, preparing = false, preparingVideo = false, problem = null)
    }

    /** `picked` taken in together, one after the other; what is said is the first reason one was left out. */
    fun attachAll(picked: List<DraftImage>, problem: String?, locked: Boolean): Attachments {
        var left = problem
        var taken = this
        for (image in picked) {
            taken = taken.attach(image, locked)
            left = left ?: taken.problem
        }
        return taken.copy(preparing = false, preparingVideo = false, problem = left.takeUnless { locked })
    }

    fun replace(old: DraftImage, new: DraftImage, locked: Boolean): Attachments = when {
        locked || old === new || images.none { it === old } -> this
        images.any { it !== old && it.duplicates(new) } -> copy(problem = "This image is already attached")
        else -> copy(images = images.map { if (it === old) new else it }, problem = null)
    }

    /** `file` taken in, under the same conditions as an image. */
    fun attachFile(file: DraftFile, locked: Boolean): Attachments = when {
        locked -> copy(preparing = false, preparingVideo = false)
        files.size >= MaxPromptFiles -> copy(preparing = false, preparingVideo = false, problem = "Up to $MaxPromptFiles files can be attached")
        files.any { kept -> kept.name == file.name && kept.bytes.contentEquals(file.bytes) } ->
            copy(preparing = false, preparingVideo = false, problem = "${file.name} is already attached")
        else -> copy(files = files + file, preparing = false, preparingVideo = false, problem = null)
    }

    fun failed(message: String) = copy(preparing = false, preparingVideo = false, problem = message)

    fun remove(attachment: DraftAttachment, locked: Boolean): Attachments = when {
        locked -> this
        else -> when (attachment) {
            is DraftImage -> copy(images = images - attachment, problem = null)
            is DraftFile -> copy(files = files - attachment, problem = null)
        }
    }
}

sealed interface Delivery {
    data object Sent : Delivery
    data class NotSent(val why: String) : Delivery
    data class Refused(val why: String) : Delivery
    data class Unknown(val why: String) : Delivery
    data class Held(val why: String) : Delivery
}

data class Draft(
    val text: String = "",
    val sending: Boolean = false,
    val delivery: Delivery? = null,
    val deliveryTarget: PromptTarget? = null,
    val images: List<DraftImage> = emptyList(),
    val preparingImage: Boolean = false,
    val imageProblem: String? = null,
    val files: List<DraftFile> = emptyList(),
    /** Text added by a shortcut while a previous message is on its way. */
    val followingText: String = "",
    /** Incremented only when the app replaces or clears [text], never for user typing. */
    val externalRevision: Long = 0L,
    val preparingVideo: Boolean = false,
) {
    val canAllowAnotherSend: Boolean
        get() = deliveryTarget?.wait == null && delivery is Delivery.Unknown

    val attachments: Attachments
        get() = Attachments(images, preparingImage, imageProblem, files, preparingVideo)

    fun with(attachments: Attachments) = copy(
        images = attachments.images,
        files = attachments.files,
        preparingImage = attachments.preparing,
        imageProblem = attachments.problem,
        preparingVideo = attachments.preparingVideo,
    )
}

/** Drafts and in-flight sends endure changes in selection, connection, and wait. */
class Drafts(private val bySession: Map<SessionKey, Draft> = emptyMap()) {
    operator fun get(session: SessionKey): Draft = bySession[session] ?: Draft()

    internal val entries: Map<SessionKey, Draft>
        get() = bySession

    /** The drafts without those of `machine`, which was forgotten. */
    internal fun without(machine: String) = Drafts(bySession.filterKeys { it.machine != machine })

    fun note(target: PromptTarget): Delivery? = get(target.session).let { draft ->
        draft.delivery.takeIf { draft.deliveryTarget == target || draft.canAllowAnotherSend }
    }

    fun edit(session: SessionKey, text: String) = change(session) {
        if (it.sending) it else it.copy(text = text)
    }

    fun insertPicked(session: SessionKey, text: String): Drafts {
        val draft = get(session)
        return if (draft.sending || draft.text.isNotEmpty()) this
        else change(session) { it.copy(text = text, externalRevision = it.externalRevision + 1) }
    }

    /** The words of a draft with nothing in it yet, given by the app; a draft the user has written in is left alone. */
    fun prefilled(session: SessionKey, text: String) = change(session) {
        if (it.sending || it.text.isNotBlank()) it
        else it.copy(text = text, externalRevision = it.externalRevision + 1)
    }

    /** A request for several issues: it fills a draft with no words, and goes below words and attachments already there. */
    fun requested(session: SessionKey, text: String) =
        if (get(session).let { it.sending || it.text.isNotBlank() }) append(session, text) else prefilled(session, text)

    internal fun append(session: SessionKey, text: String) = change(session) {
        if (it.sending) it.copy(followingText = joined(it.followingText, text))
        else it.copy(text = joined(it.text, text), externalRevision = it.externalRevision + 1)
    }

    fun canAttach(session: SessionKey): Boolean = get(session).let { it.attachments.canAttach(it.sending) }

    fun canChoose(session: SessionKey): Boolean = get(session).let { it.attachments.canChoose(it.sending) }

    fun preparingImage(session: SessionKey, video: Boolean = false) =
        change(session) { it.with(it.attachments.prepare(video)) }

    fun attach(session: SessionKey, image: DraftImage) = change(session) {
        it.with(it.attachments.attach(image, locked = it.sending))
    }

    fun attachAll(session: SessionKey, images: List<DraftImage>, problem: String?) = change(session) {
        it.with(it.attachments.attachAll(images, problem, locked = it.sending))
    }

    fun attachFile(session: SessionKey, file: DraftFile) = change(session) {
        it.with(it.attachments.attachFile(file, locked = it.sending))
    }

    fun replaceImage(session: SessionKey, old: DraftImage, new: DraftImage) = change(session) {
        it.with(it.attachments.replace(old, new, locked = it.sending))
    }

    fun imageFailed(session: SessionKey, message: String) = change(session) {
        it.with(it.attachments.failed(message))
    }

    fun removeImage(session: SessionKey, image: DraftImage) = remove(session, image)

    fun remove(session: SessionKey, attachment: DraftAttachment) = change(session) {
        it.with(it.attachments.remove(attachment, locked = it.sending))
    }

    fun sending(target: PromptTarget) = change(target.session) {
        it.copy(sending = true, delivery = null, deliveryTarget = target)
    }

    fun settled(target: PromptTarget, delivery: Delivery) = change(target.session) {
        if (delivery == Delivery.Sent) {
            Draft(
                text = it.followingText,
                delivery = delivery,
                deliveryTarget = target,
                externalRevision = it.externalRevision + 1,
            )
        } else {
            val text = if (it.followingText.isEmpty()) it.text else joined(it.text, it.followingText)
            val externalRevision = if (it.followingText.isEmpty()) it.externalRevision else it.externalRevision + 1
            it.copy(
                text = text,
                sending = false,
                delivery = delivery,
                followingText = "",
                externalRevision = externalRevision,
            )
        }
    }

    fun allowAnotherSend(session: SessionKey) = change(session) {
        if (it.canAllowAnotherSend) it.copy(delivery = null) else it
    }

    fun canSend(target: PromptTarget, text: String = get(target.session).text): Boolean {
        val draft = get(target.session)
        val delivery = note(target)
        return !draft.sending && !draft.preparingImage && (text.isNotBlank() || draft.images.isNotEmpty() || draft.files.isNotEmpty()) &&
            delivery !is Delivery.Unknown && delivery !is Delivery.Held &&
            (target.wait == null || delivery != Delivery.Sent)
    }

    internal fun withText(session: SessionKey, text: String) =
        change(session) { it.copy(text = text) }

    internal fun metadata(session: SessionKey, draft: Draft): Drafts {
        val next = draft.copy(text = "", externalRevision = 0)
        return if (get(session) == next) this else change(session) { next }
    }

    private fun change(session: SessionKey, update: (Draft) -> Draft) =
        Drafts(bySession + (session to update(get(session))))
}

private fun joined(before: String, after: String): String = if (before.isEmpty()) after else "$before\n\n$after"

internal const val MaxPromptImages = 4
internal const val TooManyImages = "Up to $MaxPromptImages images can be attached"
private const val MaxPromptFiles = 4
