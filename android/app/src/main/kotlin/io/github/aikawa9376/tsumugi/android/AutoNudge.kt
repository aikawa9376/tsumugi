package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import io.github.aikawa9376.tsumugi.core.SessionAutoNudge
import io.github.aikawa9376.tsumugi.core.SessionEntry

internal val LocalAutoNudge = compositionLocalOf<((String, Boolean) -> Unit)?> { null }

internal fun autoNudgeLabel(state: SessionAutoNudge?): String =
    if (state == null) "Auto-nudge" else "Auto-nudge · ${state.consecutiveNudges}/${state.maxNudges}"

@Composable
internal fun AutoNudgeRow(session: SessionEntry) {
    if (!session.canAutoNudge) return
    val change = LocalAutoNudge.current ?: return
    val enabled = session.autoNudge != null
    Row(
        Modifier.fillMaxWidth().heightIn(min = TsumugiSpacing.touchTarget)
            .toggleable(value = enabled, role = Role.Switch) { change(session.session, it) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(autoNudgeLabel(session.autoNudge), Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = enabled, onCheckedChange = null)
    }
}
