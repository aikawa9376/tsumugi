package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch

internal data class VoiceResult(val text: String, val why: String? = null)

/** One recording on the main thread. The recognizer only appends to the settled stretches. */
internal class LiveVoiceRefiner(
    private val scope: CoroutineScope,
    private val before: String,
    private val correct: suspend (String, String) -> VoiceInputOutcome,
) {
    var refinedText by mutableStateOf("")
        private set
    var refinedCount by mutableStateOf(0)
        private set
    private var settled = emptyList<String>()
    private var running: Job? = null
    private var sealed = false

    fun settle(words: List<String>) {
        if (sealed || words.size <= settled.size) return
        settled = words
        if (running?.isActive == true) return
        running = scope.launch {
            while (!sealed) {
                val batch = settled
                val raw = batch.drop(refinedCount).joinToString("\n")
                val outcome = correct(raw, joinSpoken(before, refinedText))
                currentCoroutineContext().ensureActive()
                if (outcome is VoiceInputOutcome.Refined) {
                    refinedText = joinSpoken(refinedText, outcome.text)
                    refinedCount = batch.size
                }
                // Even a failed batch may retry once if new words arrived during the request.
                if (settled.size == batch.size) break
            }
        }
    }

    fun seal() {
        sealed = true
    }

    fun cancel() {
        seal()
        running?.cancel()
    }

    suspend fun finish(words: List<String>, body: String? = null): VoiceResult {
        seal()
        running?.join()
        var prefix = refinedText
        val raw: String
        val heard: String
        if (body == null) {
            val tail = words.drop(refinedCount)
            raw = tail.joinToString("\n")
            heard = tail.fold(prefix, ::joinSpoken)
        } else {
            val original = words.take(refinedCount).fold("", ::joinSpoken)
            // A trigger spanning stretches can remove words from an already corrected batch.
            if (!body.startsWith(original)) prefix = ""
            raw = body.removePrefix(original).trimStart()
            heard = joinSpoken(prefix, raw)
        }
        if (raw.isBlank()) return VoiceResult(prefix)
        return when (val outcome = correct(raw, joinSpoken(before, prefix))) {
            is VoiceInputOutcome.Refined -> VoiceResult(joinSpoken(prefix, outcome.text))
            is VoiceInputOutcome.Kept -> VoiceResult(heard, outcome.why)
        }
    }
}

/** A missing chat may become reachable by Done. */
internal class VoiceChat(private val read: suspend () -> String?) {
    private var tried = false
    private var id: String? = null

    val available get() = id != null

    suspend fun session(finalRequest: Boolean): String? {
        if (!tried || (finalRequest && id == null)) {
            tried = true
            id = read()
        }
        return id
    }
}
