package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.Composable
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

/** How a session stands, as far as the colour of its badge tells. */
internal enum class StatusTone { Working, Attention, Done, Idle, Error, Dropped }

/** The one place a tone the core sends becomes the app's colour; nothing else in the app derives a tone. */
internal fun MobileStatusTone.toStatusTone(): StatusTone = when (this) {
    MobileStatusTone.WORKING -> StatusTone.Working
    MobileStatusTone.ATTENTION -> StatusTone.Attention
    MobileStatusTone.DONE -> StatusTone.Done
    MobileStatusTone.IDLE -> StatusTone.Idle
    MobileStatusTone.ERROR -> StatusTone.Error
    MobileStatusTone.DROPPED -> StatusTone.Dropped
}

internal data class SessionStatusInfo(val label: String, val tone: StatusTone)

/** What a session waits on, as the host words it, put as the badge says it. */
private fun waitingFor(asks: String): String = when (asks) {
    "permission prompt" -> "Waiting for permission"
    "waiting for input" -> "Waiting for input"
    else -> "Waiting for ${asks.removePrefix("waiting for ")}"
}

/** Its turn ended, so what it said stands, and only work it started goes on. */
internal val SessionEntry.inBackground
    get() = state == "background" && sessionStatus(this).tone == StatusTone.Working

/** A turn goes on: what it said last may not be its answer yet. */
internal val SessionEntry.inTurn
    get() = sessionStatus(this).tone == StatusTone.Working && !inBackground

internal fun sessionStatus(session: SessionEntry): SessionStatusInfo {
    // Only what the user must answer or reply to is called out; a session that waits on other
    // sessions or reported is idle.
    val attention = StatusTone.Attention
    // A worker answers to the session that opened it, not to the user. A task's leader is no worker:
    // it was requested, and its turn that ends waits for the user when the host judges a reply due.
    val requester = session.requestedBy
    val lead = session.parent.takeIf { requester == null }
        ?.let { session.parentName.orEmpty().ifEmpty { "its opener" } }
    return when (val prompt = session.prompt) {
        is Prompt.AtWindow -> SessionStatusInfo(waitingFor(prompt.asks), attention)
        is Prompt.Question -> SessionStatusInfo("Choice needed", attention)
        is Prompt.Permission -> SessionStatusInfo(waitingFor("permission prompt"), attention)
        is Prompt.Reply -> when (lead) {
            null -> SessionStatusInfo("Waiting for your reply", attention)
            else -> SessionStatusInfo("Reporting to $lead", StatusTone.Idle)
        }
        else -> when (session.state) {
            "working" -> SessionStatusInfo("Working", StatusTone.Working)
            // Its turn ended, and work it started, such as a build, goes on behind it.
            "background" -> SessionStatusInfo("In background", StatusTone.Working)
            "starting" -> SessionStatusInfo("Starting", StatusTone.Working)
            // Waiting for other sessions, not for the user: no tone calls it out.
            "awaiting" -> when (lead) {
                null -> SessionStatusInfo("Waiting for workers", StatusTone.Idle)
                else -> SessionStatusInfo("Waiting on $lead", StatusTone.Idle)
            }
            // A turn that ended with a report waits for no one.
            // A bot's Home Chat has then done what it was woken for.
            "done" -> when (lead.takeIf { session.homeChat == null }) {
                null -> SessionStatusInfo(requester?.let { "Requested by $it" } ?: "Idle", StatusTone.Idle)
                else -> SessionStatusInfo("Reporting to $lead", StatusTone.Idle)
            }
            "failed" -> SessionStatusInfo("Failed", StatusTone.Error)
            "exited" -> SessionStatusInfo("Exited", StatusTone.Error)
            "idle" -> SessionStatusInfo("Idle", StatusTone.Idle)
            else -> SessionStatusInfo(
                session.state.replaceFirstChar(Char::uppercaseChar).ifEmpty { "Unknown" },
                StatusTone.Idle,
            )
        }
    }
}

/** The session's status as a dot and words in its colour, for a line of other words. */
@Composable
internal fun SessionStatusWords(session: SessionEntry) {
    val status = sessionStatus(session)
    StatusWords(status.label, status.tone)
}

/** The session's status as a compact badge, to stand beside its name. */
@Composable
internal fun SessionStatusBadge(session: SessionEntry) {
    val status = sessionStatus(session)
    StatusBadge(status.label, status.tone)
}
