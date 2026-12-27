package io.github.aikawa9376.tsumugi.android

import android.app.PendingIntent
import android.app.Service
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.IBinder

private const val PLAY = "io.github.aikawa9376.tsumugi.PLAY_REPLY"
private const val WAIT = "io.github.aikawa9376.tsumugi.WAIT_REPLY"
private const val SENT = "sent"

class BotSpeechService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
            ?: return START_NOT_STICKY.also { stopSelf(startId) }
        val cache = BotWidgets.store(this).cache(id)
        val sent = if (intent.action == WAIT) intent.getLongExtra(SENT, -1L) else null
        val name = cache?.config?.botName.orEmpty()
        val title = if (sent == null) "Reading $name's reply" else "Waiting for $name…"
        startForeground(
            SPEECH_NOTIFICATION, speechNotification(id, title, sent != null),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
        if (cache == null || sent != null && cache.pendingAutoReadAtMs != sent) {
            stopSelf(startId)
        } else {
            BotSpeaker.begin(this, id, cache.config, waits = sent != null, service = this, startId = startId)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        BotSpeaker.destroyed(this)
        super.onDestroy()
    }

    internal companion object {
        fun waitForReply(context: Context, id: Int, sent: Long) {
            context.startForegroundService(intent(context, WAIT, id).putExtra(SENT, sent))
        }

        private fun intent(context: Context, action: String, id: Int) = Intent(context, BotSpeechService::class.java)
            .setAction(action)
            .setData(Uri.parse("tsumugi://widget/$id/listen"))
            .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)

        fun playing(context: Context, id: Int): PendingIntent = PendingIntent.getForegroundService(
            context, id, intent(context, PLAY, id), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
