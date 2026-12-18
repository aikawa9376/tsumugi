package io.github.aikawa9376.tsumugi.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.aikawa9376.tsumugi.core.BotConnectorState

/**
 * Signing a bot in to one connector: the guide, the client, the browser, and the address it ends on.
 * It lives while the connection it was opened on does; the caller drops it with that connection.
 */
@Composable
internal fun ConnectorSignInDialog(
    connector: BotConnectorState,
    steps: SignInSteps,
    rules: SignInRules,
    onSigned: () -> Unit,
    onClose: () -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val signed by rememberUpdatedState(onSigned)
    val guide = remember(connector.id) { rules.guide(connector.id, connector.label) }
    val flow = remember(steps) {
        ConnectorSignInFlow(
            kept = connector.client,
            steps = steps,
            rules = rules,
            scope = scope,
            listen = { state ->
                state?.let { expected -> LoopbackListener.bind { head -> rules.reply(head, expected) } }
            },
            openBrowser = { url ->
                try {
                    uriHandler.openUri(url)
                    true
                } catch (_: IllegalArgumentException) {
                    false
                }
            },
            onSigned = { signed() },
        )
    }
    // The secret and the port go with the dialog, however it ends.
    DisposableEffect(flow) { onDispose { flow.cancel() } }
    val fields = remember(flow) { TextFieldGroup() }
    val ui by flow.state.collectAsStateWithLifecycle()
    val kept = connector.client
    val asksClient = ui.asksClient(kept)
    val guiding = ui.stage == SignInStage.Guide
    val waiting = ui.stage == SignInStage.Waiting
    val pastedField = rememberSyncedTextFieldState(
        group = fields,
        key = flow to "pasted",
        text = ui.pasted,
        externalRevision = ui.externalRevision,
        onUserEdit = { text -> flow.edit { it.copy(pasted = text) } },
    )
    val canPaste by remember(pastedField) { derivedStateOf { pastedField.state.text.isNotBlank() } }
    val cancel = { fields.flush(); flow.cancel(); onClose() }

    AlertDialog(
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        onDismissRequest = cancel,
        title = { Text("Sign in to ${guide.label}") },
        text = {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (guiding) {
                    Text("Register an OAuth client of your own with ${guide.label}, and give it this redirect address:")
                    SelectionContainer {
                        Text(guide.redirectUri, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyMedium)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = { copyText(context, "Redirect address", guide.redirectUri) }) { Text("Copy") }
                        guide.registrationUrl?.let { page ->
                            TextButton(onClick = {
                                try {
                                    uriHandler.openUri(page)
                                } catch (_: IllegalArgumentException) {
                                    flow.edit { it.copy(error = "Could not open the browser.") }
                                }
                            }) { Text("Open registration page") }
                        }
                    }
                    if (guide.hint.isNotEmpty()) Text(guide.hint, style = MaterialTheme.typography.bodySmall)
                    if (kept) {
                        ClientChoice("Use saved client", selected = !ui.replace) { flow.edit { it.copy(replace = false) } }
                        ClientChoice("Replace", selected = ui.replace) { flow.edit { it.copy(replace = true) } }
                    }
                    if (asksClient) {
                        val clientIdField = rememberSyncedTextFieldState(
                            group = fields,
                            key = flow to "clientId",
                            text = ui.clientId,
                            externalRevision = ui.externalRevision,
                            onUserEdit = { text -> flow.edit { it.copy(clientId = text) } },
                        )
                        val clientSecretField = rememberSyncedTextFieldState(
                            group = fields,
                            key = flow to "clientSecret",
                            text = ui.clientSecret,
                            externalRevision = ui.externalRevision,
                            onUserEdit = { text -> flow.edit { it.copy(clientSecret = text) } },
                        )
                        OutlinedTextField(
                            state = clientIdField.state,
                            modifier = Modifier.fillMaxWidth(),
                            label = { Text("Client ID") },
                            lineLimits = TextFieldLineLimits.SingleLine,
                        )
                        OutlinedSecureTextField(
                            state = clientSecretField.state,
                            modifier = Modifier.fillMaxWidth(),
                            label = { Text("Client Secret") },
                            textObfuscationMode = TextObfuscationMode.Hidden,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        )
                        Text("The secret goes to the work machine and nowhere else.", style = MaterialTheme.typography.bodySmall)
                    }
                }
                if (ui.stage == SignInStage.Starting) {
                    Text("Starting the sign-in…")
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                if (waiting) {
                    Text(
                        if (ui.listening) {
                            "Waiting for the browser. Agree to the sign-in there; Tsumugi catches the redirect."
                        } else {
                            "Agree to the sign-in in the browser, then paste the address it ends on below."
                        },
                    )
                    ui.authorizeUrl?.let { url ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            TextButton(onClick = { copyText(context, "Sign-in address", url) }) { Text("Copy URL") }
                            TextButton(onClick = {
                                try {
                                    uriHandler.openUri(url)
                                } catch (_: IllegalArgumentException) {
                                    flow.edit { it.copy(error = "Could not open the browser.") }
                                }
                            }) { Text("Open again") }
                        }
                    }
                    OutlinedTextField(
                        state = pastedField.state,
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("Or paste the address the browser ended on") },
                        placeholder = { Text("${guide.redirectUri}?code=…&state=…") },
                        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 2),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    )
                }
                if (ui.stage == SignInStage.Finishing) {
                    Text("Finishing the sign-in…")
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                ui.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        dismissButton = { TextButton(onClick = cancel) { Text("Cancel") } },
        confirmButton = {
            when {
                guiding -> TextButton(onClick = { fields.flush(); flow.start() }) { Text("Sign in with browser") }
                waiting -> TextButton(
                    enabled = canPaste,
                    onClick = { fields.flush(); flow.paste() },
                ) { Text("Finish with this address") }
            }
        },
    )
}

@Composable
private fun ClientChoice(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        RadioButton(selected = selected, onClick = onSelect)
        Text(label)
    }
}

private fun copyText(context: Context, label: String, text: String) {
    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    clipboard.setPrimaryClip(ClipData.newPlainText(label, text))
}
