package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.Composable

private data class KindRow(val level: NotificationLevel, val title: String, val about: String)

private val kindRows = listOf(
    KindRow(NotificationLevel.Asks, "Questions and permission", "A session asks you something, or asks to run something."),
    KindRow(NotificationLevel.Turn, "Turn finished", "A session you started finished its turn with a report. One that ends asking you counts as a question."),
    KindRow(NotificationLevel.Failed, "Failed", "A session you started failed."),
    KindRow(NotificationLevel.Workers, "Workers' reports", "A worker finished its turn or failed. Its questions always count as questions."),
)

/** Reusable switches for each notification category, shared by Settings and the top bar menu. */
@Composable
internal fun NotificationKindsContent(
    kinds: NotificationKinds,
    onChoose: (NotificationKinds) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (row in kindRows) {
            val on = kinds.allows(row.level)
            Row(
                Modifier.fillMaxWidth()
                    .heightIn(min = 56.dp)
                    .toggleable(value = on, role = Role.Switch) { onChoose(kinds.with(row.level, it)) },
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
                    Text(row.title, style = MaterialTheme.typography.bodyLarge)
                    Text(
                        row.about, style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(checked = on, onCheckedChange = null)
            }
        }
    }
}

/** What to be notified about, each kind switched on its own. */
@Composable
internal fun NotificationSettingsDialog(
    kinds: NotificationKinds,
    onChoose: (NotificationKinds) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Notification settings", Modifier.semantics { heading() }) },
        text = { NotificationKindsContent(kinds, onChoose) },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Close") } },
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    )
}
