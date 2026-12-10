package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

/** How a session stands, as far as the colour of its badge tells. */
internal enum class StatusTone { Working, Attention, Done, Idle, Error }

internal data class SessionStatusInfo(val label: String, val tone: StatusTone)

/** What a session waits on, as the host words it, put as the badge says it. */
private fun waitingFor(asks: String): String = when (asks) {
    "permission prompt" -> "Waiting for permission"
    "waiting for input" -> "Waiting for input"
    else -> "Waiting for ${asks.removePrefix("waiting for ")}"
}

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
            "working", "background" -> SessionStatusInfo("Working", StatusTone.Working)
            "starting" -> SessionStatusInfo("Starting", StatusTone.Working)
            // Waiting for other sessions, not for the user: no tone calls it out.
            "awaiting" -> when (lead) {
                null -> SessionStatusInfo("Waiting for workers", StatusTone.Idle)
                else -> SessionStatusInfo("Waiting on $lead", StatusTone.Idle)
            }
            // A turn that ended with a report waits for no one.
            "done" -> when (lead) {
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
    val color = LocalStatusColors.current.of(status.tone).content
    androidx.compose.foundation.layout.Box(
        androidx.compose.ui.Modifier.size(6.dp)
            .background(color, androidx.compose.foundation.shape.CircleShape),
    )
    androidx.compose.material3.Text(
        status.label,
        color = color,
        style = androidx.compose.material3.MaterialTheme.typography.labelMedium,
        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
        maxLines = 1, softWrap = false,
    )
}

/** The session's status as a compact badge, to stand beside its name. */
@Composable
internal fun SessionStatusBadge(session: SessionEntry) {
    val status = sessionStatus(session)
    val palette = LocalStatusColors.current.of(status.tone)
    StatusBadge(status.label, palette.container, palette.content)
}
