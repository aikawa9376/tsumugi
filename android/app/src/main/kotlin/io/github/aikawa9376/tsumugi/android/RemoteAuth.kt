package io.github.aikawa9376.tsumugi.android

import android.text.InputType
import android.widget.EditText
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.viewinterop.AndroidView
import io.github.aikawa9376.tsumugi.core.RemoteAuthConfig
import io.github.aikawa9376.tsumugi.core.RemoteAuthRequest as Request
import io.github.aikawa9376.tsumugi.core.RemoteAuthResult as Result
import io.github.aikawa9376.tsumugi.core.connectorCallbackReply
import kotlinx.coroutines.launch

internal fun discoveryConfig() = RemoteAuthConfig("", "", "", "", "", "")

@Composable
internal fun RemoteAuth(controller: McpController, source: SettingsSource, id: String, probe: Any?) {
    key(source, id) {
        var status by remember { mutableStateOf<Result.Status?>(null) }
        var error by remember { mutableStateOf<String?>(null) }
        var open by remember { mutableStateOf(false) }
        LaunchedEffect(probe) {
            when (val result = controller.auth(source, id, Request.Status)) {
                is Result.Status -> { status = result; error = null }
                is Result.Failed -> error = result.why
                else -> Unit
            }
        }
        error?.let { Text(it) }
        status?.let { current ->
            TextButton(onClick = { open = true }) { Text("OAuth · "+current.label) }
            if (open) AuthDialog(current, { controller.auth(source, id, it) }) {
                if (it != null) status = it
                open = false
            }
        }
    }
}

@Composable
private fun AuthDialog(
    status: Result.Status,
    send: suspend (Request) -> Result,
    close: (Result.Status?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val browser = LocalUriHandler.current
    var config by remember { mutableStateOf(status.config) }
    var review by remember { mutableStateOf<Result.Status?>(null) }
    var login by remember { mutableStateOf<Result.Login?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var input by remember { mutableStateOf<EditText?>(null) }
    fun submit(request: Request) {
        if (busy) return
        busy = true
        error = null
        scope.launch {
            when (val result = send(request)) {
                is Result.Failed -> error = result.why
                is Result.Login -> login = result
                is Result.Status -> if (request is Request.Review) review = result else close(result)
            }
            busy = false
        }
    }
    LaunchedEffect(login) {
        val start = login ?: return@LaunchedEffect
        val listener = start.state?.let { expected ->
            LoopbackListener.bind { connectorCallbackReply(it, expected) }
        }
        listener.use {
            runCatching { browser.openUri(start.url) }.onFailure { error = "Could not open browser." }
            it?.redirected(300_000)?.let { url -> submit(Request.Finish(url)) }
        }
    }
    AlertDialog(
        onDismissRequest = { close(null) },
        title = { Text("Remote server OAuth") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                error?.let { Text(it) }
                val checked = review
                if (checked == null) {
                    TextButton(onClick = { config = discoveryConfig() }) { Text("Auto-discover") }
                    OutlinedTextField(config.issuer, { config = config.copy(issuer = it) }, label = { Text("Issuer") })
                    OutlinedTextField(config.clientId, { config = config.copy(clientId = it) }, label = { Text("Client ID") })
                    OutlinedTextField(config.scopes, { config = config.copy(scopes = it) }, label = { Text("Scopes") })
                    Button(enabled = !busy, onClick = { submit(Request.Review(config)) }) { Text("Review") }
                    if (status.canSignOut) TextButton(enabled = !busy, onClick = { submit(Request.SignOut) }) { Text("Sign out") }
                } else {
                    val c = checked.config
                    Text("Resource: ${checked.resource}\nIssuer: ${c.issuer}\nAuthorize: ${c.authorize}\nToken: ${c.token}\nRegistration: ${c.registration}\nClient: ${c.clientId}\nScopes: ${c.scopes}")
                    val waiting = login != null
                    if (waiting) Text("Waiting for browser. You can also paste the redirect URL.")
                    key(waiting) {
                        AndroidView(factory = { context ->
                            EditText(context).apply {
                                isSaveEnabled = false
                                importantForAutofill = android.view.View.IMPORTANT_FOR_AUTOFILL_NO
                                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                                hint = if (waiting) "Redirect URL" else "Client secret (optional)"
                                input = this
                            }
                        })
                    }
                    Button(enabled = !busy, onClick = {
                        val value = input?.text?.toString().orEmpty()
                        input?.text?.clear()
                        submit(if (waiting) Request.Finish(value) else Request.Start(checked.review, value))
                    }) { Text(if (waiting) "Finish" else if (status.canSignOut) "Sign in again" else "Sign in") }
                }
            }
        },
        confirmButton = { TextButton(onClick = { close(null) }) { Text("Close") } },
    )
}
