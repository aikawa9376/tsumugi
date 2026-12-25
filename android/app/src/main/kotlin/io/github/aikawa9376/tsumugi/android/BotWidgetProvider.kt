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
        if (intent.action != REFRESH) return super.onReceive(context, intent)
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        val config = BotWidgets.store(context).cache(id)?.config ?: return
        val pending = goAsync()
        val app = context.applicationContext
        val link = BotLink(app, config.machine)
        MainScope().launch {
            try {
                val read = withTimeoutOrNull(REFRESH_MS) { link.read(config.project, config.bot) }
                BotWidgets.show(app, id, read ?: BotReplyOutcome.Failed("The work machine is out of reach"))
            } finally {
                link.close()
                pending.finish()
            }
        }
    }

    internal companion object {
        fun refreshing(context: Context, id: Int): PendingIntent {
            val intent = Intent(context, BotWidgetProvider::class.java)
                .setAction(REFRESH)
                .setData(Uri.parse("tsumugi://widget/$id"))
                .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
            return PendingIntent.getBroadcast(
                context, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }
    }
}
