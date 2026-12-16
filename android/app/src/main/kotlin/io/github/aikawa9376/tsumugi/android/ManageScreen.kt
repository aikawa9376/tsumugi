package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/*
 * The pieces the Settings pages that manage the work machine (Skills, MCP servers) draw the same way.
 */

/**
 * What stops the page from being used, said once at its top: why it is unavailable, that it is reading, or that
 * the read failed (with a retry while the page may still ask).
 */
@Composable
internal fun ManageStatusBanners(
    unavailable: String?,
    loading: Boolean,
    failed: String?,
    onRetry: (() -> Unit)?,
) {
    if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (unavailable != null) InfoCard(unavailable)
    if (unavailable == null && failed != null) {
        InfoCard(failed, isError = true, actionLabel = if (onRetry != null) "Retry" else null, onAction = onRetry)
    }
}

/**
 * What the last change came to. A change that may have been made is never drawn as done: it says so and offers
 * to read the list again (which the page has already begun).
 */
@Composable
internal fun ManageNoticeCard(notice: ManageNotice, onDismiss: () -> Unit, onReload: (() -> Unit)?) {
    val colors = MaterialTheme.colorScheme
    val error = notice !is ManageNotice.Done
    Surface(
        shape = MaterialTheme.shapes.small,
        color = if (error) colors.errorContainer else colors.secondaryContainer,
        contentColor = if (error) colors.onErrorContainer else colors.onSecondaryContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            when (notice) {
                is ManageNotice.Done -> notice.lines.forEach { line ->
                    Text(
                        line.text,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (line.failed) colors.error else colors.onSecondaryContainer,
                    )
                }
                is ManageNotice.Failed -> Text(notice.why, style = MaterialTheme.typography.bodySmall)
                is ManageNotice.Unknown -> {
                    Text("May or may not have been applied.", style = MaterialTheme.typography.labelLarge)
                    Text(notice.why, style = MaterialTheme.typography.bodySmall)
                }
            }
            androidx.compose.foundation.layout.Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                if (notice is ManageNotice.Unknown && onReload != null) TextButton(onClick = onReload) { Text("Reload") }
                TextButton(onClick = onDismiss) { Text("Dismiss") }
            }
        }
    }
}

/** A confirmation with the words the core gave; the buttons say what is done. */
@Composable
internal fun ManageConfirmDialog(
    title: String,
    text: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    dismissLabel: String = "Cancel",
    details: List<String> = emptyList(),
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(text)
                details.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(dismissLabel) } },
        confirmButton = { TextButton(onClick = onConfirm) { Text(confirmLabel) } },
    )
}
