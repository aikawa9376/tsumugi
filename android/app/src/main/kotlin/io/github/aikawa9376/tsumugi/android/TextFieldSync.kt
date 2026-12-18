package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.TextRange
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.flow.first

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

    var lastReportedText by mutableStateOf(initialText)
        private set

    /**
     * Applies [externalText] to [state] only if [externalRevision] changed since the last applied
     * revision. Returns true when an external revision was consumed.
     */
    fun syncExternal(
        state: TextFieldState,
        externalText: String,
        externalRevision: Long,
        composing: Boolean = state.composition != null,
        keepPending: Boolean = false,
    ): Boolean {
        if (composing) return false
        if (externalRevision == appliedRevision) return false
        appliedRevision = externalRevision
        if (keepPending && state.text.toString() != lastReportedText) return true
        lastReportedText = externalText
        if (state.text.toString() != externalText) {
            state.setTextAndPlaceCursorAtEnd(externalText)
        }
        return true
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

    /** At an action boundary, read even provisional text without editing the IME span. */
    fun flush(state: TextFieldState, onUserEdit: (String) -> Unit): Boolean =
        reportIfChanged(state.text.toString(), onUserEdit)
}

internal class SyncedTextField(
    val state: TextFieldState,
    val sync: TextFieldSync,
    validate: (String) -> Boolean = { true },
) {
    val valid by derivedStateOf { validate(text) }
    val text: String get() = state.text.toString()

    fun flush(onUserEdit: (String) -> Unit) {
        sync.flush(state, onUserEdit)
    }
}

/** A form can span multiple lazy items. Read each live field before acting on the model. */
internal class TextFieldGroup {
    private val fields = mutableStateMapOf<SyncedTextField, () -> Unit>()
    val valid by derivedStateOf { fields.keys.all { it.valid } }
    val pending by derivedStateOf { fields.keys.any { it.text != it.sync.lastReportedText } }

    fun register(field: SyncedTextField, edit: (String) -> Unit): () -> Unit {
        fields[field] = { field.flush(edit) }
        return { fields.remove(field)?.invoke() }
    }

    fun flush() = fields.values.forEach { it() }
}

internal val LocalTextFields = staticCompositionLocalOf<TextFieldGroup?> { null }

@Composable
internal fun rememberSyncedTextFieldState(
    key: Any?,
    text: String,
    externalRevision: Long = 0L,
    onUserEdit: (String) -> Unit,
    validate: (String) -> Boolean = { true },
    keepPending: Boolean = false,
    group: TextFieldGroup? = LocalTextFields.current,
): SyncedTextField = key(key) {
    val currentValidate by rememberUpdatedState(validate)
    val synced = remember {
        SyncedTextField(
            state = TextFieldState(initialText = text, initialSelection = TextRange(text.length)),
            sync = TextFieldSync(initialText = text, initialExternalRevision = externalRevision),
            validate = { currentValidate(it) },
        )
    }
    // Keep the callback inside the key so disposal still writes to the outgoing session.
    val currentOnUserEdit by rememberUpdatedState(onUserEdit)
    val currentText by rememberUpdatedState(text)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(synced, lifecycle, group) {
        val leave = group?.register(synced) { currentOnUserEdit(it) }
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE) synced.flush(currentOnUserEdit)
        }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            if (leave != null) leave() else synced.flush(currentOnUserEdit)
        }
    }

    LaunchedEffect(synced, externalRevision) {
        if (synced.sync.appliedRevision == externalRevision) return@LaunchedEffect
        snapshotFlow { synced.state.composition }.first { it == null }
        synced.sync.syncExternal(synced.state, currentText, externalRevision, keepPending = keepPending)
    }

    synced
}
