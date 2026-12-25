package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.SessionEntry

/** Where the widgets are kept, one value to a key. */
internal interface KeyValues {
    fun get(key: String): String?
    fun keys(): Set<String>

    /** Keep every change at once; a null value removes its key. */
    fun put(changes: Map<String, String?>)
}

internal data class WidgetConfig(
    val machine: String,
    val project: String,
    val bot: String,
    val botName: String,
    val projectName: String,
)

internal enum class WidgetState { Working, Waiting, Idle, Error, Offline }

/** What a widget last heard of its bot. */
internal data class WidgetCache(
    val config: WidgetConfig,
    val state: WidgetState,
    val reply: String?,
    val updatedAtMs: Long,
    /** Why its bot could not be read last. */
    val error: String? = null,
)

/** A widget whose picture changed, and whether what its bot said last is to be read. */
internal data class WidgetChange(val id: Int, val needsReply: Boolean)

/** The tone the session's badge takes, as a widget shows it. */
internal fun widgetState(tone: StatusTone): WidgetState = when (tone) {
    StatusTone.Working -> WidgetState.Working
    StatusTone.Attention -> WidgetState.Waiting
    StatusTone.Done, StatusTone.Idle -> WidgetState.Idle
    StatusTone.Error -> WidgetState.Error
}

/** The start of a reply, which is all a widget has room for. */
internal fun replyPreview(reply: String): String =
    reply.trim().replace(Regex("\\s+"), " ").take(REPLY_PREVIEW)

private const val REPLY_PREVIEW = 400
private const val PREFIX = "widget."
private val fields = listOf("machine", "project", "bot", "botName", "projectName", "state", "reply", "at", "error")

/** Every widget by its id, each with its bot and what was last heard of it. */
internal class WidgetStore(private val values: KeyValues) {
    private fun key(id: Int, field: String) = "$PREFIX$id.$field"

    fun ids(): List<Int> = values.keys()
        .filter { it.startsWith(PREFIX) && it.endsWith(".machine") }
        .mapNotNull { it.removePrefix(PREFIX).removeSuffix(".machine").toIntOrNull() }
        .sorted()

    fun cache(id: Int): WidgetCache? {
        fun read(field: String) = values.get(key(id, field))
        val config = WidgetConfig(
            read("machine") ?: return null,
            read("project") ?: return null,
            read("bot") ?: return null,
            read("botName").orEmpty(),
            read("projectName").orEmpty(),
        )
        val state = WidgetState.entries.firstOrNull { it.name == read("state") } ?: WidgetState.Offline
        return WidgetCache(config, state, read("reply"), read("at")?.toLongOrNull() ?: 0, read("error"))
    }

    fun configure(id: Int, config: WidgetConfig) {
        val before = cache(id)?.config
        val same = before?.machine == config.machine && before.project == config.project && before.bot == config.bot
        val changes = mutableMapOf<String, String?>(
            key(id, "machine") to config.machine,
            key(id, "project") to config.project,
            key(id, "bot") to config.bot,
            key(id, "botName") to config.botName,
            key(id, "projectName") to config.projectName,
        )
        if (!same) for (field in listOf("state", "reply", "at", "error")) changes[key(id, field)] = null
        values.put(changes)
    }

    fun remove(id: Int) = values.put(fields.associate { key(id, it) to null })

    fun offline(id: Int, why: String? = null) {
        if (cache(id) != null) {
            values.put(mapOf(key(id, "state") to WidgetState.Offline.name, key(id, "error") to why))
        }
    }

    /** Take what was read of one widget's bot; a reply that was not read keeps the one before. */
    fun read(id: Int, chat: SessionEntry?, reply: String?, now: Long) {
        if (cache(id) == null) return
        values.put(mapOf(key(id, "error") to null))
        keep(id, chat, reply, now)
    }

    private fun keep(id: Int, chat: SessionEntry?, reply: String?, now: Long) {
        val state = chat?.let { widgetState(sessionStatus(it).tone) } ?: WidgetState.Idle
        val changes = mutableMapOf<String, String?>(key(id, "state") to state.name, key(id, "at") to now.toString())
        if (reply != null) changes[key(id, "reply")] = replyPreview(reply)
        values.put(changes)
    }

    /**
     * Take the sessions a machine lists, and say which widgets they changed. A bot none of them is
     * the Home Chat of is left as it was: a list that does not carry a chat says nothing of it.
     */
    fun take(machine: String, sessions: List<SessionEntry>, now: Long): List<WidgetChange> = ids().mapNotNull { id ->
        val before = cache(id)?.takeIf { it.config.machine == machine } ?: return@mapNotNull null
        val chat = sessions
            .filter { it.homeChat?.project == before.config.project && it.homeChat?.bot == before.config.bot }
            .minByOrNull { if (it.state == "exited" || it.state == "sleeping") 1 else 0 }
            ?: return@mapNotNull null
        val state = widgetState(sessionStatus(chat).tone)
        val reply = chat.lastAgent?.let(::replyPreview)
        if (state == before.state && (reply == null || reply == before.reply)) return@mapNotNull null
        keep(id, chat, reply, now)
        val changed = state != before.state
        val ended = changed && before.state == WidgetState.Working
        // After a failed read only a turn that ends asks again: a list that reaches a widget left
        // offline would otherwise read on every update.
        val wanted = before.error == null &&
            (changed && state == WidgetState.Waiting || before.reply == null && state != WidgetState.Working)
        WidgetChange(id, needsReply = reply == null && (ended || wanted))
    }
}
