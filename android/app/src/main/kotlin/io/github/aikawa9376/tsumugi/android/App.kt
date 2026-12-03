package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.github.aikawa9376.tsumugi.core.DiscoveredMachine
import io.github.aikawa9376.tsumugi.core.MachineEntry
import kotlinx.coroutines.delay

@Composable
fun App(model: WorkModel) {
    val screen by model.screen.collectAsStateWithLifecycle()
    var adding by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<MachineEntry?>(null) }
    val pairing = screen.pairing
    when {
        pairing != null || adding || screen.machines.isEmpty() -> PairScreen(
            pairing = pairing,
            phoneKey = screen.phoneKey,
            canCancel = screen.machines.isNotEmpty(),
            discover = model::discover,
            onPair = model::pair,
            onCancel = {
                model.cancelPairing()
                adding = false
            },
            onDone = { adding = false },
        )
        else -> WorkScreen(
            screen = screen,
            onSelect = model::select,
            onAdd = { adding = true },
            onEdit = { editing = it },
            onOpen = model::openSession,
            onOpenBot = model::openBot,
            onDraft = model::edit,
            onSend = model::send,
            onAllowAnotherSend = model::allowAnotherSend,
        )
    }
    editing?.let { machine ->
        MachineDialog(
            machine = machine,
            phoneKey = screen.phoneKey,
            onSave = { name, address, tailcat ->
                model.rename(machine.key, name)
                model.readdress(machine.key, address)
                model.setTailcat(machine.key, tailcat)
                editing = null
            },
            onForget = {
                model.forget(machine.key)
                editing = null
            },
            onDismiss = { editing = null },
        )
    }
    screen.problem?.let { problem ->
        AlertDialog(
            onDismissRequest = model::dismissProblem,
            confirmButton = { TextButton(onClick = model::dismissProblem) { Text("OK") } },
            text = { Text(problem) },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PairScreen(
    pairing: Pairing?,
    phoneKey: String,
    canCancel: Boolean,
    discover: suspend () -> Result<List<DiscoveredMachine>>,
    onPair: (String, String?) -> Unit,
    onCancel: () -> Unit,
    onDone: () -> Unit,
) {
    var address by remember { mutableStateOf("") }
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
        address = ""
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
    Scaffold(topBar = { TopAppBar(title = { Text("Pair with a work machine") }) }) { padding ->
        Column(
            modifier = Modifier.padding(padding).verticalScroll(rememberScrollState()).padding(16.dp).fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (pairing) {
                null, is Pairing.Failed -> {
                    if (pairing is Pairing.Failed) {
                        Text(pairing.why, color = MaterialTheme.colorScheme.error)
                    }
                    if (manual) {
                        OutlinedTextField(
                            value = address,
                            onValueChange = { address = it },
                            label = { Text("Work machine or Tailcat address") },
                            placeholder = { Text("work-box.local or 100.64.0.7:47130") },
                            singleLine = true,
                            visualTransformation = if (isPrivateAddress(address)) PasswordVisualTransformation() else VisualTransformation.None,
                            keyboardOptions = KeyboardOptions(keyboardType = if (isPrivateAddress(address)) KeyboardType.Password else KeyboardType.Text),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = {
                                val destination = address
                                address = ""
                                chooseMachine(destination, null)
                            }, enabled = address.isNotBlank()) {
                                Text("Pair")
                            }
                            TextButton(onClick = { address = ""; manual = false }) { Text("Find work machines") }
                        }
                    } else {
                        val result = found
                        val machines = result?.getOrNull().orEmpty()
                        when {
                            result == null -> Text("Looking for work machines…")
                            result.isFailure -> Text("Could not search this network. Check the network and try again.")
                            machines.isEmpty() -> Text(
                                "No Tsumugi gateway found. Check that both devices are on the same network, " +
                                    "and that Serve this computer and Announce on this network are on in Tsumugi Settings.",
                            )
                        }
                        machines.forEach { machine ->
                            Button(onClick = { chooseMachine(machine.address, machine.name) }) {
                                Column {
                                    Text(machine.name)
                                    Text(machine.address, style = MaterialTheme.typography.labelMedium)
                                }
                            }
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (result != null) TextButton(onClick = { search++ }) { Text("Search again") }
                            TextButton(onClick = {
                                automatic = false
                                manual = true
                            }) { Text("Enter address or Tailcat") }
                        }
                    }
                    if (canCancel) TextButton(onClick = cancel) { Text("Cancel") }
                }
                Pairing.Asking -> {
                    Text("Reaching ${target ?: "the work machine"}…")
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
                Pairing.NotAccepting -> {
                    Text("Not accepting pairing requests on ${target ?: "the work machine"}.")
                    Text("Allow pairing in Tsumugi Settings on that machine, or run `tsumugi remote pair` there.")
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
                is Pairing.Shown -> {
                    if (pairing.mismatched) {
                        Text("The code typed did not match. Type this new one.", color = MaterialTheme.colorScheme.error)
                    }
                    Text("Type this code on the work machine:")
                    Text(pairing.code, fontSize = 40.sp, fontFamily = FontFamily.Monospace)
                    TextButton(onClick = cancel) { Text("Cancel") }
                }
            }
            Spacer(Modifier.padding(8.dp))
            Text("This phone's key", style = MaterialTheme.typography.labelMedium)
            SelectionContainer {
                Text(phoneKey, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun MachineDialog(
    machine: MachineEntry,
    phoneKey: String,
    onSave: (String, String, String) -> Unit,
    onForget: () -> Unit,
    onDismiss: () -> Unit,
) {
    var name by remember { mutableStateOf(machine.name) }
    var address by remember { mutableStateOf(machine.address) }
    var tailcat by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Work machine") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Name") }, singleLine = true)
                OutlinedTextField(value = address, onValueChange = { address = it }, label = { Text("Address") }, singleLine = true)
                OutlinedTextField(
                    value = tailcat,
                    onValueChange = { tailcat = it },
                    label = { Text("Add or update Tailcat address") },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                )
                Text("Its key", style = MaterialTheme.typography.labelMedium)
                SelectionContainer { Text(machine.key, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) }
                Text("This phone's key", style = MaterialTheme.typography.labelMedium)
                SelectionContainer { Text(phoneKey, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) }
                Text(
                    "Forgetting the machine here does not revoke this phone there: run `tsumugi remote revoke` on it.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        },
        confirmButton = { TextButton(onClick = { onSave(name, address, tailcat) }) { Text("Save") } },
        dismissButton = {
            Row {
                TextButton(onClick = onForget) { Text("Forget") }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        },
    )
}
