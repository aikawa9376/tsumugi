package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.Standing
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
    CompositionLocalProvider(LocalReplyDismissals provides actions) {
        Box(Modifier.fillMaxSize()) {
            content()
            SnackbarHost(notices, Modifier.align(Alignment.TopCenter))
        }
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
        val state = rememberSwipeToDismissBoxState()
        val scope = rememberCoroutineScope()
        SwipeToDismissBox(
            state = state,
            enableDismissFromStartToEnd = false,
            enableDismissFromEndToStart = true,
            backgroundContent = {
                Box(Modifier.fillMaxSize().padding(horizontal = 12.dp), contentAlignment = Alignment.CenterEnd) {
                    Text("Dismiss reply wait", style = MaterialTheme.typography.labelMedium)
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
