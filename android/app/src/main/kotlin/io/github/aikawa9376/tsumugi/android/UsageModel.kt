package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.AccountUsage
import io.github.aikawa9376.tsumugi.core.LimitTone
import io.github.aikawa9376.tsumugi.core.MachineUsageLimits
import io.github.aikawa9376.tsumugi.core.ProfileUsage
import io.github.aikawa9376.tsumugi.core.SessionAccount
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.UsageLimit
import io.github.aikawa9376.tsumugi.core.UsageProfileEntry
import io.github.aikawa9376.tsumugi.core.UsageState
import io.github.aikawa9376.tsumugi.core.profileUsage
import kotlin.math.roundToInt

/** What the work machine told of its profiles whose agent has usage limits. */
sealed interface UsageProfiles {
    /** Not told yet. */
    data object Asking : UsageProfiles

    /** A work machine too old to list them. */
    data object TooOld : UsageProfiles
    data class Failed(val why: String) : UsageProfiles
    data class Listed(val profiles: List<UsageProfileEntry>) : UsageProfiles
}

/** Only a login that is signed out is offered to sign in again from the Overview. */
internal fun ProfileUsage.signsIn(): Boolean = state == UsageState.NOT_SIGNED_IN

/** What the usage panel draws: a line of words, or a row for each profile. */
internal sealed interface UsageView {
    data class Say(val text: String) : UsageView
    data class Rows(val rows: List<ProfileUsage>) : UsageView
}

internal fun usageView(profiles: UsageProfiles, accounts: List<AccountUsage>, nowMs: Long): UsageView = when (profiles) {
    UsageProfiles.Asking -> UsageView.Say("Reading the machine's profiles…")
    UsageProfiles.TooOld -> UsageView.Say("Update the work machine to see usage.")
    is UsageProfiles.Failed -> UsageView.Say("Could not read the profiles: ${profiles.why}")
    is UsageProfiles.Listed ->
        if (profiles.profiles.isEmpty()) UsageView.Say("No profile of this machine has usage limits.")
        else UsageView.Rows(profileUsage(profiles.profiles, accounts, nowMs.toULong()))
}

/**
 * The profile a session's details sheet shows the usage of: the one that has the session's login, or one worded
 * as a profile that polls and is signed in while the profiles are not yet known, so that held limits show at
 * once. None where the agent has no usage limits.
 */
internal fun sessionUsageEntry(session: SessionEntry, account: SessionAccount?, profiles: UsageProfiles): UsageProfileEntry? {
    if (account == null) return null
    val candidates = (profiles as? UsageProfiles.Listed)?.profiles.orEmpty()
        .filter { it.agentKey == account.agent && it.home == account.home }
    candidates.firstOrNull { it.name == session.profile }?.let { return it }
    return candidates.singleOrNull() ?: UsageProfileEntry(
        id = session.session, name = session.profile.ifEmpty { session.agent }, agent = session.agent,
        agentKey = account.agent, home = account.home, default = false, pollUsage = true, loggedOut = false,
        usageLimits = MachineUsageLimits(true, true, true),
    )
}

/** The row of [sessionUsageEntry] with what the work machine told of its login. */
internal fun sessionUsageRow(entry: UsageProfileEntry, accounts: List<AccountUsage>, nowMs: Long): ProfileUsage =
    profileUsage(listOf(entry), accounts, nowMs.toULong()).single()

/** What the session sheet needs to show its usage, which the sheet asks to be read while it is open. */
internal class SessionUsageSource(
    val account: SessionAccount?,
    val profiles: UsageProfiles,
    val accounts: List<AccountUsage>,
    val show: (Boolean) -> Unit,
    val refresh: suspend () -> Unit,
)

/** Where the sheets find [SessionUsageSource]; without one they show no usage. */
internal val LocalSessionUsage = androidx.compose.runtime.staticCompositionLocalOf<SessionUsageSource?> { null }

/** A bar's colour: blue under ordinary use, amber once the limit is high and red near it. */
internal fun limitTone(tone: LimitTone): StatusTone = when (tone) {
    LimitTone.NORMAL -> StatusTone.Working
    LimitTone.WARNING -> StatusTone.Attention
    LimitTone.CRITICAL -> StatusTone.Error
}

internal fun resourceValue(used: Float?): String = used?.let { "${it.roundToInt()}%" } ?: "N/A"

/** System readings use the desktop details panel's warning thresholds. */
internal fun resourceTone(used: Float): StatusTone = when {
    used > 95f -> StatusTone.Error
    used > 90f -> StatusTone.Attention
    else -> StatusTone.Working
}

/** What a row says after the profile's name; its icon already tells the agent of a profile named as the agent is. */
internal fun usageAgentNote(row: ProfileUsage): String? = when {
    row.name.equals(row.agent, ignoreCase = true) -> "default".takeIf { row.default }
    row.default -> "${row.agent} · default"
    else -> row.agent
}

internal fun ProfileUsage.runEstimate(): String? = estimate?.takeIf { state == UsageState.LIMITS }

/** What a row says in place of numbers; empty where there are numbers. */
internal fun usageWord(state: UsageState): String? = when (state) {
    UsageState.HIDDEN -> null
    UsageState.NOT_POLLED -> "Not polling"
    UsageState.NOT_SIGNED_IN -> "Not signed in"
    UsageState.UNAVAILABLE -> "Usage unavailable"
    UsageState.WAITING -> "Reading usage…"
    UsageState.LIMITS -> ""
}

/** A limit's share used with when it resets, as the details panel's note says it. */
internal fun limitNote(limit: UsageLimit, nowMs: Long): String {
    if (limit.reset) return "reset"
    val resets = limit.resetsMs ?: return "${limit.used}% used"
    return "${limit.used}% used · resets ${until((resets.toLong() - nowMs).coerceAtLeast(0))}"
}

/** `ms` milliseconds ahead, in the two largest whole units. */
internal fun until(ms: Long): String {
    val minutes = ms / 60_000
    val (h, m) = minutes / 60 to minutes % 60
    val (d, dh) = h / 24 to h % 24
    return when {
        minutes < 1 -> "in under a minute"
        h == 0L -> "in $m min"
        d > 0 -> if (dh == 0L) "in $d d" else "in $d d $dh h"
        m == 0L -> "in $h h"
        else -> "in $h h $m min"
    }
}
