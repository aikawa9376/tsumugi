package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.HeldStartEntry
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import kotlinx.coroutines.delay

/** What the work host puts before the id of a start it holds, which no session's id has. */
private const val HELD_PREFIX = "held-"

/** Whether [id], where a session is named, names a start the usage guard holds. */
internal fun isHeldStart(id: String): Boolean = id.startsWith(HELD_PREFIX)

/** The starts that wait for the user's choice; one that waits for its reset asks nothing. */
internal fun List<HeldStartEntry>.asking(): List<HeldStartEntry> = filter { !it.paused && it.questions.isNotEmpty() }

/** The start held for the issue [id], asking or not. */
internal fun List<HeldStartEntry>.ofIssue(id: String): HeldStartEntry? = firstOrNull { it.issue == id }

/** The start the session [id] asked for that is held, one that asks before one that waits. */
internal fun List<HeldStartEntry>.askedBy(id: String): HeldStartEntry? =
    filter { it.opener == id }.minByOrNull { it.paused }

/** What a start is held for, as `Main · Session 14% left · resets in 1 h 51 min`. */
internal fun heldWords(held: HeldStartEntry, nowMs: Long): String = listOfNotNull(
    held.profile,
    held.reading,
    held.resetsMs?.toLong()?.takeIf { it > nowMs }?.let { "resets ${until(it - nowMs)}" },
).joinToString(" · ")

/** The starts held on the machine shown, with where each answer stands and how one is sent. */
internal class HeldStarts(
    val machine: String?,
    val starts: List<HeldStartEntry> = emptyList(),
    val choices: Map<SessionKey, ChoiceStatus> = emptyMap(),
    val connected: Boolean = false,
    val choose: (SessionKey, ULong, List<QuestionChoice>) -> Unit = { _, _, _ -> },
)

internal val LocalHeldStarts = compositionLocalOf { HeldStarts(null) }

/**
 * The start [held] keeps, with the choices that let it go on. It opens at a press where it is [folded], as
 * over a session's prompt, and where it waits for its reset, which asks nothing.
 */
@Composable
internal fun HeldStartCard(held: HeldStartEntry, folded: Boolean = false) {
    val source = LocalHeldStarts.current
    val machine = source.machine ?: return
    val target = SessionKey(machine, held.id)
    var open by rememberSaveable(held.id) { mutableStateOf(!folded && !held.paused) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(CLOCK_MS)
            now = System.currentTimeMillis()
        }
    }
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.medium,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    StatusWords(
                        if (held.paused) "Waits for the reset" else "Held · low on usage",
                        if (held.paused) StatusTone.Idle else StatusTone.Attention,
                    )
                    Text(held.name, style = MaterialTheme.typography.titleSmall)
                    Text(
                        heldWords(held, now), style = MaterialTheme.typography.bodySmall,
                        color = colors.onSurfaceVariant,
                    )
                }
                if (held.questions.isNotEmpty()) {
                    TextButton(onClick = { open = !open }) {
                        Text(if (open) "Fold" else if (held.paused) "Start now" else "Choose")
                    }
                }
            }
            if (open && held.questions.isNotEmpty()) {
                key(held.wait) {
                    QuestionPanel(
                        questions = held.questions,
                        status = source.choices[target]?.takeIf { it.wait == held.wait },
                        connected = source.connected,
                        onChoose = { source.choose(target, held.wait, it) },
                    )
                }
            }
        }
    }
}
