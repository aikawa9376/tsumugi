package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.RECORD_AUDIO
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.util.Locale
import kotlinx.coroutines.delay

/** What a code of [RecognitionListener.onError] means for going on. */
internal fun speechFailure(code: Int): SpeechFailure = when (code) {
    SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> SpeechFailure.Silence
    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> SpeechFailure.Lasting("The microphone is not allowed")
    SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ->
        SpeechFailure.Lasting("The speech recognizer does not offer this device's language")
    else -> SpeechFailure.Passing
}

/** The device's recognizer, telling [dictation] what it hears. Main thread only. */
internal class DeviceSpeech(context: Context, private val dictation: () -> Dictation) : SpeechEngine {
    private val recognizer = SpeechRecognizer.createSpeechRecognizer(context).apply {
        setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) = dictation().ready()
            override fun onPartialResults(partialResults: Bundle?) = dictation().heard(words(partialResults).orEmpty())
            override fun onResults(results: Bundle?) = dictation().ended(words(results))
            override fun onError(error: Int) = dictation().ended(null, speechFailure(error))
            override fun onBeginningOfSpeech() = Unit
            override fun onEndOfSpeech() = Unit
            override fun onRmsChanged(rmsdB: Float) = Unit
            override fun onBufferReceived(buffer: ByteArray?) = Unit
            override fun onEvent(eventType: Int, params: Bundle?) = Unit
        })
    }

    // The silence it allows is asked to be long, which spares restarts where the provider heeds it.
    private val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
        .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, ALLOWED_SILENCE_MS)
        .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, ALLOWED_SILENCE_MS)

    private fun words(results: Bundle?): String? =
        results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull { !it.isNullOrBlank() }

    override fun start() = try {
        recognizer.startListening(intent)
    } catch (_: SecurityException) {
        dictation().ended(null, SpeechFailure.Lasting("The microphone is not allowed"))
    }

    override fun stop() = recognizer.stopListening()
    override fun cancel() = recognizer.cancel()
    fun destroy() = recognizer.destroy()

    private companion object {
        const val ALLOWED_SILENCE_MS = 10_000L
    }
}

/** Dictation into one session's draft: whether it can start now, how, and the one going on. */
internal class VoiceInput(val enabled: Boolean, val dictation: Dictation?, val start: () -> Unit)

/** The dictation button belongs in the field only while nothing is typed and [button] does not pause the session. */
internal fun micInField(typed: Boolean, button: ComposerButton): Boolean =
    !typed && button == ComposerButton.Send

/** Dictation into the draft of [session]; none on a device without a recognizer. */
@Composable
internal fun rememberVoiceInput(session: SessionKey, enabled: Boolean): VoiceInput? {
    val drafts = LocalVoiceDrafts.current ?: return null
    val context = LocalContext.current
    val available = remember(context) { SpeechRecognizer.isRecognitionAvailable(context) }
    if (!available) return null

    var dictation by remember(session) { mutableStateOf<Dictation?>(null) }
    val begin = {
        if (dictation == null) {
            val handler = Handler(Looper.getMainLooper())
            lateinit var made: Dictation
            val engine = DeviceSpeech(context) { made }
            made = Dictation(
                engine = engine,
                clock = SystemClock::elapsedRealtime,
                after = handler::cancellable,
                live = drafts.start(session),
                onEnd = { heard, refine ->
                    engine.destroy()
                    dictation = null
                    if (drafts.dictating == session) drafts.dictating = null
                    drafts.take(session, heard, refine, made.live)
                },
            )
            dictation = made
            drafts.dictating = session
            made.listen()
        }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) begin()
        else Toast.makeText(context, "Allow the microphone in Android settings to dictate", Toast.LENGTH_LONG).show()
    }
    val current by rememberUpdatedState(dictation)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, session) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) current?.background()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    val going = dictation
    DisposableEffect(going) { onDispose { going?.leave() } }
    return VoiceInput(enabled = enabled && going == null, dictation = going) {
        if (context.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED) begin()
        else permission.launch(RECORD_AUDIO)
    }
}

/** The microphone button that starts [voice]. */
@Composable
internal fun VoiceInputButton(voice: VoiceInput) {
    IconButton(enabled = voice.enabled, onClick = voice.start) {
        WorkspaceIcon(R.drawable.ic_microphone, Modifier.size(24.dp), description = "Dictate")
    }
}

/** Takes the input field's place while [dictation] goes on. */
@Composable
internal fun DictationPanel(dictation: Dictation, compactHeight: Boolean) {
    val colors = MaterialTheme.colorScheme
    val listening = dictation.phase == DictationPhase.Listening
    // The user speaks without touching the screen, and the app stops listening once it turns off.
    val view = LocalView.current
    DisposableEffect(view, listening) {
        view.keepScreenOn = listening
        onDispose { view.keepScreenOn = false }
    }
    var elapsed by remember(dictation) { mutableLongStateOf(dictation.elapsedMs()) }
    LaunchedEffect(dictation, listening) {
        elapsed = dictation.elapsedMs()
        while (listening) {
            delay(1000 - elapsed % 1000)
            elapsed = dictation.elapsedMs()
        }
    }
    val refined = dictation.live?.refinedText.orEmpty()
    val before = dictation.segments.drop(dictation.live?.refinedCount ?: 0).fold(refined, ::joinSpoken)
    val all = joinSpoken(before, dictation.partial)
    val scroll = rememberScrollState()
    LaunchedEffect(all, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        color = colors.surfaceContainerLow,
        border = BorderStroke(1.dp, if (listening) colors.primary else colors.outlineVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                if (all.isEmpty()) {
                    buildAnnotatedString { append("Speak; pauses are fine") }
                } else {
                    buildAnnotatedString {
                        append(refined)
                        withStyle(SpanStyle(color = colors.onSurface.copy(alpha = 0.75f))) {
                            append(before.substring(refined.length))
                        }
                        // What may still change until the stretch ends.
                        withStyle(SpanStyle(color = colors.onSurfaceVariant)) { append(all.substring(before.length)) }
                    }
                },
                Modifier.fillMaxWidth().heightIn(max = if (compactHeight) 48.dp else 120.dp).verticalScroll(scroll),
                color = if (all.isEmpty()) colors.onSurfaceVariant else colors.onSurface,
                style = MaterialTheme.typography.bodyLarge,
            )
            dictation.note?.let { Caption(it) }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                WorkspaceIcon(
                    R.drawable.ic_microphone, Modifier.size(18.dp),
                    tint = if (listening) colors.primary else colors.onSurfaceVariant,
                )
                Text(spokenTime(elapsed), Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                TextButton(onClick = dictation::cancel) { Text("Cancel") }
                if (dictation.phase == DictationPhase.Paused) {
                    TextButton(onClick = dictation::listen) { Text("Resume") }
                }
                Button(onClick = dictation::finish, enabled = dictation.phase != DictationPhase.Finishing) { Text("Done") }
            }
        }
    }
}

/** What became of the words last dictated, above the field that holds them. */
@Composable
internal fun VoiceNoteRow(note: VoiceNote, text: String, enabled: Boolean, onSwap: () -> Unit) {
    when (note) {
        is VoiceNote.Correcting -> Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
            Caption("Correcting what was heard…")
        }
        is VoiceNote.Kept -> Caption("Kept as heard. ${note.why}")
        is VoiceNote.Corrected -> Column {
            note.why?.let { Caption("Part kept as heard. $it") }
            TextButton(onClick = onSwap, enabled = enabled) {
                Text(if (text == note.corrected) "Show original" else "Show corrected")
            }
        }
    }
}
