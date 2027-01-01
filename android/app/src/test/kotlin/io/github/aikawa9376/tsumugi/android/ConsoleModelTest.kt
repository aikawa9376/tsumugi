package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ConsoleKey
import io.github.aikawa9376.tsumugi.core.ConsoleLine
import io.github.aikawa9376.tsumugi.core.ConsoleReadOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleScreen
import io.github.aikawa9376.tsumugi.core.ConsoleSendOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleSpan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ConsoleModelTest {
    @Test
    fun only_new_console_lines_reset_the_wait() {
        val before = ConsoleView(screen(1uL, "one"))
        assertFalse(before.linesChanged(ConsoleReadOutcome.Screen(screen(2uL, "one"))))
        assertFalse(before.linesChanged(ConsoleReadOutcome.Failed("offline")))
        assertTrue(before.linesChanged(ConsoleReadOutcome.Screen(screen(3uL, "two"))))
    }

    @Test
    fun copying_the_display_preserves_blank_rows_and_spaces() {
        assertEquals("  first  \n\n末尾", consoleText(screen(1uL, "  first  ", "", "末尾")).text)
    }

    @Test
    fun console_type_has_a_readable_range_even_after_restoring_an_old_preference() {
        assertEquals(9, consoleFontSize(8))
        assertEquals(12, consoleFontSize(12))
        assertEquals(16, consoleFontSize(17))
    }

    private fun button(
        supported: Boolean = true,
        live: Boolean = true,
        canInterrupt: Boolean = true,
        typed: Boolean = false,
        attached: Boolean = false,
        sending: Boolean = false,
    ) = composerButton(supported, live, canInterrupt, typed, attached, sending)

    @Test
    fun a_working_session_with_an_empty_field_pauses() {
        assertEquals(ComposerButton.Pause, button())
    }

    @Test
    fun pending_content_keeps_the_send_button() {
        for ((case, actual) in listOf(
            "typed text" to button(typed = true),
            "attachment" to button(attached = true),
            "message in flight" to button(sending = true),
        )) {
            assertEquals(case, ComposerButton.Send, actual)
        }
    }

    @Test
    fun a_session_that_cannot_be_interrupted_sends() {
        // Idle, or an agent without a key that stops a turn alone.
        assertEquals(ComposerButton.Send, button(canInterrupt = false))
    }

    @Test
    fun an_old_work_machine_or_a_lost_connection_sends() {
        assertEquals(ComposerButton.Send, button(supported = false))
        assertEquals(ComposerButton.Send, button(live = false))
    }

    @Test
    fun a_pause_is_asked_once_at_a_time_and_remembers_what_went_wrong() {
        val session = SessionKey("m", "a")
        val pauses = Pauses()
        assertTrue(pauses.canPause(session))

        val sending = pauses.sending(session)
        assertFalse(sending.canPause(session))
        assertTrue(sending[session].sending)
        assertTrue(sending.canPause(SessionKey("m", "b")))

        val refused = sending.settled(session, ConsoleSendOutcome.Refused("The session is resting"))
        assertEquals("Pause refused. The session is resting", refused[session].note)
        assertEquals(0, refused[session].sent)
        assertTrue(refused.canPause(session))

        val sent = refused.sending(session).settled(session, ConsoleSendOutcome.Sent)
        assertNull(sent[session].note)
        assertEquals(1, sent[session].sent)
    }

    @Test
    fun how_a_pause_went_is_forgotten_once_the_session_cannot_be_paused() {
        val a = SessionKey("m", "a")
        val b = SessionKey("m", "b")
        val c = SessionKey("m", "c")
        val pauses = Pauses()
            .sending(a).settled(a, ConsoleSendOutcome.NotSent("offline"))
            .sending(b).settled(b, ConsoleSendOutcome.NotSent("offline"))
            .sending(c)
        val kept = pauses.keepOnly(setOf("a"))
        assertEquals("Not paused. offline", kept[a].note)
        assertNull(kept[b].note)
        assertTrue(kept[c].sending)
        assertTrue(Pauses().isEmpty)
        assertFalse(kept.isEmpty)
        assertSame("nothing forgotten is nothing to draw", kept, kept.keepOnly(setOf("a")))
    }

    @Test
    fun a_pause_note_names_the_failure_and_nothing_for_success() {
        assertNull(pauseNote(ConsoleSendOutcome.Sent))
        assertEquals("Not paused. offline", pauseNote(ConsoleSendOutcome.NotSent("offline")))
        assertEquals("Pause unconfirmed. lost", pauseNote(ConsoleSendOutcome.Unconfirmed("lost")))
        assertEquals("too old", pauseNote(ConsoleSendOutcome.Unsupported("too old")))
    }

    private fun screen(at: ULong = 1uL, vararg rows: String) =
        ConsoleScreen(rows.map { ConsoleLine(listOf(ConsoleSpan(it, null, null, false, false, false, false, false))) }, at, exit = null, title = null)

    @Test
    fun the_screen_read_replaces_the_last_one_and_clears_the_problem() {
        val first = ConsoleView().reading().read(ConsoleReadOutcome.Screen(screen(1uL, "one")))
        assertEquals(1uL, first.screen?.capturedAtMs)
        assertFalse(first.reading)
        assertNull(first.problem)

        val failed = first.reading().read(ConsoleReadOutcome.Failed("The connection was lost"))
        assertEquals(first.screen, failed.screen)
        assertEquals("The connection was lost", failed.problem)

        val second = failed.read(ConsoleReadOutcome.Screen(screen(2uL, "two")))
        assertEquals(2uL, second.screen?.capturedAtMs)
        assertNull(second.problem)
    }

    @Test
    fun the_last_screen_is_out_of_date_once_it_cannot_be_refreshed() {
        val view = ConsoleView().read(ConsoleReadOutcome.Screen(screen(1uL, "one")))
        assertFalse(view.stale(available = true))
        assertTrue(view.stale(available = false))
        assertTrue(view.read(ConsoleReadOutcome.Failed("gone")).stale(available = true))
        // Nothing read yet means nothing to be out of date.
        assertFalse(ConsoleView().stale(available = false))
    }

    @Test
    fun the_status_line_says_why_the_screen_is_missing_or_old() {
        val none = ConsoleView()
        val some = none.read(ConsoleReadOutcome.Screen(screen(1uL, "one")))
        assertNull(some.status(null))
        assertEquals("Offline. Reconnect to read the screen.", none.status(consoleUnavailable(live = false, supported = false)))
        assertEquals(
            "Out of date. Offline. Reconnect to read the screen.",
            some.status(consoleUnavailable(live = false, supported = false)),
        )
        assertEquals(
            "The work machine is too old to show its screen; update it.",
            none.status(consoleUnavailable(live = true, supported = false)),
        )
        assertEquals("Out of date. gone", some.read(ConsoleReadOutcome.Failed("gone")).status(null))
        assertEquals("gone", none.read(ConsoleReadOutcome.Unsupported("gone")).status(null))
        assertNull(consoleUnavailable(live = true, supported = true))
    }

    @Test
    fun keys_go_one_batch_at_a_time_and_only_while_available() {
        val view = ConsoleView()
        assertTrue(view.canSend(available = true))
        assertFalse(view.canSend(available = false))
        assertFalse(view.sending().canSend(available = true))
        assertTrue(view.sending().sent(ConsoleSendOutcome.Sent).canSend(available = true))
    }

    @Test
    fun a_failed_key_says_so_and_an_unconfirmed_one_is_not_resent() {
        val sent = ConsoleView().sending().sent(ConsoleSendOutcome.NotSent("offline"))
        assertEquals("Not sent. offline", sent.keyNote)
        val unknown = ConsoleView().sending().sent(ConsoleSendOutcome.Unconfirmed("lost"))
        assertTrue(unknown.keyNote!!.startsWith("Unconfirmed. lost"))
        assertNull(ConsoleView().sending().sent(ConsoleSendOutcome.Sent).keyNote)
        // Sending again clears the old note.
        assertNull(sent.sending().keyNote)
    }

    @Test
    fun the_rescue_bar_confirms_both_control_keys() {
        assertEquals(
            listOf("Esc", "↑", "↓", "←", "→", "Tab", "Shift+Tab", "Space", "BS", "Enter", "Ctrl+C", "Ctrl+D"),
            RescueKey.entries.map { it.label },
        )
        assertEquals(listOf(RescueKey.CtrlC, RescueKey.CtrlD), RescueKey.entries.filter { it.confirms })
        assertEquals(ConsoleKey.CTRL_C, RescueKey.CtrlC.key)
        assertEquals(ConsoleKey.ESC, RescueKey.Esc.key)
    }

    @Test
    fun a_span_without_colours_takes_the_consoles_and_inverse_swaps_them() {
        val plain = ConsoleSpan("x", null, null, false, false, false, false, false)
        assertEquals(SpanColors(0xCCu, null), spanColors(plain, 0xCCu, 0x11u))

        val coloured = plain.copy(foreground = 0xFF0000u, background = 0x00FF00u)
        assertEquals(SpanColors(0xFF0000u, 0x00FF00u), spanColors(coloured, 0xCCu, 0x11u))
        assertEquals(SpanColors(0x00FF00u, 0xFF0000u), spanColors(coloured.copy(inverse = true), 0xCCu, 0x11u))

        // A cursor block: no colours, only inverse.
        assertEquals(SpanColors(0x11u, 0xCCu), spanColors(plain.copy(inverse = true), 0xCCu, 0x11u))
    }

    @Test
    fun the_console_is_opened_only_with_a_machine_and_a_connection() {
        val actions = ConsoleActions(
            read = { ConsoleReadOutcome.Failed("unused") },
            send = { _, _ -> ConsoleSendOutcome.Sent },
            sendText = { _, _, _ -> ConsoleSendOutcome.Sent },
            keyAllowed = { _, extended -> extended },
            textAllowed = { _, extended -> extended },
        )
        val live = SessionConsole(supported = true, live = true, machine = "m", generation = "g", actions = actions)
        assertEquals(ConsoleSource(SessionKey("m", "s"), "g"), live.source("s"))
        assertTrue(live.available)
        assertFalse(live.allows(RescueKey.Left))
        assertFalse(live.allows("y"))
        val modern = SessionConsole(true, true, "m", "g", actions, inputSupported = true)
        assertTrue(modern.allows(RescueKey.Left))
        assertTrue(modern.allows("y"))
        assertFalse(SessionConsole(true, false, "m", null, actions).available)
        assertFalse(SessionConsole(false, true, "m", "g", actions).available)
        assertNull(SessionConsole(true, true, null, "g", actions).source("s"))
        assertNull(SessionConsole(true, true, "m", null, actions).source("s"))
    }
}
