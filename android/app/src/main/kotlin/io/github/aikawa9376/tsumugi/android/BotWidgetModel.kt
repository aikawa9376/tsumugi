package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotReplyOutcome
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

internal enum class WidgetState { Working, Background, Waiting, Idle, Error, Offline }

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
    val autoRead: AutoReadMode = AutoReadMode.Off,
    val pendingAutoReadAtMs: Long? = null,
    val pendingBaseline: String? = null,
    /** The reply last read whole, spoken or not: another is a new one. */
    val known: String? = null,
    /** Display only. Listen can fall back to [markdown] when disconnected. */
    val previous: String? = null,
)

/** Which replies a widget reads aloud by itself, in the order its button goes through them. */
internal enum class AutoReadMode(val kept: String, val label: String, val told: String) {
    Off("false", "Auto-read: Off", "Auto-read is off"),

    /** The next reply to what was sent from its Talk sheet. */
    Talk("true", "Auto-read: Talk", "Auto-read: replies to Talk"),

    /** Every new reply, wherever it was asked for. */
    All("all", "Auto-read: All", "Auto-read: every reply"),
    ;

    val next get() = entries[(ordinal + 1) % entries.size]
}

/** A widget whose picture changed, and whether what its bot said last is to be read. */
internal data class WidgetChange(val id: Int, val needsReply: Boolean)

/** How the chat stands, in the tone and words of its badge. */
internal fun widgetState(chat: SessionEntry): WidgetState =
    if (chat.inBackground) WidgetState.Background else widgetState(sessionStatus(chat).tone)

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

/** A reply this long after the send is no longer waited for; one kept that long is a leftover. */
internal const val AUTO_READ_MS = 24 * 60 * 60_000L
internal enum class AutoRead { Wait, Skip, Play }

// Every receiver and watch can open a separate store over the same preferences.
private val autoReadLock = Any()
private val history = listOf(
    "listed", "previous", "autoRead", "pending", "baseline", "state", "reply", "markdown", "at", "error",
    "heard", "success", "failedGeneration", "known",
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
            AutoReadMode.entries.firstOrNull { it.kept == read("autoRead") } ?: AutoReadMode.Off,
            read("pending")?.toLongOrNull(), read("baseline"), read("known"), read("previous"),
        )
    }

    fun toggleAutoRead(id: Int): AutoReadMode = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized AutoReadMode.Off
        val mode = before.autoRead.next
        values.put(
            mapOf(
                key(id, "autoRead") to mode.kept, key(id, "pending") to null, key(id, "baseline") to null,
                // What it shows already is not news to a widget that starts to read every reply.
                key(id, "known") to (before.known ?: before.markdown.orEmpty()),
            ),
        )
        mode
    }

    fun armAutoRead(id: Int, config: WidgetConfig, now: Long, baseline: String?): Boolean = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized false
        if (before.config.target != config.target || before.autoRead == AutoReadMode.Off) return@synchronized false
        values.put(mapOf(key(id, "pending") to now.toString(), key(id, "baseline") to baseline))
        true
    }

    fun cancelAutoRead(id: Int) = synchronized(autoReadLock) {
        values.put(mapOf(key(id, "pending") to null, key(id, "baseline") to null))
    }

    /**
     * Whether the [reply] just read is to be spoken, which claims it: it is told once. [quiet] keeps
     * one nobody asked for from this device silent, and [failed] is a turn that ended in an error.
     */
    fun consumeAutoRead(
        id: Int, config: WidgetConfig, started: Long, now: Long, reply: String?,
        working: Boolean, call: Boolean, visible: Boolean, quiet: Boolean = false, failed: Boolean = false,
    ): AutoRead = synchronized(autoReadLock) {
        val before = cache(id) ?: return@synchronized AutoRead.Wait
        if (before.config.target != config.target) return@synchronized AutoRead.Wait
        val sent = before.pendingAutoReadAtMs
        val expired = sent != null && now - sent !in 0L until AUTO_READ_MS
        if (expired) cancelAutoRead(id)
        // What is said while it works may not be its answer yet.
        if (working) return@synchronized if (expired) AutoRead.Skip else AutoRead.Wait
        val said = reply?.ifBlank { null }
        val asked = sent != null && !expired && started >= sent
        val answers = asked && said != null && said != before.pendingBaseline
        val news = said != null && before.known != null && said.take(REPLY_MOST) != before.known
        if (said != null) values.put(mapOf(key(id, "known") to said.take(REPLY_MOST)))
        if (answers || asked && failed) cancelAutoRead(id)
        when {
            failed && asked || expired -> AutoRead.Skip
            failed || !answers && !(before.autoRead == AutoReadMode.All && news && !quiet) -> AutoRead.Wait
            call || visible -> AutoRead.Skip
            else -> AutoRead.Play
        }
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

    fun read(id: Int, config: WidgetConfig, result: BotReplyOutcome.Read, now: Long) {
        val previous = result.previous?.takeIf { result.reply == null }?.let {
            "## ${it.heading}\n${it.text.take(REPLY_MOST)}"
        }
        read(id, config, result.chat, result.reply, now, previous)
    }

    fun read(
        id: Int, config: WidgetConfig, chat: SessionEntry?, reply: String?, now: Long, previous: String? = null,
    ) {
        if (!accepts(id, config, now)) return
        values.put(
            mapOf(
                key(id, "error") to null,
                key(id, "failedGeneration") to null,
                key(id, "success") to now.toString(),
            ),
        )
        keep(id, chat, reply, now, previous = previous)
    }

    private fun keep(
        id: Int, chat: SessionEntry?, reply: String?, now: Long, preview: Boolean = false,
        previous: String? = null, switched: Boolean = false,
    ) {
        val state = chat?.let(::widgetState) ?: WidgetState.Idle
        val changes = mutableMapOf<String, String?>(key(id, "state") to state.name, key(id, "at") to now.toString())
        if (!preview) changes[key(id, "previous")] = previous
        if (switched || previous != null) {
            changes[key(id, "reply")] = null
            changes[key(id, "markdown")] = null
        }
        if (reply != null) {
            changes[key(id, "previous")] = null
            val shown = widgetReply(reply).ifBlank { null }
            changes[key(id, "reply")] = shown
            // A flattened preview has lost the line breaks that identify fences for speech.
            val markdown = if (preview) reply.substringBefore("```").substringBefore("~~~").trimEnd() else reply
            changes[key(id, "markdown")] = if (shown == null) null else markdown.take(REPLY_MOST)
        }
        values.put(changes)
    }

    /** A switch or closure can leave both the state and the preview unchanged. */
    fun take(
        machine: String, sessions: List<SessionEntry>, now: Long, generation: String? = null,
    ): List<WidgetChange> = ids().mapNotNull { id ->
        val before = cache(id)?.takeIf { it.config.machine == machine } ?: return@mapNotNull null
        val failed = values.get(key(id, "failedGeneration"))
        val retry = failed != null && generation != null && failed != generation
        if (retry) values.put(mapOf(key(id, "failedGeneration") to generation))
        val chat = sessions.widgetChat(before.config)
        val listed = values.get(key(id, "listed"))
        val switched = listed != null && listed != chat?.session
        if (listed != chat?.session) {
            values.put(mapOf(key(id, "listed") to chat?.session, key(id, "heard") to null))
        }
        if (chat == null) {
            if (switched) keep(id, null, null, now, preview = true, switched = true)
            return@mapNotNull if (retry || switched) WidgetChange(id, true) else null
        }
        val state = widgetState(chat)
        val heard = chat.lastAgent?.takeIf { switched || it != before.heard }
        if (!retry && !switched && state == before.state && heard == null) return@mapNotNull null
        if (heard != null) values.put(mapOf(key(id, "heard") to heard))
        keep(id, chat, heard, now, preview = true, switched = switched)
        val changed = state != before.state
        val ended = changed && before.state == WidgetState.Working
        val pending = before.pendingAutoReadAtMs?.let { now - it in 0L until AUTO_READ_MS } == true
        val wanted = (before.error == null || pending) &&
            (changed && state == WidgetState.Waiting ||
                (heard != null || before.reply == null) && state != WidgetState.Working)
        // The list tells the start of a reply on one line; the whole of it is read once it is written.
        WidgetChange(id, needsReply = retry || switched || ended || wanted)
    }
}
