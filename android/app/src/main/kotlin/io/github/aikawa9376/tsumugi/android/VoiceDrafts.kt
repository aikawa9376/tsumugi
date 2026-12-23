package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** What became of the words last dictated into a draft; [heard] is the whole draft with them as heard. */
internal sealed interface VoiceNote {
    val heard: String

    /** The work machine is correcting them. */
    class Correcting(override val heard: String) : VoiceNote

    /** They stay as heard, and why. */
    data class Kept(override val heard: String, val why: String) : VoiceNote

    /** [corrected] is the whole draft with them corrected. */
    data class Corrected(override val heard: String, val corrected: String) : VoiceNote

    /** Whether it still speaks of a draft that holds [text]. */
    fun of(text: String): Boolean = text == heard || (this is Corrected && text == corrected)
}

/**
 * Dictated words on their way into the drafts. They go in as heard at once, so nothing that fails later
 * loses them, and the corrected ones take their place only while the draft still holds just that.
 */
internal class VoiceDrafts(
    private val scope: CoroutineScope,
    private val fields: DraftFields,
    /** Whether the session's draft is being sent, when it must not change. */
    private val locked: (SessionKey) -> Boolean,
    /** Ask the work machine for the words corrected: the session, the speech and the draft before it. */
    private val correct: suspend (SessionKey, String, String) -> VoiceInputOutcome,
) {
    private val notes = mutableStateMapOf<SessionKey, VoiceNote>()

    /** The session dictated to, whose input field stays shown even while the connection is lost. */
    var dictating by mutableStateOf<SessionKey?>(null)

    fun note(session: SessionKey): VoiceNote? =
        notes[session]?.takeIf { it.of(fields[session].text.toString()) }

    /** Put the stretches [heard] in the draft, and have them corrected when [refine]. */
    fun take(session: SessionKey, heard: List<String>, refine: Boolean) {
        if (heard.isEmpty()) return
        fields.edit(session) { before ->
            val text = heard.fold(before, ::joinSpoken)
            if (refine) correct(session, before, heard, text) else notes.remove(session)
            text
        }
    }

    private fun correct(session: SessionKey, before: String, heard: List<String>, text: String) {
        val asked = VoiceNote.Correcting(text)
        notes[session] = asked
        scope.launch {
            val outcome = correct(session, heard.joinToString("\n"), before)
            // A later dictation has a note of its own.
            if (notes[session] !== asked) return@launch
            when (outcome) {
                is VoiceInputOutcome.Kept -> notes[session] = VoiceNote.Kept(text, outcome.why)
                is VoiceInputOutcome.Refined -> fields.edit(session) { now ->
                    if (notes[session] !== asked) return@edit now
                    val corrected = joinSpoken(before, outcome.text)
                    if (now != text || corrected == text || locked(session)) {
                        notes.remove(session)
                        now
                    } else {
                        notes[session] = VoiceNote.Corrected(text, corrected)
                        corrected
                    }
                }
            }
        }
    }

    /** Swap the corrected words and those heard, while the draft holds either. */
    fun swap(session: SessionKey) {
        if (locked(session)) return
        fields.edit(session) { now ->
            val note = notes[session] as? VoiceNote.Corrected
            when (now) {
                note?.corrected -> note.heard
                note?.heard -> note.corrected
                else -> now
            }
        }
    }
}

internal val LocalVoiceDrafts = staticCompositionLocalOf<VoiceDrafts?> { null }
