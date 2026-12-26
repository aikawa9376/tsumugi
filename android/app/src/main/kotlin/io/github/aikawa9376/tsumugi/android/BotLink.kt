package io.github.aikawa9376.tsumugi.android

import android.content.Context
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
import io.github.aikawa9376.tsumugi.core.PhoneException
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.UpdateOffer
import io.github.aikawa9376.tsumugi.core.WorkListener
import io.github.aikawa9376.tsumugi.core.WorkView
import io.github.aikawa9376.tsumugi.core.WorkWatch
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.withTimeoutOrNull

/**
 * A connection to one machine for what a widget, its sheet or its reading asks, which lasts no
 * longer than they do: nothing of it polls. Main thread only, except that asks run off it.
 */
internal class BotLink(context: Context, private val machine: String) {
    private val app = context.applicationContext as TsumugiApplication
    private var watch: WorkWatch? = null

    /** The connection last made; a new one follows when the network changes. */
    private val generation = MutableStateFlow<String?>(null)
    private val views = MutableStateFlow<WorkView?>(null)
    private var closed = false
    /** Asks under way, which keep the connection until they end. */
    private var asking = 0
    @Volatile
    private var current: Any? = null
    /** Whether the screen it serves is out of sight, so that the connection goes once nothing is asked. */
    private var released = false

    private fun open() {
        if (watch != null || closed) return
        val connection = Any()
        current = connection
        val listener = object : WorkListener {
            override fun standing(revision: ULong, standing: Standing) = Unit
            override fun updateAvailable(revision: ULong, offer: UpdateOffer?) = Unit
            override fun newPullFeedback(pulls: List<PullRequest>) = Unit
            override fun work(view: WorkView) {
                // A connection let go of while hidden may still report; only the last one made counts.
                if (current !== connection) return
                generation.value = view.generation
                views.value = view
            }
        }
        watch = try {
            app.phone.watchSessions(machine, app.multicast, listener)
        } catch (_: PhoneException) {
            null
        }
    }

    private suspend fun <T> ask(call: (WorkWatch, String) -> T): T? {
        if (!app.canUseLocalNetwork()) return null
        // Counted from before it connects, so that leaving the screen meanwhile does not lose what was sent.
        asking++
        try {
            open()
            val watch = watch ?: return null
            val generation = withTimeoutOrNull(CONNECT_MS) { generation.filterNotNull().first() } ?: return null
            // An ask blocks its thread; awaiting it apart lets whoever waits give up on it.
            return CoroutineScope(Dispatchers.IO).async {
                try {
                    call(watch, generation)
                } catch (_: IllegalStateException) {
                    null
                }
            }.await()
        } finally {
            asking--
            if (released && asking == 0) drop()
        }
    }

    suspend fun read(project: String, bot: String): BotReplyOutcome =
        ask { watch, generation -> app.phone.readBotReply(watch, generation, BotAddress(project, bot)) }
            ?: BotReplyOutcome.Failed("The work machine is out of reach")

    /** The first snapshot can already include a quick reply. Later reads follow only this chat. */
    suspend fun follow(config: WidgetConfig, ready: suspend (Boolean) -> Unit) {
        if (!app.canUseLocalNetwork()) return
        open()
        if (watch == null) return
        var initial = true
        views.filterNotNull().map { view ->
            val chat = view.sessions.widgetChat(config)
            Triple(view.generation, chat?.let { sessionStatus(it).tone }, chat?.lastAgent)
        }.distinctUntilChanged().collect { (_, tone, _) ->
            // Until the turn is seen, the chat can change and still hold the reply before it.
            if (tone == StatusTone.Working) initial = false else ready(initial)
        }
    }

    suspend fun prompt(project: String, bot: String, text: String): ReplyOutcome =
        ask { watch, generation -> app.phone.promptBot(watch, generation, BotAddress(project, bot), text) }
            ?: ReplyOutcome.NotSent("The work machine is out of reach")

    suspend fun refine(session: String, heard: String, before: String) =
        ask { watch, generation -> app.phone.refineVoiceInput(watch, generation, session, heard, before) }

    /** The screen went out of sight: the connection ends once the asks under way do, and an ask opens it again. */
    fun release() {
        released = true
        if (asking == 0) drop()
    }

    /** The screen is in sight again, or another holder took the link: the connection stays between asks. */
    fun keep() {
        released = false
    }

    private fun drop() {
        watch?.let {
            it.stop()
            it.close()
        }
        watch = null
        current = null
        generation.value = null
        views.value = null
    }

    fun close() {
        if (closed) return
        closed = true
        watch?.let {
            it.stop()
            it.close()
        }
        watch = null
    }

    private companion object {
        const val CONNECT_MS = 8_000L
    }
}
