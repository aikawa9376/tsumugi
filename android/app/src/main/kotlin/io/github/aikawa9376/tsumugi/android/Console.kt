package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.staticCompositionLocalOf
import io.github.aikawa9376.tsumugi.core.ConsoleKey
import io.github.aikawa9376.tsumugi.core.ConsoleReadOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleScreen
import io.github.aikawa9376.tsumugi.core.ConsoleSendOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleSpan
import io.github.aikawa9376.tsumugi.core.TerminalEntry

/** What the button beside the message field does. */
internal enum class ComposerButton { Send, Pause }

/**
 * The button beside the field is the pause button only while the session works, the field is
 * empty and nothing is attached. The verdicts are the core's: [supported] is whether the work
 * machine takes the ask and [canInterrupt] whether this session's agent stops with one key; this
 * only chooses between them.
 */
internal fun composerButton(
    supported: Boolean,
    live: Boolean,
    canInterrupt: Boolean,
    typed: Boolean,
    attached: Boolean,
    sending: Boolean,
): ComposerButton =
    if (supported && live && canInterrupt && !typed && !attached && !sending) ComposerButton.Pause
    else ComposerButton.Send

/** Where pausing one session stands, for the pause button and its note. */
data class PauseStatus(val sending: Boolean = false, val note: String? = null, val sent: Int = 0)

/** Where pausing each session stands. */
class Pauses(private val bySession: Map<SessionKey, PauseStatus> = emptyMap()) {
    operator fun get(session: SessionKey): PauseStatus = bySession[session] ?: PauseStatus()

    fun canPause(session: SessionKey): Boolean = !get(session).sending

    val isEmpty: Boolean get() = bySession.isEmpty()

    /**
     * Forget how pausing went for sessions that cannot be paused now: a note about an earlier turn
     * has no place beside a later one. A pause on its way is kept to settle.
     */
    fun keepOnly(pausable: Set<String>): Pauses {
        val kept = bySession.filter { (session, status) -> status.sending || session.session in pausable }
        return if (kept.size == bySession.size) this else Pauses(kept)
    }

    fun sending(session: SessionKey) = Pauses(bySession + (session to get(session).copy(sending = true, note = null)))

    fun settled(session: SessionKey, outcome: ConsoleSendOutcome): Pauses {
        val before = get(session)
        val sent = outcome == ConsoleSendOutcome.Sent
        val after = PauseStatus(sending = false, note = pauseNote(outcome), sent = if (sent) before.sent + 1 else before.sent)
        return Pauses(bySession + (session to after))
    }
}

/** What went wrong with a pause, in words; nothing when it went through. */
internal fun pauseNote(outcome: ConsoleSendOutcome): String? = when (outcome) {
    ConsoleSendOutcome.Sent -> null
    is ConsoleSendOutcome.Unsupported -> outcome.why
    is ConsoleSendOutcome.NotSent -> "Not paused. ${outcome.why}"
    is ConsoleSendOutcome.Refused -> "Pause refused. ${outcome.why}"
    is ConsoleSendOutcome.Unconfirmed -> "Pause unconfirmed. ${outcome.why}"
}

/** What went wrong with keys sent to the console, in words; nothing when they went through. */
internal fun keysNote(outcome: ConsoleSendOutcome): String? = when (outcome) {
    ConsoleSendOutcome.Sent -> null
    is ConsoleSendOutcome.Unsupported -> outcome.why
    is ConsoleSendOutcome.NotSent -> "Not sent. ${outcome.why}"
    is ConsoleSendOutcome.Refused -> "Refused. ${outcome.why}"
    is ConsoleSendOutcome.Unconfirmed -> "Unconfirmed. ${outcome.why} Read the screen before sending again."
}

/** A console of one session on one connection; reads for another are refused. */
internal data class ConsoleSource(val session: SessionKey, val generation: String, val terminal: Boolean = false)

internal class ConsoleActions(
    val read: suspend (ConsoleSource) -> ConsoleReadOutcome,
    val send: suspend (ConsoleSource, List<ConsoleKey>) -> ConsoleSendOutcome,
    val sendText: suspend (ConsoleSource, String, Boolean) -> ConsoleSendOutcome,
    val keyAllowed: (ConsoleKey, Boolean) -> Boolean,
    val textAllowed: (String, Boolean) -> Boolean,
)

/** What the session sheet needs to open the console view, and what the view reads through. */
internal data class SessionConsole(
    val supported: Boolean,
    val live: Boolean,
    val machine: String?,
    val generation: String?,
    val actions: ConsoleActions,
    val inputSupported: Boolean = false,
    val terminalSupported: Boolean = false,
    val terminals: List<TerminalEntry> = emptyList(),
    val terminal: Boolean = false,
) {
    fun allows(key: RescueKey) = actions.keyAllowed(key.key, inputSupported)
    fun allows(text: String) = actions.textAllowed(text, inputSupported)

    /** Reads and keys go only while the connection is live and the work machine takes them. */
    val available: Boolean get() = supported && live

    fun source(session: String): ConsoleSource? {
        val machine = machine ?: return null
        val generation = generation ?: return null
        return ConsoleSource(SessionKey(machine, session), generation, terminal)
    }
}

/** Pauses a session; the composer's pause button asks it. */
internal val LocalPauseSession = androidx.compose.runtime.compositionLocalOf<(SessionKey) -> Unit> { {} }

internal val LocalSessionConsole = staticCompositionLocalOf<SessionConsole?> { null }

/** Why the console view cannot be used now; nothing while it can. */
internal fun consoleUnavailable(live: Boolean, supported: Boolean): String? = when {
    !live -> "Offline. Reconnect to read the screen."
    !supported -> "The work machine is too old to show its screen; update it."
    else -> null
}

internal fun consoleFontSize(size: Int) = size.coerceIn(9, 16)

internal class ConsoleBackoff(followUp: Boolean, manual: Boolean) {
    private val normal = Backoff(4_000L, 16_000L)
    private val early = when {
        !followUp -> emptyList()
        manual -> listOf(CONSOLE_KEY_SETTLE_MS, 1_000L, 2_000L)
        else -> listOf(1_000L, 2_000L)
    }.iterator()

    fun next(changed: Boolean) = if (early.hasNext()) early.next() else normal.next(changed)
}

internal fun consoleBackoff(followUp: Boolean = false, manual: Boolean = false) =
    ConsoleBackoff(followUp, manual)

/** Time a typed key is given to show before the screen is read again. */
internal const val CONSOLE_KEY_SETTLE_MS = 350L

/** What the console view holds: the last screen read, and what has gone wrong since. */
internal data class ConsoleView(
    val screen: ConsoleScreen? = null,
    /** Why the last read failed; the screen above is then out of date. */
    val problem: String? = null,
    val reading: Boolean = false,
    val sending: Boolean = false,
    /** What went wrong with the last keys sent. */
    val keyNote: String? = null,
) {
    fun reading(): ConsoleView = copy(reading = true)

    fun linesChanged(outcome: ConsoleReadOutcome): Boolean =
        outcome is ConsoleReadOutcome.Screen && outcome.screen.lines != screen?.lines

    fun read(outcome: ConsoleReadOutcome): ConsoleView = when (outcome) {
        is ConsoleReadOutcome.Screen -> copy(screen = outcome.screen, problem = null, reading = false)
        is ConsoleReadOutcome.Unsupported -> copy(problem = outcome.why, reading = false)
        is ConsoleReadOutcome.Failed -> copy(problem = outcome.why, reading = false)
    }

    fun sending(): ConsoleView = copy(sending = true, keyNote = null)

    fun sent(outcome: ConsoleSendOutcome): ConsoleView = copy(sending = false, keyNote = keysNote(outcome))

    /** Keys go only while the screen can be read, one batch at a time. */
    fun canSend(available: Boolean): Boolean = available && !sending

    /** The screen is shown as out of date when it could not be read lately or cannot be now. */
    fun stale(available: Boolean): Boolean = screen != null && (!available || problem != null)

    /** The line over the screen when it is not simply current. */
    fun status(unavailable: String?): String? = when {
        unavailable != null -> if (screen != null) "Out of date. $unavailable" else unavailable
        problem != null -> if (screen != null) "Out of date. $problem" else problem
        else -> null
    }
}

/** The keys the rescue bar sends, in the order it draws them. */
internal enum class RescueKey(val label: String, val key: ConsoleKey, val confirms: Boolean = false) {
    Esc("Esc", ConsoleKey.ESC),
    Up("↑", ConsoleKey.UP),
    Down("↓", ConsoleKey.DOWN),
    Left("←", ConsoleKey.LEFT),
    Right("→", ConsoleKey.RIGHT),
    Tab("Tab", ConsoleKey.TAB),
    BackTab("Shift+Tab", ConsoleKey.BACK_TAB),
    Space("Space", ConsoleKey.SPACE),
    Backspace("BS", ConsoleKey.BACKSPACE),
    Enter("Enter", ConsoleKey.ENTER),
    CtrlC("Ctrl+C", ConsoleKey.CTRL_C, confirms = true),
    CtrlD("Ctrl+D", ConsoleKey.CTRL_D, confirms = true),
}

/** A span's colours as `0xRRGGBB`, with the console's own where the span names none. */
internal data class SpanColors(val foreground: UInt, val background: UInt?)

/** Inverse swaps the two; the background stays unpainted (null) unless the span or its inverse names one. */
internal fun spanColors(span: ConsoleSpan, defaultForeground: UInt, defaultBackground: UInt): SpanColors {
    val foreground = span.foreground ?: defaultForeground
    val background = span.background
    return if (span.inverse) SpanColors(background ?: defaultBackground, foreground)
    else SpanColors(foreground, background)
}

internal class ConsoleInput(val text: String = "", val hidden: Boolean = false) {
    fun leaving() = if (hidden) ConsoleInput() else this
    fun after(result: ConsoleSendOutcome) =
        if (result == ConsoleSendOutcome.Sent || result is ConsoleSendOutcome.Unconfirmed) ConsoleInput() else this
}

internal data class ConsoleTarget(val id: String, val name: String, val entry: TerminalEntry? = null) {
    fun acceptsInput(exit: Int?) = entry == null || (entry.running && exit == null)

    fun warning(key: RescueKey): String {
        val subject = if (entry == null) "the agent" else "the running program"
        return if (key == RescueKey.CtrlD) "This can signal the end of input and close $subject."
        else if (entry == null) "This interrupts the running program and can end the agent."
        else "This can interrupt and end $subject."
    }
}

internal fun TerminalEntry.target() = ConsoleTarget(id, name, this)

internal const val EmptyTerminals = "No terminals open"

internal fun terminalGroups(entries: List<TerminalEntry>) = entries.groupBy {
    when {
        !it.running -> "Exited"
        it.openedByAgent -> "Opened by agents"
        else -> "Other running"
    }
}

internal fun terminalUnavailable(live: Boolean, supported: Boolean) =
    if (live && !supported) "The work machine is too old to show terminals; update it."
    else consoleUnavailable(live, supported)
