package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.Standing

internal val LocalPreviewModel = compositionLocalOf<WorkModel?> { null }

internal fun previewLabel(number: UShort, active: UShort?) =
    if (active == number) "Stop $number" else "Open $number"

@Composable
internal fun PreviewButtons(detail: SessionDetail, generation: String?) {
    val model = LocalPreviewModel.current ?: return
    val browser = LocalUriHandler.current
    var active by remember(detail.session, generation, detail.ports) { mutableStateOf(model.previewing()) }
    var failure by remember(detail.session) { mutableStateOf<String?>(null) }
    Row(Modifier.horizontalScroll(rememberScrollState())) {
        for (port in detail.ports) {
            TextButton(enabled = generation != null, onClick = {
                failure = null
                if (active == port.number) {
                    model.stopPreview()
                } else if (generation != null) {
                    runCatching {
                        browser.openUri(model.preview(generation, detail.session, port.number))
                    }.onFailure {
                        model.stopPreview()
                        failure = it.message ?: "Could not open preview."
                    }
                }
                active = model.previewing()
            }) { Text(previewLabel(port.number, active) + " · " + port.process) }
        }
    }
    failure?.let { Text(it) }
}

@Composable
internal fun MachinePortsButton(screen: Screen, modifier: Modifier = Modifier) {
    val model = LocalPreviewModel.current ?: return
    var open by remember(screen.machine) { mutableStateOf(false) }
    androidx.compose.material3.FilledTonalButton(
        onClick = { open = true }, modifier,
        enabled = screen.standing == Standing.Live,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 13.dp, vertical = 8.dp),
    ) {
        WorkspaceIcon(R.drawable.ic_world, Modifier.size(18.dp))
        Text("Ports", Modifier.padding(start = 7.dp))
    }
    if (!open) return
    DisposableEffect(model) {
        model.showMachinePorts(true)
        onDispose { model.showMachinePorts(false) }
    }
    val browser = LocalUriHandler.current
    val context = androidx.compose.ui.platform.LocalContext.current
    var active by remember(screen.generation, screen.machinePorts) { mutableStateOf(model.previewing()) }
    var failure by remember { mutableStateOf<String?>(null) }
    val generation = screen.generation
    androidx.compose.material3.AlertDialog(
        onDismissRequest = { open = false },
        title = { Text("Listening ports") },
        confirmButton = { TextButton(onClick = { open = false }) { Text("Close") } },
        text = {
            androidx.compose.foundation.lazy.LazyColumn {
                failure?.let {
                    item { Text(it, color = androidx.compose.material3.MaterialTheme.colorScheme.error) }
                }
                if (screen.machinePorts.isEmpty()) item { Quiet("No ports reported.") }
                items(screen.machinePorts.size) { index ->
                    val port = screen.machinePorts[index]
                    if (index > 0) androidx.compose.material3.HorizontalDivider(Modifier.padding(vertical = 6.dp))
                    Text(
                        ":${port.number}  ${port.process}",
                        style = androidx.compose.material3.MaterialTheme.typography.titleMedium,
                    )
                    Text(
                        "${port.sessionName} · ${port.address}",
                        style = androidx.compose.material3.MaterialTheme.typography.bodySmall,
                        color = androidx.compose.material3.MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                        TextButton(onClick = { copyToClipboard(context, port.address, "Server address") }) {
                            Text("Copy")
                        }
                        if (port.previewable && generation != null) {
                            TextButton(onClick = {
                                failure = null
                                if (active == port.number) {
                                    model.stopPreview()
                                } else {
                                    runCatching {
                                        browser.openUri(model.preview(generation, port.sessionId, port.number))
                                    }.onFailure {
                                        model.stopPreview()
                                        failure = it.message ?: "Could not open preview."
                                    }
                                }
                                active = model.previewing()
                            }) { Text(previewLabel(port.number, active)) }
                        }
                    }
                }
            }
        },
    )
}
