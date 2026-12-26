package io.github.aikawa9376.tsumugi.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import java.util.Locale
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

private const val PLAY = "io.github.aikawa9376.tsumugi.PLAY_REPLY"
private const val CHANNEL = "bot_speech"
private const val NOTIFICATION = 3

/** Reads one bot's latest reply aloud, for as long as that takes. Started only by a tap. */
class BotSpeechService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var scope = MainScope()
    private var tts: TextToSpeech? = null
    private var link: BotLink? = null

    private val sound = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()

    /** Quiets music while it reads, and ends the reading for a call or another player. */
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        .setAudioAttributes(sound)
        .setWillPauseWhenDucked(false)
        .setOnAudioFocusChangeListener { change ->
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) stopSelf()
        }
        .build()

    /** Counts what is being read; what belongs to one before is dropped. */
    private var reading = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        val config = id?.let { BotWidgets.store(this).cache(it)?.config }
        if (intent?.action != PLAY || id == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        silence()
        val before = speaking
        speaking = id
        // Android ends a foreground start that never shows its notification, so it comes first.
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Reading replies", NotificationManager.IMPORTANCE_LOW),
        )
        startForeground(
            NOTIFICATION,
            Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.tsumugi_mark)
                .setContentTitle(config?.let { "Reading ${it.botName}'s reply" } ?: "Reading a reply")
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .addAction(Notification.Action.Builder(null, "Stop", BotWidgetProvider.stopping(this, id)).build())
                .build(),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
        if (config == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        before?.let { BotWidgets.render(this, it) }
        BotWidgets.render(this, id)
        val turn = reading
        val started = System.currentTimeMillis()
        val connected = BotLink(this, config.machine)
        link = connected
        scope.launch {
            val read = connected.read(config.project, config.bot)
            connected.close()
            if (turn != reading) return@launch
            val store = BotWidgets.store(this@BotSpeechService)
            if (!store.accepts(id, config, started)) return@launch finished(turn)
            BotWidgets.show(this@BotSpeechService, listOf(id), config, started, read)
            val reply = (read as? BotReplyOutcome.Read)?.reply ?: store.cache(id)?.markdown
            speak(reply.orEmpty(), turn)
        }
        return START_NOT_STICKY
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
        tts = TextToSpeech(this) { status ->
            main.post {
                val engine = tts
                if (turn != reading || engine == null) return@post
                if (status != TextToSpeech.SUCCESS) return@post finished(turn)
                val audio = getSystemService(AudioManager::class.java)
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
        if (turn != reading) return
        // More callbacks can arrive before Android destroys the service.
        reading++
        stopSelf()
    }

    private fun silence() {
        reading++
        link?.close()
        link = null
        tts?.stop()
        tts?.shutdown()
        tts = null
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
    }

    override fun onDestroy() {
        silence()
        scope.cancel()
        val before = speaking
        speaking = null
        before?.let { BotWidgets.render(this, it) }
        super.onDestroy()
    }

    internal companion object {
        /** The widget whose reply is being read; none while silent. */
        var speaking: Int? = null
            private set

        private fun intent(context: Context, action: String, id: Int) = Intent(context, BotSpeechService::class.java)
            .setAction(action)
            .setData(Uri.parse("tsumugi://widget/$id/listen"))
            .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)

        fun playing(context: Context, id: Int): PendingIntent = PendingIntent.getForegroundService(
            context, id, intent(context, PLAY, id), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}

internal enum class SpeechEvent { Done, Error, Stop }

internal class BotSpeechTurn(private val turn: Int, private val lastIndex: Int) {
    fun ends(current: Int, event: SpeechEvent, id: String?): Boolean =
        current == turn && (event != SpeechEvent.Done || id == "$turn:$lastIndex")
}
