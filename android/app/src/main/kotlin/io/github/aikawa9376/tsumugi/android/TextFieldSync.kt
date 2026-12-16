package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.TextRange

/**
 * Coordinates one-way user edits from a Compose [TextFieldState] into an external model
 * (typically a [kotlinx.coroutines.flow.StateFlow]) while applying external replacements
 * only when [externalRevision] advances.
 *
 * Because stale [kotlinx.coroutines.flow.StateFlow] echoes carry the same [externalRevision],
 * they never overwrite in-flight keystrokes or destroy the IME's active composing region.
 */
internal class TextFieldSync(
    initialText: String,
    initialExternalRevision: Long = 0L,
) {
    var appliedRevision: Long = initialExternalRevision
        private set

    var lastReportedText: String = initialText
        private set

    /**
     * Applies [externalText] to [state] only if [externalRevision] changed since the last applied
     * revision. Returns true when an external revision was consumed.
     */
    fun syncExternal(state: TextFieldState, externalText: String, externalRevision: Long): Boolean {
        if (externalRevision == appliedRevision) return false
        appliedRevision = externalRevision
        lastReportedText = externalText
        if (state.text.toString() != externalText) {
            state.setTextAndPlaceCursorAtEnd(externalText)
        }
        return true
    }

    /**
     * Replaces [state]'s text immediately from a local UI action (such as tapping a suggestion
     * chip, accepting voice dictation, or choosing from a companion dropdown) without waiting
     * for a [kotlinx.coroutines.flow.StateFlow] round-trip.
     */
    fun applyLocalExternal(state: TextFieldState, text: String) {
        lastReportedText = text
        if (state.text.toString() != text) {
            state.setTextAndPlaceCursorAtEnd(text)
        }
    }

    /**
     * Reports [currentText] to [onUserEdit] if it differs from [lastReportedText].
     * Returns true when [onUserEdit] was invoked.
     */
    fun reportIfChanged(currentText: String, onUserEdit: (String) -> Unit): Boolean {
        if (currentText == lastReportedText) return false
        lastReportedText = currentText
        onUserEdit(currentText)
        return true
    }

    /** Immediately forwards any pending edit in [state] before a submit action runs. */
    fun flush(state: TextFieldState, onUserEdit: (String) -> Unit): Boolean =
        reportIfChanged(state.text.toString(), onUserEdit)
}

internal class SyncedTextField(
    val state: TextFieldState,
    val sync: TextFieldSync,
) {
    val text: String get() = state.text.toString()

    fun applyExternal(text: String, onUserEdit: (String) -> Unit) {
        sync.applyLocalExternal(state, text)
        onUserEdit(text)
    }

    fun flush(onUserEdit: (String) -> Unit) {
        sync.flush(state, onUserEdit)
    }
}

@Composable
internal fun rememberSyncedTextFieldState(
    key: Any?,
    text: String,
    externalRevision: Long = 0L,
    onUserEdit: (String) -> Unit,
    onExternalSync: (() -> Unit)? = null,
): SyncedTextField {
    val synced = remember(key) {
        SyncedTextField(
            state = TextFieldState(initialText = text, initialSelection = TextRange(text.length)),
            sync = TextFieldSync(initialText = text, initialExternalRevision = externalRevision),
        )
    }
    val currentOnUserEdit by rememberUpdatedState(onUserEdit)
    val currentOnExternalSync by rememberUpdatedState(onExternalSync)
    val currentText by rememberUpdatedState(text)

    LaunchedEffect(synced, externalRevision) {
        if (synced.sync.syncExternal(synced.state, currentText, externalRevision)) {
            currentOnExternalSync?.invoke()
        }
    }

    LaunchedEffect(synced) {
        snapshotFlow { synced.state.text.toString() }.collect { typed ->
            synced.sync.reportIfChanged(typed, currentOnUserEdit)
        }
    }

    return synced
}
