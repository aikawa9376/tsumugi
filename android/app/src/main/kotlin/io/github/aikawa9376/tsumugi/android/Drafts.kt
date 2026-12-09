package io.github.aikawa9376.tsumugi.android

data class SessionKey(val machine: String, val session: String)

data class PromptTarget(val session: SessionKey, val generation: String, val wait: ULong? = null)

class DraftImage(val mime: String, val bytes: ByteArray)

/** The pictures written into a message or an issue, the one being prepared, and why one was left out. */
data class Attachments(
    val images: List<DraftImage> = emptyList(),
    val preparing: Boolean = false,
    val problem: String? = null,
) {
    fun canAttach(locked: Boolean): Boolean = !locked && !preparing && images.size < MaxPromptImages

    fun prepare() = copy(preparing = true, problem = null)

    /** `image` taken in, unless what it is attached to is already on its way, is full or holds it. */
    fun attach(image: DraftImage, locked: Boolean): Attachments = when {
        locked || images.size >= MaxPromptImages -> copy(preparing = false)
        images.any { kept -> kept.mime == image.mime && kept.bytes.contentEquals(image.bytes) } ->
            copy(preparing = false, problem = "This image is already attached")
        else -> copy(images = images + image, preparing = false, problem = null)
    }

    fun failed(message: String) = copy(preparing = false, problem = message)

    fun remove(image: DraftImage, locked: Boolean): Attachments =
        if (locked) this else copy(images = images - image, problem = null)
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
) {
    val canAllowAnotherSend: Boolean
        get() = deliveryTarget?.wait == null && delivery is Delivery.Unknown

    val attachments: Attachments
        get() = Attachments(images, preparingImage, imageProblem)

    fun with(attachments: Attachments) = copy(
        images = attachments.images,
        preparingImage = attachments.preparing,
        imageProblem = attachments.problem,
    )
}

/** Drafts and in-flight sends endure changes in selection, connection, and wait. */
class Drafts(private val bySession: Map<SessionKey, Draft> = emptyMap()) {
    operator fun get(session: SessionKey): Draft = bySession[session] ?: Draft()

    fun note(target: PromptTarget): Delivery? = get(target.session).let { draft ->
        draft.delivery.takeIf { draft.deliveryTarget == target || draft.canAllowAnotherSend }
    }

    fun edit(session: SessionKey, text: String) = change(session) {
        if (it.sending) it else it.copy(text = text)
    }

    fun insertPicked(session: SessionKey, text: String): Drafts {
        val draft = get(session)
        return if (draft.sending || draft.text.isNotEmpty()) this else edit(session, text)
    }

    /** The words of a draft with nothing in it yet, given by the app; a draft the user has written in is left alone. */
    fun prefilled(session: SessionKey, text: String) = change(session) {
        if (it.sending || it.text.isNotBlank()) it else it.copy(text = text)
    }

    fun canAttach(session: SessionKey): Boolean = get(session).let { it.attachments.canAttach(it.sending) }

    fun preparingImage(session: SessionKey) = change(session) { it.with(it.attachments.prepare()) }

    fun attach(session: SessionKey, image: DraftImage) = change(session) {
        it.with(it.attachments.attach(image, locked = it.sending))
    }

    fun imageFailed(session: SessionKey, message: String) = change(session) {
        it.with(it.attachments.failed(message))
    }

    fun removeImage(session: SessionKey, image: DraftImage) = change(session) {
        it.with(it.attachments.remove(image, locked = it.sending))
    }

    fun sending(target: PromptTarget) = change(target.session) {
        it.copy(sending = true, delivery = null, deliveryTarget = target)
    }

    fun settled(target: PromptTarget, delivery: Delivery) = change(target.session) {
        if (delivery == Delivery.Sent) {
            Draft(delivery = delivery, deliveryTarget = target)
        } else {
            it.copy(sending = false, delivery = delivery)
        }
    }

    fun allowAnotherSend(session: SessionKey) = change(session) {
        if (it.canAllowAnotherSend) it.copy(delivery = null) else it
    }

    fun canSend(target: PromptTarget): Boolean {
        val draft = get(target.session)
        val delivery = note(target)
        return !draft.sending && !draft.preparingImage && (draft.text.isNotBlank() || draft.images.isNotEmpty()) &&
            delivery !is Delivery.Unknown && delivery !is Delivery.Held &&
            (target.wait == null || delivery != Delivery.Sent)
    }

    private fun change(session: SessionKey, update: (Draft) -> Draft) =
        Drafts(bySession + (session to update(get(session))))
}

private const val MaxPromptImages = 4
