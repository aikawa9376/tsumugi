package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

internal data class SessionAlert(
    val target: SessionKey,
    val name: String,
    val status: String,
    val agent: String,
    val question: Prompt.Question?,
    val update: Boolean,
    val botId: String?,
)

/** What a notification is about, which the user switches on or off. */
internal enum class NotificationLevel { Asks, Turn, Failed, Workers }

/** Which notifications the user chose; only what waits on them is on to begin with. */
internal data class NotificationKinds(
    val asks: Boolean = true,
    val turn: Boolean = false,
    val failed: Boolean = false,
    val workers: Boolean = false,
) {
    fun allows(level: NotificationLevel): Boolean = when (level) {
        NotificationLevel.Asks -> asks
        NotificationLevel.Turn -> turn
        NotificationLevel.Failed -> failed
        NotificationLevel.Workers -> workers
    }

    fun with(level: NotificationLevel, on: Boolean): NotificationKinds = when (level) {
        NotificationLevel.Asks -> copy(asks = on)
        NotificationLevel.Turn -> copy(turn = on)
        NotificationLevel.Failed -> copy(failed = on)
        NotificationLevel.Workers -> copy(workers = on)
    }
}

internal class NotificationTransitions(private val machine: String) {
    private data class Wait(
        val kind: String,
        val number: ULong?,
        val question: Prompt.Question?,
        val alerted: Boolean,
        val reply: Boolean,
    )

    private var host: String? = null
    private var limits = emptyMap<String, ULong>()
    private var previous = emptyMap<String, Wait>()

    /**
     * The alerts for what [sessions] newly are. Every change is remembered
     * whether [kinds] lets it notify or not, so switching a kind on later does
     * not bring back what happened while it was off.
     */
    fun take(
        host: String,
        sessions: List<SessionEntry>,
        viewing: SessionKey?,
        kinds: NotificationKinds = NotificationKinds(),
        clearReply: (SessionKey) -> Unit = {},
    ): List<SessionAlert> {
        val sameHost = this.host == host
        val next = mutableMapOf<String, Wait>()
        val alerts = mutableListOf<SessionAlert>()
        for (entry in sessions) {
            val limit = entry.autoNudgeNotice
            if (sameHost && limit != null && limit != limits[entry.session] && kinds.asks) {
                val target = SessionKey(machine, entry.session)
                if (viewing != target) {
                    alerts += SessionAlert(target, entry.name, "Auto-nudge limit reached", entry.agentKey, null, false, entry.botId)
                }
            }
            val kind = kindOf(entry) ?: continue
            val before = previous[entry.session]?.takeIf { sameHost && it.kind == kind }
            val question = (entry.prompt as? Prompt.Question)?.takeIf { it.questions.isNotEmpty() }
            // The host can clear a wait number before its session listing changes.
            val oldNumber = before?.number
            val number = entry.wait
            val newWait = number != null && oldNumber != null && number > oldNumber
            val target = SessionKey(machine, entry.session)
            val allowed = sameHost && target != viewing && kinds.allows(levelOf(entry))
            val dismissed = sameHost && kind == "reported" && previous[entry.session]?.reply == true
            if (dismissed) clearReply(target)
            val announce = allowed && !dismissed && (before == null || newWait)
            val announced = !newWait && before?.alerted == true
            val update = allowed && announced && question != null && question != before?.question
            next[entry.session] = Wait(
                kind, listOfNotNull(number, oldNumber).maxOrNull(), question, announce || announced,
                entry.prompt is Prompt.Reply,
            )
            if (announce || update) {
                alerts += SessionAlert(target, entry.name, statusOf(entry), entry.agentKey, question, update, entry.botId)
            }
        }
        this.host = host
        limits = sessions.mapNotNull { entry -> entry.autoNudgeNotice?.let { entry.session to it } }.toMap()
        previous = next
        return alerts
    }

    private fun kindOf(entry: SessionEntry): String? = when (val prompt = entry.prompt) {
        is Prompt.Question -> "waiting for input"
        is Prompt.AtWindow -> prompt.asks
        is Prompt.Permission -> "permission prompt"
        is Prompt.Reply -> "done"
        else -> when (entry.state) {
            // Told from a turn that waits for a reply, which it may turn out to be.
            "done" -> if (entry.prompt is Prompt.Message) "reported" else "done"
            "failed" -> "failed"
            else -> null
        }
    }

    private fun levelOf(entry: SessionEntry): NotificationLevel {
        val worker = entry.parent != null && entry.requestedBy == null
        return when {
            entry.prompt is Prompt.Question || entry.prompt is Prompt.AtWindow ||
                entry.prompt is Prompt.Permission -> NotificationLevel.Asks
            worker -> NotificationLevel.Workers
            entry.prompt is Prompt.Reply -> NotificationLevel.Asks
            entry.state == "failed" -> NotificationLevel.Failed
            else -> NotificationLevel.Turn
        }
    }

    private fun statusOf(entry: SessionEntry): String {
        val badge = sessionStatus(entry).label
        return when {
            entry.prompt is Prompt.Reply || entry.state == "done" ->
                if (entry.prompt !is Prompt.Reply && (entry.parent == null || entry.requestedBy != null)) "Turn finished" else "Turn finished · $badge"
            levelOf(entry) == NotificationLevel.Workers && entry.prompt !is Prompt.AtWindow &&
                entry.prompt !is Prompt.Question && entry.prompt !is Prompt.Permission -> "$badge · worker of ${entry.parentName.orEmpty().ifEmpty { "its opener" }}"
            else -> badge
        }
    }
}
