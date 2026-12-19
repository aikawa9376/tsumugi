package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle

@Composable
internal fun ForegroundPolling(vararg keys: Any?, poll: suspend () -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle, *keys) {
        lifecycle.pollWhileStarted(poll)
    }
}

internal suspend fun Lifecycle.pollWhileStarted(poll: suspend () -> Unit) {
    repeatOnLifecycle(Lifecycle.State.STARTED) { poll() }
}
