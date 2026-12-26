package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.Standing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private class MapValues : KeyValues {
    val kept = mutableMapOf<String, String>()
    override fun get(key: String) = kept[key]
    override fun keys(): Set<String> = kept.keys.toSet()
    override fun put(changes: Map<String, String?>) {
        for ((key, value) in changes) if (value == null) kept.remove(key) else kept[key] = value
    }
}

private fun config(bot: String, machine: String = "m") = WidgetConfig(machine, "p", bot, bot.uppercase(), "Project")

private fun chat(bot: String, state: String = "working", lastAgent: String? = null) =
    testSession("s-$bot", state = state).copy(homeChat = BotAddress("p", bot), lastAgent = lastAgent)

class BotWidgetModelTest {
    @Test
    fun only_an_offline_widget_with_a_saved_reply_needs_a_separate_error() {
        val cache = WidgetCache(config("a"), WidgetState.Offline, "saved", 0, "Update host")
        assertEquals("Update host", widgetErrorBanner(cache))
        assertEquals("Out of reach. Tap ↻ to try again.", widgetErrorBanner(cache.copy(error = null)))
        assertNull(widgetErrorBanner(cache.copy(reply = null)))
        assertNull(widgetErrorBanner(cache.copy(state = WidgetState.Idle)))
    }

    private val values = MapValues()
    private val store = WidgetStore(values)

    @Test
    fun each_widget_is_updated_on_its_own_by_the_sessions_of_its_machine() {
        store.configure(1, config("a"))
        store.configure(2, config("b"))
        store.configure(3, config("a", machine = "other"))

        val changes = store.take("m", listOf(chat("a"), chat("b", "idle")), now = 5)

        assertEquals(listOf(1, 2), changes.map { it.id })
        assertEquals(WidgetState.Working, store.cache(1)?.state)
        assertEquals(WidgetState.Idle, store.cache(2)?.state)
        assertNull(store.cache(3)?.state?.takeIf { it != WidgetState.Offline })
        assertTrue(store.take("m", listOf(chat("a"), chat("b", "idle")), now = 6).isEmpty())
    }

    @Test
    fun a_turn_that_ends_asks_for_the_reply_and_one_that_starts_does_not() {
        store.configure(1, config("a"))
        assertEquals(false, store.take("m", listOf(chat("a")), now = 1).single().needsReply)
        assertEquals(true, store.take("m", listOf(chat("a", "idle")), now = 2).single().needsReply)
        assertEquals(true, store.take("m", listOf(chat("a", "failed")), now = 3).isNotEmpty())
    }

    @Test
    fun a_reply_the_list_carries_is_kept_and_a_list_without_one_keeps_the_last() {
        store.configure(1, config("a"))
        store.take("m", listOf(chat("a", lastAgent = "done  it")), now = 1)
        assertEquals("done it", store.cache(1)?.reply)
        store.take("m", listOf(chat("a", "idle")), now = 2)
        assertEquals("done it", store.cache(1)?.reply)
    }

    @Test
    fun the_whole_of_a_reply_whose_start_a_list_told_is_read_once_it_is_written() {
        store.configure(1, config("a"))
        assertEquals(false, store.take("m", listOf(chat("a", lastAgent = "one two")), now = 1).single().needsReply)
        val written = listOf(chat("a", "idle", lastAgent = "one two three…"))
        assertEquals(true, store.take("m", written, now = 2).single().needsReply)
        store.read(1, chat("a", "idle"), "one two\n\nthree four", now = 3)
        assertTrue(store.take("m", written, now = 4).isEmpty())
        assertEquals("one two\n\nthree four", store.cache(1)?.reply)
    }

    @Test
    fun a_reply_keeps_its_lines_and_loses_the_marks_of_its_markdown() {
        assertEquals(
            "Done\n\n• #186: see docs\n  • run cargo test\n1. next",
            widgetReply("## Done\n\n\n\n- **#186**: see  [docs](https://example.com)\n  - run `cargo test`\n1. next\n"),
        )
    }

    @Test
    fun a_bot_with_no_listed_chat_is_idle_and_keeps_its_reply() {
        store.configure(1, config("a"))
        store.read(1, chat = null, reply = "hello", now = 1)
        assertEquals(WidgetState.Idle, store.cache(1)?.state)
        store.read(1, chat = null, reply = null, now = 2)
        assertEquals("hello", store.cache(1)?.reply)
        assertEquals(2L, store.cache(1)?.updatedAtMs)
        store.offline(1)
        assertEquals(WidgetState.Offline, store.cache(1)?.state)
        assertEquals("hello", store.cache(1)?.reply)
    }

    @Test
    fun why_a_read_failed_is_kept_until_a_read_succeeds_or_another_bot_is_chosen() {
        val why = "Update Tsumugi on the work machine to use the bot widget"
        store.configure(1, config("a"))
        store.offline(1, why)
        assertEquals(why, store.cache(1)?.error)
        store.take("m", listOf(chat("a", "idle")), now = 1)
        assertEquals(why, store.cache(1)?.error)
        store.read(1, chat = null, reply = null, now = 2)
        assertNull(store.cache(1)?.error)

        store.offline(1, why)
        store.configure(1, config("a"))
        assertEquals(why, store.cache(1)?.error)
        store.configure(1, config("b"))
        assertNull(store.cache(1)?.error)
    }

    @Test
    fun a_widget_with_no_reply_asks_for_one_when_it_first_hears_of_an_idle_chat() {
        store.configure(1, config("a"))
        assertEquals(true, store.take("m", listOf(chat("a", "idle")), now = 1).single().needsReply)
        store.read(1, chat("a", "idle"), reply = "hello", now = 2)
        assertTrue(store.take("m", listOf(chat("a", "idle")), now = 3).isEmpty())
    }

    @Test
    fun a_failed_read_is_not_asked_again_by_each_list_but_by_the_end_of_a_turn() {
        store.configure(1, config("a"))
        store.offline(1, "too old")
        assertEquals(false, store.take("m", listOf(chat("a", "idle")), now = 1).single().needsReply)
        store.take("m", listOf(chat("a")), now = 2)
        assertEquals(true, store.take("m", listOf(chat("a", "idle")), now = 3).single().needsReply)
    }

    @Test
    fun only_a_lost_or_refused_connection_is_a_problem_to_report() {
        assertEquals("gone", connectionProblem(Standing.Lost("gone")))
        assertEquals("revoked", connectionProblem(Standing.Refused("revoked")))
        assertNull(connectionProblem(Standing.Connecting))
        assertNull(connectionProblem(Standing.Live))
    }

    @Test
    fun removing_a_widget_leaves_nothing_of_it() {
        store.configure(1, config("a"))
        store.configure(2, config("b"))
        store.read(1, chat = null, reply = "hello", now = 1)
        store.offline(1, "gone")
        store.remove(1)
        assertNull(store.cache(1))
        assertEquals(listOf(2), store.ids())
        assertTrue(values.kept.keys.none { it.startsWith("widget.1.") })
    }

    @Test
    fun choosing_another_bot_drops_the_reply_of_the_one_before() {
        store.configure(1, config("a"))
        store.read(1, chat = null, reply = "hello", now = 1)
        store.configure(1, config("b"))
        assertNull(store.cache(1)?.reply)
    }

    @Test
    fun the_five_states_follow_the_tones_of_the_session_badge() {
        assertEquals(WidgetState.Working, widgetState(StatusTone.Working))
        assertEquals(WidgetState.Waiting, widgetState(StatusTone.Attention))
        assertEquals(WidgetState.Idle, widgetState(StatusTone.Done))
        assertEquals(WidgetState.Idle, widgetState(StatusTone.Idle))
        assertEquals(WidgetState.Error, widgetState(StatusTone.Error))
    }
}
