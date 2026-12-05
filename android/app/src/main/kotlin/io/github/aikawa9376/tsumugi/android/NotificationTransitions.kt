package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

internal data class SessionAlert(val target: SessionKey, val name: String, val status: String)

internal class NotificationTransitions(private val machine: String) {
    private data class Wait(val kind: String, val number: ULong?)

    private var host: String? = null
    private var previous = emptyMap<String, Wait>()

    fun take(host: String, sessions: List<SessionEntry>, viewing: SessionKey?): List<SessionAlert> {
        val sameHost = this.host == host
        val next = mutableMapOf<String, Wait>()
        val alerts = mutableListOf<SessionAlert>()
        for (entry in sessions) {
            val kind = when (val prompt = entry.prompt) {
                is Prompt.Question -> "waiting for input"
                is Prompt.AtWindow -> prompt.asks
                is Prompt.Reply -> "done"
                else -> "done".takeIf { entry.state == "done" }
            } ?: continue
            val before = previous[entry.session]?.takeIf { sameHost && it.kind == kind }
            // The host can clear a wait number before its session listing changes.
            next[entry.session] = Wait(kind, entry.wait ?: before?.number)
            val newWait = entry.wait != null && before?.number != null && entry.wait != before.number
            val target = SessionKey(machine, entry.session)
            if (sameHost && (before == null || newWait) && target != viewing) {
                val badge = sessionStatus(entry).label
                val status = if (entry.prompt is Prompt.Reply) "Turn finished · $badge" else badge
                alerts += SessionAlert(target, entry.name, status)
            }
        }
        this.host = host
        previous = next
        return alerts
    }
}
