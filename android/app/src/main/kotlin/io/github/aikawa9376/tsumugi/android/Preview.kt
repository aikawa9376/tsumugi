package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import io.github.aikawa9376.tsumugi.core.PreviewPort
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.Standing

internal val LocalPreviewModel = compositionLocalOf<WorkModel?> { null }

internal fun previewAction(number: UShort, active: UShort?) = if (active == number) "Stop" else "Open"

internal fun previewLabel(number: UShort, active: UShort?) = "${previewAction(number, active)} $number"

internal fun portLabel(port: PreviewPort) = "${port.number} · ${port.process}"

/** Stops the preview of a port when it is the one open, and opens it otherwise; what went wrong, if anything. */
private fun togglePreview(
    model: WorkModel, browser: UriHandler, generation: String, session: String, number: UShort, active: UShort?,
): String? {
    if (active == number) {
        model.stopPreview()
        return null
    }
    return runCatching { browser.openUri(model.preview(generation, session, number)) }.exceptionOrNull()?.let {
        model.stopPreview()
        it.message ?: "Could not open preview."
    }
}

/** The session's web ports, as a button that lists them in a sheet; nothing for a session without one. */
@Composable
internal fun SessionPortsButton(detail: SessionDetail?, generation: String?) {
    if (detail == null || detail.ports.isEmpty() || LocalPreviewModel.current == null) return
    var open by remember(detail.session) { mutableStateOf(false) }
    val count = detail.ports.size
    // The badge sticks out past the circle: room for it before what follows.
    Box(
        Modifier.padding(end = 8.dp).size(40.dp),
        contentAlignment = Alignment.Center,
    ) {
        // Only the ripple is clipped to the circle, so the badge is never cut.
        Box(
            Modifier.matchParentSize().clip(CircleShape).clickable(role = Role.Button) { open = true }
                .semantics { contentDescription = if (count == 1) "1 port" else "$count ports" },
        )
        BadgedBox(badge = { CountBadge("$count", LocalKindColors.current.port) }, modifier = Modifier.clearAndSetSemantics {}) {
            WorkspaceIcon(kindIcon(Kind.Port), Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    if (open) SessionPortsSheet(detail, generation) { open = false }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SessionPortsSheet(detail: SessionDetail, generation: String?, onClose: () -> Unit) {
    val model = LocalPreviewModel.current ?: return
    val browser = LocalUriHandler.current
    var active by remember(detail.session, generation, detail.ports) { mutableStateOf(model.previewing()) }
    var failure by remember(detail.session) { mutableStateOf<String?>(null) }
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp).padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Ports", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            for (port in detail.ports) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    KindIcon(Kind.Port, 18.dp)
                    Text(portLabel(port), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                    TextButton(enabled = generation != null, onClick = {
                        if (generation != null) {
                            failure = togglePreview(model, browser, generation, detail.session, port.number, active)
                            active = model.previewing()
                        }
                    }) { Text(previewAction(port.number, active)) }
                }
            }
        }
    }
}

@Composable
internal fun MachinePortsButton(screen: Screen, modifier: Modifier = Modifier) {
    val model = LocalPreviewModel.current ?: return
    var open by remember(screen.machine) { mutableStateOf(false) }
    androidx.compose.material3.FilledTonalButton(
        onClick = { open = true }, modifier,
        enabled = screen.standing == Standing.Live,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 6.dp, vertical = 8.dp),
    ) {
        KindIcon(Kind.Port, 18.dp, enabled = screen.standing == Standing.Live)
        Text("Ports", Modifier.padding(start = 4.dp), maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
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
        containerColor = androidx.compose.material3.MaterialTheme.colorScheme.surfaceContainerLow,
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
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        KindIcon(Kind.Port, 18.dp)
                        Text(
                            ":${port.number}  ${port.process}",
                            style = androidx.compose.material3.MaterialTheme.typography.titleMedium,
                        )
                    }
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
                                failure = togglePreview(model, browser, generation, port.sessionId, port.number, active)
                                active = model.previewing()
                            }) { Text(previewLabel(port.number, active)) }
                        }
                    }
                }
            }
        },
    )
}
