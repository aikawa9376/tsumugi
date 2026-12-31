package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.material3.IconButton
import androidx.compose.ui.semantics.semantics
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
internal val LocalHoldQueued = compositionLocalOf<(SessionKey, ULong) -> (String) -> Unit> { { _, _ -> { _ -> } } }
internal val LocalCancelQueued = compositionLocalOf<(SessionKey, ULong) -> Unit> { { _, _ -> } }

internal class QueueEditor {
    var item by mutableStateOf<ULong?>(null)
    var text by mutableStateOf("")
    /** Where the message was tapped, for the field's first caret. */
    var caret = 0
    var save: ((String) -> Unit)? = null
    var pane: LayoutCoordinates? = null
    var field: LayoutCoordinates? = null

    fun open(item: ULong, message: String, caret: Int) {
        finish()
        text = message
        this.caret = caret
        this.item = item
    }

    fun finish() {
        val commit = save
        save = null
        item = null
        field = null
        commit?.invoke(text)
    }
}

/** Where in [whole] the character [short] of its one-line form stands, whose runs of white space are single spaces. */
internal fun unshortened(whole: String, short: Int): Int {
    var seen = 0
    var gap = false
    whole.forEachIndexed { at, c ->
        if (c.isWhitespace()) {
            gap = seen > 0
            if (gap && seen == short) return at
        } else {
            if (gap) seen++
            gap = false
            if (seen >= short) return at
            seen++
        }
    }
    return whole.trimEnd().length
}

internal fun Modifier.finishQueueOutside(editor: QueueEditor) = onGloballyPositioned { editor.pane = it }
    .pointerInput(editor) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val pane = editor.pane
            val field = editor.field
            if (pane != null && field != null && pane.isAttached && field.isAttached &&
                !pane.localBoundingBoxOf(field).contains(down.position)
            ) editor.finish()
        }
    }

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
    editableIds: List<ULong?>,
    selection: SessionKey,
    editor: QueueEditor,
    words: QueuePanelWords,
    send: QueueSend,
    canSend: Boolean,
    onSendNow: () -> Unit,
    onSideChat: (ULong) -> Unit,
) {
    if (queued.isEmpty()) return
    val hold = LocalHoldQueued.current
    val cancel = LocalCancelQueued.current
    DisposableEffect(editor) { onDispose { editor.finish() } }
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
            LaunchedEffect(open, editableIds) {
                if (!open || editor.item !in editableIds) editor.finish()
            }
            if (open) {
                queued.forEachIndexed { index, message ->
                    val item = editableIds.getOrNull(index)
                    key(item ?: index) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            val row = Modifier.weight(1f).padding(start = IconIndent)
                            if (item != null && editor.item == item) {
                                val focus = remember { FocusRequester() }
                                var focused by remember { mutableStateOf(false) }
                                var value by remember { mutableStateOf(TextFieldValue(editor.text, TextRange(editor.caret))) }
                                BasicTextField(
                                    value = value,
                                    onValueChange = { next ->
                                        value = next
                                        if (next.text != editor.text && editor.item == item) {
                                            if (editor.save == null) editor.save = hold(selection, item)
                                            editor.text = next.text
                                        }
                                    },
                                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                                    textStyle = MaterialTheme.typography.bodySmall.copy(color = MaterialTheme.colorScheme.onSurfaceVariant),
                                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                                    keyboardActions = KeyboardActions(onDone = { editor.finish() }),
                                    modifier = row.focusRequester(focus).onGloballyPositioned { editor.field = it }
                                        .onFocusChanged {
                                            if (it.isFocused) focused = true
                                            else if (focused && editor.item == item) editor.finish()
                                        },
                                )
                                LaunchedEffect(Unit) { focus.requestFocus() }
                            } else {
                              val laid = remember { arrayOfNulls<TextLayoutResult>(1) }
                              Text(
                                queuedLine(message),
                                onTextLayout = { laid[0] = it },
                                style = MaterialTheme.typography.bodySmall,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = if (item == null || !canSend) row else row.semantics {
                                    onClick("Edit") {
                                        editor.open(item, message, message.length)
                                        true
                                    }
                                }.pointerInput(item, message) {
                                    detectTapGestures { tap ->
                                        val at = laid[0]?.getOffsetForPosition(tap) ?: 0
                                        editor.open(item, message, unshortened(message, at))
                                    }
                                },
                              )
                            }
                            if (item != null) {
                                IconButton(onClick = { cancel(selection, item) }, enabled = canSend) {
                                    WorkspaceIcon(R.drawable.ic_x, description = "Cancel queued message", modifier = Modifier.size(16.dp))
                                }
                            }
                            queuedIds.getOrNull(index)?.let { id ->
                                TextButton(onClick = { onSideChat(id) }, enabled = canSend) { Text("Side chat") }
                            }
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
