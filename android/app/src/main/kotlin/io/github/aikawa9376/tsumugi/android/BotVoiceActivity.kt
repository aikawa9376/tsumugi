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
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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

/** The words the sheet holds, what it says of them, and whose they are. */
internal data class SheetDraft(
    val text: String = "",
    val note: String? = null,
    val correcting: Boolean = false,
    /** The words are the user's once they touch them: nothing replaces or sends them by itself. */
    val touched: Boolean = false,
) {
    fun correcting() = copy(correcting = true)

    fun claimed() = copy(touched = true, correcting = false)

    fun edited(words: String) = claimed().copy(text = words)

    fun sending() = claimed().copy(note = null)

    /** There was no chat to ask for a correction. */
    fun uncorrected() = copy(correcting = false)

    /** Take what became of the correction; null is a work machine out of reach. */
    fun corrected(outcome: VoiceInputOutcome?): SheetDraft = if (touched || !correcting) this else when (outcome) {
        is VoiceInputOutcome.Refined -> copy(text = outcome.text, correcting = false)
        is VoiceInputOutcome.Kept -> copy(note = "Kept as heard. ${outcome.why}", correcting = false)
        null -> copy(note = "Kept as heard. The work machine is out of reach", correcting = false)
    }
}

/**
 * The sheet over the home screen that records for one widget's bot. It records only while it is
 * shown, and sends only on a tap or after the countdown of a spoken phrase.
 */
class BotVoiceActivity : ComponentActivity() {
    private val scope = MainScope()
    private var widgetId = AppWidgetManager.INVALID_APPWIDGET_ID
    private var config: WidgetConfig? = null
    private var link: BotLink? = null
    private var engine: DeviceSpeech? = null
    private var dictation by mutableStateOf<Dictation?>(null)
    private var draft by mutableStateOf(SheetDraft())
    private var finishing: LiveVoiceRefiner? = null
    private var correction: Job? = null
    private var counting by mutableStateOf(false)
    private var sending by mutableStateOf(false)
    private var countdown: Job? = null

    private val microphone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) listen() else say("Allow the microphone in Android settings to dictate")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        val config = BotWidgets.store(this).cache(id)?.config ?: return finish()
        widgetId = id
        this.config = config
        link = BotLink(this, config.machine)
        setContent { TsumugiTheme { Sheet(config) } }
        when {
            !SpeechRecognizer.isRecognitionAvailable(this) -> say("This device has no speech recognizer; type the message")
            checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED -> listen()
            else -> microphone.launch(RECORD_AUDIO)
        }
    }

    private fun say(note: String) {
        draft = draft.copy(note = note)
    }

    private fun listen() {
        val handler = Handler(Looper.getMainLooper())
        lateinit var made: Dictation
        val link = link ?: return
        val config = config ?: return
        val chat = VoiceChat {
            (link.read(config.project, config.bot) as? BotReplyOutcome.Read)?.chat?.session
        }
        val live = LiveVoiceRefiner(scope, "") { raw, before ->
            val session = chat.session(finalRequest = made.phase == DictationPhase.Over)
            if (session == null) VoiceInputOutcome.Kept("No running chat was available")
            else link.refine(session, raw, before)
                ?: VoiceInputOutcome.Kept("The work machine is out of reach")
        }
        val speech = DeviceSpeech(this) { made }
        engine = speech
        made = Dictation(
            engine = speech,
            clock = SystemClock::elapsedRealtime,
            after = handler::cancellable,
            live = live,
            onEnd = { segments, refine -> heard(segments, refine, live, chat) },
            isLast = { said -> BotWidgets.trigger(this)?.let { spokenTrigger(said, it) } != null },
        )
        dictation = made
        made.listen()
    }

    private fun heard(segments: List<String>, refine: Boolean, live: LiveVoiceRefiner, chat: VoiceChat) {
        dictation = null
        engine?.destroy()
        engine = null
        if (isDestroyed) return
        // Only Cancel ends a dictation the sheet still shows without asking for correction.
        if (!refine) return finish()
        val trigger = BotWidgets.trigger(this)
        val spoken = trigger?.let { spokenTrigger(segments, it) }
        draft = draft.copy(text = spoken ?: segments.fold("", ::joinSpoken))
        if (draft.text.isBlank()) return live.cancel()
        val send = spoken != null
        finishing = live
        draft = draft.correcting()
        correction = scope.launch {
            val result = live.finish(segments, spoken)
            finishing = null
            draft = when {
                draft.touched || !draft.correcting -> draft
                !chat.available -> draft.uncorrected()
                result.why == null -> draft.corrected(VoiceInputOutcome.Refined(result.text))
                result.text == draft.text -> draft.corrected(VoiceInputOutcome.Kept(result.why))
                else -> draft.copy(text = result.text, note = "Part kept as heard. ${result.why}", correcting = false)
            }
            // Nothing is sent from a sheet that is not on screen.
            if (send && !draft.touched && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
                startCountdown()
            }
        }
    }

    /** The words are the user's now: no correction of them is waited for. */
    private fun claim(next: SheetDraft) {
        correction?.cancel()
        correction = null
        finishing?.cancel()
        finishing = null
        draft = next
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
        val message = draft.text.trim()
        if (message.isEmpty() || sending) return
        stopCountdown()
        claim(draft.sending())
        sending = true
        // Closing the sheet does not take back what is on its way, so its outcome is seen to all the same.
        MainScope().launch {
            val store = BotWidgets.store(this@BotVoiceActivity)
            val enabled = (store.cache(widgetId)?.autoRead ?: AutoReadMode.Off) != AutoReadMode.Off
            val before = if (enabled) {
                link.read(config.project, config.bot) as? BotReplyOutcome.Read
            } else null
            when (val outcome = link.prompt(config.project, config.bot, message)) {
                ReplyOutcome.Sent -> {
                    if (before != null) awaitReply(config, link, before.reply)
                    val note = if (enabled && before == null) " Auto-read skipped because the previous reply was unavailable." else ""
                    Toast.makeText(applicationContext, "Sent to ${config.botName}.$note", Toast.LENGTH_SHORT).show()
                    finish()
                }
                is ReplyOutcome.NotSent -> tell("Not sent: ${outcome.why}")
                is ReplyOutcome.Refused -> tell("Refused: ${outcome.why}")
                is ReplyOutcome.Unknown -> tell("It may have been sent. Check before sending again. ${outcome.why}")
                is ReplyOutcome.Held -> tell(outcome.why)
            }
            sending = false
            if (isDestroyed) this@BotVoiceActivity.link?.close()
        }
    }

    /** Say it in the sheet, or over what the user went on to once the sheet is closed. */
    private fun tell(note: String) {
        if (isDestroyed) Toast.makeText(applicationContext, "${config?.botName}: $note", Toast.LENGTH_LONG).show()
        else say(note)
    }

    private fun awaitReply(config: WidgetConfig, connected: BotLink, baseline: String?) {
        val app = application as TsumugiApplication
        val store = BotWidgets.store(app)
        BotSpeaker.stop(widgetId, automaticOnly = true)
        val sent = System.currentTimeMillis()
        val id = widgetId
        if (!store.armAutoRead(widgetId, config, sent, baseline)) return
        if (config.machine in app.notificationWatches) {
            link = null
            connected.keep()
            // The background connection tells of the reply; one written before the wait began is read here.
            MainScope().launch {
                val started = System.currentTimeMillis()
                val read = connected.read(config.project, config.bot)
                connected.close()
                if (read is BotReplyOutcome.Read) BotWidgets.show(app, listOf(id), config, started, read)
            }
        } else {
            try {
                BotSpeechService.waitForReply(this, widgetId, sent)
            } catch (_: IllegalStateException) {
                // Android may have backgrounded the sheet while the host was acknowledging the send.
                store.cancelAutoRead(widgetId)
                Toast.makeText(app, "Could not wait for a reply", Toast.LENGTH_SHORT).show()
            }
        }
    }

    override fun onStart() {
        super.onStart()
        BotSpeaker.talking = true
        link?.keep()
    }

    override fun onResume() {
        super.onResume()
        BotWidgets.renewAutoRead(this, widgetId)
    }

    override fun onStop() {
        super.onStop()
        BotSpeaker.talking = false
        link?.release()
        dictation?.background()
        if (counting) {
            stopCountdown()
            claim(draft.claimed())
        }
    }

    override fun onDestroy() {
        dictation?.leave()
        engine?.destroy()
        correction?.cancel()
        scope.cancel()
        // What is being sent closes it.
        if (!sending) link?.close()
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
                    var autoRead by remember { mutableStateOf(BotWidgets.store(this@BotVoiceActivity).cache(widgetId)?.autoRead ?: AutoReadMode.Off) }
                    DisposableEffect(widgetId) {
                        val unregister = BotWidgets.observeAutoRead(this@BotVoiceActivity, widgetId) { autoRead = it }
                        onDispose { unregister() }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        BotPictureIcon(config.machine, config.bot, BOT_ICON_TITLE_DP)
                        Text(
                            "${config.botName} · ${config.projectName}", Modifier.weight(1f),
                            style = MaterialTheme.typography.titleMedium,
                        )
                        FilterChip(
                            selected = autoRead != AutoReadMode.Off,
                            onClick = { BotWidgets.toggleAutoRead(this@BotVoiceActivity, widgetId) },
                            enabled = !sending,
                            label = { Text(autoRead.label) },
                        )
                    }
                    val listening = dictation
                    if (listening != null) DictationPanel(listening, compactHeight = false) else Editor()
                    draft.note?.let { Caption(it) }
                }
            }
        }
    }

    @Composable
    private fun Editor() {
        OutlinedTextField(
            draft.text,
            onValueChange = {
                stopCountdown()
                claim(draft.edited(it))
            },
            Modifier.fillMaxWidth().heightIn(max = 200.dp),
            placeholder = { Text("Message") },
            enabled = !sending,
        )
        if (draft.correcting) Caption("Correcting what was heard…")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (counting) {
                Caption("Sending in a moment…", Modifier.weight(1f))
                TextButton(onClick = {
                    claim(draft.claimed())
                    stopCountdown()
                }) { Text("Cancel") }
            } else {
                Box(Modifier.weight(1f))
                TextButton(onClick = ::finish, enabled = !sending) { Text("Close") }
            }
            Button(onClick = ::send, enabled = !sending && draft.text.isNotBlank()) {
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
