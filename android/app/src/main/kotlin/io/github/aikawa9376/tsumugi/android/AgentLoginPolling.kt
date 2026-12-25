package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AgentLoginProfile

/** What decides when the sign-ins are asked for: each time runs every agent's program on the machine. */
internal data class AgentLoginPolling(
    val dialog: Boolean,
    val settings: Boolean,
    val profiles: List<AgentLoginProfile>?,
) {
    /** How long to wait before asking, or null until something here changes; `answered` tells how the last ask went. */
    fun delayAfter(previous: AgentLoginPolling?, answered: Boolean = true): Long? = when {
        previous == null || dialog && !previous.dialog || settings && !previous.settings -> 0L
        !answered || dialog || settings || profiles == null || profiles.any { it.loggedOut } -> 60_000L
        else -> null
    }
}
