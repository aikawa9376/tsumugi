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
    data class Corrected(override val heard: String, val corrected: String, val why: String? = null) : VoiceNote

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

    fun start(session: SessionKey) = refiner(session, fields[session].text.toString())

    private fun refiner(session: SessionKey, before: String) =
        LiveVoiceRefiner(scope, before) { raw, existing -> correct(session, raw, existing) }

    fun take(session: SessionKey, heard: List<String>, refine: Boolean, live: LiveVoiceRefiner? = null) {
        if (!refine || heard.isEmpty()) live?.cancel() else live?.seal()
        if (heard.isEmpty()) return
        var before = ""
        fields.edit(session) { draft ->
            before = draft
            notes.remove(session)
            heard.fold(draft, ::joinSpoken)
        }
        if (!refine) return
        // Queue behind the insertion even during IME conversion. An already finished result
        // can return synchronously, so the field must hold the original before we ask.
        fields.edit(session) { text ->
            val asked = VoiceNote.Correcting(text)
            notes[session] = asked
            scope.launch {
                val result = (live ?: refiner(session, before)).finish(heard)
                if (notes[session] !== asked) return@launch
                fields.edit(session) replace@{ now ->
                    if (notes[session] !== asked) return@replace now
                    val corrected = joinSpoken(before, result.text)
                    if (now != text || locked(session)) {
                        notes.remove(session)
                        now
                    } else if (corrected == text) {
                        if (result.why == null) notes.remove(session)
                        else notes[session] = VoiceNote.Kept(text, result.why)
                        now
                    } else {
                        notes[session] = VoiceNote.Corrected(text, corrected, result.why)
                        corrected
                    }
                }
            }
            text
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
