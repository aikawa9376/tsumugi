package io.github.aikawa9376.tsumugi.android

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.content.Intent
import android.net.Uri
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome

private const val STOP_SPEECH = "io.github.aikawa9376.tsumugi.STOP_REPLY"
private const val REFRESH = "io.github.aikawa9376.tsumugi.REFRESH_WIDGET"

/** A receiver has about ten seconds; what is not read by then is out of reach. */
private const val REFRESH_MS = 9_000L

class BotWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        for (id in ids) BotWidgets.render(context, id)
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        val store = BotWidgets.store(context)
        for (id in ids) store.remove(id)
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != REFRESH && intent.action != STOP_SPEECH) return super.onReceive(context, intent)
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        if (intent.action == STOP_SPEECH) {
            if (BotSpeechService.speaking == id) {
                context.stopService(Intent(context, BotSpeechService::class.java))
            } else {
                BotWidgets.render(context, id)
            }
            return
        }
        val (config, ids) = BotWidgets.store(context).reads(listOf(id)).entries.singleOrNull() ?: return
        val started = System.currentTimeMillis()
        val pending = goAsync()
        val app = context.applicationContext
        val link = BotLink(app, config.machine)
        MainScope().launch {
            try {
                val read = withTimeoutOrNull(REFRESH_MS) { link.read(config.project, config.bot) }
                BotWidgets.show(
                    app, ids, config, started, read ?: BotReplyOutcome.Failed("The work machine is out of reach"),
                )
            } finally {
                link.close()
                pending.finish()
            }
        }
    }

    internal companion object {
        fun refreshing(context: Context, id: Int) = broadcast(context, id, REFRESH)
        fun stopping(context: Context, id: Int) = broadcast(context, id, STOP_SPEECH)

        private fun broadcast(context: Context, id: Int, action: String): PendingIntent {
            val intent = Intent(context, BotWidgetProvider::class.java)
                .setAction(action)
                .setData(Uri.parse("tsumugi://widget/$id"))
                .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
            return PendingIntent.getBroadcast(
                context, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }
    }
}
