package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import java.util.UUID
import kotlin.concurrent.thread
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.MobileStatusTone
import io.github.aikawa9376.tsumugi.core.PhoneException
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.UpdateOffer
import io.github.aikawa9376.tsumugi.core.WorkListener
import io.github.aikawa9376.tsumugi.core.WorkView as NativeWorkView
import io.github.aikawa9376.tsumugi.core.WorkWatch

internal fun Context.canUseLocalNetwork(): Boolean =
    Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN ||
        checkSelfPermission(ACCESS_LOCAL_NETWORK) == PERMISSION_GRANTED

internal fun Context.canPostNotifications(): Boolean =
    getSystemService(NotificationManager::class.java).areNotificationsEnabled()

internal object BackgroundNotifications {
    private const val PREFERENCES = "background_notifications"
    private const val ENABLED = "enabled"
    private const val ASKED = "asked"
    const val RESTART_MACHINE = "io.github.aikawa9376.tsumugi.RESTART_MACHINE"

    private fun preferences(context: Context) = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    fun enabled(context: Context) = preferences(context).getBoolean(ENABLED, false)

    fun enable(context: Context, enabled: Boolean) {
        preferences(context).edit().putBoolean(ENABLED, enabled).apply()
    }

    /** The kinds of notification the user chose, for every machine. */
    fun kinds(context: Context): NotificationKinds {
        val saved = preferences(context)
        val default = NotificationKinds()
        return NotificationKinds(
            asks = saved.getBoolean("kind_asks", default.asks),
            turn = saved.getBoolean("kind_turn", default.turn),
            failed = saved.getBoolean("kind_failed", default.failed),
            workers = saved.getBoolean("kind_workers", default.workers),
        )
    }

    fun choose(context: Context, kinds: NotificationKinds) {
        preferences(context).edit()
            .putBoolean("kind_asks", kinds.asks)
            .putBoolean("kind_turn", kinds.turn)
            .putBoolean("kind_failed", kinds.failed)
            .putBoolean("kind_workers", kinds.workers)
            .apply()
    }

    fun asked(context: Context) = preferences(context).getBoolean(ASKED, false)

    fun markAsked(context: Context) {
        preferences(context).edit().putBoolean(ASKED, true).apply()
    }

    fun sync(context: Context, hasMachines: Boolean, restartMachine: String? = null) {
        val service = Intent(context, SessionNotificationService::class.java)
        if (!hasMachines || !enabled(context) || !context.canPostNotifications() || !context.canUseLocalNetwork()) {
            context.stopService(service)
            return
        }
        try {
            context.startForegroundService(service.putExtra(RESTART_MACHINE, restartMachine))
        } catch (error: IllegalStateException) {
            Log.w("SessionNotifications", "Could not start background notifications", error)
        } catch (error: SecurityException) {
            Log.w("SessionNotifications", "Could not start background notifications", error)
        }
    }
}

private const val OPEN_SESSION = "io.github.aikawa9376.tsumugi.OPEN_SESSION"
private const val OPEN_PULL_FEEDBACK = "io.github.aikawa9376.tsumugi.OPEN_PULL_FEEDBACK"
private const val MONITOR_CHANNEL = "session_monitor"
private const val SESSION_CHANNEL = "session_alerts"
private const val PULL_FEEDBACK_CHANNEL = "pull_feedback"
private const val MONITOR_ID = 1
private const val ALERT_ID = 2
internal const val QUESTION_ALERT_TOKEN = "io.github.aikawa9376.tsumugi.QUESTION_ALERT_TOKEN"

private fun SessionKey.notificationUri(): Uri =
    Uri.Builder().scheme("tsumugi").authority("session").appendPath(machine).appendPath(session).build()

internal fun Intent.sessionNotificationTarget(): SessionKey? {
    if (action != OPEN_SESSION) return null
    val uri = data ?: return null
    if (uri.scheme != "tsumugi" || uri.authority != "session" || uri.pathSegments.size != 2) return null
    return SessionKey(uri.pathSegments[0], uri.pathSegments[1])
}

private fun PullFeedbackTarget.notificationUri(): Uri =
    Uri.Builder().scheme("tsumugi").authority("pull-feedback")
        .appendPath(machine).appendPath(pull.repository).appendPath(pull.number.toString()).build()

private val pullRepository = Regex("[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+")

internal fun Intent.pullFeedbackNotificationTarget(): PullFeedbackTarget? {
    if (action != OPEN_PULL_FEEDBACK) return null
    val uri = data ?: return null
    if (uri.scheme != "tsumugi" || uri.authority != "pull-feedback" || uri.pathSegments.size != 3) return null
    val (machine, repository, rawNumber) = uri.pathSegments
    val number = rawNumber.toULongOrNull()?.takeIf { it != 0uL } ?: return null
    if (!pullRepository.matches(repository) || repository.split('/').any { it == "." || it == ".." }) return null
    return PullFeedbackTarget(machine, PullRequest(
        repository, number, "", "https://github.com/$repository/pull/$number", "", MobileStatusTone.IDLE,
    ))
}

private fun Context.activityIntent(target: SessionKey? = null): PendingIntent {
    val intent = Intent(this, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    if (target != null) {
        intent.action = OPEN_SESSION
        intent.data = target.notificationUri()
    }
    return PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
}

internal fun Context.sessionAlertBuilder(
    target: SessionKey,
    title: CharSequence?,
    machine: CharSequence?,
): Notification.Builder = Notification.Builder(this, SESSION_CHANNEL)
    .setSmallIcon(R.drawable.tsumugi_mark)
    .setContentTitle(title)
    .setSubText(machine)
    .setVisibility(Notification.VISIBILITY_PRIVATE)
    .setContentIntent(activityIntent(target))
    .setAutoCancel(true)

internal fun NotificationManager.activeSessionAlert(target: SessionKey): Notification? =
    activeNotifications.firstOrNull { it.tag == target.notificationUri().toString() && it.id == ALERT_ID }
        ?.notification

internal fun NotificationManager.postSessionAlert(target: SessionKey, notification: Notification) {
    notify(target.notificationUri().toString(), ALERT_ID, notification)
}

class SessionNotificationService : Service() {
    private val work get() = application as TsumugiApplication
    private val manager get() = getSystemService(NotificationManager::class.java)
    private val connectivity get() = getSystemService(ConnectivityManager::class.java)
    private val handler = Handler(Looper.getMainLooper())
    private val watchers = mutableMapOf<String, MachineWatch>()
    private val network = DefaultNetwork<Network>()
    private var observingNetwork = false
    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(current: Network) {
            if (observingNetwork && network.available(current)) reconnect()
        }

        override fun onLost(current: Network) {
            if (observingNetwork && network.lost(current)) {
                for (watch in watchers.values) watch.stop()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        manager.createNotificationChannels(
            listOf(
                NotificationChannel(MONITOR_CHANNEL, "Background connection", NotificationManager.IMPORTANCE_LOW)
                    .apply {
                        setShowBadge(false)
                        setSound(null, null)
                        enableVibration(false)
                    },
                NotificationChannel(SESSION_CHANNEL, "Session alerts", NotificationManager.IMPORTANCE_DEFAULT),
                NotificationChannel(PULL_FEEDBACK_CHANNEL, "Pull request comments", NotificationManager.IMPORTANCE_DEFAULT),
            ),
        )
        startForeground(
            MONITOR_ID,
            Notification.Builder(this, MONITOR_CHANNEL)
                .setSmallIcon(R.drawable.tsumugi_mark)
                .setContentTitle("Background notifications are on")
                .setContentText("Listening to paired work machines")
                .setOngoing(true)
                .setShowWhen(false)
                .setContentIntent(activityIntent())
                .build(),
        )
        if (!syncWatches(restartMachine = intent?.getStringExtra(BackgroundNotifications.RESTART_MACHINE))) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (!observingNetwork) {
            connectivity.registerDefaultNetworkCallback(networkCallback, handler)
            observingNetwork = true
        }
        return START_STICKY
    }

    private fun syncWatches(restartMachine: String? = null, reconnect: Boolean = false): Boolean {
        if (!BackgroundNotifications.enabled(this) || !canPostNotifications() || !canUseLocalNetwork()) return false
        val machines = try {
            work.phone.machines()
        } catch (error: PhoneException) {
            Log.w("SessionNotifications", "Could not read paired work machines", error)
            return false
        }
        val paired = machines.mapTo(mutableSetOf()) { it.key }
        for (key in watchers.keys.toList()) {
            if (key !in paired) watchers.remove(key)?.stop()
        }
        for (machine in machines) {
            val watch = watchers.getOrPut(machine.key) { MachineWatch(machine.key) }
            val addressChanged = watch.machine?.address != machine.address
            watch.machine = machine
            if (network.connected && (watch.watch == null || addressChanged || reconnect || machine.key == restartMachine)) {
                watch.restart()
            }
        }
        return machines.isNotEmpty()
    }

    private fun reconnect() {
        if (!syncWatches(reconnect = true)) stopSelf()
    }

    private inner class MachineWatch(private val key: String) {
        var machine: MachineEntry? = null
        var watch: WorkWatch? = null
            private set
        private val transitions = NotificationTransitions(key)
        private var token = Any()

        fun stop() {
            token = Any()
            work.notificationWatches.remove(key)
            watch?.stop()
            watch?.close()
            watch = null
        }

        /** Read what the bots of these widgets said, now that their turn ended or they ask. */
        private fun readForWidgets(ids: List<Int>, generation: String) {
            val watch = watch ?: return
            for (id in ids) {
                val config = BotWidgets.store(this@SessionNotificationService).cache(id)?.config ?: continue
                thread(name = "widget-reply") {
                    val read = try {
                        work.phone.readBotReply(watch, generation, BotAddress(config.project, config.bot))
                    } catch (_: IllegalStateException) {
                        return@thread
                    }
                    if (read is BotReplyOutcome.Read) {
                        handler.post { BotWidgets.show(this@SessionNotificationService, id, read) }
                    }
                }
            }
        }

        fun restart() {
            stop()
            val current = token
            val listener = object : WorkListener {
                override fun standing(revision: ULong, standing: Standing) = Unit
                override fun updateAvailable(revision: ULong, offer: UpdateOffer?) = Unit

                override fun newPullFeedback(pulls: List<PullRequest>) {
                    handler.post {
                        if (current != token) return@post
                        if (!canPostNotifications()) {
                            stopSelf()
                            return@post
                        }
                        for (pull in pulls) postPullFeedback(PullFeedbackTarget(key, pull), machine?.name.orEmpty())
                    }
                }

                override fun work(view: NativeWorkView) {
                    handler.post {
                        if (current != token) return@post
                        if (!canPostNotifications()) {
                            stopSelf()
                            return@post
                        }
                        readForWidgets(BotWidgets.take(this@SessionNotificationService, key, view.sessions), view.generation)
                        for (alert in transitions.take(
                            view.workGeneration, view.sessions, work.visibleSession,
                            BackgroundNotifications.kinds(this@SessionNotificationService),
                        )) {
                            postAlert(alert, machine?.name.orEmpty(), view.generation)
                        }
                    }
                }
            }
            watch = try {
                work.phone.watchSessions(key, work.multicast, listener)
            } catch (error: PhoneException) {
                Log.w("SessionNotifications", "Could not watch a paired work machine", error)
                null
            }
            watch?.let { work.notificationWatches[key] = it }
        }
    }

    private fun postAlert(alert: SessionAlert, machine: String, generation: String) {
        if (alert.update && manager.activeSessionAlert(alert.target) == null) return
        val builder = sessionAlertBuilder(alert.target, alert.name, machine)
            .setContentText(alert.status)
            .setOnlyAlertOnce(alert.update)
        alert.question?.let { question ->
            val body = question.questions.joinToString("\n\n") { it.text }
            val token = UUID.randomUUID().toString()
            builder.setContentText(body)
                .setStyle(Notification.BigTextStyle().bigText(body))
                .setAllowSystemGeneratedContextualActions(false)
                .setExtras(Bundle().apply { putString(QUESTION_ALERT_TOKEN, token) })
            builder.addQuestionActions(this, alert, generation, token)
        }
        manager.postSessionAlert(alert.target, builder.build())
    }

    private fun postPullFeedback(target: PullFeedbackTarget, machine: String) {
        val uri = target.notificationUri()
        val intent = Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .setAction(OPEN_PULL_FEEDBACK)
            .setData(uri)
        val pull = target.pull
        val alert = Notification.Builder(this, PULL_FEEDBACK_CHANNEL)
            .setSmallIcon(R.drawable.tsumugi_mark)
            .setContentTitle("New pull request feedback")
            .setContentText("${pull.repository}#${pull.number} · ${pull.title}")
            .setSubText(machine)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setContentIntent(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
            .setAutoCancel(true)
            .build()
        manager.notify(uri.toString(), ALERT_ID, alert)
    }

    override fun onDestroy() {
        if (observingNetwork) {
            observingNetwork = false
            connectivity.unregisterNetworkCallback(networkCallback)
        }
        for (watch in watchers.values) watch.stop()
        watchers.clear()
        handler.removeCallbacksAndMessages(null)
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
}
