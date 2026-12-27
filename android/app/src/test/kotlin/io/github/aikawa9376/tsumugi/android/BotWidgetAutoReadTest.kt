package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotAddress
import java.util.concurrent.CountDownLatch
import java.util.concurrent.FutureTask
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BotWidgetAutoReadTest {
    private val values = MapValues()
    private val store = WidgetStore(values)
    private val config = WidgetConfig("m", "p", "b", "Bot", "Project")

    init {
        store.configure(1, config)
        store.configure(2, config)
    }

    private fun arm() {
        if (store.cache(1)!!.autoRead == AutoReadMode.Off) store.toggleAutoRead(1)
        assertTrue(store.armAutoRead(1, config, 100, "before"))
    }

    private fun consume(
        text: String? = "after", now: Long = 101, call: Boolean = false, visible: Boolean = false,
        started: Long = 100, working: Boolean = false, source: WidgetStore = store,
        quiet: Boolean = false, failed: Boolean = false,
    ) = source.consumeAutoRead(1, config, started, now, text, working, call, visible, quiet, failed)

    @Test
    fun only_a_voice_send_on_an_enabled_widget_arms_its_own_turn() {
        assertFalse(store.armAutoRead(1, config, 100, "before"))
        store.toggleAutoRead(1)
        assertEquals(AutoReadMode.Off, store.cache(2)!!.autoRead)
        assertEquals(AutoRead.Wait, consume())
        arm()
        assertEquals(AutoRead.Wait, consume(started = 99))
        assertEquals(AutoRead.Wait, consume(working = true))
        assertEquals(AutoRead.Play, consume())
        assertEquals(AutoRead.Wait, consume())
        assertNull(store.cache(1)!!.pendingAutoReadAtMs)
    }

    @Test
    fun an_earlier_refresh_failure_does_not_hide_the_reply_to_a_confirmed_send() {
        store.offline(1, config, "Offline", now = 90)
        arm()
        val chat = testSession("chat", state = "idle").copy(homeChat = BotAddress("p", "b"), lastAgent = "new")
        assertTrue(store.take("m", listOf(chat), 101).single { it.id == 1 }.needsReply)
        assertTrue(store.take("m", listOf(chat), 102).isEmpty())
    }

    @Test
    fun a_reply_not_to_be_heard_spends_the_turn_and_one_not_written_yet_does_not() {
        for (read in listOf(
            { consume(call = true) }, { consume(visible = true) }, { consume(failed = true) },
            { consume(now = 100 + AUTO_READ_MS) }, { consume(now = 99) },
        )) {
            arm()
            assertEquals(AutoRead.Skip, read())
            assertNull(store.cache(1)!!.pendingAutoReadAtMs)
        }
        arm()
        for (text in listOf("before", null, " ")) assertEquals(AutoRead.Wait, consume(text))
        // The reply to what was said into this device is read though it is silenced, however long it took.
        assertEquals(AutoRead.Play, consume(now = 99 + AUTO_READ_MS, quiet = true))
    }

    @Test
    fun every_new_reply_is_read_once_when_all_are_wanted() {
        store.read(1, config, null, "shown", 90)
        store.toggleAutoRead(1)
        assertEquals(AutoReadMode.All, store.toggleAutoRead(1))
        assertEquals(AutoRead.Wait, consume("shown"))
        assertEquals(AutoRead.Wait, consume("on it", working = true))
        assertEquals(AutoRead.Play, consume("on it"))
        assertEquals(AutoRead.Wait, consume("on it"))
        assertEquals(AutoRead.Play, consume("done"))
        // One that came while it was to be quiet is not made up for later.
        assertEquals(AutoRead.Skip, consume("in a call", call = true))
        assertEquals(AutoRead.Wait, consume("in a call"))
        assertEquals(AutoRead.Wait, consume("at night", quiet = true))
        assertEquals(AutoRead.Wait, consume("at night"))
        assertEquals(AutoRead.Wait, consume("broke", failed = true))
        arm()
        assertEquals(AutoRead.Play, consume("answer", quiet = true))
        assertEquals(AutoRead.Wait, consume("answer"))
    }

    @Test
    fun turning_off_cancelling_and_replacing_a_bot_clear_pending_speech() {
        arm()
        store.toggleAutoRead(1)
        assertNull(store.cache(1)!!.pendingAutoReadAtMs)
        assertEquals(AutoReadMode.Off, store.toggleAutoRead(1))
        assertNull(store.cache(1)!!.pendingBaseline)
        arm()
        store.cancelAutoRead(1)
        assertNull(store.cache(1)!!.pendingAutoReadAtMs)
        arm()
        store.configure(1, config.copy(bot = "other"))
        assertNull(store.cache(1)!!.pendingAutoReadAtMs)
        assertEquals(AutoReadMode.Off, store.cache(1)!!.autoRead)
    }

    @Test
    fun competing_refreshes_across_store_instances_claim_a_reply_once() {
        arm()
        val start = CountDownLatch(1)
        val tasks = List(2) {
            FutureTask<AutoRead> {
                start.await()
                consume(source = WidgetStore(values))
            }.also { Thread(it).start() }
        }
        start.countDown()
        assertEquals(1, tasks.count { it.get() == AutoRead.Play })
    }

    @Test
    fun a_replaced_speaker_cannot_end_the_new_turn() {
        val old = BotSpeechTurn(1, 0)
        assertFalse(old.ends(2, SpeechEvent.Stop, null))
        assertFalse(old.ends(2, SpeechEvent.Done, "1:0"))
        assertTrue(BotSpeechTurn(2, 0).ends(2, SpeechEvent.Done, "2:0"))
    }
}
