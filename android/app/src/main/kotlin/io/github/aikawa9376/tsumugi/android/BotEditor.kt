package io.github.aikawa9376.tsumugi.android

import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.view.View
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.aikawa9376.tsumugi.core.BotAction
import io.github.aikawa9376.tsumugi.core.BotAddress
import io.github.aikawa9376.tsumugi.core.BotChoices
import io.github.aikawa9376.tsumugi.core.BotConnectorState
import io.github.aikawa9376.tsumugi.core.BotDrawing
import io.github.aikawa9376.tsumugi.core.BotEditOutcome
import io.github.aikawa9376.tsumugi.core.BotFields
import io.github.aikawa9376.tsumugi.core.BotMcpServer
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.BotSlackView
import io.github.aikawa9376.tsumugi.core.BotTidyState
import io.github.aikawa9376.tsumugi.core.BotTrigger
import io.github.aikawa9376.tsumugi.core.ConnectorLoginOutcome
import io.github.aikawa9376.tsumugi.core.EditorChoice
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.SlackAction
import io.github.aikawa9376.tsumugi.core.SlackOutcome
import io.github.aikawa9376.tsumugi.core.SlackSender
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.slackManifest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal val LocalEditBot = staticCompositionLocalOf<((BotAddress) -> Unit)?> { null }

internal fun editorPicture(projects: List<BotProject>, address: BotAddress) =
    projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.picture

internal fun hasRunningChat(sessions: List<SessionEntry>, address: BotAddress): Boolean =
    sessions.any { it.homeChat == address && it.state != "sleeping" && it.state != "exited" }

/** Whether a save changes what a new Home Chat starts with: its agent, model or effort. */
internal fun botLaunchChanged(was: BotFields, fields: BotFields): Boolean =
    was.profile != fields.profile || was.model != fields.model || was.effort != fields.effort

/** Whether the bot may read all projects' progress; null where the work machine does not offer it. */
internal fun crossProjectRead(choices: BotChoices?, projects: List<BotProject>, address: BotAddress): Boolean? {
    if (choices?.crossProjectRead != true) return null
    return projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.crossProjectRead
}

/** The ids of the MCP servers the bot has on. */
internal fun botMcpServers(projects: List<BotProject>, address: BotAddress): Set<String> =
    projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.mcpServers.orEmpty().toSet()

/** The events the bot can be started on; none where the work machine starts none. */
internal fun botTriggers(choices: BotChoices?, projects: List<BotProject>, address: BotAddress): List<BotTrigger> {
    if (choices == null || choices.triggerModes.isEmpty() || choices.triggerRests.isEmpty()) return emptyList()
    return projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.triggers.orEmpty()
}

internal fun BotTrigger.asked(enabled: Boolean = this.enabled, mode: String = this.mode, rest: String = this.rest) =
    BotAction.Trigger(source, enabled, mode, rest)

internal fun botSavedProfile(projects: List<BotProject>, address: BotAddress): String? =
    projects.firstOrNull { it.id == address.project }?.bots?.firstOrNull { it.id == address.bot }?.fields?.profile

internal fun botEditorBusy(edit: Boolean, switching: Boolean, schedules: Boolean, slack: Boolean) =
    edit || switching || schedules || slack

internal data class BotEditorKey(val machine: String, val address: BotAddress)
internal data class BotEditorTarget(val key: BotEditorKey, val projectName: String, val first: BotFields)
internal data class BotEditorSource(val key: BotEditorKey, val watchId: Long, val generation: String)

internal data class BotSwitch(
    val sending: Boolean = false,
    val outcome: BotEditOutcome? = null,
    val exists: Boolean? = null,
    val checking: Boolean = false,
    val checked: BotEditorSource? = null,
    val requested: BotEditorSource? = null,
    val chat: String? = null,
    val wait: ULong? = null,
) {
    fun maySend(force: Boolean): Boolean = !sending && when (outcome) {
        is BotEditOutcome.Waits -> force
        null, is BotEditOutcome.Failed -> !force
        else -> false
    }
}

internal class BotEditorActions(
    val drawing: suspend (BotEditorSource) -> Result<BotDrawing>,
    val choices: suspend (BotEditorSource) -> Result<BotChoices>,
    val slack: suspend (BotEditorSource) -> Result<BotSlackView?>,
    val changeSlack: suspend (BotEditorSource, SlackAction, String, String) -> Result<SlackOutcome>,
    val connectors: suspend (BotEditorSource) -> Result<List<BotConnectorState>>,
    val tidy: suspend (BotEditorSource) -> Result<BotTidyState>,
    /** None where the work machine does not keep which bot has which. */
    val mcpServers: suspend (BotEditorSource) -> Result<List<BotMcpServer>?>,
    val hasChat: suspend (BotEditorSource) -> Result<Boolean>,
    val change: suspend (BotEditorSource, BotAction) -> BotEditOutcome,
    val switches: StateFlow<Map<BotEditorKey, BotSwitch>>,
    val switch: (BotEditorSource, Boolean) -> Unit,
    val checkSwitch: (BotEditorSource) -> Unit,
    val clearSwitch: (BotEditorKey) -> Unit,
    val signIn: ConnectorSignInActions,
)

/** The connector a sign-in dialog is open for, on the connection it was opened on. */
internal data class SignInTarget(val source: BotEditorSource, val connector: BotConnectorState)

internal fun Screen.botSource(key: BotEditorKey): BotEditorSource? {
    if (standing != Standing.Live || machine != key.machine) return null
    if (botProjects.none { it.id == key.address.project && it.bots.any { bot -> bot.id == key.address.bot } }) return null
    return generation?.let { BotEditorSource(key, watchId, it) }
}

internal data class TidyAction(val action: BotAction, val label: String, val enabled: Boolean)

internal fun tidyActions(settings: BotTidyState, hasChat: Boolean): List<TidyAction> = buildList {
    add(TidyAction(BotAction.TidyNow, if (settings.running) "Tidying…" else "Tidy now", !settings.running))
    if (hasChat) add(TidyAction(BotAction.TidyAndEnd, "Tidy & end", !settings.running))
}

internal fun lastTidyText(settings: BotTidyState, nowMs: Long): String? {
    val ended = settings.lastEndedMs ?: return null
    val summary = settings.lastSummary ?: return null
    return "${age(nowMs, ended.toLong())} · $summary"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BotEditor(
    target: BotEditorTarget,
    screen: Screen,
    actions: BotEditorActions,
    onClose: () -> Unit,
) {
    val source = screen.botSource(target.key)
    val switches by actions.switches.collectAsStateWithLifecycle()
    val switching = switches[target.key]?.takeUnless { it.sending && it.requested != source } ?: BotSwitch()
    var was by remember(target) { mutableStateOf(target.first) }
    var draft by remember(target) { mutableStateOf(target.first) }
    var choices by remember(target) { mutableStateOf<BotChoices?>(null) }
    var catalogError by remember(target) { mutableStateOf<String?>(null) }
    var connectors by remember(target) { mutableStateOf<List<BotConnectorState>?>(null) }
    var tidy by remember(source) { mutableStateOf<BotTidyState?>(null) }
    val savedProfile = botSavedProfile(screen.botProjects, target.key.address)
    var mcpError by remember(source, savedProfile, screen.configRevision) { mutableStateOf<String?>(null) }
    var mcpServers by remember(source, savedProfile, screen.configRevision) { mutableStateOf<List<BotMcpServer>?>(null) }
    var detailsError by remember(target) { mutableStateOf<String?>(null) }
    var note by remember(target) { mutableStateOf<String?>(null) }
    var problem by remember(target) { mutableStateOf<String?>(null) }
    var busy by remember(source) { mutableStateOf(false) }
    var reload by remember(target) { mutableStateOf(0) }
    var offerSwitch by remember(target) { mutableStateOf(false) }
    var signInFor by remember(target) { mutableStateOf<SignInTarget?>(null) }
    val signInRules = remember { SignInRules() }
    // Not tied to the source: a change its connection cut off still tells how it ended.
    val scope = rememberCoroutineScope()

    ForegroundPolling(source, reload) {
        if (source == null) return@ForegroundPolling
        var firstRead = true
        while (true) {
            actions.choices(source).fold(
                onSuccess = { choices = it; catalogError = null },
                onFailure = { catalogError = it.message },
            )
            // An empty model list can also be final, so retry it quickly only once.
            val pending = choices?.profiles?.any { it.models.isEmpty() } ?: true
            delay(if (firstRead && (pending || catalogError != null)) 3_000 else 60_000)
            firstRead = false
        }
    }
    LaunchedEffect(source, reload) {
        if (source == null) return@LaunchedEffect
        detailsError = null
        coroutineScope {
            val readConnectors = async { actions.connectors(source) }
            val readTidy = async { actions.tidy(source) }
            readConnectors.await().fold(
                onSuccess = { connectors = it },
                onFailure = { detailsError = it.message },
            )
            readTidy.await().fold(
                onSuccess = { tidy = it },
                onFailure = { if (detailsError == null) detailsError = it.message },
            )
        }
    }
    LaunchedEffect(source, reload, savedProfile, screen.configRevision) {
        if (source == null) return@LaunchedEffect
        actions.mcpServers(source).fold(
            onSuccess = { mcpServers = it; mcpError = null },
            onFailure = { mcpError = it.message },
        )
    }
    ForegroundPolling(source, tidy?.running) {
        if (source != null && tidy?.running == true) {
            while (tidy?.running == true) {
                delay(5_000)
                actions.tidy(source).onSuccess { tidy = it }
            }
        }
    }
    // A sign-in belongs to the connection it began on: a replaced one ends it, secret and listener with it.
    LaunchedEffect(source) {
        if (signInFor?.source != source) signInFor = null
    }
    LaunchedEffect(source, switching.outcome) {
        if (source != null && switching.outcome is BotEditOutcome.Unknown && switching.checked != source) {
            actions.checkSwitch(source)
        }
    }

    var schedulesBusy by remember(source) { mutableStateOf(false) }
    var slackBusy by remember(source) { mutableStateOf(false) }
    var preparing by remember(target) { mutableStateOf(false) }
    var chosen by remember(target) { mutableStateOf<ByteArray?>(null) }
    val blocked = preparing || botEditorBusy(busy, switching.sending, schedulesBusy, slackBusy)
    val enabled = source != null && choices?.editable == true && !blocked
    val close = {
        if (!blocked) {
            actions.clearSwitch(target.key)
            onClose()
        }
    }
    val update: (BotAction) -> Unit = update@{ action ->
        if (!enabled || busy) return@update
        busy = true
        problem = null
        note = null
        scope.launch {
            try {
                when (val result = actions.change(source, action)) {
                    BotEditOutcome.Done -> {
                        if (action is BotAction.Save) {
                            val launchChanged = botLaunchChanged(action.was, action.fields)
                            was = action.fields
                            draft = action.fields
                            note = "Bot settings saved."
                            if (launchChanged && switching.outcome !is BotEditOutcome.Unknown &&
                                switching.outcome !is BotEditOutcome.Reserved
                            ) {
                                actions.clearSwitch(target.key)
                                actions.hasChat(source).fold(
                                    onSuccess = { offerSwitch = it },
                                    onFailure = { problem = "Saved. Could not check the Home Chat. Use New Home Chat when connected." },
                                )
                            }
                        } else {
                            when (action) {
                                is BotAction.Connector -> connectors = connectors?.map {
                                    if (it.id == action.connector) it.copy(enabled = action.on) else it
                                }
                                BotAction.TidyNow, BotAction.TidyAndEnd -> tidy = tidy?.copy(running = true)
                                is BotAction.Nightly -> tidy = tidy?.copy(nightly = action.on)
                                is BotAction.SwitchAfterTidy -> tidy = tidy?.copy(newChat = action.on)
                                else -> Unit
                            }
                            reload += 1
                        }
                    }
                    is BotEditOutcome.Failed -> {
                        problem = result.why
                        if (action is BotAction.DrawPicture || action is BotAction.FinishDrawing) reload += 1
                    }
                    is BotEditOutcome.Unknown -> {
                        problem = "The change may have been saved. ${result.why}"
                        reload += 1
                    }
                    else -> problem = "The work machine did not confirm the settings change."
                }
            } finally {
                busy = false
            }
        }
    }
    val loginSupported = choices?.connectorLogin == true
    val signOut: (BotConnectorState) -> Unit = signOut@{ connector ->
        if (source == null || blocked || !loginSupported) return@signOut
        busy = true
        problem = null
        note = null
        scope.launch {
            try {
                when (val result = actions.signIn.signOut(source, connector.id)) {
                    ConnectorLoginOutcome.Done -> {
                        note = "Signed out of ${connector.label}."
                        reload += 1
                    }
                    is ConnectorLoginOutcome.Failed -> problem = result.why
                }
            } finally {
                busy = false
            }
        }
    }
    val requestSwitch: (Boolean) -> Unit = { force ->
        if (enabled && !busy) {
            offerSwitch = false
            actions.switch(source, force)
        }
    }
    val name = remember(target, was) { TextFieldState(was.name) }
    val description = remember(target, was) { TextFieldState(was.description) }
    fun cleaned(): BotFields {
        val title = name.text.toString()
        val body = description.text.toString()
        return draft.copy(
            name = if (title == was.name) title else title.trim(),
            description = if (body == was.description) body else body.trim(),
        )
    }
    val changed by remember(draft, was, name, description) {
        derivedStateOf { cleaned().let { it.name.isNotEmpty() && it != was } }
    }
    val canDismiss by rememberUpdatedState(!blocked)
    ModalBottomSheet(
        onDismissRequest = close,
        sheetState = rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded),
            confirmValueChange = { it != SheetValue.Hidden || canDismiss },
        ),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState())
                .navigationBarsPadding().imePadding().padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            SectionHeading("Edit Bot")
            val address = target.key.address
            val picture = editorPicture(screen.botProjects, address)
            if (picture != null) {
                val resolver = LocalContext.current.contentResolver
                val picker = rememberLauncherForActivityResult(PickVisualMedia()) { uri ->
                    if (uri != null) {
                        preparing = true
                        scope.launch {
                            val png = withContext(Dispatchers.IO) {
                                runCatching { prepareBotPicture(ImageDecoder.createSource(resolver, uri)) }.getOrNull()
                            }
                            preparing = false
                            chosen = png
                            if (png == null) problem = "Cannot read this picture. Choose another image."
                        }
                    }
                }
                // The connection can be down on the way back from the picker.
                LaunchedEffect(chosen, enabled) {
                    val png = chosen
                    if (png != null && enabled) {
                        chosen = null
                        update(BotAction.Picture(png))
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    BotPictureIcon(target.key.machine, address.bot, BOT_ICON_PREVIEW_DP, picture)
                    TextButton(
                        onClick = { picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) },
                        enabled = enabled,
                    ) { Text("Choose image…") }
                    TextButton(onClick = { update(BotAction.Picture(null)) }, enabled = enabled && picture.hash != null) {
                        Text("Use automatic")
                    }
                }
                if (picture.canDraw && source != null) {
                    DrawingControls(source, actions, enabled, reload, update)
                }
            }
            Text(target.projectName, style = MaterialTheme.typography.bodyMedium)
            if (source == null) Text("The bot or connection is unavailable.")
            if (choices?.editable == false) Text("Update Tsumugi on the work machine to edit this bot.")
            if (choices == null && catalogError == null && source != null) LinearProgressIndicator(Modifier.fillMaxWidth())
            catalogError?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            OutlinedTextField(
                state = name,
                label = { Text("Name") },
                modifier = Modifier.fillMaxWidth(),
                enabled = enabled,
                lineLimits = TextFieldLineLimits.SingleLine,
            )
            OutlinedTextField(
                state = description,
                label = { Text("Description") },
                modifier = Modifier.fillMaxWidth(),
                enabled = enabled,
                lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 2),
            )
            EditorDropdown("Role", "None", draft.role, choices?.roles.orEmpty(), enabled) {
                draft = draft.copy(role = it)
            }
            val profiles = choices?.profiles.orEmpty()
            val effortEditable = choices?.effortEditable == true
            ProfileModelPicker(
                profiles = profiles,
                defaultProfile = choices?.defaultProfile,
                profile = draft.profile,
                model = draft.model,
                enabled = enabled,
                onProfile = {
                    draft = draft.copy(
                        profile = it,
                        effort = editorEffortAfterChange(effortEditable, draft.effort, profiles, choices?.defaultProfile, it, draft.model),
                    )
                },
                onModel = {
                    draft = draft.copy(
                        model = it,
                        effort = editorEffortAfterChange(effortEditable, draft.effort, profiles, choices?.defaultProfile, draft.profile, it),
                    )
                },
                effort = draft.effort,
                effortEditable = effortEditable,
                onEffort = { draft = draft.copy(effort = it) },
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { update(BotAction.Save(was, cleaned())) },
                    enabled = enabled && changed,
                ) { Text("Save") }
                TextButton(onClick = close, enabled = !blocked) { Text("Close") }
            }
            note?.let { Text(it) }
            problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }

            HorizontalDivider()
            SectionHeading("Home Chat")
            if (switching.sending) LinearProgressIndicator(Modifier.fillMaxWidth())
            when (val outcome = switching.outcome) {
                BotEditOutcome.Done -> Text("New Home Chat opened.")
                BotEditOutcome.Reserved -> Text("A new Home Chat is reserved for the end of the current turn.")
                is BotEditOutcome.Unknown -> {
                    Text("The work machine did not confirm the switch.")
                    when (switching.exists) {
                        true -> Text("A Home Chat runs or can be resumed. Open it from Bots to see which conversation is active.")
                        false -> Text("There is no Home Chat to resume. Opening the bot will start one.")
                        null -> Text(outcome.why)
                    }
                    TextButton(
                        onClick = { source?.let(actions.checkSwitch) },
                        enabled = source != null && !switching.checking,
                    ) { Text(if (switching.checking) "Checking…" else "Check Home Chat") }
                }
                else -> {
                    if (outcome is BotEditOutcome.Failed) Text(outcome.why, color = MaterialTheme.colorScheme.error)
                    TextButton(
                        onClick = { requestSwitch(false) },
                        enabled = enabled && switching.maySend(force = false) && !offerSwitch,
                    ) { Text(if (outcome is BotEditOutcome.Failed) "Retry New Home Chat" else "New Home Chat") }
                }
            }

            HorizontalDivider()
            SectionHeading("Connectors")
            Text(connectorsNote(choices))
            connectors?.forEach { connector ->
                val row = connectorRowUi(connector, loginSupported)
                BotToggle(
                    label = connector.label,
                    detail = row.detail,
                    checked = connector.enabled,
                    enabled = enabled,
                    onChange = { update(BotAction.Connector(connector.id, it)) },
                )
                if (row.actions.isNotEmpty()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (action in row.actions) {
                            TextButton(
                                enabled = source != null && !blocked,
                                onClick = {
                                    when (action) {
                                        ConnectorAction.SignOut -> signOut(connector)
                                        else -> source?.let { signInFor = SignInTarget(it, connector) }
                                    }
                                },
                            ) { Text(connectorActionLabel(action)) }
                        }
                    }
                }
            }

            mcpServers?.let { servers ->
                HorizontalDivider()
                SectionHeading("MCP servers")
                if (servers.isEmpty()) {
                    Text("Servers set to Selected bots only in Settings show here.")
                }
                val on = botMcpServers(screen.botProjects, target.key.address)
                for (server in servers) {
                    BotToggle(
                        label = server.name,
                        detail = server.holds.joinToString(", ").ifEmpty { null },
                        checked = server.id in on,
                        enabled = enabled,
                        onChange = { update(BotAction.McpServer(server.id, it)) },
                    )
                }
            }

            key(source) { SlackMessages(source, was.name, actions, !blocked) { slackBusy = it } }

            crossProjectRead(choices, screen.botProjects, target.key.address)?.let { on ->
                HorizontalDivider()
                SectionHeading("Other projects")
                BotToggle(
                    label = "Read all projects' progress",
                    checked = on,
                    enabled = enabled,
                    detail = "Names, session counts and task titles only. Applies immediately.",
                    onChange = { update(BotAction.CrossProjectRead(it)) },
                )
            }

            val triggers = botTriggers(choices, screen.botProjects, target.key.address)
            if (triggers.isNotEmpty()) {
                HorizontalDivider()
                SectionHeading("GitHub events")
                Text(
                    "Starts the bot by itself on an event of a pull request checked out on the work machine. " +
                        "It reports to Catch Up and never pushes, merges or posts. Changes apply immediately.",
                )
                for (trigger in triggers) {
                    BotToggle(
                        label = trigger.label,
                        checked = trigger.enabled,
                        enabled = enabled,
                        detail = trigger.heldBy?.let { "$it answers this now. Turning it on here moves it to this bot." },
                        onChange = { update(trigger.asked(enabled = it)) },
                    )
                    EditorChoiceField("What the bot does", trigger.mode, choices?.triggerModes.orEmpty(), enabled) {
                        update(trigger.asked(mode = it))
                    }
                    EditorChoiceField("Rest after a run", trigger.rest, choices?.triggerRests.orEmpty(), enabled) {
                        update(trigger.asked(rest = it))
                    }
                }
            }

            val offered = choices
            val schedules = botSchedules(offered, screen.botProjects, target.key.address)
            if (offered != null && schedules != null) {
                key(target) { BotSchedules(source, schedules, offered, actions, enabled) { schedulesBusy = it } }
            }

            HorizontalDivider()
            SectionHeading("Memory tidy")
            Text("Changes apply immediately.")
            tidy?.let { settings ->
                BotToggle("Nightly tidy", settings.nightly, enabled, onChange = { update(BotAction.Nightly(it)) })
                BotToggle("Switch to a new Home Chat after tidy", settings.newChat, enabled, onChange = {
                    update(BotAction.SwitchAfterTidy(it))
                })
                lastTidyText(settings, System.currentTimeMillis())?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    tidyActions(settings, hasRunningChat(screen.sessions, target.key.address)).forEach { button ->
                        TextButton(
                            onClick = { update(button.action) },
                            enabled = enabled && button.enabled,
                        ) { Text(button.label) }
                    }
                }
            }
            (detailsError ?: mcpError)?.let {
                Text(it, color = MaterialTheme.colorScheme.error)
                TextButton(onClick = { reload += 1 }, enabled = source != null && !blocked) { Text("Reload settings") }
            }
        }
    }
    signInFor?.takeIf { it.source == source && loginSupported }?.let { open ->
        ConnectorSignInDialog(
            connector = open.connector,
            steps = remember(open) { actions.signIn.steps(open.source, open.connector.id) },
            rules = signInRules,
            onSigned = {
                note = "Signed in to ${open.connector.label}."
                reload += 1
                signInFor = null
            },
            onClose = { signInFor = null },
        )
    }
    if (offerSwitch) {
        AlertDialog(
            onDismissRequest = { offerSwitch = false },
            title = { Text("Switch to a new Home Chat?") },
            text = { Text("The current chat keeps its Agent and Model. Its conversation stays in history.") },
            confirmButton = {
                TextButton(onClick = { requestSwitch(false) }, enabled = enabled && switching.maySend(false)) {
                    Text("Switch")
                }
            },
            dismissButton = { TextButton(onClick = { offerSwitch = false }) { Text("Later") } },
        )
    }
    val waits = switching.outcome as? BotEditOutcome.Waits
    if (waits != null && !switching.sending) {
        AlertDialog(
            onDismissRequest = { actions.clearSwitch(target.key) },
            title = { Text("Home Chat is waiting") },
            text = { Text("The Home Chat is waiting for ${waits.what}. End it and start a new one?") },
            confirmButton = {
                TextButton(onClick = { requestSwitch(true) }, enabled = enabled) { Text("Switch anyway") }
            },
            dismissButton = { TextButton(onClick = { actions.clearSwitch(target.key) }) { Text("Cancel") } },
        )
    }
}

/** A choice among [choices], the first of which is the usual one. */
@Composable
internal fun EditorChoiceField(label: String, value: String, choices: List<EditorChoice>, enabled: Boolean, onChoice: (String) -> Unit) {
    val usual = choices.firstOrNull() ?: return
    EditorDropdown(label, usual.label, value.takeIf { it != usual.id }, choices.drop(1), enabled) {
        onChoice(it ?: usual.id)
    }
}

@Composable
internal fun BotToggle(
    label: String,
    checked: Boolean,
    enabled: Boolean,
    detail: String? = null,
    onChange: (Boolean) -> Unit,
) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            Text(label)
            detail?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
        Switch(checked = checked, onCheckedChange = onChange, enabled = enabled)
    }
}

internal data class SlackUiState(
    val settings: BotSlackView? = null,
    val readError: String? = null,
    val uncertain: String? = null,
) {
    val visible get() = settings != null || readError != null || uncertain != null

    fun onReadSuccess(view: BotSlackView?) = SlackUiState(view)

    fun onChange(result: SlackOutcome?) = when {
        result == null || result.recheck -> SlackUiState(
            uncertain = result?.error ?: "The work machine did not confirm the change. Checking Slack settings again.",
        )
        else -> result.state?.let { onReadSuccess(it) } ?: this
    }
}

@Composable
internal fun ReportBotChange(source: BotEditorSource?, changing: Boolean, onBusyChange: (Boolean) -> Unit) {
    DisposableEffect(source, changing) {
        onBusyChange(changing)
        onDispose { onBusyChange(false) }
    }
}

@Composable
private fun SlackMessages(
    source: BotEditorSource?,
    name: String,
    actions: BotEditorActions,
    editable: Boolean,
    onBusyChange: (Boolean) -> Unit,
) {
    if (source == null) return
    val scope = rememberCoroutineScope()
    var changing by remember { mutableStateOf(false) }
    ReportBotChange(source, changing, onBusyChange)
    var ui by remember { mutableStateOf(SlackUiState()) }
    var error by remember(source) { mutableStateOf<String?>(null) }
    var notice by remember(source) { mutableStateOf<String?>(null) }
    var revision by remember(source) { mutableStateOf(0) }

    ForegroundPolling(source, changing, revision) {
        if (changing) return@ForegroundPolling
        val started = revision
        while (ui.settings == null || ui.settings?.refresh == true) {
            if (ui.settings != null) delay(5_000)
            val result = actions.slack(source)
            // An earlier read must not overwrite a change that has already finished.
            if (changing || started != revision) return@ForegroundPolling
            result.fold(
                onSuccess = { ui = ui.onReadSuccess(it) },
                onFailure = { ui = ui.copy(readError = it.message ?: "Cannot read Slack settings.") },
            )
            if (ui.settings == null) return@ForegroundPolling
        }
    }
    val state = ui.settings
    if (!ui.visible) return

    fun change(action: SlackAction, app: String = "", bot: String = "") {
        if (changing || !editable) return
        changing = true
        revision++
        error = null
        notice = null
        scope.launch {
            try {
                val result = actions.changeSlack(source, action, app, bot).getOrNull()
                ui = ui.onChange(result)
                if (result != null && !result.recheck) {
                    notice = result.notice
                    error = result.error
                }
            } finally {
                changing = false
            }
        }
    }

    HorizontalDivider()
    SectionHeading("Slack messages")
    val enabled = editable && !changing
    ui.readError?.let {
        Text(it, color = MaterialTheme.colorScheme.error)
        if (state == null) TextButton(onClick = { revision++ }, enabled = enabled) { Text("Retry") }
    }
    (ui.uncertain ?: error)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    notice?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    if (state == null) {
        if (ui.readError == null) LinearProgressIndicator(Modifier.fillMaxWidth())
        return
    }
    val receive = state.receive
    if (receive == null) {
        key(source) {
            SlackSetup(name, enabled, changing) { app, bot -> change(SlackAction.Connect, app, bot) }
        }
        return
    }

    BotToggle(receive, state.enabled, enabled, if (state.failed) null else state.status) {
        change(SlackAction.Enabled(it))
    }
    if (state.failed) Text(state.status, color = MaterialTheme.colorScheme.error)
    if (state.pending.isNotEmpty()) Text("Waiting for approval", style = MaterialTheme.typography.bodySmall)
    state.pending.forEach { sender ->
        key("pending", sender.member) {
            SlackRow(sender) {
                TextButton(onClick = { change(SlackAction.Allow(sender.member)) }, enabled = enabled) { Text("Allow") }
                TextButton(onClick = { change(SlackAction.Ignore(sender.member)) }, enabled = enabled) { Text("Ignore") }
            }
        }
    }
    if (state.allowed.isNotEmpty()) Text("Allowed to message this bot", style = MaterialTheme.typography.bodySmall)
    state.allowed.forEach { sender ->
        key("allowed", sender.member) {
            SlackRow(sender) {
                TextButton(onClick = { change(SlackAction.Revoke(sender.member)) }, enabled = enabled) { Text("Remove") }
            }
        }
    }
    state.hint?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    BotToggle("Reply in Slack automatically", state.automaticReplies, enabled, state.replyNote) {
        change(SlackAction.AutoReply(it))
    }
    var confirm by remember(source, receive) { mutableStateOf(false) }
    TextButton(onClick = { confirm = true }, enabled = enabled) { Text("Disconnect") }
    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            text = { Text(state.disconnect.orEmpty()) },
            confirmButton = {
                TextButton(onClick = { confirm = false; change(SlackAction.Remove) }, enabled = enabled) {
                    Text("Confirm disconnect", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun SlackRow(sender: SlackSender, buttons: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(sender.label)
            sender.age?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
        buttons()
    }
}

internal class SlackTokens {
    val app = TextFieldState()
    val bot = TextFieldState()

    fun clear() {
        app.edit { replace(0, length, "") }
        bot.edit { replace(0, length, "") }
    }
}

@Composable
private fun SlackSetup(name: String, enabled: Boolean, changing: Boolean, connect: (String, String) -> Unit) {
    val context = LocalContext.current
    val uri = LocalUriHandler.current
    val view = LocalView.current
    val tokens = remember { SlackTokens() }
    val app = tokens.app
    val bot = tokens.bot
    DisposableEffect(view) {
        val previous = view.importantForAutofill
        view.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        onDispose {
            tokens.clear()
            view.importantForAutofill = previous
        }
    }
    Text("Let approved people talk to this bot by direct message in Slack. Each bot needs its own Slack app.")
    Text("Create an app from a manifest in Slack. Paste the copied manifest and install the app to your workspace.")
    var feedback by remember { mutableStateOf<String?>(null) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton(enabled = enabled, onClick = {
            feedback = runCatching { copyToClipboard(context, slackManifest(name), "Slack manifest") }
                .fold({ "Manifest copied" }, { "Cannot copy manifest." })
        }) { Text("Copy manifest") }
        TextButton(enabled = enabled, onClick = {
            feedback = runCatching { uri.openUri("https://api.slack.com/apps") }
                .fold({ null }, { "Cannot open Slack apps." })
        }) { Text("Open Slack apps") }
    }
    feedback?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    Text("In Basic Information, generate an app-level token with connections:write. Find the bot token under OAuth & Permissions.")
    SlackToken(app, "App-level token (xapp-)", enabled)
    SlackToken(bot, "Bot token (xoxb-)", enabled)
    Button(
        enabled = enabled && app.text.isNotBlank() && bot.text.isNotBlank(),
        onClick = { connect(app.text.toString(), bot.text.toString()) },
    ) { Text(if (changing) "Connecting…" else "Connect") }
}

@Composable
private fun SlackToken(field: TextFieldState, label: String, enabled: Boolean) {
    OutlinedSecureTextField(
        state = field,
        enabled = enabled,
        modifier = Modifier.fillMaxWidth(),
        label = { Text(label) },
        textObfuscationMode = TextObfuscationMode.Hidden,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DrawingControls(
    source: BotEditorSource,
    actions: BotEditorActions,
    enabled: Boolean,
    reload: Int,
    update: (BotAction) -> Unit,
) {
    var drawing by remember(source) { mutableStateOf<BotDrawing?>(null) }
    var problem by remember(source) { mutableStateOf<String?>(null) }
    var chosen by remember(source) { mutableStateOf<String?>(null) }
    val hint = remember(source) { TextFieldState() }
    ForegroundPolling(source, reload) {
        while (true) {
            val state = actions.drawing(source).fold(
                onSuccess = {
                    problem = null
                    it
                },
                onFailure = {
                    problem = it.message ?: "Cannot read the picture request."
                    null
                },
            )
            drawing = state
            if (state != null && !state.drawingNow()) break
            delay(if (state == null) 5_000 else 2_000)
        }
    }
    problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    val state = drawing ?: return
    val run = state.run
    val profile = state.profiles.firstOrNull { it.id == chosen } ?: state.profiles.firstOrNull()
    if (state.drawingNow()) {
        Text("Codex is drawing…")
        LinearProgressIndicator(Modifier.fillMaxWidth())
    } else {
        state.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        state.png?.let { png ->
            val preview = remember(png) { BitmapFactory.decodeByteArray(png, 0, png.size)?.asImageBitmap() }
            if (preview != null && run != null) {
                Image(preview, "Candidate picture", Modifier.size(112.dp))
                TextButton(onClick = { update(BotAction.FinishDrawing(run, true)) }, enabled = enabled) {
                    Text("Use this")
                }
            } else {
                Text("Cannot show the preview.", color = MaterialTheme.colorScheme.error)
            }
        }
        if (profile == null) {
            Text("No Codex profile on the work host.")
        } else {
            if (state.profiles.size > 1) {
                EditorChoiceField("Codex profile", profile.id, state.profiles, enabled) { chosen = it }
            }
            OutlinedTextField(
                state = hint,
                label = { Text("Picture hint (optional)") },
                modifier = Modifier.fillMaxWidth(),
                enabled = enabled,
                lineLimits = TextFieldLineLimits.SingleLine,
            )
        }
    }
    Row {
        if (!state.drawingNow() && profile != null) {
            TextButton(
                onClick = { update(BotAction.DrawPicture(profile.id, hint.text.toString(), run)) },
                enabled = enabled,
            ) { Text(if (run == null) "Create with AI" else "Try again") }
        }
        if (run != null) {
            TextButton(onClick = { update(BotAction.FinishDrawing(run, false)) }, enabled = enabled) {
                Text("Cancel")
            }
        }
    }
}

private fun BotDrawing.drawingNow() = run != null && png == null && error == null
