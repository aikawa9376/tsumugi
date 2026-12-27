package io.github.aikawa9376.tsumugi.android

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome

private const val STOP_SPEECH = "io.github.aikawa9376.tsumugi.STOP_REPLY"
private const val TOGGLE_AUTO_READ = "io.github.aikawa9376.tsumugi.TOGGLE_AUTO_READ"
private const val REFRESH = "io.github.aikawa9376.tsumugi.REFRESH_WIDGET"

/** A receiver has about ten seconds; what is not read by then is out of reach. */
private const val REFRESH_MS = 9_000L

class BotWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        for (id in ids) BotWidgets.render(context, id)
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        BotWidgets.render(context, id)
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        val store = BotWidgets.store(context)
        for (id in ids) {
            BotSpeaker.stop(id)
            store.remove(id)
        }
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action !in setOf(REFRESH, STOP_SPEECH, TOGGLE_AUTO_READ)) return super.onReceive(context, intent)
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        if (intent.action == TOGGLE_AUTO_READ) return BotWidgets.toggleAutoRead(context, id)
        if (intent.action == STOP_SPEECH) {
            // Without one, the app was closed while it waited or read.
            if (!BotSpeaker.stop(id)) BotWidgets.store(context).cancelAutoRead(id)
            BotWidgets.render(context, id)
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
        fun toggling(context: Context, id: Int) = broadcast(context, id, TOGGLE_AUTO_READ)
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
