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
) {
    val target get() = BotTarget(machine, project, bot)
}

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
    val markdown: String? = null,
    val autoRead: Boolean = false,
    val pendingAutoReadAtMs: Long? = null,
    val pendingBaseline: String? = null,
)

/** A widget whose picture changed, and whether what its bot said last is to be read. */
internal data class WidgetChange(val id: Int, val needsReply: Boolean)

/** The tone the session's badge takes, as a widget shows it. */
internal fun widgetState(tone: StatusTone): WidgetState = when (tone) {
    StatusTone.Working -> WidgetState.Working
    StatusTone.Attention -> WidgetState.Waiting
    StatusTone.Done, StatusTone.Idle, StatusTone.Dropped -> WidgetState.Idle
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
internal const val REPLY_MOST = 4000
private const val PREFIX = "widget."
internal const val AUTO_READ_MS = 300_000L
internal enum class AutoRead { Wait, Skip, Play }

// Every receiver and watch can open a separate store over the same preferences.
private val autoReadLock = Any()
private val history = listOf(
    "autoRead", "pending", "baseline", "state", "reply", "markdown", "at", "error", "heard", "success", "failedGeneration",
)
private val fields = listOf("machine", "project", "bot", "botName", "projectName") + history

internal fun List<SessionEntry>.widgetChat(config: WidgetConfig) =
    filter { it.homeChat?.project == config.project && it.homeChat?.bot == config.bot }
        .minByOrNull { if (it.state == "exited" || it.state == "sleeping") 1 else 0 }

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
        return WidgetCache(
            config, state, read("reply")?.ifBlank { null }, read("at")?.toLongOrNull() ?: 0,
            read("error"), read("heard"), read("markdown"),
            read("autoRead").toBoolean(), read("pending")?.toLongOrNull(), read("baseline"),
        )
    }

    fun toggleAutoRead(id: Int) = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized false
        val enabled = !before.autoRead
        values.put(mapOf(key(id, "autoRead") to enabled.toString(), key(id, "pending") to null, key(id, "baseline") to null))
        enabled
    }

    fun armAutoRead(id: Int, config: WidgetConfig, now: Long, baseline: String?): Boolean = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized false
        if (before.config.target != config.target || !before.autoRead) return@synchronized false
        values.put(mapOf(key(id, "pending") to now.toString(), key(id, "baseline") to baseline))
        true
    }

    fun cancelAutoRead(id: Int) = synchronized(autoReadLock) {
        values.put(mapOf(key(id, "pending") to null, key(id, "baseline") to null))
    }

    fun consumeAutoRead(
        id: Int, config: WidgetConfig, started: Long, now: Long, reply: String?,
        working: Boolean, call: Boolean, visible: Boolean,
    ): AutoRead = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized AutoRead.Wait
        val sent = before.pendingAutoReadAtMs ?: return@synchronized AutoRead.Wait
        if (before.config.target != config.target || started < sent) return@synchronized AutoRead.Wait
        val expired = now - sent !in 0L until AUTO_READ_MS
        if (working && !expired) return@synchronized AutoRead.Wait
        cancelAutoRead(id)
        if (!before.autoRead || expired || reply.isNullOrBlank() || reply == before.pendingBaseline || call || visible) {
            AutoRead.Skip
        } else AutoRead.Play
    }

    fun configure(id: Int, config: WidgetConfig) = synchronized(autoReadLock) {
        val before = cache(id)?.config
        val same = before?.target == config.target
        val changes = mutableMapOf<String, String?>(
            key(id, "machine") to config.machine,
            key(id, "project") to config.project,
            key(id, "bot") to config.bot,
            key(id, "botName") to config.botName,
            key(id, "projectName") to config.projectName,
        )
        if (!same) for (field in history) changes[key(id, field)] = null
        values.put(changes)
    }

    fun remove(id: Int) = synchronized(autoReadLock) { values.put(fields.associate { key(id, it) to null }) }

    fun reads(requested: List<Int>, setup: Int? = null): Map<WidgetConfig, List<Int>> {
        val targets = (requested + listOfNotNull(setup)).mapNotNull { cache(it)?.config }
            .distinctBy { it.target }
        if (targets.isEmpty()) return emptyMap()
        val widgets = ids().groupBy { cache(it)?.config?.target }
        return targets.associateWith { widgets[it.target].orEmpty() }
    }

    fun accepts(id: Int, config: WidgetConfig, started: Long): Boolean {
        if (cache(id)?.config?.target != config.target) return false
        val success = values.get(key(id, "success"))?.toLongOrNull() ?: 0
        // One ahead of the clock was kept before the clock was set back.
        return started >= success || success > System.currentTimeMillis()
    }

    fun offline(id: Int, config: WidgetConfig, why: String? = null, now: Long, generation: String? = null) {
        if (!accepts(id, config, now)) return
        values.put(
            mapOf(
                key(id, "state") to WidgetState.Offline.name,
                key(id, "error") to why,
                key(id, "failedGeneration") to generation,
            ),
        )
    }

    fun read(id: Int, config: WidgetConfig, chat: SessionEntry?, reply: String?, now: Long) {
        if (!accepts(id, config, now)) return
        values.put(
            mapOf(
                key(id, "error") to null,
                key(id, "failedGeneration") to null,
                key(id, "success") to now.toString(),
            ),
        )
        keep(id, chat, reply, now)
    }

    private fun keep(id: Int, chat: SessionEntry?, reply: String?, now: Long, preview: Boolean = false) {
        val state = chat?.let { widgetState(sessionStatus(it).tone) } ?: WidgetState.Idle
        val changes = mutableMapOf<String, String?>(key(id, "state") to state.name, key(id, "at") to now.toString())
        if (reply != null) {
            val shown = widgetReply(reply).ifBlank { null }
            changes[key(id, "reply")] = shown
            // A flattened preview has lost the line breaks that identify fences for speech.
            val markdown = if (preview) reply.substringBefore("```").substringBefore("~~~").trimEnd() else reply
            changes[key(id, "markdown")] = if (shown == null) null else markdown.take(REPLY_MOST)
        }
        values.put(changes)
    }

    /**
     * Take the sessions a machine lists, and say which widgets they changed. A bot none of them is
     * the Home Chat of is left as it was: a list that does not carry a chat says nothing of it.
     */
    fun take(
        machine: String, sessions: List<SessionEntry>, now: Long, generation: String? = null,
    ): List<WidgetChange> = ids().mapNotNull { id ->
        val before = cache(id)?.takeIf { it.config.machine == machine } ?: return@mapNotNull null
        val failed = values.get(key(id, "failedGeneration"))
        val retry = failed != null && generation != null && failed != generation
        if (retry) values.put(mapOf(key(id, "failedGeneration") to generation))
        val chat = sessions.widgetChat(before.config)
            ?: return@mapNotNull if (retry) WidgetChange(id, true) else null
        val state = widgetState(sessionStatus(chat).tone)
        val heard = chat.lastAgent?.takeIf { it != before.heard }
        if (!retry && state == before.state && heard == null) return@mapNotNull null
        if (heard != null) values.put(mapOf(key(id, "heard") to heard))
        keep(id, chat, heard, now, preview = true)
        val changed = state != before.state
        val ended = changed && before.state == WidgetState.Working
        val pending = before.pendingAutoReadAtMs?.let { now - it in 0L until AUTO_READ_MS } == true
        val wanted = (before.error == null || pending) &&
            (changed && state == WidgetState.Waiting ||
                (heard != null || before.reply == null) && state != WidgetState.Working)
        // The list tells the start of a reply on one line; the whole of it is read once it is written.
        WidgetChange(id, needsReply = retry || ended || wanted)
    }
}
