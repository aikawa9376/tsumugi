package io.github.aikawa9376.tsumugi.android

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.os.Build
import android.view.View
import android.widget.RemoteViews
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import io.github.aikawa9376.tsumugi.core.SessionEntry

private const val PREFERENCES = "bot_widgets"
private const val TRIGGER_ON = "trigger.on"
private const val TRIGGER_PHRASE = "trigger.phrase"
internal const val DEFAULT_TRIGGER = "送信して"

private val WidgetCache.offlineReason get() = error ?: "Out of reach. Tap ↻ to try again."

internal fun widgetErrorBanner(cache: WidgetCache): String? =
    if (cache.state == WidgetState.Offline && cache.reply != null) cache.offlineReason else null

private class PreferenceValues(private val preferences: SharedPreferences) : KeyValues {
    override fun get(key: String): String? = preferences.getString(key, null)
    override fun keys(): Set<String> = preferences.all.keys
    override fun put(changes: Map<String, String?>) {
        val editor = preferences.edit()
        for ((key, value) in changes) if (value == null) editor.remove(key) else editor.putString(key, value)
        editor.apply()
    }
}

/** The widgets on the home screen: what they keep, and drawing them. Main thread only. */
internal object BotWidgets {
    private fun preferences(context: Context) = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    fun store(context: Context) = WidgetStore(PreferenceValues(preferences(context)))

    /** The phrase that sends what was dictated; none while it is off, as it is to begin with. */
    fun trigger(context: Context): String? = preferences(context).takeIf { it.getBoolean(TRIGGER_ON, false) }
        ?.getString(TRIGGER_PHRASE, DEFAULT_TRIGGER)

    fun triggerPhrase(context: Context): String =
        preferences(context).getString(TRIGGER_PHRASE, DEFAULT_TRIGGER) ?: DEFAULT_TRIGGER

    fun setTrigger(context: Context, on: Boolean, phrase: String) {
        preferences(context).edit().putBoolean(TRIGGER_ON, on).putString(TRIGGER_PHRASE, phrase).apply()
    }

    /** Draw what a machine lists on its widgets, and return those whose bot's reply is to be read. */
    fun take(context: Context, machine: String, sessions: List<SessionEntry>): List<Int> {
        val changes = store(context).take(machine, sessions, System.currentTimeMillis())
        for (change in changes) render(context, change.id)
        return changes.filter { it.needsReply }.map { it.id }
    }

    /** Keep and draw what was read of the bot of widget [id]. */
    fun show(context: Context, id: Int, read: BotReplyOutcome) {
        when (read) {
            is BotReplyOutcome.Read -> store(context).read(id, read.chat, read.reply, System.currentTimeMillis())
            is BotReplyOutcome.Failed -> store(context).offline(id, read.why)
        }
        render(context, id)
    }

    fun render(context: Context, id: Int) {
        val cache = store(context).cache(id) ?: return
        val views = RemoteViews(context.packageName, R.layout.widget_bot)
        val config = cache.config
        views.setTextViewText(R.id.widget_bot, config.botName)
        views.setTextViewText(R.id.widget_project, config.projectName)
        val (label, color) = when (cache.state) {
            WidgetState.Working -> "Working" to R.color.widget_working
            WidgetState.Waiting -> "Waiting" to R.color.widget_attention
            WidgetState.Idle -> "Idle" to R.color.widget_idle
            WidgetState.Error -> "Error" to R.color.widget_error
            WidgetState.Offline -> "Offline" to R.color.widget_offline
        }
        views.setTextViewText(R.id.widget_state, "● $label")
        views.setTextColor(R.id.widget_state, context.getColor(color))
        val banner = widgetErrorBanner(cache)
        views.setTextViewText(R.id.widget_error, banner.orEmpty())
        views.setViewVisibility(R.id.widget_error, if (banner == null) View.GONE else View.VISIBLE)
        showReply(
            context, views, id, config,
            cache.reply ?: if (cache.state == WidgetState.Offline) {
                cache.offlineReason
            } else {
                "No reply yet."
            },
        )
        val speaking = BotSpeechService.speaking == id
        views.setTextViewText(R.id.widget_listen_label, if (speaking) "Stop" else context.getString(R.string.widget_listen))
        views.setImageViewResource(
            R.id.widget_listen_icon, if (speaking) R.drawable.ic_player_stop else R.drawable.ic_volume,
        )
        views.setOnClickPendingIntent(R.id.widget_header, openBot(context, id, config))
        views.setOnClickPendingIntent(R.id.widget_talk, activity(context, id, BotVoiceActivity.intent(context, id)))
        views.setOnClickPendingIntent(
            R.id.widget_listen,
            if (speaking) BotWidgetProvider.stopping(context, id) else BotSpeechService.playing(context, id),
        )
        views.setOnClickPendingIntent(R.id.widget_refresh, BotWidgetProvider.refreshing(context, id))
        views.setViewVisibility(R.id.widget_refresh, View.VISIBLE)
        AppWidgetManager.getInstance(context).updateAppWidget(id, views)
    }

    /** The reply as a list of one, which scrolls; its first lines before Android 12. */
    private fun showReply(context: Context, views: RemoteViews, id: Int, config: WidgetConfig, reply: String) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            views.setViewVisibility(R.id.widget_replies, View.GONE)
            views.setViewVisibility(R.id.widget_reply, View.VISIBLE)
            views.setTextViewText(R.id.widget_reply, reply)
            views.setOnClickPendingIntent(R.id.widget_reply, openBot(context, id, config))
            return
        }
        val row = RemoteViews(context.packageName, R.layout.widget_reply)
        row.setTextViewText(R.id.widget_reply_text, reply)
        row.setOnClickFillInIntent(R.id.widget_reply_text, Intent())
        views.setRemoteAdapter(
            R.id.widget_replies, RemoteViews.RemoteCollectionItems.Builder().addItem(0, row).build(),
        )
        // What a row adds to is filled in when tapped, so it cannot be immutable; it names its activity.
        views.setPendingIntentTemplate(
            R.id.widget_replies,
            PendingIntent.getActivity(
                context, id, openIntent(context, config).setIdentifier(FROM_REPLY),
                PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            ),
        )
    }

    private fun openIntent(context: Context, config: WidgetConfig) = Intent(context, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        .setAction(OPEN_BOT)
        .setData(botUri(config))

    private fun openBot(context: Context, id: Int, config: WidgetConfig): PendingIntent =
        activity(context, id, openIntent(context, config))

    private fun activity(context: Context, id: Int, intent: Intent): PendingIntent =
        PendingIntent.getActivity(context, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
}

/** Sets the intent a tap on the reply sends apart from the header's, which Android would take for one. */
private const val FROM_REPLY = "reply"
internal const val OPEN_BOT = "io.github.aikawa9376.tsumugi.OPEN_BOT"

internal data class BotTarget(val machine: String, val project: String, val bot: String)

private fun botUri(config: WidgetConfig): Uri = Uri.Builder().scheme("tsumugi").authority("bot")
    .appendPath(config.machine).appendPath(config.project).appendPath(config.bot).build()

internal fun Intent.botTarget(): BotTarget? {
    if (action != OPEN_BOT) return null
    val uri = data ?: return null
    if (uri.scheme != "tsumugi" || uri.authority != "bot" || uri.pathSegments.size != 3) return null
    val (machine, project, bot) = uri.pathSegments
    return BotTarget(machine, project, bot)
}
