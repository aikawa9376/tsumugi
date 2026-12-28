package io.github.aikawa9376.tsumugi.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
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
private const val OFFER = "bot_speech_offer"

/** How long a connection is held for the reply alone, where no background connection watches the machine. */
private const val HOLD_MS = 30 * 60_000L

internal fun Context.speechNotification(id: Int, title: String, waiting: Boolean): Notification {
    getSystemService(NotificationManager::class.java).createNotificationChannel(
        NotificationChannel(CHANNEL, "Reading replies", NotificationManager.IMPORTANCE_LOW),
    )
    val action = if (waiting) "Cancel" else "Stop"
    return Notification.Builder(this, CHANNEL)
        .setSmallIcon(R.drawable.tsumugi_mark)
        .setContentTitle(title)
        .apply {
            BotWidgets.store(this@speechNotification).cache(id)?.config?.let { config ->
                this@speechNotification.botIcon(config.machine, config.bot)?.let { setLargeIcon(it) }
            }
        }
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
    private var waiting = automatic && service != null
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

    private fun start(reply: BotReplyOutcome.Read?) {
        current = this
        if (reply != null) return announce(reply)
        BotWidgets.render(app, id)
        if (waiting) main.postDelayed(timeout, HOLD_MS)
        val connected = BotLink(app, config.machine)
        link = connected
        scope.launch {
            if (waiting) {
                connected.follow(config) { initial -> fetch(connected, initial) }
                stop()
            } else {
                fetch(connected, false)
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
        if (initial && read is BotReplyOutcome.Read && read.previous == null &&
            read.reply == store.cache(id)?.pendingBaseline &&
            read.chat?.let { sessionStatus(it).tone } != StatusTone.Error
        ) return
        BotWidgets.show(app, listOf(id), config, started, read)
        if (!automatic) {
            val reply = (read as? BotReplyOutcome.Read)?.reply ?: store.cache(id)?.markdown
            speak(reply.orEmpty(), reading)
        }
    }

    /** Speak the reply that came by itself. */
    private fun announce(read: BotReplyOutcome.Read) {
        waiting = false
        replySession = read.chat?.let { SessionKey(config.machine, it.session) }
        main.removeCallbacks(timeout)
        scope.cancel()
        link?.close()
        link = null
        val notice = app.speechNotification(id, "Reading ${config.botName}'s reply", false)
        val tag = if (service == null) DIRECT else null
        app.getSystemService(NotificationManager::class.java).notify(tag, SPEECH_NOTIFICATION, notice)
        BotWidgets.render(app, id)
        speak(read.reply.orEmpty(), reading)
    }

    /** It could not be read by itself, as where Android lets nothing play from the background: a tap plays it. */
    private fun offer() {
        val notice = Notification.Builder(app, CHANNEL)
            .setSmallIcon(R.drawable.tsumugi_mark)
            .setContentTitle("New reply from ${config.botName}")
            .setContentText("Tap to listen")
            .apply { app.botIcon(config.machine, config.bot)?.let { setLargeIcon(it) } }
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setContentIntent(BotSpeechService.playing(app, id))
            .setAutoCancel(true)
            .build()
        app.getSystemService(NotificationManager::class.java).notify(OFFER, id, notice)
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
                if (status != TextToSpeech.SUCCESS) return@post failed(turn)
                if (automatic && (visible || inCall)) return@post finished(turn)
                if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                    return@post failed(turn)
                }
                engine.setAudioAttributes(sound)
                engine.language = Locale.getDefault()
                val speech = BotSpeechTurn(turn, pieces.lastIndex)
                engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                    private fun progress(event: SpeechEvent, id: String?) {
                        main.post {
                            if (!speech.ends(reading, event, id)) return@post
                            if (event == SpeechEvent.Error) failed(turn) else finished(turn)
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
                    if (spoken != TextToSpeech.SUCCESS) return@post failed(turn)
                }
            }
        }
    }

    private fun failed(turn: Int) {
        if (automatic && turn == reading) offer()
        finished(turn)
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
        // After whatever ended this one began its own.
        main.post { playQueued() }
    }

    companion object {
        private var current: BotSpeaker? = null
        val speaking get() = current?.id

        /** The newest reply of each widget that came while it could not be read, in the order they came. */
        private val queued = linkedMapOf<Int, () -> Unit>()

        /** The Talk sheet is open: its microphone would hear a reply that begins by itself. */
        var talking = false
            set(value) {
                field = value
                playQueued()
            }

        private fun playQueued() {
            if (current == null && !talking) queued.keys.firstOrNull()?.let { queued.remove(it) }?.invoke()
        }

        /** Whether there was a wait or a reading of the widget to stop. */
        fun stop(id: Int, automaticOnly: Boolean = false): Boolean {
            queued.remove(id)
            val speaker = current?.takeIf { it.id == id && (!automaticOnly || it.automatic) } ?: return false
            speaker.stop()
            return true
        }

        fun destroyed(service: Service) {
            current?.takeIf { it.service === service }?.stop()
        }

        /** Whether what was just read of the bot is to be spoken on this device now. */
        fun judge(
            context: Context, store: WidgetStore, id: Int, config: WidgetConfig, started: Long, read: BotReplyOutcome.Read,
        ): AutoRead {
            val app = context.applicationContext as TsumugiApplication
            if (read.reply == null && read.previous != null) queued.remove(id)
            val audio = app.getSystemService(AudioManager::class.java)
            val notices = app.getSystemService(NotificationManager::class.java)
            val tone = read.chat?.let { sessionStatus(it).tone }
            val session = read.chat?.let { SessionKey(config.machine, it.session) }
            return store.consumeAutoRead(
                id, config, started, System.currentTimeMillis(), read.reply,
                working = read.chat?.inTurn == true,
                call = audio.mode == AudioManager.MODE_IN_CALL || audio.mode == AudioManager.MODE_IN_COMMUNICATION,
                visible = session != null && app.visibleSession == session,
                quiet = audio.ringerMode != AudioManager.RINGER_MODE_NORMAL ||
                    notices.currentInterruptionFilter > NotificationManager.INTERRUPTION_FILTER_ALL,
                failed = tone == StatusTone.Error,
            )
        }

        fun play(context: Context, id: Int, config: WidgetConfig, read: BotReplyOutcome.Read) {
            val now = current
            when {
                talking -> queued[id] = { play(context, id, config, read) }
                now == null -> speaker(context, id, config, automatic = true).start(read)
                now.waiting && now.id == id -> now.announce(read)
                now.waiting -> {
                    now.stop()
                    speaker(context, id, config, automatic = true).start(read)
                }
                // Listen was tapped, and is about to speak this very reply.
                now.id == id && now.link != null -> Unit
                else -> queued[id] = { play(context, id, config, read) }
            }
        }

        /** The reply this widget waited for is not to be spoken. */
        fun skip(id: Int) {
            current?.takeIf { it.waiting && it.id == id }?.stop()
        }

        /** Read the latest reply, or hold a connection until the next one when it [waits]. */
        fun begin(context: Context, id: Int, config: WidgetConfig, waits: Boolean, service: Service, startId: Int) {
            queued.remove(id)
            current?.stop()
            speaker(context, id, config, waits, service, startId).start(null)
        }

        private fun speaker(
            context: Context, id: Int, config: WidgetConfig, automatic: Boolean, service: Service? = null, startId: Int = 0,
        ) = BotSpeaker(context.applicationContext as TsumugiApplication, id, config, automatic, service, startId)
    }
}

internal enum class SpeechEvent { Done, Error, Stop }

internal class BotSpeechTurn(private val turn: Int, private val lastIndex: Int) {
    fun ends(current: Int, event: SpeechEvent, id: String?): Boolean =
        current == turn && (event != SpeechEvent.Done || id == "$turn:$lastIndex")
}
