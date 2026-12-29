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
import android.widget.Toast
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.WorkWatch
import io.github.aikawa9376.tsumugi.core.markdown

private const val PREFERENCES = "bot_widgets"
private const val TRIGGER_ON = "trigger.on"
private const val TRIGGER_PHRASE = "trigger.phrase"
internal const val DEFAULT_TRIGGER = "送信して"

private val WidgetCache.problem get() = error ?: if (state == WidgetState.Offline) {
    "Out of reach. Tap ↻ to try again."
} else null

internal fun widgetErrorBanner(cache: WidgetCache): String? =
    if (cache.reply != null || cache.previous != null) cache.problem else null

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

    fun toggleAutoRead(context: Context, id: Int) {
        val mode = store(context).toggleAutoRead(id)
        BotSpeaker.stop(id, automaticOnly = true)
        val watched = BackgroundNotifications.enabled(context)
        renewAutoRead(context, id)
        val note = if (mode == AutoReadMode.All && !watched) {
            ". Turn on background notifications to hear them while the app is closed."
        } else ""
        Toast.makeText(context.applicationContext, mode.told + note, Toast.LENGTH_LONG).show()
        render(context, id)
    }

    /**
     * Start the background connection again while the user acts: Android lets a service it brought
     * back by itself play nothing from the background.
     */
    fun renewAutoRead(context: Context, id: Int) {
        val mode = store(context).cache(id)?.autoRead ?: AutoReadMode.Off
        if (mode != AutoReadMode.Off && BackgroundNotifications.enabled(context)) {
            BackgroundNotifications.sync(context, hasMachines = true)
        }
    }

    fun observeAutoRead(context: Context, id: Int, changed: (AutoReadMode) -> Unit): () -> Unit {
        val prefs = preferences(context)
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ ->
            changed(store(context).cache(id)?.autoRead ?: AutoReadMode.Off)
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        changed(store(context).cache(id)?.autoRead ?: AutoReadMode.Off)
        return { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }

    fun take(
        context: Context, machine: String, sessions: List<SessionEntry>, generation: String? = null, setup: Int? = null,
    ): Map<WidgetConfig, List<Int>> {
        val store = store(context)
        val changes = store.take(machine, sessions, System.currentTimeMillis(), generation)
        for (change in changes) render(context, change.id)
        if (setup != null && changes.none { it.id == setup }) render(context, setup)
        return store.reads(changes.filter { it.needsReply }.map { it.id }, setup)
    }

    fun show(
        context: Context, ids: List<Int>, config: WidgetConfig, started: Long,
        read: BotReplyOutcome, generation: String? = null,
    ) {
        val store = store(context)
        for (id in ids) {
            if (!store.accepts(id, config, started)) continue
            val spoken = (read as? BotReplyOutcome.Read)?.let { BotSpeaker.judge(context, store, id, config, started, it) }
            when (read) {
                is BotReplyOutcome.Read -> store.read(id, config, read, started)
                is BotReplyOutcome.Failed -> store.offline(id, config, read.why, started, generation)
            }
            render(context, id)
            if (spoken == AutoRead.Play) BotSpeaker.play(context, id, config, read as BotReplyOutcome.Read)
            else if (spoken == AutoRead.Skip) BotSpeaker.skip(id)
        }
    }

    fun render(context: Context, id: Int) {
        val cache = store(context).cache(id) ?: return
        val views = RemoteViews(context.packageName, R.layout.widget_bot)
        val config = cache.config
        val icon = context.botIcon(config.machine, config.bot, BOT_ICON_INLINE_DP)
        views.setViewVisibility(R.id.widget_picture, if (icon == null) View.GONE else View.VISIBLE)
        if (icon != null) views.setImageViewBitmap(R.id.widget_picture, icon)
        views.setOnClickPendingIntent(R.id.widget_picture, openBot(context, id, config))
        views.setTextViewText(R.id.widget_bot, config.botName)
        views.setTextViewText(R.id.widget_project, config.projectName)
        val (label, color) = when (cache.state) {
            WidgetState.Working -> "Working" to R.color.widget_working
            WidgetState.Background -> "In background" to R.color.widget_working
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
        showReply(context, views, id, cache)
        views.setTextViewText(R.id.widget_talk_label, context.getString(R.string.widget_talk))
        val speaking = BotSpeaker.speaking == id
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
        val auto = R.id.widget_auto_read
        for ((view, mode) in listOf(
            R.id.widget_auto_off to AutoReadMode.Off,
            R.id.widget_auto_talk to AutoReadMode.Talk,
            R.id.widget_auto_all to AutoReadMode.All,
        )) views.setViewVisibility(view, if (cache.autoRead == mode) View.VISIBLE else View.GONE)
        views.setContentDescription(auto, cache.autoRead.told)
        views.setOnClickPendingIntent(auto, BotWidgetProvider.toggling(context, id))
        views.setOnClickPendingIntent(R.id.widget_refresh, BotWidgetProvider.refreshing(context, id))
        views.setViewVisibility(R.id.widget_refresh, View.VISIBLE)
        val manager = AppWidgetManager.getInstance(context)
        val width = manager.getAppWidgetOptions(id).getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH)
        val icons = if (width in 1 until 224) View.GONE else View.VISIBLE
        views.setViewVisibility(R.id.widget_talk_icon, icons)
        views.setViewVisibility(R.id.widget_listen_icon, icons)
        manager.updateAppWidget(id, views)
    }

    private fun showReply(context: Context, views: RemoteViews, id: Int, cache: WidgetCache) {
        val config = cache.config
        val lines = widgetLines(cache, cache.problem ?: "No reply yet.", ::markdown)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            views.setViewVisibility(R.id.widget_replies, View.GONE)
            views.setViewVisibility(R.id.widget_reply, View.VISIBLE)
            views.setTextViewText(R.id.widget_reply, widgetText(context, lines, singleView = true))
            views.setOnClickPendingIntent(R.id.widget_reply, openBot(context, id, config))
            return
        }
        views.setViewVisibility(R.id.widget_replies, View.VISIBLE)
        views.setViewVisibility(R.id.widget_reply, View.GONE)
        views.setTextViewText(R.id.widget_reply, "")
        val items = RemoteViews.RemoteCollectionItems.Builder().setViewTypeCount(3)
        for ((index, line) in lines.withIndex()) {
            val layout = when {
                line.code -> R.layout.widget_code
                line.rule -> R.layout.widget_rule
                else -> R.layout.widget_reply
            }
            val row = RemoteViews(context.packageName, layout)
            if (!line.rule) row.setTextViewText(R.id.widget_reply_text, widgetText(context, listOf(line)))
            row.setOnClickFillInIntent(R.id.widget_reply_text, Intent())
            items.addItem(index.toLong(), row)
        }
        views.setRemoteAdapter(R.id.widget_replies, items.build())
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

internal fun TsumugiApplication.readWidgetReply(
    watch: WorkWatch, generation: String, config: WidgetConfig,
): BotReplyOutcome = try {
    phone.readBotReply(watch, generation, BotAddress(config.project, config.bot))
} catch (_: Exception) {
    // The watch was closed under it, which its own words do not tell a reader.
    BotReplyOutcome.Failed("The work machine is out of reach")
}
