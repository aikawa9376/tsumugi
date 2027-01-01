package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.SwipeToDismissBoxDefaults
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import io.github.aikawa9376.tsumugi.core.Standing
import kotlin.math.abs
import kotlinx.coroutines.launch

internal class ReplyDismissals(private val sessions: Set<String>, private val dismiss: (String) -> Unit) {
    fun action(session: String): (() -> Unit)? = if (session in sessions) ({ dismiss(session) }) else null

    fun swipe(session: String, direction: SwipeToDismissBoxValue) {
        if (direction == SwipeToDismissBoxValue.EndToStart) action(session)?.invoke()
    }
}

internal val LocalReplyDismissals = compositionLocalOf { ReplyDismissals(emptySet()) {} }

@Composable
internal fun ReplyDismissHost(screen: Screen, model: WorkModel, content: @Composable () -> Unit) {
    val notices = remember(screen.machine) { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val needs = screen.board?.overview?.needsYou
    val actions = remember(needs, screen.generation, screen.standing, model) {
        val sessions = needs.orEmpty().filter { it.canDismissReply && screen.standing == Standing.Live }
            .mapTo(mutableSetOf()) { it.session }
        ReplyDismissals(sessions) { session ->
            model.dismissReplyWait(session) { why -> scope.launch { notices.showSnackbar(why) } }
        }
    }
    val nudge: ((String, Boolean) -> Unit)? = if (screen.standing != Standing.Live) null else ({ session, enabled ->
        model.setAutoNudge(session, enabled) { why -> scope.launch { notices.showSnackbar(why) } }
    })
    val cancelWake: ((String) -> Unit)? = if (screen.standing != Standing.Live) null else ({ id ->
        model.cancelWake(id) { why -> scope.launch { notices.showSnackbar(why) } }
    })
    CompositionLocalProvider(
        LocalReplyDismissals provides actions,
        LocalAutoNudge provides nudge,
        LocalCancelWake provides cancelWake,
    ) {
        Box(Modifier.fillMaxSize()) {
            content()
            SnackbarHost(notices, Modifier.align(Alignment.TopCenter))
        }
    }
}

/** One cue per gesture, even when the finger moves back across the threshold. */
internal class ReplySwipeFeedback {
    private var signalled = false

    fun crossed(distance: Float, threshold: Float): Boolean {
        if (signalled || distance < threshold) return false
        signalled = true
        return true
    }
}

@Composable
internal fun ReplySwipe(session: String, content: @Composable () -> Unit) {
    val actions = LocalReplyDismissals.current
    if (actions.action(session) == null) {
        content()
        return
    }
    key(session) {
        val threshold = SwipeToDismissBoxDefaults.positionalThreshold
        val state = rememberSwipeToDismissBoxState(positionalThreshold = threshold)
        val haptics = LocalHapticFeedback.current
        val revealed = remember(state) {
            derivedStateOf { state.dismissDirection == SwipeToDismissBoxValue.EndToStart }
        }
        val scope = rememberCoroutineScope()
        SwipeToDismissBox(
            state = state,
            modifier = Modifier.pointerInput(state, threshold, haptics) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    val feedback = ReplySwipeFeedback()
                    val limit = threshold(size.width.toFloat())
                    // Observe after Material has handled the drag without consuming the row's taps.
                    do {
                        val event = awaitPointerEvent(PointerEventPass.Final)
                        if (state.dismissDirection == SwipeToDismissBoxValue.EndToStart &&
                            feedback.crossed(abs(state.requireOffset()), limit)
                        ) {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
            enableDismissFromStartToEnd = false,
            enableDismissFromEndToStart = true,
            backgroundContent = {
                if (revealed.value) {
                    val colors = MaterialTheme.colorScheme
                    Box(
                        Modifier.fillMaxSize().background(colors.surfaceContainerHigh, MaterialTheme.shapes.medium)
                            .padding(horizontal = TsumugiSpacing.lg),
                        contentAlignment = Alignment.CenterEnd,
                    ) {
                        WorkspaceIcon(R.drawable.ic_check, description = "Dismiss reply wait", tint = colors.onSurface)
                    }
                }
            },
            onDismiss = { direction ->
                actions.swipe(session, direction)
                // The listing owns the row. It stays in Sessions and may still need a reply if refused.
                scope.launch { state.reset() }
            },
        ) { content() }
    }
}
