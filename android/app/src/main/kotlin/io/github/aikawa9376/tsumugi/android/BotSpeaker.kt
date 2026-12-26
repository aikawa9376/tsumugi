package io.github.aikawa9376.tsumugi.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import java.util.Locale
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

private const val CHANNEL = "bot_speech"
internal const val SPEECH_NOTIFICATION = 3
private const val DIRECT = "bot_speech"

internal fun Context.speechNotification(id: Int, title: String, waiting: Boolean): Notification {
    getSystemService(NotificationManager::class.java).createNotificationChannel(
        NotificationChannel(CHANNEL, "Reading replies", NotificationManager.IMPORTANCE_LOW),
    )
    val action = if (waiting) "Cancel" else "Stop"
    return Notification.Builder(this, CHANNEL)
        .setSmallIcon(R.drawable.tsumugi_mark)
        .setContentTitle(title)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setOngoing(true)
        .addAction(Notification.Action.Builder(null, action, BotWidgetProvider.stopping(this, id)).build())
        .build()
}

/** One main-thread owner for the wait, the engine and all callbacks of a reading. */
internal class BotSpeaker private constructor(
    private val app: TsumugiApplication,
    private val id: Int,
    private val config: WidgetConfig,
    private val automatic: Boolean,
    private val service: Service?,
    private val startId: Int,
) {
    private val main = Handler(Looper.getMainLooper())
    private val scope = MainScope()
    private var tts: TextToSpeech? = null
    private var link: BotLink? = null
    private var waiting = automatic
    private val timeout = Runnable { stop() }
    private val audio = app.getSystemService(AudioManager::class.java)
    private var reading = 0
    private var replySession: SessionKey? = null
    private val inCall get() = audio.mode == AudioManager.MODE_IN_CALL || audio.mode == AudioManager.MODE_IN_COMMUNICATION
    private val visible get() = replySession != null && app.visibleSession == replySession

    private val sound = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()

    /** Quiets music while it reads, and ends the reading for a call or another player. */
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        .setAudioAttributes(sound)
        .setWillPauseWhenDucked(false)
        .setOnAudioFocusChangeListener { change ->
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) stop()
        }
        .build()

    private fun start(sent: Long?, existing: BotLink?) {
        current = this
        BotWidgets.render(app, id)
        if (sent != null) {
            main.postDelayed(timeout, (AUTO_READ_MS - (System.currentTimeMillis() - sent)).coerceIn(0L, AUTO_READ_MS))
        }
        val connected = existing ?: BotLink(app, config.machine)
        link = connected
        scope.launch {
            if (automatic && service != null) {
                connected.follow(config) { initial -> fetch(connected, initial) }
                stop()
            } else {
                fetch(connected, automatic)
                connected.close()
                link = null
            }
        }
    }

    private suspend fun fetch(connected: BotLink, initial: Boolean) {
        val started = System.currentTimeMillis()
        val read = connected.read(config.project, config.bot)
        if (current !== this || automatic && !waiting) return
        val store = BotWidgets.store(app)
        if (!store.accepts(id, config, started)) {
            if (!automatic) stop()
            return
        }
        // The snapshot just after sending may still describe the previous idle turn.
        if (initial && read is BotReplyOutcome.Read && read.reply == store.cache(id)?.pendingBaseline &&
            read.chat?.let { sessionStatus(it).tone } != StatusTone.Error
        ) return
        BotWidgets.show(app, listOf(id), config, started, read)
        if (!automatic) {
            val reply = (read as? BotReplyOutcome.Read)?.reply ?: store.cache(id)?.markdown
            speak(reply.orEmpty(), reading)
        }
    }

    private fun receive(started: Long, read: BotReplyOutcome) {
        val result = read as? BotReplyOutcome.Read
        val chat = result?.chat
        replySession = chat?.let { SessionKey(config.machine, it.session) }
        val tone = chat?.let { sessionStatus(it).tone }
        val reply = result?.reply?.takeUnless { tone == StatusTone.Error }
        when (BotWidgets.store(app).consumeAutoRead(
            id, config, started, System.currentTimeMillis(), reply, tone == StatusTone.Working, inCall, visible,
        )) {
            AutoRead.Wait -> return
            AutoRead.Skip -> stop()
            AutoRead.Play -> {
                waiting = false
                main.removeCallbacks(timeout)
                scope.cancel()
                link?.close()
                link = null
                val notice = app.speechNotification(id, "Reading ${config.botName}'s reply", false)
                if (service == null) {
                    app.getSystemService(NotificationManager::class.java).notify(DIRECT, SPEECH_NOTIFICATION, notice)
                } else {
                    service.startForeground(SPEECH_NOTIFICATION, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
                }
                speak(reply.orEmpty(), reading)
            }
        }
    }

    private fun speak(reply: String, turn: Int) {
        val japanese = Locale.getDefault().language == "ja"
        val words = speechText(
            reply,
            code = if (japanese) "コードブロック" else "code block",
            link = if (japanese) "のリンク" else "link",
        )
        val pieces = speechPieces(words, TextToSpeech.getMaxSpeechInputLength() - 1)
        if (pieces.isEmpty()) return finished(turn)
        tts = TextToSpeech(app) { status ->
            main.post {
                val engine = tts
                if (turn != reading || engine == null) return@post
                if (status != TextToSpeech.SUCCESS) return@post finished(turn)
                if (automatic && (visible || inCall)) return@post finished(turn)
                if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return@post finished(turn)
                engine.setAudioAttributes(sound)
                engine.language = Locale.getDefault()
                val speech = BotSpeechTurn(turn, pieces.lastIndex)
                engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                    private fun progress(event: SpeechEvent, id: String?) {
                        main.post {
                            if (speech.ends(reading, event, id)) finished(turn)
                        }
                    }

                    override fun onStart(utteranceId: String?) = Unit
                    override fun onDone(utteranceId: String?) = progress(SpeechEvent.Done, utteranceId)
                    override fun onStop(utteranceId: String?, interrupted: Boolean) =
                        progress(SpeechEvent.Stop, utteranceId)

                    override fun onError(utteranceId: String?, errorCode: Int) =
                        progress(SpeechEvent.Error, utteranceId)

                    @Deprecated("The older callback, which some engines still call")
                    override fun onError(utteranceId: String?) = progress(SpeechEvent.Error, utteranceId)
                })
                pieces.forEachIndexed { index, piece ->
                    val spoken = engine.speak(piece, TextToSpeech.QUEUE_ADD, null, "$turn:$index")
                    if (spoken != TextToSpeech.SUCCESS) return@post finished(turn)
                }
            }
        }
    }

    private fun finished(turn: Int) {
        if (turn == reading) stop()
    }

    private fun stop() {
        if (current !== this) return
        current = null
        reading++
        main.removeCallbacks(timeout)
        scope.cancel()
        link?.close()
        if (waiting) BotWidgets.store(app).cancelAutoRead(id)
        tts?.stop()
        tts?.shutdown()
        tts = null
        audio.abandonAudioFocusRequest(focus)
        if (service == null) app.getSystemService(NotificationManager::class.java).cancel(DIRECT, SPEECH_NOTIFICATION)
        else service.stopSelf(startId)
        BotWidgets.render(app, id)
    }

    companion object {
        private var current: BotSpeaker? = null
        val speaking get() = current?.id

        fun stop(id: Int, automaticOnly: Boolean = false) {
            current?.takeIf { it.id == id && (!automaticOnly || it.automatic) }?.stop()
        }

        fun destroyed(service: Service) {
            current?.takeIf { it.service === service }?.stop()
        }

        fun receive(id: Int, config: WidgetConfig, started: Long, read: BotReplyOutcome) {
            current?.takeIf { it.waiting && it.id == id && it.config.target == config.target }?.receive(started, read)
        }

        fun begin(
            context: Context, id: Int, config: WidgetConfig, sent: Long?,
            service: Service? = null, startId: Int = 0, existing: BotLink? = null,
        ) {
            current?.stop()
            val app = context.applicationContext as TsumugiApplication
            BotSpeaker(app, id, config, sent != null, service, startId).start(sent, existing)
        }
    }
}

internal enum class SpeechEvent { Done, Error, Stop }

internal class BotSpeechTurn(private val turn: Int, private val lastIndex: Int) {
    fun ends(current: Int, event: SpeechEvent, id: String?): Boolean =
        current == turn && (event != SpeechEvent.Done || id == "$turn:$lastIndex")
}
