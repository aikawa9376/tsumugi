package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.aikawa9376.tsumugi.core.DiscoveredMachine
import kotlinx.coroutines.delay

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PairScreen(
    pairing: Pairing?,
    phoneKey: String,
    canCancel: Boolean,
    discover: suspend () -> Result<List<DiscoveredMachine>>,
    onPair: (String, String?) -> Unit,
    onCancel: () -> Unit,
    onDone: () -> Unit,
) {
    var address by remember { mutableStateOf(TextFieldState()) }
    var manual by rememberSaveable { mutableStateOf(false) }
    var automatic by rememberSaveable { mutableStateOf(!canCancel) }
    var target by rememberSaveable { mutableStateOf<String?>(null) }
    var search by remember { mutableLongStateOf(0L) }
    var found by remember { mutableStateOf<Result<List<DiscoveredMachine>>?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val choosing = pairing == null || pairing is Pairing.Failed

    val beginPairing = { destination: String, name: String? ->
        target = pairingTarget(name)
        onPair(destination, name)
    }
    val chooseMachine = { destination: String, name: String? ->
        automatic = false
        beginPairing(destination, name)
    }
    val cancel = {
        automatic = false
        address = TextFieldState()
        onCancel()
    }
    LaunchedEffect(lifecycle, search, pairing, manual) {
        if (!choosing || manual) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            found = null
            if (pairing is Pairing.Failed && automatic) delay(8_000)
            while (true) {
                val result = discover()
                found = result
                val machines = result.getOrNull().orEmpty()
                if (machines.isNotEmpty()) {
                    if (automatic) {
                        machines.singleOrNull()?.let { beginPairing(it.address, it.name) }
                    }
                    break
                }
                delay(8_000)
            }
        }
    }
    LaunchedEffect(pairing) {
        if (pairing == null && target != null) {
            target = null
            onDone()
        }
    }
    PairingLayout(
        title = if (pairing is Pairing.Shown) "Enter pairing code" else "Pair a work machine",
        description = if (pairing is Pairing.Shown) "Type this code in Tsumugi on ${target ?: "the work machine"}."
        else "Connect this phone to Tsumugi on your computer.",
    ) {
        PairingPanel {
            when (pairing) {
                null, is Pairing.Failed -> {
                    if (pairing is Pairing.Failed) {
                        Text(pairing.why, color = MaterialTheme.colorScheme.error)
                    }
                    if (manual) {
                        PairingHeading("Enter an address")
                        val privateAddress by remember(address) {
                            derivedStateOf { isPrivateAddress(address.text.toString()) }
                        }
                        OutlinedTextField(
                            state = address,
                            label = { Text("Work machine or Tailcat address") },
                            placeholder = { Text("work-box.local or 100.64.0.7:47130") },
                            lineLimits = TextFieldLineLimits.SingleLine,
                            outputTransformation = OutputTransformation {
                                if (isPrivateAddress(asCharSequence().toString())) {
                                    for (i in 0 until length) replace(i, i + 1, "•")
                                }
                            },
                            keyboardOptions = KeyboardOptions(
                                keyboardType = if (privateAddress) KeyboardType.Password else KeyboardType.Text,
                            ),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        PairingActions {
                            Button(
                                onClick = {
                                    val destination = address.text.toString()
                                    address = TextFieldState()
                                    chooseMachine(destination, null)
                                },
                                enabled = remember(address) { derivedStateOf { address.text.isNotBlank() } }.value,
                            ) { Text("Pair") }
                            TextButton(onClick = {
                                address = TextFieldState()
                                manual = false
                            }) { Text("Find work machines") }
                        }
                    } else {
                        val result = found
                        val machines = result?.getOrNull().orEmpty()
                        PairingHeading("Nearby work machines")
                        when {
                            result == null -> PairingProgress("Looking for work machines…")
                            result.isFailure -> PairingNote("Could not search this network. Check the network and try again.")
                            machines.isEmpty() -> PairingNote(
                                "No Tsumugi gateway found. Check that both devices are on the same network, " +
                                    "and that Serve this computer and Announce on this network are on in Tsumugi Settings.",
                            )
                        }
                        machines.forEach { machine ->
                            Surface(
                                shape = MaterialTheme.shapes.small,
                                color = MaterialTheme.colorScheme.surfaceContainerLow,
                            ) {
                                ListItem(
                                    supportingContent = { Text(machine.address) },
                                    leadingContent = { IconTile(R.drawable.ic_device_desktop) },
                                    trailingContent = { WorkspaceIcon(R.drawable.ic_arrow_right, Modifier.size(18.dp)) },
                                    colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
                                    modifier = Modifier.clickable(role = Role.Button) { chooseMachine(machine.address, machine.name) },
                                ) { Text(machine.name) }
                            }
                        }
                        PairingActions {
                            FilledTonalButton(onClick = {
                                automatic = false
                                manual = true
                            }) { Text("Enter address") }
                            if (result != null) TextButton(onClick = { search++ }) { Text("Search again") }
                        }
                    }
                    if (canCancel) TextButton(onClick = cancel) { Text("Cancel") }
                }
                Pairing.Asking -> {
                    PairingProgress("Reaching ${target ?: "the work machine"}…")
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
                Pairing.NotAccepting -> {
                    PairingHeading("Pairing requests are closed")
                    PairingNote("Allow pairing in Tsumugi Settings on ${target ?: "the work machine"}, or run `tsumugi remote pair` there.")
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
                is Pairing.Shown -> {
                    if (pairing.mismatched) {
                        Text("The code typed did not match. Type this new one.", color = MaterialTheme.colorScheme.error)
                    }
                    Surface(
                        modifier = Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.medium,
                        color = MaterialTheme.colorScheme.primaryContainer,
                        contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                    ) {
                        Text(
                            pairing.code, Modifier.padding(vertical = 24.dp, horizontal = 12.dp),
                            style = MaterialTheme.typography.headlineLarge,
                            textAlign = TextAlign.Center,
                            fontFamily = FontFamily.Monospace,
                            letterSpacing = 3.sp,
                        )
                    }
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
            }
        }
        if (phoneKey.isNotEmpty()) {
            Column(
                Modifier.padding(horizontal = 4.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text("This phone's key", style = MaterialTheme.typography.labelLarge)
                SelectionContainer {
                    Text(
                        phoneKey, fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PairingLayout(
    title: String,
    description: String,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Scaffold(
        modifier = Modifier.imePadding(),
        containerColor = colors.background,
        topBar = {
            TopAppBar(
                title = {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        WeaveMark(29.dp)
                        Text("Tsumugi")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = colors.background),
            )
        },
    ) { padding ->
        Box(
            Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding)
                .verticalScroll(rememberScrollState()),
            contentAlignment = Alignment.TopCenter,
        ) {
            Column(
                Modifier.widthIn(max = 540.dp).fillMaxWidth().padding(start = 18.dp, end = 18.dp, top = 12.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.large,
                    color = colors.primaryContainer,
                    contentColor = colors.onPrimaryContainer,
                ) {
                    Column(
                        Modifier.padding(22.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Surface(
                            color = colors.surface,
                            contentColor = colors.primary,
                            shape = MaterialTheme.shapes.small,
                        ) {
                            Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
                                WorkspaceIcon(R.drawable.ic_device_desktop, Modifier.size(23.dp))
                            }
                        }
                        Text(
                            title, Modifier.semantics { heading() },
                            style = MaterialTheme.typography.headlineMedium,
                        )
                        Text(description, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                content()
            }
        }
    }
}

@Composable
internal fun PairingPanel(content: @Composable ColumnScope.() -> Unit) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
            content = content,
        )
    }
}

@Composable
private fun PairingHeading(title: String) {
    Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
}

@Composable
private fun PairingProgress(label: String) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularProgressIndicator(Modifier.size(17.dp), strokeWidth = 2.dp)
        PairingNote(label)
    }
}

@Composable
private fun PairingNote(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PairingActions(content: @Composable FlowRowScope.() -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), content = content)
}
