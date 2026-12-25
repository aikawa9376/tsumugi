package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Standing
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.MonotonicFrameClock
import androidx.compose.runtime.Recomposer
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.*
import org.junit.Test

class DraftFieldsTest {
    private val key = SessionKey("machine", "a")
    private val target = PromptTarget(key, "gen")

    @Test
    fun a_side_chat_clears_only_the_draft_it_sent_and_only_on_success() = runBlocking {
        val image = DraftImage("image/png", byteArrayOf(1))
        val state = MutableStateFlow(Screen(drafts = Drafts().attach(key, image)))
        val fields = DraftFields(this, state) { false }
        fields.edit(key) { "idea" }
        val sent = fields.forSend(target)!!
        fields.finishSideChat(target, sent, false)
        assertEquals(sent, fields.forSend(target))
        fields.edit(key) { "another idea" }
        fields.finishSideChat(target, sent, true)
        assertEquals("another idea", fields.forSend(target)!!.text)
        fields.finishSideChat(target, fields.forSend(target)!!, true)
        assertEquals("", fields[key].text.toString())
        assertTrue(state.value.drafts[key].images.isEmpty())
    }

    @Test
    fun typing_recomposes_only_the_field_and_send_readiness() = runBlocking(Frames) {
        val state = MutableStateFlow(Screen())
        val fields = DraftFields(this, state)
        val field = fields[key]
        var screens = 0
        var inputs = 0
        var buttons = 0
        val recomposer = Recomposer(coroutineContext)
        val job = launch { recomposer.runRecomposeAndApplyChanges() }
        yield()
        val composition = Composition(object : AbstractApplier<Unit>(Unit) {
            override fun insertBottomUp(index: Int, instance: Unit) {}
            override fun insertTopDown(index: Int, instance: Unit) {}
            override fun move(from: Int, to: Int, count: Int) {}
            override fun remove(index: Int, count: Int) {}
            override fun onClear() {}
        }, recomposer)
        val owner = object : LifecycleOwner {
            override val lifecycle = LifecycleRegistry.createUnsafe(this)
        }
        owner.lifecycle.currentState = Lifecycle.State.RESUMED
        val edits = mutableListOf<String>()
        lateinit var form: SyncedTextField
        try {
            composition.setContent {
                CompositionLocalProvider(LocalLifecycleOwner provides owner) {
                    form = rememberSyncedTextFieldState(key, "", onUserEdit = { edits.add(it) })
                }
                val screen by state.collectAsState()
                val input = remember(screen) { ComposerInput(field) { screen.drafts.canSend(target, it) } }
                screens++
                Count { input.field.text.also { inputs++ } }
                Count { input.sendEnabled.also { buttons++ } }
            }
            yield()
            for (word in listOf("は", "ば", "ばっ", "")) {
                field.edit { replace(0, length, word) }
                Snapshot.sendApplyNotifications()
                yield()
                recomposer.awaitIdle()
            }
            form.state.edit { append("latest") }
            Snapshot.sendApplyNotifications()
            // A pause longer than the old debounce must not publish the edit.
            delay(350)
            assertTrue(edits.isEmpty())
            owner.lifecycle.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
            assertEquals(listOf("latest"), edits)
            form.state.edit { append(" words") }
            composition.dispose()
            assertEquals(listOf("latest", "latest words"), edits)
            assertEquals(1, screens)
            assertEquals(5, inputs)
            assertEquals(3, buttons)
        } finally {
            composition.dispose()
            recomposer.cancel()
            job.join()
        }
    }

    @Test
    fun queued_edits_use_the_committed_words_and_survive_switching_sessions() = runBlocking {
        val composing = mutableStateOf(true)
        val fields = DraftFields(this, MutableStateFlow(Screen())) { composing.value }
        val field = fields[key]
        field.edit { append("は") }
        fields.edit(key) { joinSpoken(it, "voice") }
        fields.edit(key) { "$it\n\npull" }
        yield()
        assertEquals("は", field.text.toString())
        field.edit { replace(0, length, "ば") }
        fields[key.copy(session = "b")].edit { append("other") }
        composing.value = false
        Snapshot.sendApplyNotifications()
        yield()
        assertEquals("ばvoice\n\npull", fields[key].text.toString())
    }

    @Test
    fun outside_writes_use_the_live_draft_without_publishing_its_text() = runBlocking {
        val state = MutableStateFlow(Screen(
            machine = key.machine, session = key.session, standing = Standing.Live,
            sessions = listOf(testSession("a")), generation = "host:terminal",
        ))
        val fields = DraftFields(this, state)
        val source = checkNotNull(state.value.promptPickerSource())
        val image = DraftImage("image/png", byteArrayOf(1))
        state.value = state.value.attached(ImageTarget.Prompt(key), image)
        val attached = state.value
        fields.update(key) { state.value.pickedPrompt(source, "/plan ", live = it) }
        fields[key].edit { append("今日") }
        fields.update(key) { it.prefilled(key, "ignored") }
        fields.update(key) { it.requested(key, "issues") }
        fields.update(key) { it.append(key, "pull") }
        assertSame(attached, state.value)
        assertEquals("", state.value.drafts[key].text)
        val sent = fields.forSend(target)!!
        assertEquals("/plan 今日\n\nissues\n\npull", sent.text)
        assertEquals(listOf(image), sent.images)
        state.value = state.value.copy(drafts = state.value.drafts.sending(target))
        assertNull(fields.forSend(target))
        fields.update(key) { it.requested(key, "next") }
        fields.update(key) { it.settled(target, Delivery.Sent) }
        assertEquals("next", fields[key].text.toString())
        assertTrue(state.value.drafts[key].images.isEmpty())
        fields.edit(key) { "" }
        fields.update(key) { it.prefilled(key, "bot") }
        assertEquals("bot", fields[key].text.toString())
    }

    private object Frames : MonotonicFrameClock {
        override suspend fun <R> withFrameNanos(onFrame: (Long) -> R) = onFrame(System.nanoTime())
    }
}

@Composable
private fun Count(read: () -> Unit) = read()
