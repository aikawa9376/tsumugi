package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import io.github.aikawa9376.tsumugi.core.AgentLoginProgress

data class LoginAttempt(
    val machine: String,
    val workGeneration: String,
    val profile: String,
    val name: String,
    val key: String,
    val progress: AgentLoginProgress = AgentLoginProgress.Preparing,
    val inFlight: Boolean = false,
    val problem: String? = null,
) {
    fun uses(machine: String?, workGeneration: String?) =
        this.machine == machine && this.workGeneration == workGeneration

    fun receive(expected: LoginAttempt, next: AgentLoginProgress): LoginAttempt =
        if (this != expected) this else copy(
            progress = next,
            inFlight = false,
            problem = problem.takeIf { progress == next },
        )

    fun pause(): LoginAttempt =
        if (progress.pending()) copy(progress = AgentLoginProgress.Preparing, inFlight = false, problem = null)
        else this

    override fun toString() = "LoginAttempt(machine=$machine, profile=$profile)"
}

internal fun AgentLoginProgress.pending(): Boolean = when (this) {
    AgentLoginProgress.Preparing, is AgentLoginProgress.PasteCode, is AgentLoginProgress.DeviceCode,
    AgentLoginProgress.Verifying, AgentLoginProgress.Cancelling -> true
    else -> false
}

@Composable
internal fun AgentLoginDialog(
    profiles: List<AgentLoginProfile>?,
    attempt: LoginAttempt?,
    connected: Boolean,
    onStart: (AgentLoginProfile) -> Unit,
    onSubmit: (String) -> Unit,
    onCancel: () -> Unit,
    onClose: () -> Unit,
    onDone: () -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    val progress = attempt?.progress
    val code = remember(attempt?.key, progress is AgentLoginProgress.PasteCode) { TextFieldState() }
    var browserProblem by remember(attempt?.key) { mutableStateOf<String?>(null) }
    val ready = connected && attempt?.inFlight != true
    val url = when (progress) {
        is AgentLoginProgress.PasteCode -> progress.url
        is AgentLoginProgress.DeviceCode -> progress.url
        else -> null
    }
    AlertDialog(
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        onDismissRequest = onClose,
        title = { Text(attempt?.let { "Sign in to ${it.name}" } ?: "Agent sign-in") },
        text = {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (!connected) {
                    Text("Waiting for a connection to the work machine")
                } else if (progress == null) {
                    val signedOut = profiles.orEmpty().filter { it.loggedOut }
                    when {
                        profiles == null -> Text("Checking profile sign-ins")
                        signedOut.isEmpty() -> Text("No agent profiles are reported signed out")
                        else -> for (profile in signedOut) {
                            TextButton(onClick = { onStart(profile) }) {
                                Column {
                                    Text("Sign in to ${profile.name}")
                                    Text(profile.agent, style = MaterialTheme.typography.bodySmall)
                                }
                            }
                        }
                    }
                } else {
                    when (progress) {
                        AgentLoginProgress.Preparing -> Text("Starting sign-in on the work machine")
                        is AgentLoginProgress.PasteCode -> Text("Sign in in your browser, then paste the full authorization code here.")
                        is AgentLoginProgress.DeviceCode -> {
                            Text("Enter this code on the sign-in page in your browser.")
                            SelectionContainer {
                                Text(progress.code, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleLarge)
                            }
                        }
                        AgentLoginProgress.Verifying -> Text("Waiting for the agent to finish signing in")
                        AgentLoginProgress.Cancelling -> Text("Cancelling sign-in")
                        AgentLoginProgress.Succeeded -> Text("Signed in on the work machine")
                        AgentLoginProgress.Cancelled -> Text("Sign-in cancelled")
                        AgentLoginProgress.TimedOut -> Text("Sign-in timed out")
                        AgentLoginProgress.Expired -> Text("This sign-in attempt is no longer available")
                        is AgentLoginProgress.Failed -> Text(progress.why)
                        is AgentLoginProgress.Refused -> Text(progress.why)
                    }
                    if (url != null) {
                        TextButton(
                            enabled = ready,
                            onClick = {
                                browserProblem = try {
                                    uriHandler.openUri(url)
                                    null
                                } catch (_: IllegalArgumentException) {
                                    "Could not open the sign-in page"
                                }
                            },
                        ) { Text("Open sign-in page") }
                    }
                    if (progress is AgentLoginProgress.PasteCode) {
                        OutlinedSecureTextField(
                            state = code,
                            modifier = Modifier.fillMaxWidth(),
                            enabled = ready,
                            label = { Text("Authorization code") },
                            textObfuscationMode = TextObfuscationMode.Hidden,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        )
                    }
                }
                (attempt?.problem ?: browserProblem)?.let {
                    Text(it, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        dismissButton = {
            if (progress?.pending() == true) {
                TextButton(
                    enabled = ready && progress != AgentLoginProgress.Cancelling,
                    onClick = onCancel,
                ) { Text("Cancel sign-in") }
            }
        },
        confirmButton = {
            if (connected && progress is AgentLoginProgress.PasteCode) {
                TextButton(enabled = ready && remember(code) { derivedStateOf { code.text.isNotBlank() } }.value, onClick = { onSubmit(code.text.toString()) }) {
                    Text("Send code")
                }
            } else {
                TextButton(onClick = if (progress?.pending() == false) onDone else onClose) {
                    Text(if (progress?.pending() == false) "Done" else "Close")
                }
            }
        },
    )
}
