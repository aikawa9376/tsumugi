package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.QueuePanelWords

private const val QueuedLineChars = 60

/** What was typed while the agent worked, in the one line the queue lists it by. */
internal fun queuedLine(text: String): String {
    val line = text.trim().replace(Regex("\\s+"), " ")
    return when {
        line.isEmpty() -> "…"
        line.length > QueuedLineChars -> line.take(QueuedLineChars - 1) + "…"
        else -> line
    }
}

/** A message's words without the `[Image #N]` chips its pictures are drawn in place of. */
internal fun withoutPictureChips(text: String, hasPictures: Boolean): String =
    if (!hasPictures) text else text.replace(Regex("\\[Image #\\d+]"), " ").lines().joinToString("\n") { it.trim() }.trim()

data class QueueSend(val sending: Boolean = false, val note: String? = null)

/** Where sending each session's queued messages now stands. */
class QueueSends(private val bySession: Map<SessionKey, QueueSend> = emptyMap()) {
    operator fun get(session: SessionKey): QueueSend = bySession[session] ?: QueueSend()

    fun canSend(session: SessionKey, queued: List<String>, live: Boolean): Boolean =
        live && queued.isNotEmpty() && !get(session).sending

    fun sending(session: SessionKey) = QueueSends(bySession + (session to QueueSend(sending = true)))

    val isEmpty get() = bySession.isEmpty()

    fun settled(session: SessionKey, note: String?) =
        QueueSends(if (note == null) bySession - session else bySession + (session to QueueSend(note = note)))

    fun prune(sessions: Set<SessionKey>, emptySelected: SessionKey?, workChanged: Boolean): QueueSends {
        val kept = bySession.filter { (key, send) ->
            send.sending || (!workChanged && key in sessions && key != emptySelected)
        }
        return if (kept.size == bySession.size) this else QueueSends(kept)
    }
}

internal val LocalStartSideChat = compositionLocalOf<(SessionKey, ULong?, (Result<String>) -> Unit) -> Unit> { { _, _, _ -> } }
internal val LocalSendQueuedNow = compositionLocalOf<(SessionKey) -> Unit> { {} }

/**
 * What the user typed while the agent worked and it has not taken in yet, a line each. When it takes
 * them in, and whether they can be sent now, the core says as [words]. Sending now sends all of them:
 * no agent has a key for one alone.
 */
@Composable
internal fun QueuePanel(
    queued: List<String>,
    queuedIds: List<ULong?>,
    words: QueuePanelWords,
    send: QueueSend,
    canSend: Boolean,
    onSendNow: () -> Unit,
    onSideChat: (ULong) -> Unit,
) {
    if (queued.isEmpty()) return
    var open by rememberSaveable { mutableStateOf(false) }
    Surface(Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surfaceVariant) {
        Column(
            Modifier.padding(horizontal = TsumugiSpacing.xl, vertical = TsumugiSpacing.sm),
            verticalArrangement = Arrangement.spacedBy(TsumugiSpacing.sm),
        ) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { open = !open },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                WorkspaceIcon(
                    if (open) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right,
                    Modifier.size(18.dp),
                    description = if (open) "Hide the queue" else "Show the queue",
                )
                Text(
                    "Queued · ${queued.size}",
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.weight(1f),
                )
                if (words.sendNow) {
                    TextButton(onClick = onSendNow, enabled = canSend) {
                        Text(if (send.sending) "Sending…" else "Send now")
                    }
                }
            }
            if (open) {
                queued.forEachIndexed { index, message ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            queuedLine(message),
                            style = MaterialTheme.typography.bodySmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f).padding(start = IconIndent),
                        )
                        queuedIds.getOrNull(index)?.let { id ->
                            TextButton(onClick = { onSideChat(id) }, enabled = canSend) { Text("Side chat") }
                        }
                    }
                }
                Text(
                    words.note,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = IconIndent),
                )
            }
            send.note?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}
