package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.PendingPermission
import io.github.aikawa9376.tsumugi.core.PermissionChoice

/** Answers the permission dialog of a session, naming its wait and the request: set where the model is. */
internal val LocalAnswerPermission =
    compositionLocalOf<(SessionKey, ULong, ULong, PermissionChoice) -> Unit> { { _, _, _, _ -> } }

/** The answers [request] offers: allowing it for the session only where the dialog does, never for a dangerous one. */
internal fun answersOf(request: PendingPermission): List<PermissionChoice> = buildList {
    add(PermissionChoice.ALLOW)
    if (request.offersSession && !request.dangerous) add(PermissionChoice.ALLOW_SESSION)
    add(PermissionChoice.DENY)
}

/** Whether [choice] to [request] asks again before it is sent: any allowing of a dangerous request does. */
internal fun needsConfirmation(request: PendingPermission, choice: PermissionChoice): Boolean =
    request.dangerous && choice != PermissionChoice.DENY

/** What to call the tool of a request: its name, or its server and name for one of an MCP server. */
internal fun toolName(tool: String): String {
    val parts = tool.split("__")
    return if (tool.startsWith("mcp__") && parts.size >= 3) "${parts[1]} · ${parts.drop(2).joinToString("__")}" else tool
}

/**
 * The permission dialog a session waits on: what the tool is asked to do, in full, and the answers the dialog offers.
 * Nothing is sent until one is tapped, and a dangerous request asks once more.
 */
@Composable
internal fun PermissionPanel(
    request: PendingPermission,
    status: ChoiceStatus?,
    connected: Boolean,
    onAnswer: (PermissionChoice) -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val enabled = connected && status?.sending != true
    var confirming by rememberSaveable(request.request) { mutableStateOf(false) }
    fun answer(choice: PermissionChoice) {
        if (needsConfirmation(request, choice)) confirming = true else onAnswer(choice)
    }
    Surface(color = colors.surface) {
        Column(
            Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                "Permission needed · ${toolName(request.tool)}", Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
            )
            if (request.dangerous) {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = colors.errorContainer,
                    contentColor = colors.onErrorContainer,
                ) {
                    Text(
                        "This looks destructive. Read the whole command before you allow it.",
                        Modifier.padding(10.dp), style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
            if (request.target.isNotEmpty()) RequestText(request.target)
            if (request.text.isNotEmpty()) RequestText(request.text, small = true)
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedButton(onClick = { answer(PermissionChoice.DENY) }, enabled = enabled) { Text("Deny") }
                Button(onClick = { answer(PermissionChoice.ALLOW) }, enabled = enabled) {
                    Text(if (status?.sending == true) "Sending…" else "Allow once")
                }
            }
            if (PermissionChoice.ALLOW_SESSION in answersOf(request)) {
                FilledTonalButton(
                    onClick = { answer(PermissionChoice.ALLOW_SESSION) }, enabled = enabled,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Allow for this session") }
            }
            status?.note?.let {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = colors.errorContainer,
                    contentColor = colors.onErrorContainer,
                ) { Text(it, Modifier.padding(10.dp), style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
    if (confirming) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text("Allow this destructive request?") },
            text = { RequestText(request.target.ifEmpty { request.text }) },
            confirmButton = {
                TextButton(
                    onClick = { confirming = false; onAnswer(PermissionChoice.ALLOW) },
                    colors = ButtonDefaults.textButtonColors(contentColor = colors.error),
                ) { Text("Allow anyway") }
            },
            dismissButton = { TextButton(onClick = { confirming = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun RequestText(text: String, small: Boolean = false) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceVariant,
    ) {
        SelectionContainer {
            Text(
                text, Modifier.padding(10.dp), fontFamily = FontFamily.Monospace,
                style = if (small) MaterialTheme.typography.bodySmall else MaterialTheme.typography.bodyMedium,
            )
        }
    }
}
