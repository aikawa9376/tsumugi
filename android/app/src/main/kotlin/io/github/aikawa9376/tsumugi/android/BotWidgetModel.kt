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
    /** The start of the reply as a list of sessions last told it. */
    val heard: String? = null,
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

private val heading = Regex("^\\s*#{1,6}\\s+")
private val bullet = Regex("^(\\s*)[-*+]\\s+")
private val linkText = Regex("!?\\[([^\\]]*)]\\([^)]*\\)")
private val marks = Regex("\\*\\*|~~|`+")

/** A reply as a widget shows it, in plain text: its lines, without the marks of its Markdown. */
internal fun widgetReply(reply: String): String = reply.lines()
    .filterNot { it.trim().startsWith("```") }
    .joinToString("\n") { line ->
        line.replace(heading, "").replace(bullet, "$1• ").replace(linkText, "$1").replace(marks, "")
            .replace(Regex("(?<=\\S)[ \\t]+"), " ").trimEnd()
    }
    .replace(Regex("\n{3,}"), "\n\n").trim()
    .let { if (it.length > REPLY_MOST) it.take(REPLY_MOST) + "…" else it }

/** As much of a reply as is handed to the home screen. */
private const val REPLY_MOST = 4000
private const val PREFIX = "widget."
private val fields = listOf("machine", "project", "bot", "botName", "projectName", "state", "reply", "at", "error", "heard")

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
        return WidgetCache(config, state, read("reply"), read("at")?.toLongOrNull() ?: 0, read("error"), read("heard"))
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
        if (!same) for (field in listOf("state", "reply", "at", "error", "heard")) changes[key(id, field)] = null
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
        if (reply != null) changes[key(id, "reply")] = widgetReply(reply)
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
        val heard = chat.lastAgent?.takeIf { it != before.heard }
        if (state == before.state && heard == null) return@mapNotNull null
        if (heard != null) values.put(mapOf(key(id, "heard") to heard))
        keep(id, chat, heard, now)
        val changed = state != before.state
        val ended = changed && before.state == WidgetState.Working
        // After a failed read only a turn that ends asks again: a list that reaches a widget left
        // offline would otherwise read on every update.
        val wanted = before.error == null &&
            (changed && state == WidgetState.Waiting ||
                (heard != null || before.reply == null) && state != WidgetState.Working)
        // The list tells the start of a reply on one line; the whole of it is read once it is written.
        WidgetChange(id, needsReply = ended || wanted)
    }
}
