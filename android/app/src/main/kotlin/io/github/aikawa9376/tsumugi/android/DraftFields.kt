package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.TextRange
import io.github.aikawa9376.tsumugi.core.IssueEntry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** Main-thread state owned by WorkModel, including while a session has no composer on screen. */
internal class DraftFields(
    private val scope: CoroutineScope,
    private val state: MutableStateFlow<Screen>,
    private val composing: (TextFieldState) -> Boolean = { it.composition != null },
) {
    private val fields = mutableMapOf<SessionKey, TextFieldState>()
    private val waiting = mutableMapOf<SessionKey, MutableList<(String) -> String>>()

    operator fun get(key: SessionKey) = fields.getOrPut(key) { TextFieldState() }

    /** The words a previous process kept, put back before any composer reads them. */
    fun restore(words: Map<SessionKey, KeptWords>) {
        words.forEach { (key, kept) ->
            fields[key] = TextFieldState(kept.text, TextRange(kept.selectionStart, kept.selectionEnd))
        }
    }

    /** The words written to sessions of `machine`, which was forgotten, are dropped. */
    fun forget(machine: String) {
        fields.keys.removeAll { it.machine == machine }
    }

    fun words(): Map<SessionKey, KeptWords> = fields.mapValues { (_, field) ->
        KeptWords(field.text.toString(), field.selection.start, field.selection.end)
    }

    fun forSend(target: PromptTarget): Draft? {
        val screen = state.value
        val text = get(target.session).text.toString()
        if (!screen.drafts.canSend(target, text)) return null
        return screen.drafts[target.session].copy(text = text)
    }

    fun finishSideChat(target: PromptTarget, sent: Draft, success: Boolean) {
        if (success) update(target.session) { drafts ->
            if (drafts[target.session] == sent) drafts.settled(target, Delivery.Sent) else drafts
        }
    }

    /** Queue operations, not their results. Dictation must append to the final IME spelling. */
    fun edit(key: SessionKey, change: (String) -> String) {
        val field = get(key)
        waiting[key]?.let {
            it.add(change)
            return
        }
        if (!composing(field)) {
            apply(field, change)
            return
        }
        waiting[key] = mutableListOf(change)
        scope.launch {
            snapshotFlow { composing(field) }.first { !it }
            waiting.remove(key)?.forEach { apply(field, it) }
        }
    }

    /** Run the draft rules against live words. Only attachment and delivery state belongs in Screen. */
    fun update(key: SessionKey, change: (Drafts) -> Drafts) {
        edit(key) { text ->
            val screen = state.value
            val next = change(screen.drafts.withText(key, text))[key]
            val metadata = screen.drafts.metadata(key, next)
            if (metadata !== screen.drafts) state.value = screen.copy(drafts = metadata)
            next.text
        }
    }

    private fun apply(field: TextFieldState, change: (String) -> String) {
        val before = field.text.toString()
        val after = change(before)
        if (after != before) field.setTextAndPlaceCursorAtEnd(after)
    }
}

internal class ComposerInput(val field: TextFieldState, canSend: (String) -> Boolean) {
    val typing by derivedStateOf { field.text.isNotEmpty() }
    val sendEnabled by derivedStateOf { canSend(field.text.toString()) }
}

internal fun TextFieldState.insertIssue(issue: IssueEntry) {
    edit {
        val start = selection.min
        val before = if (start == 0) null else charAt(start - 1)
        val space = before != null && !before.isWhitespace() && before !in "([{<「『（【〈《“‘\"'、。・：/"
        val word = if (issue.number == 0uL) issue.title else "#${issue.number}"
        val added = if (space) " $word " else "$word "
        replace(start, selection.max, added)
        selection = TextRange(start + added.length)
    }
}
