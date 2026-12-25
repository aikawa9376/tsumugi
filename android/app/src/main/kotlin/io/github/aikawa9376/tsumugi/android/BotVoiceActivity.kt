package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.RECORD_AUDIO
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.SpeechRecognizer
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val COUNTDOWN_MS = 1_500L

/**
 * The sheet over the home screen that records for one widget's bot. It records only while it is
 * shown, and sends only on a tap or after the countdown of a spoken phrase.
 */
class BotVoiceActivity : ComponentActivity() {
    private val scope = MainScope()
    private var config: WidgetConfig? = null
    private var link: BotLink? = null
    private var engine: DeviceSpeech? = null
    private var dictation by mutableStateOf<Dictation?>(null)
    private var text by mutableStateOf("")
    private var note by mutableStateOf<String?>(null)
    private var correcting by mutableStateOf(false)
    private var counting by mutableStateOf(false)
    private var sending by mutableStateOf(false)
    private var countdown: Job? = null

    /** The words are the user's once they touch them: nothing replaces or sends them by itself. */
    private var touched = false

    private val microphone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) listen() else note = "Allow the microphone in Android settings to dictate"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        val config = BotWidgets.store(this).cache(id)?.config ?: return finish()
        this.config = config
        link = BotLink(this, config.machine)
        setContent { TsumugiTheme { Sheet(config) } }
        when {
            !SpeechRecognizer.isRecognitionAvailable(this) -> note = "This device has no speech recognizer; type the message"
            checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED -> listen()
            else -> microphone.launch(RECORD_AUDIO)
        }
    }

    private fun listen() {
        val handler = Handler(Looper.getMainLooper())
        lateinit var made: Dictation
        val speech = DeviceSpeech(this) { made }
        engine = speech
        made = Dictation(
            engine = speech,
            clock = SystemClock::elapsedRealtime,
            after = { ms, action -> handler.postDelayed(action, ms) },
            onEnd = ::heard,
            isLast = { said -> BotWidgets.trigger(this)?.let { spokenTrigger(said, it) } != null },
        )
        dictation = made
        made.listen()
    }

    private fun heard(segments: List<String>, refine: Boolean) {
        dictation = null
        engine?.destroy()
        engine = null
        if (isDestroyed) return
        // Only Cancel ends a dictation the sheet still shows without asking for correction.
        if (!refine) return finish()
        val trigger = BotWidgets.trigger(this)
        val spoken = trigger?.let { spokenTrigger(segments, it) }
        val raw = spoken ?: segments.joinToString("\n")
        text = spoken ?: segments.fold("", ::joinSpoken)
        if (text.isBlank()) return
        correct(raw, send = spoken != null)
    }

    private fun correct(raw: String, send: Boolean) {
        val link = link ?: return
        val config = config ?: return
        correcting = true
        scope.launch {
            val session = (link.read(config.project, config.bot) as? BotReplyOutcome.Read)?.chat?.session
            if (session != null) {
                when (val outcome = link.refine(session, raw, "")) {
                    is VoiceInputOutcome.Refined -> if (!touched) text = outcome.text
                    is VoiceInputOutcome.Kept -> note = "Kept as heard. ${outcome.why}"
                    null -> note = "Kept as heard. The work machine is out of reach"
                }
            }
            correcting = false
            // Nothing is sent from a sheet that is not on screen.
            if (send && !touched && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) startCountdown()
        }
    }

    private fun startCountdown() {
        counting = true
        countdown = scope.launch {
            delay(COUNTDOWN_MS)
            counting = false
            send()
        }
    }

    private fun stopCountdown() {
        countdown?.cancel()
        countdown = null
        counting = false
    }

    private fun send() {
        val link = link ?: return
        val config = config ?: return
        val message = text.trim()
        if (message.isEmpty() || sending) return
        stopCountdown()
        touched = true
        sending = true
        note = null
        scope.launch {
            when (val outcome = link.prompt(config.project, config.bot, message)) {
                ReplyOutcome.Sent -> {
                    Toast.makeText(applicationContext, "Sent to ${config.botName}", Toast.LENGTH_SHORT).show()
                    finish()
                }
                is ReplyOutcome.NotSent -> note = "Not sent: ${outcome.why}"
                is ReplyOutcome.Refused -> note = "Refused: ${outcome.why}"
                is ReplyOutcome.Unknown -> note = "It may have been sent. Check before sending again. ${outcome.why}"
                is ReplyOutcome.Held -> note = outcome.why
            }
            sending = false
        }
    }

    override fun onStop() {
        super.onStop()
        dictation?.background()
        if (counting) {
            stopCountdown()
            touched = true
        }
    }

    override fun onDestroy() {
        dictation?.leave()
        engine?.destroy()
        scope.cancel()
        link?.close()
        super.onDestroy()
    }

    @Composable
    private fun Sheet(config: WidgetConfig) {
        Box(
            Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, indication = null) {
                if (!sending) finish()
            },
            contentAlignment = Alignment.BottomCenter,
        ) {
            Surface(
                Modifier.fillMaxWidth().clickable(remember { MutableInteractionSource() }, indication = null) {},
                shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                color = MaterialTheme.colorScheme.surface,
            ) {
                Column(
                    Modifier.navigationBarsPadding().imePadding().padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text("${config.botName} · ${config.projectName}", style = MaterialTheme.typography.titleMedium)
                    val listening = dictation
                    if (listening != null) DictationPanel(listening, compactHeight = false) else Editor()
                    note?.let { Caption(it) }
                }
            }
        }
    }

    @Composable
    private fun Editor() {
        OutlinedTextField(
            text,
            onValueChange = {
                touched = true
                stopCountdown()
                text = it
            },
            Modifier.fillMaxWidth().heightIn(max = 200.dp),
            placeholder = { Text("Message") },
            enabled = !sending,
        )
        if (correcting) Caption("Correcting what was heard…")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (counting) {
                Caption("Sending in a moment…", Modifier.weight(1f))
                TextButton(onClick = {
                    touched = true
                    stopCountdown()
                }) { Text("Cancel") }
            } else {
                Box(Modifier.weight(1f))
                TextButton(onClick = ::finish, enabled = !sending) { Text("Close") }
            }
            Button(onClick = ::send, enabled = !sending && text.isNotBlank()) {
                Text(if (sending) "Sending…" else "Send")
            }
        }
    }

    internal companion object {
        fun intent(context: Context, id: Int): Intent = Intent(context, BotVoiceActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            .setData(Uri.parse("tsumugi://widget/$id/talk"))
            .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
    }
}
