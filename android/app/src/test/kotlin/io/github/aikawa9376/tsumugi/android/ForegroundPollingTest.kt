package io.github.aikawa9376.tsumugi.android

import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.*
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class ForegroundPollingTest {
    @Test
    fun `polling stops in the background and refreshes immediately on return`() = runTest {
        Dispatchers.setMain(StandardTestDispatcher(testScheduler))
        try {
            val owner = object : LifecycleOwner {
                override val lifecycle = LifecycleRegistry.createUnsafe(this)
            }
            val lifecycle = owner.lifecycle
            var calls = 0
            launch {
                lifecycle.pollWhileStarted {
                    while (true) {
                        calls++
                        delay(1_000)
                    }
                }
            }
            lifecycle.currentState = Lifecycle.State.STARTED
            runCurrent()
            assertEquals(1, calls)
            advanceTimeBy(1_500)
            assertEquals(2, calls)
            lifecycle.currentState = Lifecycle.State.CREATED
            advanceTimeBy(5_000)
            assertEquals(2, calls)
            lifecycle.currentState = Lifecycle.State.STARTED
            runCurrent()
            assertEquals(3, calls)
            lifecycle.currentState = Lifecycle.State.DESTROYED
            runCurrent()
        } finally {
            Dispatchers.resetMain()
        }
    }
}
