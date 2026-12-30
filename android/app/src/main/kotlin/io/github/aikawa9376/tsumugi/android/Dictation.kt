package io.github.aikawa9376.tsumugi.android

import android.os.Handler
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** The device's speech recognizer, which hears one stretch of speech for each start. */
internal interface SpeechEngine {
    fun start()

    /** End the stretch; its last words are still told. */
    fun stop()

    /** Drop the stretch; nothing more of it is told. */
    fun cancel()
}

/** Why a stretch ended without words of its own. */
internal sealed interface SpeechFailure {
    /** Nothing was said, or nothing that was understood. */
    data object Silence : SpeechFailure

    /** Starting again may work. */
    data object Passing : SpeechFailure

    /** Starting again fails the same way. */
    data class Lasting(val why: String) : SpeechFailure
}

internal enum class DictationPhase { Listening, Paused, Finishing, Over }

/** Runs [action] on this thread after [ms], unless the returned function is called first. */
internal fun Handler.cancellable(ms: Long, action: () -> Unit): () -> Unit {
    val task = Runnable(action)
    postDelayed(task, ms)
    return { removeCallbacks(task) }
}

/**
 * One dictation over as many stretches as the recognizer cuts it into: it is started again whenever it
 * ends by itself, and every word heard is kept until the user is done or cancels.
 *
 * It is started again once a stretch has told its result or error, not at the end of speech: until then
 * the recognizer is busy and refuses.
 *
 * Main thread only. [after] runs an action later on that thread and returns what takes it back, and
 * [onEnd] is told once how it ended: the stretches heard, none when cancelled, and whether they are
 * to be corrected.
 */
internal class Dictation(
    private val engine: SpeechEngine,
    private val clock: () -> Long,
    private val after: (Long, () -> Unit) -> () -> Unit,
    /** Whether what was heard so far ends the dictation, as Done does. */
    private val isLast: (List<String>) -> Boolean = { false },
    val live: LiveVoiceRefiner? = null,
    private val onEnd: (List<String>, Boolean) -> Unit,
) {
    var phase by mutableStateOf(DictationPhase.Paused)
        private set
    var segments by mutableStateOf(emptyList<String>())
        private set

    /** What the stretch heard now seems to say, until its result. */
    var partial by mutableStateOf("")
        private set

    /** Why it is paused. */
    var note by mutableStateOf<String?>(null)
        private set

    private var running = false
    private var ready = false
    private var failures = 0
    private var lastHeard = 0L
    private var spent = 0L
    private var since = 0L

    /** The actions put off and not yet run, each with what takes it back. */
    private val pending = mutableMapOf<Int, () -> Unit>()
    private var timers = 0

    /** How long it has listened, pauses left out. */
    fun elapsedMs(): Long = spent + if (phase == DictationPhase.Listening) clock() - since else 0

    /** Start listening, or go on after a pause. */
    fun listen() {
        if (phase != DictationPhase.Paused) return
        phase = DictationPhase.Listening
        note = null
        failures = 0
        since = clock()
        lastHeard = since
        begin()
    }

    /** The recognizer hears the stretch it was started for. */
    fun ready() {
        ready = running
    }

    fun heard(words: String) {
        if (!running || words.isBlank()) return
        partial = words.trim()
        lastHeard = clock()
    }

    /** The stretch ended with [words], or for [failure]. */
    fun ended(words: String?, failure: SpeechFailure? = null) {
        if (!running) return
        // A recognizer may tell one end twice; this one is of the stretch before.
        if (failure == SpeechFailure.Silence && !ready) return
        running = false
        if (!words.isNullOrBlank()) {
            partial = words.trim()
            lastHeard = clock()
        }
        keepPartial()
        val last = phase != DictationPhase.Finishing && !words.isNullOrBlank() && isLast(segments)
        if (!last && phase == DictationPhase.Listening) live?.settle(segments)
        when {
            phase == DictationPhase.Finishing -> end(refine = true)
            // Off the recognizer's own call, as its next start is.
            last -> later(0) {
                stopClock()
                end(refine = true)
            }
            failure is SpeechFailure.Lasting -> pause(failure.why)
            failure == SpeechFailure.Passing -> {
                failures++
                if (failures >= MAX_FAILURES) pause("The speech recognizer does not answer")
                else later(FIRST_RETRY_MS shl (failures - 1)) { begin() }
            }
            isQuiet() -> pause(QUIET_NOTE)
            else -> {
                failures = 0
                // Off the recognizer's own call, which some refuse to be started again from.
                later(0) { begin() }
            }
        }
    }

    fun finish() {
        when (phase) {
            DictationPhase.Listening -> {
                stopClock()
                phase = DictationPhase.Finishing
                takeBack()
                if (!running) return end(refine = true)
                engine.stop()
                later(LAST_WORDS_MS) {
                    engine.cancel()
                    end(refine = true)
                }
            }
            DictationPhase.Paused -> end(refine = true)
            DictationPhase.Finishing, DictationPhase.Over -> Unit
        }
    }

    fun cancel() {
        if (phase == DictationPhase.Over) return
        engine.cancel()
        segments = emptyList()
        partial = ""
        end(refine = false)
    }

    /** The app went to the background, where it never listens. */
    fun background() {
        when (phase) {
            DictationPhase.Listening -> pause("Paused while the app was in the background")
            DictationPhase.Finishing -> {
                engine.cancel()
                end(refine = true)
            }
            DictationPhase.Paused, DictationPhase.Over -> Unit
        }
    }

    /** The screen it is shown on is gone: hand over what was heard as it is. */
    fun leave() {
        if (phase == DictationPhase.Over) return
        engine.cancel()
        end(refine = false)
    }

    private fun begin() {
        takeBack()
        running = true
        ready = false
        engine.start()
        if (running) watchQuiet()
    }

    /** A recognizer that tells nothing at all is not left listening either. */
    private fun watchQuiet() {
        later(QUIET_MS - (clock() - lastHeard)) { if (isQuiet()) pause(QUIET_NOTE) else watchQuiet() }
    }

    private fun isQuiet() = clock() - lastHeard >= QUIET_MS

    private fun pause(why: String) {
        takeBack()
        if (running) engine.cancel()
        running = false
        keepPartial()
        live?.settle(segments)
        stopClock()
        phase = DictationPhase.Paused
        note = why
    }

    private fun end(refine: Boolean) {
        takeBack()
        running = false
        keepPartial()
        phase = DictationPhase.Over
        if (refine) live?.seal() else live?.cancel()
        onEnd(segments, refine)
    }

    private fun stopClock() {
        spent = elapsedMs()
        since = clock()
    }

    private fun keepPartial() {
        if (partial.isNotEmpty()) segments = segments + partial
        partial = ""
    }

    private fun later(ms: Long, action: () -> Unit) {
        val timer = timers++
        pending[timer] = after(ms.coerceAtLeast(0)) { if (pending.remove(timer) != null) action() }
    }

    private fun takeBack() {
        pending.values.forEach { it() }
        pending.clear()
    }

    companion object {
        /** How long nothing is said before it stops listening. */
        const val QUIET_MS = 120_000L

        /** How long Done waits for the last words. */
        const val LAST_WORDS_MS = 1_500L
        const val FIRST_RETRY_MS = 150L
        const val MAX_FAILURES = 6
        const val QUIET_NOTE = "Stopped listening: nothing was said for 2 minutes"
    }
}

/** [next] spoken after [text]: with a space between words, but none in scripts written without. */
internal fun joinSpoken(text: String, next: String): String {
    val words = next.trim()
    if (words.isEmpty()) return text
    if (text.isEmpty() || text.last().isWhitespace()) return text + words
    val spaced = !text.last().writtenUnspaced() && !words.first().writtenUnspaced()
    return text + (if (spaced) " " else "") + words
}

/** The blocks of scripts written without spaces between words. */
private val unspacedBlocks = setOf(
    Character.UnicodeBlock.HIRAGANA,
    Character.UnicodeBlock.KATAKANA,
    Character.UnicodeBlock.CJK_UNIFIED_IDEOGRAPHS,
    Character.UnicodeBlock.CJK_UNIFIED_IDEOGRAPHS_EXTENSION_A,
    Character.UnicodeBlock.CJK_SYMBOLS_AND_PUNCTUATION,
    Character.UnicodeBlock.HALFWIDTH_AND_FULLWIDTH_FORMS,
)

private fun Char.writtenUnspaced(): Boolean = Character.UnicodeBlock.of(this) in unspacedBlocks

/** The time a dictation took, as `m:ss`. */
internal fun spokenTime(ms: Long): String = "%d:%02d".format(ms / 60_000, ms / 1000 % 60)
