package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.Standing
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

internal data class NotificationMenu(
    val enabled: Boolean,
    val toggle: () -> Unit,
    val kinds: NotificationKinds = NotificationKinds(),
    val choose: (NotificationKinds) -> Unit = {},
)

@Composable
internal fun App(
    model: WorkModel,
    onInstallUpdate: () -> Unit,
    notifications: NotificationMenu,
    onMachineEdited: (String) -> Unit,
) {
    val screen by model.screen.collectAsStateWithLifecycle()
    val pickImage = rememberImagePicker(model)
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { model.keepDrafts() }
    var adding by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<MachineEntry?>(null) }
    val pairing = screen.pairing
    val connected = screen.standing == Standing.Live
    val attempt = screen.loginAttempt
    var signingIn by rememberSaveable(screen.machine) { mutableStateOf(false) }
    var handledNotification by rememberSaveable { mutableStateOf<String?>(null) }
    LaunchedEffect(screen.notificationOpen) {
        if (screen.notificationOpen != null && screen.notificationOpen != handledNotification) {
            handledNotification = screen.notificationOpen
            adding = false
            editing = null
            signingIn = false
            if (pairing != null) model.cancelPairing()
        }
    }
    val settingsOpen = remember { mutableIntStateOf(0) }
    val dialogOpen = signingIn && pairing == null && !adding
    val polling by rememberUpdatedState(
        AgentLoginPolling(dialogOpen, settingsOpen.intValue > 0, screen.agentLoginProfiles),
    )
    ForegroundPolling(screen.watchId, screen.workGeneration, connected) {
        var previous: AgentLoginPolling? = null
        var answered = true
        while (connected) {
            val current = polling
            val wait = current.delayAfter(previous, answered)
            previous = current
            val changes = snapshotFlow { polling }
            when {
                wait == null -> changes.first { it != current }
                wait == 0L -> answered = model.refreshAgentLoginProfiles()
                withTimeoutOrNull(wait) { changes.first { it != current } } == null ->
                    answered = model.refreshAgentLoginProfiles()
            }
        }
    }
    ForegroundPolling(screen.watchId, screen.workGeneration, connected, attempt?.key) {
        while (connected && model.refreshAgentLogin()) delay(1_500)
    }
    if (dialogOpen) {
        AgentLoginDialog(
            profiles = screen.agentLoginProfiles,
            attempt = attempt,
            connected = connected,
            onStart = model::startAgentLogin,
            onSubmit = model::submitAgentLogin,
            onCancel = model::cancelAgentLogin,
            onClose = {
                model.dismissAgentLoginResult()
                signingIn = false
            },
            onDone = {
                model.dismissAgentLoginResult()
                signingIn = false
            },
        )
    }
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
        else -> CompositionLocalProvider(
            LocalPictures provides remember(model, screen.machine, screen.session) {
                model.pictureLoader(screen.machine, screen.session)
            },
            LocalResourceReader provides model::readResource,
            LocalStartSideChat provides model::startSideChat,
            LocalHoldQueued provides model::holdQueued,
            LocalCancelQueued provides model::cancelQueued,
            LocalSendQueuedNow provides model::sendQueuedNow,
            LocalReviewActions provides model.reviewActions,
            LocalPreviewModel provides model,
            LocalPauseSession provides model::pauseSession,
            LocalSettingsOpen provides settingsOpen,
            LocalVoiceDrafts provides model.voiceDrafts,
            LocalSessionConsole provides remember(
                screen.consoleSupported, screen.standing == Standing.Live, screen.machine, screen.generation, screen.consoleInputSupported, model,
                screen.terminalSupported, screen.terminals,
            ) {
                SessionConsole(
                    screen.consoleSupported, screen.standing == Standing.Live, screen.machine, screen.generation,
                    model.consoleActions, screen.consoleInputSupported,
                    screen.terminalSupported, screen.terminals,
                )
            },
            LocalAnswerPermission provides model::answerPermission,
            LocalHeldStarts provides remember(
                model, screen.machine, screen.heldStarts, screen.choices, screen.standing == Standing.Live,
            ) {
                HeldStarts(
                    screen.machine, screen.heldStarts, screen.choices, screen.standing == Standing.Live, model::choose,
                )
            },
            LocalSessionUsage provides remember(model, screen.sessionAccount, screen.usageProfiles, screen.usage) {
                SessionUsageSource(
                    screen.sessionAccount, screen.usageProfiles, screen.usage,
                    model::showSessionUsage, model::refreshUsageProfiles,
                )
            },
            LocalShowEarlier provides model::showEarlier,
            LocalComposerPickerActions provides remember(model) {
                ComposerPickerActions(model::recentPromptCommands, model::promptHistory, model::pickPrompt)
            },
        ) {
            ReplyDismissHost(screen, model) {
                WorkScreen(
                    screen = screen,
                    onSelect = model::select,
                    onAdd = { adding = true },
                    onEdit = { editing = it },
                    onNavigate = model::navigate,
                    onBack = model::back,
                    onOpenBot = model::openBotFor,
                    botEditorActions = model.botEditorActions,
                    secretActions = model.secretActions,
                    projectChanges = model.projectChanges,
                    feedbackActions = remember(model) {
                        PullFeedbackActions(
                            model::openPullFeedback, model::closePullFeedback, model::readPullFeedback,
                            model::sendPullFeedback, model::askPullFeedbackBot,
                        )
                    },
                    usageActions = remember(model) { UsageActions(model::showUsage, model::refreshUsageProfiles) },
                    catchUpActions = model.catchUpActions,
                    endedActions = model.endedActions,
                    readiness = model.readiness,
                    settingsActions = model.machineSettingsActions,
                    manageActions = model.manageActions,
                    issueActions = remember(model, screen.machine, pickImage) {
                        val machine = screen.machine
                        IssueActions(
                            open = model::openIssueDraft,
                            edit = { slot, title, body ->
                                machine?.let { model.editIssue(it, slot, title, body) }
                            },
                            save = model::saveIssue,
                            saveAsNew = model::saveIssueAsNew,
                            discard = model::discardIssue,
                            hide = model::hideIssue,
                            move = model::moveIssue,
                            setPredecessors = model::setPredecessors,
                            pickImage = { slot, source ->
                                machine?.let { pickImage(ImageTarget.Issue(slot.key(it)), source) }
                            },
                            removeImage = model::removeIssueAttachment,
                            replaceImage = { slot, old, new ->
                                machine?.let { model.replaceImage(ImageTarget.Issue(slot.key(it)), old, new) }
                            },
                            showTaskUsage = model::showTaskUsage,
                            showIssuePulls = model::showIssuePulls,
                            bulk = model::bulkIssues,
                        )
                    },
                    draftFields = model.draftFields,
                    onPickImage = { session, source -> pickImage(ImageTarget.Prompt(session), source) },
                    onRemoveImage = model::removeAttachment,
                    onReplaceImage = { session, old, new -> model.replaceImage(ImageTarget.Prompt(session), old, new) },
                    onSend = model::send,
                    onAllowAnotherSend = model::allowAnotherSend,
                    onChoose = model::choose,
                    onDownloadUpdate = model::downloadUpdate,
                    onInstallUpdate = onInstallUpdate,
                    onAgentLogin = { signingIn = true },
                    notifications = notifications,
                )
            }
        }
    }
    editing?.let { machine ->
        MachineDialog(
            machine = machine,
            phoneKey = screen.phoneKey,
            onSave = { name, address, tailcat ->
                model.rename(machine.key, name)
                model.readdress(machine.key, address)
                model.setTailcat(machine.key, tailcat) { onMachineEdited(machine.key) }
                editing = null
            },
            onForget = {
                model.forget(machine.key) { onMachineEdited(machine.key) }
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

@Composable
private fun MachineDialog(
    machine: MachineEntry,
    phoneKey: String,
    onSave: (String, String, String) -> Unit,
    onForget: () -> Unit,
    onDismiss: () -> Unit,
) {
    val name = remember(machine.key) { TextFieldState(machine.name) }
    val address = remember(machine.key) { TextFieldState(machine.address) }
    val tailcat = remember(machine.key) { TextFieldState("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { IconTile(R.drawable.ic_device_desktop, size = 48.dp) },
        title = { Text("Work machine") },
        text = {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedTextField(state = name, label = { Text("Name") }, lineLimits = TextFieldLineLimits.SingleLine, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(state = address, label = { Text("Address") }, lineLimits = TextFieldLineLimits.SingleLine, modifier = Modifier.fillMaxWidth())
                OutlinedSecureTextField(
                    state = tailcat,
                    label = { Text("Add or update Tailcat address") },
                    textObfuscationMode = TextObfuscationMode.Hidden,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    modifier = Modifier.fillMaxWidth(),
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
        confirmButton = { TextButton(onClick = { onSave(name.text.toString(), address.text.toString(), tailcat.text.toString()) }) { Text("Save") } },
        dismissButton = {
            Row {
                TextButton(onClick = onForget) { Text("Forget") }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        },
    )
}
