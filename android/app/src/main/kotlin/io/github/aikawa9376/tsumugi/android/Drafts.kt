package io.github.aikawa9376.tsumugi.android

data class SessionKey(val machine: String, val session: String)

data class PromptTarget(val session: SessionKey, val generation: String, val wait: ULong? = null)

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
        return !draft.sending && draft.text.isNotBlank() &&
            delivery !is Delivery.Unknown && delivery !is Delivery.Held &&
            (target.wait == null || delivery != Delivery.Sent)
    }

    private fun change(session: SessionKey, update: (Draft) -> Draft) =
        Drafts(bySession + (session to update(get(session))))
}
