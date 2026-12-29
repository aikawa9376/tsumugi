package io.github.aikawa9376.tsumugi.android

import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.DisplayRoute
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.PhoneException
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.UpdateOffer
import io.github.aikawa9376.tsumugi.core.WorkListener
import io.github.aikawa9376.tsumugi.core.WorkView
import io.github.aikawa9376.tsumugi.core.WorkWatch

/** What to tell of a connection that brings no bots to choose from; a try under way tells nothing. */
internal fun connectionProblem(standing: Standing): String? = when (standing) {
    is Standing.Lost -> standing.why
    is Standing.Refused -> standing.why
    else -> null
}

/** Chooses the machine, project and bot of a widget, and how dictation to any of them sends. */
class BotWidgetConfigActivity : ComponentActivity() {
    private val app get() = application as TsumugiApplication

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        setResult(RESULT_CANCELED, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id))
        if (id == AppWidgetManager.INVALID_APPWIDGET_ID) return finish()
        val machines = try {
            app.phone.machines()
        } catch (_: PhoneException) {
            emptyList()
        }
        setContent {
            TsumugiTheme {
                var machine by remember { mutableStateOf(machines.singleOrNull()) }
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.safeDrawingPadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        TriggerSettings()
                        val chosen = machine
                        when {
                            !app.canUseLocalNetwork() -> Text("Open Tsumugi and allow the local network first.")
                            machines.isEmpty() -> Text("Pair a work machine in Tsumugi first.")
                            chosen == null -> Choices("Work machine", machines, { it.name }) { machine = it }
                            else -> Bots(chosen, onBack = { machine = null }.takeIf { machines.size > 1 }) { project, botId, name, sessions ->
                                finishWith(id, WidgetConfig(chosen.key, project.id, botId, name, project.name), sessions)
                            }
                        }
                    }
                }
            }
        }
    }

    private fun finishWith(id: Int, config: WidgetConfig, sessions: List<SessionEntry>) {
        val store = BotWidgets.store(this)
        if (store.cache(id)?.config?.target != config.target) {
            BotSpeaker.stop(id)
        }
        store.configure(id, config)
        // A change taken here is not told again, so other widgets of the machine read now too.
        val reads = BotWidgets.take(this, config.machine, sessions, setup = id)
        for (widgets in reads.values) BotWidgetProvider.refreshing(this, widgets.first()).send()
        setResult(RESULT_OK, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id))
        finish()
    }

    @androidx.compose.runtime.Composable
    private fun TriggerSettings() {
        var on by remember { mutableStateOf(BotWidgets.trigger(this) != null) }
        var phrase by remember { mutableStateOf(BotWidgets.triggerPhrase(this)) }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Send on a spoken phrase", style = MaterialTheme.typography.titleSmall)
                Caption("Words that end with the phrase are sent after a cancellable countdown.")
            }
            Switch(on, onCheckedChange = {
                on = it
                BotWidgets.setTrigger(this@BotWidgetConfigActivity, it, phrase)
            })
        }
        if (on) {
            OutlinedTextField(
                phrase,
                onValueChange = {
                    phrase = it
                    BotWidgets.setTrigger(this@BotWidgetConfigActivity, true, it)
                },
                Modifier.fillMaxWidth(), label = { Text("Trigger phrase") }, singleLine = true,
            )
        }
    }

    @androidx.compose.runtime.Composable
    private fun Bots(
        machine: MachineEntry,
        onBack: (() -> Unit)?,
        onChoose: (BotProject, String, String, List<SessionEntry>) -> Unit,
    ) {
        var projects by remember(machine) { mutableStateOf<List<BotProject>?>(null) }
        var problem by remember(machine) { mutableStateOf<String?>(null) }
        var sessions by remember(machine) { mutableStateOf(emptyList<SessionEntry>()) }
        // Connected only while in sight: what it last listed stays shown until the screen returns.
        val visible = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value
            .isAtLeast(Lifecycle.State.STARTED)
        DisposableEffect(machine, visible) {
            if (!visible) return@DisposableEffect onDispose {}
            val main = Handler(Looper.getMainLooper())
            var watch: WorkWatch? = null
            var shown = true
            val listener = object : WorkListener {
                override fun standing(revision: ULong, standing: Standing) {
                    val why = connectionProblem(standing) ?: return
                    main.post { if (shown) problem = why }
                }
                override fun updateAvailable(revision: ULong, offer: UpdateOffer?) = Unit
                override fun newPullFeedback(pulls: List<PullRequest>) = Unit
                override fun work(view: WorkView) {
                    main.post {
                        if (!shown) return@post
                        sessions = view.sessions
                        projects = view.projects
                        watch?.let { app.botPictures.take(machine.key, view.generation, view.projects, it) }
                    }
                }
            }
            try {
                watch = app.phone.watch(
                    machine.key, null, installedVersion(app).toULong(), DisplayRoute(), app.multicast, listener,
                )
            } catch (error: PhoneException) {
                problem = error.message
            }
            onDispose {
                shown = false
                watch?.stop()
                watch?.close()
            }
        }
        if (onBack != null) TextButton(onClick = onBack) { Text("‹ ${machine.name}") }
        val listed = projects
        when {
            listed == null && problem != null -> Text(problem.orEmpty())
            listed == null -> Text("Connecting to ${machine.name}…")
            listed.isEmpty() -> Text("No project of ${machine.name} has a bot.")
            else -> Choices(
                "Bot",
                listed.flatMap { project -> project.bots.map { project to it } },
                { (project, bot) -> "${bot.name} · ${project.name}" },
                leading = { (_, bot) -> BotPictureIcon(machine.key, bot.id, BOT_ICON_LIST_DP, bot.picture) },
            ) { (project, bot) -> onChoose(project, bot.id, bot.name, sessions) }
        }
    }

    @androidx.compose.runtime.Composable
    private fun <T> Choices(
        title: String,
        choices: List<T>,
        label: (T) -> String,
        leading: (@androidx.compose.runtime.Composable (T) -> Unit)? = null,
        onChoose: (T) -> Unit,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        LazyColumn {
            items(choices) { choice ->
                Row(
                    Modifier.fillMaxWidth().clickable { onChoose(choice) }.padding(vertical = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    leading?.invoke(choice)
                    Text(label(choice))
                }
            }
        }
    }
}
