package io.github.aikawa9376.tsumugi.android

import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import io.github.aikawa9376.tsumugi.core.OutgoingChoice
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val ANSWER = "io.github.aikawa9376.tsumugi.ANSWER_QUESTION"
private const val REPLY = "reply"
private const val OPTION_LABEL = "option_label"
private const val CONFIRMATION_MS = 5_000L

internal fun Notification.Builder.addQuestionActions(
    context: Context,
    alert: SessionAlert,
    generation: String,
    token: String,
) {
    val question = alert.question ?: return
    val actions = questionNotificationActions(question.questions)

    fun action(label: String, number: Int?): Notification.Action {
        val uri = Uri.Builder().scheme("tsumugi").authority("answer")
            .appendPath(alert.target.machine)
            .appendPath(alert.target.session)
            .appendPath(generation)
            .appendPath(alert.agent)
            .appendPath(question.wait.toString())
            .appendPath(number?.toString() ?: REPLY)
            .appendPath(token)
            .build()
        val intent = Intent(context, SessionQuestionReceiver::class.java)
            .setAction(ANSWER)
            .setData(uri)
        if (number != null) intent.putExtra(OPTION_LABEL, label)
        val mutability = when {
            number != null -> PendingIntent.FLAG_IMMUTABLE
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> PendingIntent.FLAG_MUTABLE
            else -> 0
        }
        val pending = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_ONE_SHOT or mutability)
        return Notification.Action.Builder(Icon.createWithResource(context, R.drawable.tsumugi_mark), label, pending)
            .setAllowGeneratedReplies(false)
            .apply {
                if (number == null) {
                    addRemoteInput(RemoteInput.Builder(REPLY).setLabel(label).build())
                    setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY)
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) setAuthenticationRequired(true)
            }
            .build()
    }

    actions.options.forEachIndexed { index, label -> addAction(action(label, index + 1)) }
    if (actions.reply) addAction(action("Reply", null))
}

class SessionQuestionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val uri = intent.data ?: return
        if (intent.action != ANSWER || uri.scheme != "tsumugi" || uri.authority != "answer") return
        val parts = uri.pathSegments
        if (parts.size != 7) return
        val target = SessionKey(parts[0], parts[1])
        val wait = parts[4].toULongOrNull() ?: return
        val number = parts[5].toUIntOrNull()
        if (number == null && parts[5] != REPLY) return
        val token = parts[6]
        val own = if (number == null) {
            RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REPLY)?.toString()?.trim()
        } else {
            null
        }
        val choice = OutgoingChoice(
            parts[2], target.session, parts[3], wait, listOf(QuestionChoice(listOfNotNull(number), own)),
        )
        val label = intent.getStringExtra(OPTION_LABEL)

        val manager = context.getSystemService(NotificationManager::class.java)
        if (manager.activeSessionAlert(target)?.extras?.getString(QUESTION_ALERT_TOKEN) != token) return
        if (!sending.add(token)) return
        val app = context.applicationContext as TsumugiApplication
        val watch = app.notificationWatches[target.machine]
        val keyguard = context.getSystemService(KeyguardManager::class.java)
        val pending = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try {
                val outcome = if (watch == null || keyguard.isDeviceLocked) {
                    null
                } else {
                    try {
                        app.phone.sendNotificationChoice(watch, target.machine, choice)
                    } catch (_: IllegalStateException) {
                        // The service may have closed the watch after the tap.
                        null
                    }
                }
                val status = when (outcome) {
                    ReplyOutcome.Sent -> if (label == null) "Reply sent" else "Answered: $label"
                    is ReplyOutcome.Unknown -> "Answer not confirmed"
                    is ReplyOutcome.Held -> "Answer already sent or pending"
                    else -> "Answer not sent"
                }
                withContext(Dispatchers.Main) {
                    val original = manager.activeSessionAlert(target) ?: return@withContext
                    if (original.extras.getString(QUESTION_ALERT_TOKEN) != token) return@withContext
                    val result = context.sessionAlertBuilder(
                        target,
                        original.extras.getCharSequence(Notification.EXTRA_TITLE),
                        original.extras.getCharSequence(Notification.EXTRA_SUB_TEXT),
                    )
                        .setContentText(status)
                        .setOnlyAlertOnce(true)
                        .setAllowSystemGeneratedContextualActions(false)
                    if (outcome == ReplyOutcome.Sent) result.setTimeoutAfter(CONFIRMATION_MS)
                    if (context.canPostNotifications()) manager.postSessionAlert(target, result.build())
                }
            } finally {
                withContext(Dispatchers.Main) {
                    sending.remove(token)
                    pending.finish()
                }
            }
        }
    }

    private companion object {
        val sending = mutableSetOf<String>()
    }
}
