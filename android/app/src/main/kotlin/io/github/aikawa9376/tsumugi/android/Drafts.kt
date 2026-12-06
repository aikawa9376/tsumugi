package io.github.aikawa9376.tsumugi.android

data class SessionKey(val machine: String, val session: String)

data class PromptTarget(val session: SessionKey, val generation: String, val wait: ULong? = null)

class DraftImage(val mime: String, val bytes: ByteArray)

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

    /** The words of a draft with nothing in it yet, given by the app; a draft the user has written in is left alone. */
    fun prefilled(session: SessionKey, text: String) = change(session) {
        if (it.sending || it.text.isNotBlank()) it else it.copy(text = text)
    }

    fun canAttach(session: SessionKey): Boolean = get(session).let {
        !it.sending && !it.preparingImage && it.images.size < MaxPromptImages
    }

    fun preparingImage(session: SessionKey) = change(session) {
        it.copy(preparingImage = true, imageProblem = null)
    }

    fun attach(session: SessionKey, image: DraftImage) = change(session) {
        when {
            // The prompt is already on its way without it.
            it.sending -> it.copy(preparingImage = false)
            it.images.size >= MaxPromptImages -> it.copy(preparingImage = false)
            it.images.any { kept -> kept.mime == image.mime && kept.bytes.contentEquals(image.bytes) } ->
                it.copy(preparingImage = false, imageProblem = "This image is already attached")
            else -> it.copy(images = it.images + image, preparingImage = false, imageProblem = null)
        }
    }

    fun imageFailed(session: SessionKey, message: String) = change(session) {
        it.copy(preparingImage = false, imageProblem = message)
    }

    fun removeImage(session: SessionKey, image: DraftImage) = change(session) {
        if (it.sending) it else it.copy(images = it.images - image, imageProblem = null)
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
