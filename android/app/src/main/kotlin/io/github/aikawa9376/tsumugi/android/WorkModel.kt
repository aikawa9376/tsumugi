package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.RemoteAuthResult
import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.ContentResolver
import android.graphics.ImageDecoder
import android.media.MediaMetadataRetriever
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.provider.OpenableColumns
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.core.content.IntentCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import io.github.aikawa9376.tsumugi.core.AccountUsage
import io.github.aikawa9376.tsumugi.core.AgentLoginAction
import io.github.aikawa9376.tsumugi.core.AgentLoginProfile
import io.github.aikawa9376.tsumugi.core.AgentLoginProgress
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.BotAction
import io.github.aikawa9376.tsumugi.core.BotEditOutcome
import io.github.aikawa9376.tsumugi.core.ConnectorLoginOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleReadOutcome
import io.github.aikawa9376.tsumugi.core.ConsoleSendOutcome
import io.github.aikawa9376.tsumugi.core.canInterruptSession
import io.github.aikawa9376.tsumugi.core.consoleKeyAllowed
import io.github.aikawa9376.tsumugi.core.consoleTextAllowed
import io.github.aikawa9376.tsumugi.core.BotProject
import io.github.aikawa9376.tsumugi.core.QuestionChoice
import io.github.aikawa9376.tsumugi.core.DiscoveredMachine
import io.github.aikawa9376.tsumugi.core.DisplayRoute
import io.github.aikawa9376.tsumugi.core.AiSummaryOutcome
import io.github.aikawa9376.tsumugi.core.EndedOutcome
import io.github.aikawa9376.tsumugi.core.ExternalSkillOutcome
import io.github.aikawa9376.tsumugi.core.ShippedChangeOutcome
import io.github.aikawa9376.tsumugi.core.SkillDeleteOutcome
import io.github.aikawa9376.tsumugi.core.SkillInstallOutcome
import io.github.aikawa9376.tsumugi.core.SkillPreviewOutcome
import io.github.aikawa9376.tsumugi.core.SkillSearchOutcome
import io.github.aikawa9376.tsumugi.core.McpDiscoverOutcome
import io.github.aikawa9376.tsumugi.core.McpProbeOutcome
import io.github.aikawa9376.tsumugi.core.McpReadOutcome
import io.github.aikawa9376.tsumugi.core.McpRegistryOutcome
import io.github.aikawa9376.tsumugi.core.McpSaveOutcome
import io.github.aikawa9376.tsumugi.core.SkillsReadOutcome
import io.github.aikawa9376.tsumugi.core.GroupKind
import io.github.aikawa9376.tsumugi.core.HeldStartEntry
import io.github.aikawa9376.tsumugi.core.IssueChange
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueMove
import io.github.aikawa9376.tsumugi.core.IssueOutcome
import io.github.aikawa9376.tsumugi.core.IssueTarget
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.MachineSettings
import io.github.aikawa9376.tsumugi.core.MachineSettingsOutcome
import io.github.aikawa9376.tsumugi.core.NewIssue
import io.github.aikawa9376.tsumugi.core.OutgoingChoice
import io.github.aikawa9376.tsumugi.core.OutgoingPermission
import io.github.aikawa9376.tsumugi.core.PermissionChoice
import io.github.aikawa9376.tsumugi.core.OutgoingPrompt
import io.github.aikawa9376.tsumugi.core.PairListener
import io.github.aikawa9376.tsumugi.core.PairStep
import io.github.aikawa9376.tsumugi.core.PhoneException
import io.github.aikawa9376.tsumugi.core.PredecessorDraft
import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.PromptFile
import io.github.aikawa9376.tsumugi.core.PromptImage
import io.github.aikawa9376.tsumugi.core.PullFeedback
import io.github.aikawa9376.tsumugi.core.PullFeedbackDelivery
import io.github.aikawa9376.tsumugi.core.PullFeedbackSelection
import io.github.aikawa9376.tsumugi.core.PullRequest
import io.github.aikawa9376.tsumugi.core.ReadinessModel
import io.github.aikawa9376.tsumugi.core.ReadinessOutcome
import io.github.aikawa9376.tsumugi.core.ReviewAction
import io.github.aikawa9376.tsumugi.core.ReviewTarget
import io.github.aikawa9376.tsumugi.core.ReplyOutcome
import io.github.aikawa9376.tsumugi.core.LessonOutcome
import io.github.aikawa9376.tsumugi.core.ReportOutcome
import io.github.aikawa9376.tsumugi.core.ResourceOutcome
import io.github.aikawa9376.tsumugi.core.ResumeOutcome
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.SessionAccount
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Standing
import io.github.aikawa9376.tsumugi.core.ProjectOutcome
import io.github.aikawa9376.tsumugi.core.ProjectSecretEntry
import io.github.aikawa9376.tsumugi.core.SystemResource
import io.github.aikawa9376.tsumugi.core.Task
import io.github.aikawa9376.tsumugi.core.UpdateOffer
import io.github.aikawa9376.tsumugi.core.VoiceInputOutcome
import io.github.aikawa9376.tsumugi.core.WorkListener
import io.github.aikawa9376.tsumugi.core.WorkView as NativeWorkView
import io.github.aikawa9376.tsumugi.core.WorkWatch
import io.github.aikawa9376.tsumugi.core.maxPromptFileBytes
import io.github.aikawa9376.tsumugi.core.maxPromptImageBytes
import io.github.aikawa9376.tsumugi.core.maxTaskTitleChars
import io.github.aikawa9376.tsumugi.core.newIssueId
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.async
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How a pairing stands, as the pairing screen shows it. */
sealed interface Pairing {
    data object Asking : Pairing
    data object NotAccepting : Pairing
    data class Shown(val code: String, val mismatched: Boolean) : Pairing
    data class Failed(val why: String) : Pairing
}

enum class UpdateTransfer { Idle, Downloading, Ready, Installing }

data class Screen(
    val phoneKey: String = "",
    val machines: List<MachineEntry> = emptyList(),
    val machine: String? = null,
    /** The screens visited on this machine; [session] follows it and is set nowhere else. */
    val nav: NavStack = NavStack(),
    val session: String? = null,
    val notificationOpen: String? = null,
    val pullComments: PullRequest? = null,
    val standing: Standing? = null,
    val sessions: List<SessionEntry> = emptyList(),
    val botProjects: List<BotProject> = emptyList(),
    /** The issues, tasks and overview of the work last received. */
    val board: Board? = null,
    val catchUp: Map<String, CatchUpState> = emptyMap(),
    val machineSettings: Map<String, MachineSettingsState> = emptyMap(),
    val configRevision: ULong = 0uL,
    /** What was written for issues not yet saved, by group. */
    val issueDrafts: IssueDrafts = IssueDrafts(),
    val agentLoginProfiles: List<AgentLoginProfile>? = null,
    /** The limits the work machine last told of each login, and the profiles they belong to. */
    val machinePorts: List<io.github.aikawa9376.tsumugi.core.MachinePort> = emptyList(),
    val usage: List<AccountUsage> = emptyList(),
    /** The starts the usage guard keeps waiting, the oldest first. */
    val heldStarts: List<HeldStartEntry> = emptyList(),
    val usageProfiles: UsageProfiles = UsageProfiles.Asking,
    /** The login the open session runs in; none without usage limits to show. */
    val sessionAccount: SessionAccount? = null,
    val systemResources: List<SystemResource>? = null,
    val loginAttempts: Map<String, LoginAttempt> = emptyMap(),
    val openingBot: Boolean = false,
    val detail: SessionDetail? = null,
    /** When the machine was last heard from, as of the connection's end; while live, when it was first. */
    val asOfMs: Long? = null,
    val watchId: Long = 0,
    val promptSelectionRevision: Long = 0,
    val promptPickerRevision: Long = 0,
    val generation: String? = null,
    val workGeneration: String? = null,
    val drafts: Drafts = Drafts(),
    val reviewSupported: Boolean = false,
    /** Whether the work machine takes the asks that pause a session and read its console. */
    val consoleSupported: Boolean = false,
    val terminalSupported: Boolean = false,
    val terminals: List<io.github.aikawa9376.tsumugi.core.TerminalEntry> = emptyList(),
    val consoleInputSupported: Boolean = false,
    val pauses: Pauses = Pauses(),
    val reviewDrafts: ReviewDrafts = ReviewDrafts(),
    val reviewBusy: Set<SessionKey> = emptySet(),
    /** The sessions whose review reads the uncommitted changes alone; the others read the whole worktree. */
    val reviewUncommitted: Set<SessionKey> = emptySet(),
    val sideChatsStarting: Set<SessionKey> = emptySet(),
    val queueSends: QueueSends = QueueSends(),
    /** The answers chosen for questions, by the session they were asked in. */
    val choices: Map<SessionKey, ChoiceStatus> = emptyMap(),
    /** A pairing under way; none while none is. */
    val pairing: Pairing? = null,
    val updateOffer: UpdateOffer? = null,
    val updateTransfer: UpdateTransfer = UpdateTransfer.Idle,
    val problem: String? = null,
) {
    val loginAttempt: LoginAttempt?
        get() = loginAttempts[machine]
}

/** What the document picker came to: a picture to prepare as one, or any other file as it is. */
private sealed interface PickedDocument {
    data class Picture(val image: DraftImage) : PickedDocument
    data class Other(val file: DraftFile) : PickedDocument
}

internal fun Screen.canAttach(target: ImageTarget): Boolean = when (target) {
    is ImageTarget.Prompt -> drafts.canAttach(target.session)
    is ImageTarget.Issue -> issueDrafts.canAttach(target.key)
}

internal fun Screen.canChoose(target: ImageTarget): Boolean = when (target) {
    is ImageTarget.Prompt -> drafts.canChoose(target.session)
    is ImageTarget.Issue -> issueDrafts.canChoose(target.key)
}

internal fun Screen.attachedFile(target: ImageTarget, file: DraftFile): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.attachFile(target.session, file))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.attachFile(target.key, file))
}

internal fun Screen.preparingImage(target: ImageTarget, video: Boolean = false): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.preparingImage(target.session, video))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.preparingImage(target.key, video))
}

/** What is attached where `target` points; null once the issue being written there is gone. */
internal fun Screen.attachments(target: ImageTarget): Attachments? = when (target) {
    is ImageTarget.Prompt -> drafts[target.session].attachments
    is ImageTarget.Issue -> issueDrafts[target.key]?.attachments
}

internal fun Screen.attached(target: ImageTarget, image: DraftImage): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.attach(target.session, image))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.attach(target.key, image))
}

/** The pictures picked together, and why one of them was left out. */
internal fun Screen.attached(target: ImageTarget, images: List<DraftImage>, problem: String?): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.attachAll(target.session, images, problem))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.attachAll(target.key, images, problem))
}

internal fun Screen.replaceImage(target: ImageTarget, old: DraftImage, new: DraftImage): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.replaceImage(target.session, old, new))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.replaceImage(target.key, old, new))
}

internal fun Screen.imageFailed(target: ImageTarget, message: String): Screen = when (target) {
    is ImageTarget.Prompt -> copy(drafts = drafts.imageFailed(target.session, message))
    is ImageTarget.Issue -> copy(issueDrafts = issueDrafts.imageFailed(target.key, message))
}

internal fun Screen.canStartSideChat(key: SessionKey, item: ULong?): Boolean =
    standing == Standing.Live && machine == key.machine && session == key.session &&
        key !in sideChatsStarting && detail != null && detail.session == key.session && detail.offersSideChat &&
        (item == null || (!queueSends[key].sending && item in detail.queuedIds))

internal fun Screen.showSession(session: String?): Screen =
    if (this.session == session) this else copy(
        session = session,
        detail = null,
        promptSelectionRevision = promptSelectionRevision + 1,
    )

/** Shows what [to] has last. */
internal fun Screen.navigate(to: NavStack): Screen = (if (nav == to) this else copy(nav = to)).showSession(to.session)

/** Which screens of the history can still be shown, by what the machine lists now. */
internal fun Screen.navStands(): (NavEntry) -> Boolean {
    val live = standing == Standing.Live
    val listed = if (live) sessions.map { it.session }.toSet() else null
    val told = if (live && board?.overview != null) projects().map { it.id }.toSet() else null
    return { entry -> navStands(entry, listed, told) }
}

internal fun Screen.promptPickerSource(): PromptPickerSource? {
    val machine = machine ?: return null
    val entry = sessions.firstOrNull { it.session == session } ?: return null
    return PromptPickerSource(
        selection = PromptPickerSelection(SessionKey(machine, entry.session), promptSelectionRevision),
        watchId = watchId,
        connectionRevision = promptPickerRevision,
        generation = generation.takeIf { standing == Standing.Live },
        agent = entry.agentKey,
        directory = entry.cwd,
        profile = entry.profile,
    )
}

internal fun Screen.pickedPrompt(
    source: PromptPickerSource,
    text: String,
    command: String? = null,
    live: Drafts = drafts,
): Drafts {
    if (source.generation == null || promptPickerSource() != source) return live
    if (command != null && detail?.takeIf { it.session == session }?.commands.orEmpty().none { it.name == command }) {
        return live
    }
    return live.insertPicked(source.session, text)
}

internal class WidgetBotOpen {
    var target: BotTarget? = null

    fun take(screen: Screen): BotTarget? {
        val pending = target ?: return null
        if (screen.machine != pending.machine) {
            target = null
            return null
        }
        if (screen.standing != Standing.Live || screen.openingBot ||
            screen.botProjects.none { it.id == pending.project && it.bots.any { bot -> bot.id == pending.bot } }
        ) return null
        target = null
        return pending
    }
}

internal fun Screen.withStanding(next: Standing, heardAt: Long?): Screen {
    val live = next == Standing.Live
    val connectionChanged = (standing == Standing.Live) != live
    return copy(
        standing = next,
        asOfMs = if (live) asOfMs else heardAt,
        catchUp = if (live) catchUp else catchUp.mapValues { (_, review) -> review.connection(null) },
        machineSettings = if (live) machineSettings else machineSettings.mapValues { (_, settings) -> settings.connection(null) },
        generation = generation.takeIf { live },
        loginAttempts = if (live) loginAttempts else loginAttempts.mapValues { (_, attempt) -> attempt.pause() },
        promptPickerRevision = if (connectionChanged) promptPickerRevision + 1 else promptPickerRevision,
    )
}

internal fun Screen.newAgentLoginAttempt(profile: AgentLoginProfile): LoginAttempt? {
    val machine = machine ?: return null
    val workGeneration = workGeneration ?: return null
    if (standing != Standing.Live || generation == null || loginAttempt?.progress?.pending() == true ||
        agentLoginProfiles?.any { it.id == profile.id && it.loggedOut } != true
    ) return null
    return LoginAttempt(
        machine, workGeneration, profile.id, profile.name, UUID.randomUUID().toString().replace("-", ""),
    )
}

fun SessionEntry.target(key: SessionKey, generation: String?): PromptTarget? {
    if (generation == null) return null
    return when (val kind = prompt) {
        Prompt.Message -> PromptTarget(key, generation)
        is Prompt.Reply -> PromptTarget(key, generation, kind.wait)
        is Prompt.Question, is Prompt.Permission, is Prompt.AtWindow, Prompt.Unavailable -> null
    }
}

internal fun nextEarlier(
    current: Pair<String, UInt>?, session: String?, machineChanged: Boolean = false,
): Pair<String, UInt>? = current?.takeIf { !machineChanged && it.first == session }

/** Where the history is kept while Android has ended the app, and the machine it is of. */
private const val NAV_STACK = "nav"
private const val NAV_MACHINE = "nav-machine"

class WorkModel(application: Application, private val savedState: SavedStateHandle) : AndroidViewModel(application) {
    private val work = application as TsumugiApplication
    private val phone = work.phone
    private val multicast = work.multicast
    private val installedVersion = installedVersion(application)
    private val draftStore = DraftStore(application.noBackupFilesDir.resolve("drafts"))
    // Read at once rather than on IO: a photo the camera returns after Android ended the app must find its draft.
    private val restoredDrafts = draftStore.read().restored()
    private val state = MutableStateFlow(
        Screen(phoneKey = phone.key(), drafts = restoredDrafts.drafts(), issueDrafts = restoredDrafts.issueDrafts()),
    )
    internal val draftFields = DraftFields(viewModelScope, state).also { it.restore(restoredDrafts.words()) }
    private val draftWrites = Channel<KeptDrafts>(Channel.CONFLATED)

    init {
        viewModelScope.launch(Dispatchers.IO) {
            for (kept in draftWrites) {
                try {
                    draftStore.write(kept)
                } catch (_: IOException) {
                }
            }
        }
        // The first write also removes the files of drafts that were sent or discarded before the last exit.
        viewModelScope.launch {
            state.map { it.drafts to it.issueDrafts }
                .distinctUntilChanged { old, new -> old.first === new.first && old.second === new.second }
                .collect { keepDrafts() }
        }
    }
    internal val voiceDrafts = VoiceDrafts(
        viewModelScope, draftFields, { state.value.drafts[it].sending }, ::correctDictation,
    )
    val screen: StateFlow<Screen> = state.asStateFlow()

    private val confirmation = MutableStateFlow<Intent?>(null)
    val installConfirmation: StateFlow<Intent?> = confirmation.asStateFlow()
    private val pictures = PictureStore()

    internal fun pictureLoader(machine: String?, session: String?) =
        PictureLoader(machine, session, pictures, ::picture)

    private val commandPreferences = application.getSharedPreferences("recent-prompt-commands", Context.MODE_PRIVATE)
    private val recentCommands = RecentCommands(
        readSlot = { commandPreferences.getString(it.toString(), null) },
        save = { names ->
            val edit = commandPreferences.edit().clear()
            names.forEachIndexed { index, name -> edit.putString(index.toString(), name) }
            edit.apply()
        },
    )
    private val updateInstaller = UpdateInstaller(application, ::installStatus)
    private var readyUpdate: File? = null

    private val widgetOwner = Any()
    @Volatile
    private var watching: WorkWatch? = null
    private val connectivity = application.getSystemService(ConnectivityManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val connection = DisplayConnection<Network>()
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var expiry: Runnable? = null
    private var displayRevision = 0uL
    /** The machine last heard from and when. Out of [Screen], so that hearing what is already shown draws nothing. */
    private var heard: Pair<String, Long>? = null
    private var route = DisplayRoute()
    private var pairingTask: Task? = null

    init {
        // Read at once: the first frame chooses between pairing and a machine, and the first watch needs it.
        val machines = machines()
        val machine = machines.firstOrNull()?.key
        state.update {
            it.copy(machines = machines, machine = machine).navigate(
                // A history of another machine names sessions and projects this one does not have.
                if (savedState.get<String>(NAV_MACHINE) == machine) NavStack.decoded(savedState[NAV_STACK]) else NavStack(),
            )
        }
        viewModelScope.launch {
            state.map { it.machine to it.nav }.distinctUntilChanged().collect { (machine, nav) ->
                savedState[NAV_MACHINE] = machine
                savedState[NAV_STACK] = nav.encoded()
            }
        }
    }

    /** machines.json is read and written off the main thread, one call at a time in the order asked. */
    private val machinesIo = Dispatchers.IO.limitedParallelism(1)

    private fun machines(): List<MachineEntry> = try {
        phone.machines()
    } catch (error: PhoneException) {
        state.update { it.copy(problem = error.message) }
        emptyList()
    }

    private suspend fun loadMachines(): List<MachineEntry> =
        withContext(machinesIo) { runCatching { phone.machines() } }.getOrElse { error ->
            if (error !is PhoneException) throw error
            state.update { it.copy(problem = error.message) }
            emptyList()
        }

    private fun observeNetwork() {
        if (networkCallback != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            private var initial = true

            override fun onAvailable(network: Network) {
                if (networkCallback !== this) return
                val first = initial
                initial = false
                // Reconcile after the callback, once the manager exposes the new default.
                main.post {
                    if (networkCallback === this &&
                        connection.available(network, connectivity.activeNetwork, first)
                    ) restartWatch()
                }
            }

            override fun onLost(network: Network) {
                if (networkCallback === this && connection.lost(network)) restartWatch()
            }
        }
        connectivity.registerDefaultNetworkCallback(callback, main)
        networkCallback = callback
    }

    fun start() {
        if (connection.foreground) return
        observeNetwork()
        cancelExpiry()
        val networkChanged = connection.sample(connectivity.activeNetwork)
        val retained = connection.start(SystemClock.elapsedRealtime())
        val watch = watching
        if (networkChanged) {
            restartWatch()
        } else if (retained && watch != null) {
            state.update { it.copy(standing = Standing.Connecting) }
            watch.resume(++displayRevision)
        } else {
            restartWatch(resetRoute = false)
        }
    }

    fun stop() {
        if (!connection.foreground) return
        widgetReads.release(widgetOwner)
        val healthy = watching?.pause(++displayRevision) == true
        val pause = connection.stop(SystemClock.elapsedRealtime(), healthy)
        if (pause == null) {
            clearWatch()
            return
        }
        state.update { it.disconnectDisplay() }
        val timer = Runnable {
            if (connection.expire(pause, SystemClock.elapsedRealtime())) {
                expiry = null
                clearWatch()
            }
        }
        expiry = timer
        main.postDelayed(timer, (pause.until - SystemClock.elapsedRealtime()).coerceAtLeast(0))
    }

    private fun cancelExpiry() {
        expiry?.let(main::removeCallbacks)
        expiry = null
    }

    /** None until the machine shown is heard from: a time from an earlier visit is not of what is shown now. */
    private fun Screen.heardAt(): Long? = asOfMs?.let { first -> heard?.takeIf { it.first == machine }?.second ?: first }

    private fun Screen.disconnectDisplay() = copy(
        catchUp = catchUp.mapValues { (_, review) -> review.connection(null) },
        machineSettings = machineSettings.mapValues { (_, settings) -> settings.connection(null) },
        standing = null,
        asOfMs = heardAt(),
        generation = null,
        reviewSupported = false,
        consoleSupported = false,
        consoleInputSupported = false,
        openingBot = false,
        agentLoginProfiles = null,
        usageProfiles = UsageProfiles.Asking,
        loginAttempts = loginAttempts.mapValues { (_, attempt) -> attempt.pause() },
        updateOffer = null,
        updateTransfer = if (updateTransfer == UpdateTransfer.Downloading) UpdateTransfer.Idle else updateTransfer,
    )

    private fun clearWatch() {
        widgetReads.release(widgetOwner)
        watching?.stop()
        watching?.close()
        watching = null
        state.update { it.disconnectDisplay().copy(watchId = it.watchId + 1) }
    }

    private fun restartWatch(resetRoute: Boolean = true, machineChanged: Boolean = false) {
        clearEarlier(machineChanged)
        connection.invalidate()
        cancelExpiry()
        clearWatch()
        if (resetRoute) {
            route.close()
            route = DisplayRoute()
        }
        if (!connection.canConnect) return
        val screen = state.value
        val key = screen.machine ?: return
        displayRevision = 0uL
        watching = try {
            phone.watch(key, screen.session, installedVersion.toULong(), route, multicast, Listener(screen.watchId))
        } catch (error: PhoneException) {
            state.update { it.copy(problem = error.message) }
            null
        }
        watching?.showUsage(usageShown)
        watching?.showMachinePorts(machinePortsShown)
        watching?.showSessionUsage(sessionUsageShown)
        watching?.showTaskUsage(taskUsageShown)
        earlierShown?.let { (session, messages) -> watching?.showEarlier(session, messages) }
        watching?.showIssuePulls(issuePullsShown)
    }

    fun select(key: String) {
        if (key == state.value.machine) return
        taskUsageShown = null
        issuePullsShown = emptyList()
        state.update { it.showMachine(key) }
        restartWatch(machineChanged = true)
    }

    private fun Screen.showMachine(key: String?): Screen {
        if (key == machine) return this
        return copy(
            machine = key, nav = NavStack(), session = null, sessions = emptyList(), botProjects = emptyList(), board = null, detail = null,
            terminalSupported = false, terminals = emptyList(),
            pullComments = null,
            standing = null, asOfMs = null, watchId = watchId + 1, generation = null, configRevision = 0uL,
            agentLoginProfiles = null, workGeneration = null, machinePorts = emptyList(), usage = emptyList(), usageProfiles = UsageProfiles.Asking,
            heldStarts = emptyList(),
            sessionAccount = null, systemResources = null,
        )
    }

    /** Whether the Overview shows agent and system usage, which a new watch declares again. */
    private var usageShown = false
    private var machinePortsShown = false

    fun showMachinePorts(shown: Boolean) {
        machinePortsShown = shown
        watching?.showMachinePorts(shown)
    }

    /** Request agent and system usage while the Overview is shown. */
    fun showUsage(shown: Boolean) {
        usageShown = shown
        watching?.showUsage(shown)
    }

    /** Whether the open session's details sheet shows its login's usage, which a new watch declares again. */
    private var sessionUsageShown = false

    /** Request the open session's login usage while its details sheet is shown. */
    fun showSessionUsage(shown: Boolean) {
        sessionUsageShown = shown
        watching?.showSessionUsage(shown)
    }

    /** How far back the open conversation is read, which a new watch declares again. */
    private var earlierShown: Pair<String, UInt>? = null

    private fun clearEarlier(machineChanged: Boolean = false) {
        val current = earlierShown ?: return
        earlierShown = nextEarlier(current, state.value.session, machineChanged)
        // The core takes the larger of the requested and default tails for the matching session.
        if (earlierShown == null) watching?.showEarlier("", 0u)
    }

    private fun selectSession() {
        clearEarlier()
        watching?.select(state.value.session)
    }

    /** Read the open conversation's last [messages], once it is scrolled back to where it begins. */
    fun showEarlier(messages: UInt) {
        val session = state.value.session ?: return
        earlierShown = session to messages
        watching?.showEarlier(session, messages)
    }

    private var taskUsageShown: String? = null

    fun showTaskUsage(task: String?) {
        taskUsageShown = task
        watching?.showTaskUsage(task)
    }

    private var issuePullsShown = emptyList<String>()

    fun showIssuePulls(issues: List<String>) {
        issuePullsShown = issues
        watching?.showIssuePulls(issues)
    }

    suspend fun refreshUsageProfiles() {
        val watch = watching ?: return
        val before = state.value
        val generation = before.generation ?: return
        if (before.standing != Standing.Live) return
        val told = withContext(Dispatchers.IO) { runCatching { phone.usageProfiles(watch, generation) } }
        val profiles = told.fold(
            onSuccess = { it?.let(UsageProfiles::Listed) ?: UsageProfiles.TooOld },
            onFailure = { UsageProfiles.Failed(it.message ?: "no answer") },
        )
        state.update {
            if (it.watchId == before.watchId && it.generation == generation) it.copy(usageProfiles = profiles) else it
        }
    }

    fun previewing() = watching?.previewing()

    fun stopPreview() = watching?.stopPreview()

    fun preview(generation: String, session: String, port: UShort): String =
        phone.preview(watching ?: error("Disconnected"), generation, session, port)

    /** Changes the screen, and asks the work machine for the session then shown when it is another. */
    private fun move(change: (Screen) -> Screen) {
        val before = state.value.session
        state.update(change)
        if (state.value.session != before) selectSession()
    }

    internal fun navigate(change: (NavStack) -> NavStack) = move { it.navigate(change(it.nav)) }

    /** One step back through the screens visited. */
    fun back() = move { it.navigate(it.nav.back(it.navStands())) }

    internal fun openNotification(target: SessionKey) {
        val before = state.value
        if (before.machines.none { it.key == target.machine }) return
        val navigation = UUID.randomUUID().toString()
        val nav = if (isHeldStart(target.session)) NavStack.ofHeldStart() else NavStack.ofSession(target.session)
        state.update {
            it.showMachine(target.machine).navigate(nav).copy(notificationOpen = navigation, pullComments = null)
        }
        if (before.machine == target.machine) selectSession() else restartWatch(machineChanged = true)
    }

    /** A widget's bot, to be opened once its machine lists it. */
    private val widgetBot = WidgetBotOpen()

    internal fun openBotFromWidget(target: BotTarget) {
        if (state.value.machines.none { it.key == target.machine }) return
        widgetBot.target = target
        select(target.machine)
        openWidgetBot()
    }

    private fun openWidgetBot() {
        val target = widgetBot.take(state.value) ?: return
        openBot(
            target.project, target.bot, null, null,
            place = { screen, pending ->
                screen.navigate(NavStack.ofRequest(pending))
                    .copy(notificationOpen = UUID.randomUUID().toString(), pullComments = null)
            },
        ) {}
    }

    /** Read what the bots of these widgets said, where the list did not carry it. */
    private fun readForWidgets(watch: WorkWatch, generation: String, reads: Map<WidgetConfig, List<Int>>) {
        for ((config, ids) in reads) {
            val request = widgetReads.start(config.target, widgetOwner, generation)
            val started = System.currentTimeMillis()
            viewModelScope.launch {
                val read = withContext(Dispatchers.IO) { work.readWidgetReply(watch, generation, config) }
                if (watching !== watch || state.value.generation != generation) return@launch
                if (!widgetReads.finish(config.target, request)) return@launch
                BotWidgets.show(work, ids, config, started, read, generation)
            }
        }
    }

    internal fun openPullFeedback(pull: PullRequest) {
        state.update { if (it.board?.pullFeedback == null) it else it.copy(pullComments = pull) }
    }

    internal fun closePullFeedback() = state.update { it.copy(pullComments = null) }

    internal fun openPullNotification(target: PullFeedbackTarget) {
        val before = state.value
        if (before.machines.none { it.key == target.machine }) return
        val navigation = UUID.randomUUID().toString()
        state.update {
            it.showMachine(target.machine).navigate(NavStack.ofPullFeedback())
                .copy(notificationOpen = navigation, pullComments = target.pull)
        }
        if (before.machine == target.machine) selectSession() else restartWatch(machineChanged = true)
    }

    internal val catchUpActions = CatchUpActions(::refreshCatchUp, ::acknowledgeCatchUp, ::readReport, ::settleLesson)

    internal val endedActions = EndedActions(::readEnded, ::resumeEnded, ::summarizeEnded)

    internal val machineSettingsActions = MachineSettingsActions(
        start = { source, dir, prompt, agent, profile, preset ->
            val watch = watching
            val from = state.value.nav.current
            if (watch == null || state.value.settingsSource(source.machine) != source) {
                "The work machine is disconnected"
            } else {
                when (val result = withContext(Dispatchers.IO) {
                    phone.startSession(watch, source.generation, dir, prompt, agent, profile, preset)
                }) {
                    is ResumeOutcome.Resumed -> {
                        if (watching === watch && state.value.settingsSource(source.machine) == source) {
                            // Whoever has left the page since is not taken away from where they are.
                            navigate { if (it.current == from) it.push(NavEntry.Session(result.session)) else it }
                        }
                        "Session started"
                    }
                    is ResumeOutcome.Failed -> result.why
                    is ResumeOutcome.Unknown -> "The session may have started. ${result.why}"
                }
            }
        },
        refresh = ::refreshMachineSettings,
        edit = ::editMachineSettings,
        save = ::saveMachineSettings,
        applyConflictLatest = ::applyMachineSettingsConflictLatest,
        discard = ::discardMachineSettings,
    )

    /**
     * The pages that manage what the work machine gives its agents (Skills, MCP servers). Each ask is bound to
     * the connection `source` it was begun on: it is not sent once that connection is gone, and an answer that
     * arrives after the connection changed says so instead of being taken for the work host's.
     */
    internal val manageActions = ManageActions(
        skills = SkillsController(
            viewModelScope,
            SkillsGateway(
                read = { source ->
                    manageAsk(source, { SkillsReadOutcome.Failed(it) }, { SkillsReadOutcome.Failed(it) }) {
                        phone.readSkills(it, source.generation)
                    }
                },
                preview = { source, place, name ->
                    manageAsk(source, { SkillPreviewOutcome.Failed(it) }, { SkillPreviewOutcome.Failed(it) }) {
                        phone.previewSkill(it, source.generation, place, name)
                    }
                },
                changeShipped = { source, change ->
                    manageAsk(source, { ShippedChangeOutcome.Failed(it) }, { ShippedChangeOutcome.Unknown(it, true) }) {
                        phone.changeShippedSkills(it, source.generation, change)
                    }
                },
                replaceLeft = { source, copies ->
                    manageAsk(source, { ShippedChangeOutcome.Failed(it) }, { ShippedChangeOutcome.Unknown(it, true) }) {
                        phone.replaceLeftSkills(it, source.generation, copies)
                    }
                },
                search = { source, query ->
                    manageAsk(source, { SkillSearchOutcome.Failed(it) }, { SkillSearchOutcome.Failed(it) }) {
                        phone.searchSkills(it, source.generation, query)
                    }
                },
                checkUpdate = { source, place, name ->
                    manageAsk(source, { ExternalSkillOutcome.Failed(it) }, { ExternalSkillOutcome.Failed(it) }) {
                        phone.checkSkillUpdate(it, source.generation, place, name)
                    }
                },
                resolve = { source, form ->
                    manageAsk(source, { ExternalSkillOutcome.Failed(it) }, { ExternalSkillOutcome.Failed(it) }) {
                        phone.resolveExternalSkill(it, source.generation, form)
                    }
                },
                install = { source, proposalId, confirmed ->
                    manageAsk(source, { SkillInstallOutcome.Failed(it) }, { SkillInstallOutcome.Unknown(it, true) }) {
                        phone.installExternalSkill(it, source.generation, proposalId, confirmed)
                    }
                },
                delete = { source, place, name, confirmed ->
                    manageAsk(source, { SkillDeleteOutcome.Failed(it) }, { SkillDeleteOutcome.Unknown(it, true) }) {
                        phone.deleteSkill(it, source.generation, place, name, confirmed)
                    }
                },
            ),
        ),
        mcp = McpController(
            viewModelScope,
            McpGateway(
                read = { source ->
                    manageAsk(source, { McpReadOutcome.Failed(it) }, { McpReadOutcome.Failed(it) }) {
                        phone.readMcpServers(it, source.generation)
                    }
                },
                save = { source, change ->
                    manageAsk(source, { McpSaveOutcome.Failed(it) }, { McpSaveOutcome.Unknown(it) }) {
                        phone.saveMcpServers(it, source.generation, change)
                    }
                },
                confirm = { source, change, shown ->
                    manageAsk(source, { McpSaveOutcome.Failed(it) }, { McpSaveOutcome.Unknown(it) }) {
                        phone.confirmMcpSave(it, source.generation, change, shown)
                    }
                },
                search = { source, query, cursor ->
                    manageAsk(source, { McpRegistryOutcome.Failed(it) }, { McpRegistryOutcome.Failed(it) }) {
                        phone.searchMcpRegistry(it, source.generation, query, cursor)
                    }
                },
                auth = { source, id, request ->
                    manageAsk(source, { RemoteAuthResult.Failed(it) }, { RemoteAuthResult.Failed(it) }) {
                        phone.remoteAuth(it, source.generation, id, request)
                    }
                },
                probe = { source, id ->
                    manageAsk(source, { McpProbeOutcome.Failed(it) }, { McpProbeOutcome.Failed(it) }) {
                        phone.probeMcpServer(it, source.generation, id)
                    }
                },
                discover = { source ->
                    manageAsk(source, { McpDiscoverOutcome.Failed(it) }, { McpDiscoverOutcome.Failed(it) }) {
                        phone.discoverMcpServers(it, source.generation)
                    }
                },
            ),
        ),
    )

    /**
     * One ask of a managing page, off the main thread. [notSent] says an ask that was not sent because the
     * connection is already gone; [unsure] says one that was, whose answer was lost or came after the
     * connection changed (a change may have been made, a read has nothing to show).
     */
    private suspend fun <T> manageAsk(
        source: SettingsSource,
        notSent: (String) -> T,
        unsure: (String) -> T,
        send: (WorkWatch) -> T,
    ): T {
        val watch = manageWatch(source) ?: return notSent("The connection changed before sending.")
        val outcome = withContext(Dispatchers.IO) { runCatching { send(watch) } }
        return if (manageWatch(source) === watch) {
            outcome.getOrElse { unsure(it.message ?: "The work machine did not confirm it.") }
        } else {
            unsure("The connection changed before the work machine answered.")
        }
    }

    private fun manageWatch(source: SettingsSource): WorkWatch? =
        watching?.takeIf { state.value.settingsSource(source.machine) == source }

    private fun refreshMachineSettings(machine: String, replaceDraft: Boolean) {
        val before = state.value
        val source = before.settingsSource(machine) ?: return
        val watch = watching ?: return
        val current = (before.machineSettings[machine] ?: MachineSettingsState()).connection(source)
        if (current.status == MachineSettingsStatus.Loading || current.status == MachineSettingsStatus.Saving) return
        val configRev = before.configRevision
        val pending = current.beginRead(source, configRev)
        state.update { it.copy(machineSettings = it.machineSettings + (machine to pending)) }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.readMachineSettings(watch, source.generation) }
            }
            state.update { screen ->
                if (watching !== watch || screen.settingsSource(machine) != source ||
                    screen.machineSettings[machine] !== pending
                ) {
                    screen
                } else {
                    val finished = result.fold(
                        onSuccess = { pending.loaded(it, source, screen.configRevision, replaceDraft) },
                        onFailure = { pending.readFailed(it.message ?: "Could not load work machine settings.", source) },
                    )
                    screen.copy(machineSettings = screen.machineSettings + (machine to finished))
                }
            }
        }
    }

    private fun editMachineSettings(machine: String, transform: (MachineSettings) -> MachineSettings) {
        state.update { screen ->
            val current = screen.machineSettings[machine] ?: return@update screen
            val updated = current.edit(transform)
            if (updated === current) screen else screen.copy(machineSettings = screen.machineSettings + (machine to updated))
        }
    }

    private fun saveMachineSettings(machine: String) {
        val before = state.value
        val source = before.settingsSource(machine) ?: return
        val watch = watching ?: return
        val current = (before.machineSettings[machine] ?: return).connection(source)
        val snapshot = current.snapshot ?: return
        val draft = current.draft ?: return
        if (!current.editable || !current.hasChanges) return
        val invalid = validateDraft(draft)
        if (invalid != null) {
            state.update {
                it.copy(machineSettings = it.machineSettings + (machine to current.copy(status = MachineSettingsStatus.Failed(invalid))))
            }
            return
        }
        val pending = current.beginSave(source)
        state.update { it.copy(machineSettings = it.machineSettings + (machine to pending)) }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                runCatching {
                    phone.saveMachineSettings(watch, source.generation, snapshot.revision, snapshot.settings, draft)
                }.getOrElse {
                    MachineSettingsOutcome.Unknown(it.message ?: "The work machine did not confirm saving settings.")
                }
            }
            state.update { screen ->
                if (watching !== watch || screen.settingsSource(machine) != source ||
                    screen.machineSettings[machine] !== pending
                ) {
                    screen
                } else {
                    val finished = pending.saveResult(outcome, source)
                    screen.copy(machineSettings = screen.machineSettings + (machine to finished))
                }
            }
        }
    }

    private fun applyMachineSettingsConflictLatest(machine: String) {
        state.update { screen ->
            val current = screen.machineSettings[machine] ?: return@update screen
            screen.copy(machineSettings = screen.machineSettings + (machine to current.applyLatestFromConflict()))
        }
    }

    private fun discardMachineSettings(machine: String) {
        state.update { screen ->
            val current = screen.machineSettings[machine] ?: return@update screen
            screen.copy(machineSettings = screen.machineSettings + (machine to current.discardChanges()))
        }
    }

    private fun refreshCatchUp(machine: String) {
        val source = state.value.catchUpSource(machine) ?: return
        requestCatchUp(source, displayedThrough = null)
    }

    private suspend fun readReport(ask: ReportAsk): ReportOutcome {
        val watch = watching ?: return ReportOutcome.Failed("The work machine is disconnected")
        return withContext(Dispatchers.IO) { phone.readReport(watch, ask.generation, ask.id) }
    }

    /** The words of the file at [path], which a project of the machine shown keeps. */
    internal suspend fun readResource(path: String): ResourceOutcome {
        val watch = watching
        val generation = state.value.generation
        if (watch == null || generation == null) return ResourceOutcome.Failed("The work machine is disconnected")
        return withContext(Dispatchers.IO) { phone.readResource(watch, generation, path) }
    }

    private suspend fun settleLesson(ask: LessonAsk): LessonOutcome {
        val watch = watching ?: return LessonOutcome.Failed("The work machine is disconnected")
        val outcome = withContext(Dispatchers.IO) {
            runCatching { phone.settleLesson(watch, ask.source.generation, ask.id, ask.edit) }
                .getOrElse { LessonOutcome.Failed(it.message ?: "The work machine did not say whether the lesson was settled") }
        }
        if (outcome == LessonOutcome.Settled) {
            state.update { screen ->
                val review = screen.catchUp[ask.machine] ?: return@update screen
                screen.copy(catchUp = screen.catchUp + (ask.machine to review.lessonSettled(ask.id)))
            }
        }
        return outcome
    }

    private suspend fun readEnded(ask: EndedAsk): EndedOutcome {
        val watch = watching ?: return EndedOutcome.Failed("The work machine is disconnected")
        return withContext(Dispatchers.IO) { phone.readEndedSession(watch, ask.generation, ask.code) }
    }

    private suspend fun summarizeEnded(ask: EndedAsk): AiSummaryOutcome {
        val watch = watching ?: return AiSummaryOutcome.Failed("The work machine is disconnected")
        return withContext(Dispatchers.IO) { phone.summarizeEndedSession(watch, ask.generation, ask.code) }
    }

    /** Resume an ended session and, while its connection stands, show the session that goes on with it. */
    private suspend fun resumeEnded(ask: EndedAsk): ResumeOutcome {
        val watch = watching ?: return ResumeOutcome.Failed("The work machine is disconnected")
        val outcome = withContext(Dispatchers.IO) { phone.resumeEndedSession(watch, ask.generation, ask.code) }
        if (outcome is ResumeOutcome.Resumed && watching === watch && state.value.generation == ask.generation) {
            navigate { it.push(NavEntry.Session(outcome.session)) }
        }
        return outcome
    }

    private fun acknowledgeCatchUp(source: CatchUpSource, through: ULong) = requestCatchUp(source, through)

    private fun requestCatchUp(source: CatchUpSource, displayedThrough: ULong?) {
        val before = state.value
        val machine = source.machine
        if (before.catchUpSource(machine) != source) return
        val watch = watching ?: return
        val review = (before.catchUp[machine] ?: CatchUpState()).connection(source)
        if (!review.canRefresh()) return
        val pending = if (displayedThrough == null) review.beginRead(source) else review.beginAck(source, displayedThrough)
        if (displayedThrough != null && pending.ackBoundary(source) != displayedThrough) return
        state.update { it.copy(catchUp = it.catchUp + (machine to pending)) }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    if (displayedThrough == null) {
                        pending.read(phone.readCatchUp(watch, source.generation), System.currentTimeMillis())
                    } else {
                        val confirmed = phone.acknowledgeCatchUp(watch, source.generation, displayedThrough)
                        if (confirmed == null) pending.copy(status = CatchUpStatus.Unsupported)
                        else pending.acknowledged(confirmed.checkpoint, confirmed.through)
                    }
                }
            }
            state.update { current ->
                if (watching !== watch || current.catchUpSource(machine) != source || current.catchUp[machine] !== pending) {
                    current
                } else {
                    val finished = result.getOrElse { pending.failed(it.message ?: "Catch Up failed.") }
                    current.copy(catchUp = current.catchUp + (machine to finished))
                }
            }
        }
    }

    internal suspend fun readPullFeedback(pull: PullRequest): Result<PullFeedback> {
        val before = state.value
        val watch = watching
        val generation = before.generation
        if (watch == null || generation == null || before.standing != Standing.Live || before.pullComments != pull) {
            return Result.failure(IllegalStateException("Connect to the work machine to read comments"))
        }
        val read = withContext(Dispatchers.IO) {
            runCatching { phone.readPullFeedback(watch, generation, pull.repository, pull.number) }
        }
        val after = state.value
        return if (watching === watch && after.generation == generation && after.pullComments == pull) read
        else Result.failure(IllegalStateException("The selected pull request or connection changed"))
    }

    internal suspend fun sendPullFeedback(
        pull: PullRequest,
        entries: List<PullFeedbackSelection>,
    ): PullFeedbackDelivery {
        val before = state.value
        val watch = watching
        val generation = before.generation
        if (watch == null || generation == null || before.standing != Standing.Live ||
            before.pullComments != pull || entries.isEmpty()
        ) return PullFeedbackDelivery.Failed("The selected pull request or connection changed")
        return withContext(Dispatchers.IO) {
            runCatching { phone.sendPullFeedback(watch, generation, pull.repository, pull.number, entries) }
                .getOrElse { PullFeedbackDelivery.Unconfirmed(it.message ?: "The work machine did not confirm delivery") }
        }
    }

    internal fun askPullFeedbackBot(pull: PullRequest, project: String, bot: String) {
        val screen = state.value
        if (screen.pullComments == pull && screen.board?.pullFeedback != null) {
            openBot(project, bot, pullFeedbackPrompt(pull), pull) {}
        }
    }

    private val botSwitches = MutableStateFlow<Map<BotEditorKey, BotSwitch>>(emptyMap())

    private fun secretWatch(source: SecretSource): WorkWatch? =
        watching?.takeIf { source.matches(state.value) }

    private suspend fun projectEntries(
        source: SecretSource,
        ask: (WorkWatch) -> List<ProjectSecretEntry>,
    ): Result<List<ProjectSecretEntry>> {
        val changed = IllegalStateException("The connection changed.")
        val watch = secretWatch(source) ?: return Result.failure(changed)
        val result = withContext(Dispatchers.IO) { runCatching { ask(watch) } }
        return if (secretWatch(source) === watch) result else Result.failure(changed)
    }

    internal val projectChanges = ProjectChanges(viewModelScope, report = { why ->
        state.update { it.copy(problem = "Project change: $why") }
    }) { source, change ->
        manageAsk(source, { ProjectOutcome.Failed(it) }, { ProjectOutcome.Unconfirmed(it) }) {
            phone.changeProject(it, source.generation, change)
        }
    }

    internal val secretActions = SecretActions(
        supported = { source -> secretWatch(source)?.supportsProjectSecrets(source.generation, source.project) == true },
        list = { source ->
            projectEntries(source) { phone.listProjectSecrets(it, source.generation, source.project) }
        },
        save = { source, form, value ->
            projectEntries(source) { phone.saveProjectSecret(it, source.generation, source.project, form, value) }
        },
        delete = { source, name ->
            projectEntries(source) { phone.deleteProjectSecret(it, source.generation, source.project, name) }
        },
    )

    internal val botEditorActions = BotEditorActions(
        drawing = { source ->
            readBotEditor(source) { phone.readBotDrawing(it, source.generation, source.key.address) }
        },
        choices = { source ->
            readBotEditor(source) { phone.botChoices(it, source.generation) }
        },
        slack = { source ->
            readBotEditor(source) { phone.botSlack(it, source.generation, source.key.address) }
        },
        changeSlack = { source, action, appToken, botToken ->
            readBotEditor(source) {
                phone.changeBotSlack(it, source.generation, source.key.address, action, appToken, botToken)
            }
        },
        connectors = { source ->
            readBotEditor(source) { phone.botConnectors(it, source.generation, source.key.address) }
        },
        tidy = { source ->
            readBotEditor(source) { phone.botTidy(it, source.generation, source.key.address) }
        },
        mcpServers = { source ->
            readBotEditor(source) { phone.botMcpServers(it, source.generation, source.key.address) }
        },
        hasChat = { source ->
            readBotEditor(source) { phone.botHasHomeChat(it, source.generation, source.key.address) }
        },
        change = ::changeBot,
        switches = botSwitches.asStateFlow(),
        switch = ::switchBotChat,
        checkSwitch = ::checkBotSwitch,
        clearSwitch = ::clearBotSwitch,
        signIn = ConnectorSignInActions(
            keepClient = { source, connector, id, secret ->
                loginStep(source) { phone.setBotConnectorClient(it, source.generation, source.key.address, connector, id, secret) }
            },
            start = { source, connector ->
                readBotEditor(source) { phone.startBotConnectorLogin(it, source.generation, source.key.address, connector) }
            },
            finish = { source, connector, redirected ->
                loginStep(source) { phone.finishBotConnectorLogin(it, source.generation, source.key.address, connector, redirected) }
            },
            signOut = { source, connector ->
                loginStep(source) { phone.signOutBotConnector(it, source.generation, source.key.address, connector) }
            },
        ),
    )

    /**
     * One step of a connector sign-in. A confirmation that arrives after the connection was replaced is not
     * reported as success, and a send the connection dropped is a failure, not a success.
     */
    private suspend fun loginStep(source: BotEditorSource, send: (WorkWatch) -> ConnectorLoginOutcome): ConnectorLoginOutcome {
        val watch = botWatch(source) ?: return ConnectorLoginOutcome.Failed("The connection changed before sending.")
        val outcome = withContext(Dispatchers.IO) {
            runCatching { send(watch) }
                .getOrElse { ConnectorLoginOutcome.Failed(it.message ?: "The work machine did not confirm it.") }
        }
        return if (botWatch(source) === watch) outcome
        else ConnectorLoginOutcome.Failed("The connection changed. Reload the connectors to see whether it went through.")
    }

    private fun botWatch(source: BotEditorSource): WorkWatch? {
        val screen = state.value
        return watching?.takeIf {
            screen.machine == source.key.machine && screen.watchId == source.watchId &&
                screen.generation == source.generation && screen.standing == Standing.Live
        }
    }

    private suspend fun <T> readBotEditor(source: BotEditorSource, read: (WorkWatch) -> T): Result<T> {
        val watch = botWatch(source) ?: return Result.failure(IllegalStateException("The connection changed."))
        val result = withContext(Dispatchers.IO) { runCatching { read(watch) } }
        return if (botWatch(source) === watch) result else Result.failure(IllegalStateException("The connection changed."))
    }

    private suspend fun changeBot(source: BotEditorSource, action: BotAction): BotEditOutcome {
        val watch = botWatch(source) ?: return BotEditOutcome.Failed("The connection changed before sending.")
        return withContext(Dispatchers.IO) {
            runCatching { phone.changeBot(watch, source.generation, source.key.address, action) }
                .getOrElse { BotEditOutcome.Unknown(it.message ?: "The work machine did not confirm the change.") }
        }
    }

    private fun switchBotChat(source: BotEditorSource, force: Boolean) {
        val before = botSwitches.value[source.key]?.takeUnless { it.sending && it.requested != source } ?: BotSwitch()
        if (!before.maySend(force)) return
        val chat = state.value.sessions.firstOrNull { it.homeChat == source.key.address }
        if (force && (before.requested != source || before.chat != chat?.session || before.wait != chat?.wait)) {
            botSwitches.update {
                it + (source.key to BotSwitch(outcome = BotEditOutcome.Failed("The Home Chat changed. Check it and try again.")))
            }
            return
        }
        val pending = before.copy(sending = true, requested = source)
        botSwitches.update { it + (source.key to pending) }
        viewModelScope.launch {
            val outcome = try {
                changeBot(source, BotAction.NewChat(force))
            } catch (failure: Throwable) {
                botSwitches.update { if (it[source.key] === pending) it + (source.key to before) else it }
                throw failure
            }
            botSwitches.update {
                if (it[source.key] !== pending) it
                else it + (source.key to BotSwitch(outcome = outcome, requested = source, chat = chat?.session, wait = chat?.wait))
            }
            if (outcome is BotEditOutcome.Unknown && botWatch(source) != null) checkBotSwitch(source)
        }
    }

    private fun checkBotSwitch(source: BotEditorSource) {
        val held = botSwitches.value[source.key] ?: return
        if (held.outcome !is BotEditOutcome.Unknown || held.checking || botWatch(source) == null) return
        botSwitches.update { it + (source.key to held.copy(checking = true, checked = source)) }
        viewModelScope.launch {
            val exists = botEditorActions.hasChat(source).getOrNull()
            botSwitches.update {
                it + (source.key to held.copy(exists = exists, checked = source.takeIf { exists != null }))
            }
        }
    }

    private fun clearBotSwitch(key: BotEditorKey) {
        botSwitches.update {
            val held = it[key]
            if (held?.sending == true || held?.outcome is BotEditOutcome.Unknown) it else it - key
        }
    }

    /** Open a bot's Home Chat, with `prefill` as its draft when the draft has no words yet. */
    fun openBot(project: String, bot: String, prefill: String? = null) = openBot(project, bot, prefill, null) {}

    /** Open a bot's Home Chat for `request`, which is told once the chat is open and never when it is not. */
    internal fun openBotFor(project: String, bot: String, request: BotRequest?) {
        if (request == null) openBot(project, bot) else {
            openBot(project, bot, request.text, null, request.several, opened = request.opened)
        }
    }

    /** The last bot asked for, which the page that waits for its chat names. */
    private var botRequest = 0L

    /**
     * The page of the chat is opened at once, by [place], and waits for its session: leaving it drops the
     * request. For a pull request the sheet that asks stays until the chat is there.
     */
    private fun openBot(
        project: String,
        bot: String,
        prefill: String?,
        pull: PullRequest?,
        several: Boolean = false,
        place: (Screen, NavEntry.Session) -> Screen = { screen, pending -> screen.navigate(screen.nav.push(pending)) },
        opened: () -> Unit,
    ) {
        val watch = watching ?: return
        val before = state.value
        val generation = before.generation ?: return
        if (before.standing != Standing.Live || before.openingBot ||
            before.botProjects.none { it.id == project && it.bots.any { entry -> entry.id == bot } }
        ) return
        val request = ++botRequest
        move {
            val opening = it.copy(openingBot = true)
            if (pull == null) place(opening, NavEntry.Session(null, request = request)) else opening
        }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.openBot(watch, generation, project, bot) }
            }
            if (watching === watch) state.update { it.copy(openingBot = false) }
            val current = state.value
            val heard = watching === watch && current.generation == generation
            val wanted = if (pull == null) current.nav.waitsFor(request) else current.pullComments == pull
            if (!heard || !wanted) {
                navigate { it.resolved(request, null) }
                return@launch
            }
            if (result.isFailure) navigate { it.resolved(request, null) }
            result.fold(
                onSuccess = { session ->
                    move {
                        if (pull == null) it.navigate(it.nav.resolved(request, session))
                        else it.copy(pullComments = null).navigate(it.nav.push(NavEntry.Session(session)))
                    }
                    if (prefill != null && current.machine != null) {
                        val key = SessionKey(current.machine, session)
                        draftFields.update(key) { drafts ->
                            when {
                                several -> drafts.requested(key, prefill)
                                pull == null -> drafts.prefilled(key, prefill)
                                else -> drafts.append(key, prefill)
                            }
                        }
                    }
                    opened()
                },
                onFailure = { error ->
                    state.update { it.copy(problem = error.message ?: "Could not open the Home Chat") }
                },
            )
        }
    }

    private inner class Listener(private val watchId: Long) : WorkListener {
        private val kept = KeptView()

        override fun newPullFeedback(pulls: List<PullRequest>) = Unit

        // Posting also lets a watch returned by phone.watch be assigned before
        // reading the native view associated with its first work callback.
        private fun current(revision: ULong): WorkWatch? =
            watching?.takeIf { connection.foreground && state.value.watchId == watchId && displayRevision == revision }

        override fun updateAvailable(revision: ULong, offer: UpdateOffer?) {
            main.post {
                if (current(revision) != null) state.update { it.copy(updateOffer = offer) }
            }
        }

        override fun standing(revision: ULong, standing: Standing) {
            main.post {
                val watch = current(revision) ?: return@post
                val live = standing == Standing.Live
                if (live && (state.value.generation == null || watch.liveGeneration() != state.value.generation)) return@post
                if (!live) widgetReads.release(widgetOwner)
                if (live) viewModelScope.launch {
                    val current = withContext(machinesIo) { runCatching { phone.machines() }.getOrNull() }
                    if (current != null) state.update { it.copy(machines = current) }
                }
                state.update { it.withStanding(standing, it.heardAt()) }
                if (live) openWidgetBot()
            }
        }

        override fun work(view: NativeWorkView) {
            // Compared with what is shown here, on the core's thread, not on the one that draws.
            val told = kept.next(view)
            main.post {
                val generation = told.generation
                val workGeneration = told.workGeneration
                val sessions = told.sessions
                val detail = told.detail
                val configRevision = told.configRevision
                val watch = current(told.revision) ?: return@post
                if (watch.liveGeneration() != generation) return@post
                val now = System.currentTimeMillis()
                state.value.machine?.let { heard = it to now }
                state.value.machine?.let {
                    if (state.value.generation != generation || state.value.botProjects !== told.projects) {
                        work.botPictures.take(it, generation, told.projects, watch)
                    }
                    readForWidgets(watch, generation, widgetReads.take(work, it, sessions, widgetOwner, generation))
                }
                var autoRefreshMachine: String? = null
                state.update { screen ->
                    val selected = screen.session
                    val machine = screen.machine
                    val currentDetail = when {
                        detail != null && selected == detail.session -> detail
                        screen.generation == generation && sessions.any { it.session == selected } -> screen.detail
                        else -> null
                    }
                    val login = screen.loginAttempt
                    val attempts = if (login != null && login.progress.pending() && !login.uses(screen.machine, workGeneration)) {
                        screen.loginAttempts + (login.machine to login.copy(
                            progress = AgentLoginProgress.Expired, inFlight = false, problem = null,
                        ))
                    } else screen.loginAttempts
                    val updatedSettings = screen.machine?.let { machineKey ->
                        screen.machineSettings[machineKey]?.let { existing ->
                            val (nextState, shouldRefresh) = existing.noteHostConfigRevision(
                                configRevision, pendingEdits = machineSettingsActions.fields(machineKey).pending,
                            )
                            if (shouldRefresh) autoRefreshMachine = machineKey
                            if (nextState === existing) screen.machineSettings
                            else screen.machineSettings + (machineKey to nextState)
                        }
                    } ?: screen.machineSettings
                    screen.copy(
                        sessions = sessions, botProjects = told.projects, detail = currentDetail,
                        asOfMs = screen.asOfMs ?: now, generation = generation, loginAttempts = attempts,
                        board = told.board ?: screen.board,
                        reviewSupported = told.reviewSupported,
                        consoleSupported = told.consoleSupported,
                        terminalSupported = told.terminalConsoleSupported,
                        terminals = told.terminals.orEmpty(),
                        consoleInputSupported = told.consoleInputSupported,
                        queueSends = if (machine == null || screen.queueSends.isEmpty) screen.queueSends else screen.queueSends.prune(
                            sessions.mapTo(mutableSetOf()) { SessionKey(machine, it.session) },
                            detail?.takeIf { it.session == selected && it.queued.isEmpty() }?.let { SessionKey(machine, it.session) },
                            screen.workGeneration != workGeneration,
                        ),
                        pauses = if (screen.pauses.isEmpty) screen.pauses else screen.pauses.keepOnly(
                            sessions.filter { canInterruptSession(it.agentKey, it.state) }.map { it.session }.toSet(),
                        ),
                        machinePorts = told.machinePorts,
                        usage = told.usage,
                        heldStarts = told.heldStarts,
                        sessionAccount = told.sessionAccount,
                        systemResources = told.systemResources,
                        configRevision = configRevision,
                        machineSettings = updatedSettings,
                        choices = screen.choices.takeIf { screen.workGeneration == workGeneration }.orEmpty(),
                        workGeneration = workGeneration,
                        usageProfiles = screen.usageProfiles.takeIf { screen.workGeneration == workGeneration }
                            ?: UsageProfiles.Asking,
                        agentLoginProfiles = screen.agentLoginProfiles.takeIf { screen.workGeneration == workGeneration },
                    )
                }
                autoRefreshMachine?.let { refreshMachineSettings(it, replaceDraft = true) }
                openWidgetBot()
            }
        }
    }

    /** Whether the machine answered; what it said last stays when it did not. */
    suspend fun refreshAgentLoginProfiles(): Boolean {
        val watch = watching ?: return false
        val before = state.value
        val generation = before.generation ?: return false
        if (before.standing != Standing.Live) return false
        val profiles = withContext(Dispatchers.IO) {
            runCatching { phone.agentLoginProfiles(watch, generation) }
        }.getOrElse { return false }
        state.update {
            val justSignedIn = it.loginAttempt?.progress == AgentLoginProgress.Succeeded &&
                before.loginAttempt?.progress != AgentLoginProgress.Succeeded
            if (it.watchId == before.watchId && it.generation == generation && !justSignedIn) {
                it.copy(agentLoginProfiles = profiles)
            } else it
        }
        return true
    }

    fun startAgentLogin(profile: AgentLoginProfile) {
        val attempt = state.value.newAgentLoginAttempt(profile) ?: return
        sendAgentLogin(AgentLoginAction.Start(profile.id), attempt)
    }

    fun submitAgentLogin(code: String) = sendAgentLogin(AgentLoginAction.Submit(code))
    fun cancelAgentLogin() = sendAgentLogin(AgentLoginAction.Cancel)

    fun dismissAgentLoginResult() {
        state.update { screen ->
            val login = screen.loginAttempt ?: return@update screen
            if (login.progress.pending()) screen else screen.copy(loginAttempts = screen.loginAttempts - login.machine)
        }
    }

    private fun sendAgentLogin(action: AgentLoginAction, newAttempt: LoginAttempt? = null) {
        val watch = watching ?: return
        val screen = state.value
        val attempt = newAttempt ?: screen.loginAttempt ?: return
        val displayGeneration = screen.generation ?: return
        if (screen.standing != Standing.Live || !attempt.uses(screen.machine, screen.workGeneration) ||
            attempt.inFlight || !attempt.progress.pending()
        ) return
        val sending = attempt.copy(inFlight = true, problem = null)
        val current = state.updateAndGet {
            if (it.watchId != screen.watchId || it.standing != Standing.Live || it.generation != displayGeneration ||
                !sending.uses(it.machine, it.workGeneration) || it.loginAttempt != screen.loginAttempt
            ) it else it.copy(loginAttempts = it.loginAttempts + (sending.machine to sending))
        }
        if (current.loginAttempt == sending) {
            viewModelScope.launch { askAgentLogin(watch, displayGeneration, sending, action) }
        }
    }

    suspend fun refreshAgentLogin(): Boolean {
        val watch = watching ?: return false
        val screen = state.value
        val attempt = screen.loginAttempt ?: return false
        if (screen.standing != Standing.Live || !attempt.uses(screen.machine, screen.workGeneration) ||
            !attempt.progress.pending()
        ) return false
        val displayGeneration = screen.generation ?: return false
        if (!attempt.inFlight) askAgentLogin(watch, displayGeneration, attempt, AgentLoginAction.Read)
        return state.value.loginAttempt?.let { it.key == attempt.key && it.progress.pending() } == true
    }

    private suspend fun askAgentLogin(
        watch: WorkWatch,
        displayGeneration: String,
        before: LoginAttempt,
        action: AgentLoginAction,
    ) {
        val result = withContext(Dispatchers.IO) {
            runCatching { phone.agentLogin(watch, displayGeneration, before.key, action) }
        }
        val received = result.getOrNull()
        state.update { current ->
            val attempt = current.loginAttempt ?: return@update current
            if (current.generation != displayGeneration || !before.uses(current.machine, current.workGeneration) ||
                attempt != before
            ) {
                return@update current
            }
            val next = when (received) {
                null -> attempt.copy(inFlight = false)
                is AgentLoginProgress.Refused -> if (action is AgentLoginAction.Start) {
                    attempt.receive(before, AgentLoginProgress.Failed(received.why))
                } else attempt.copy(inFlight = false, problem = received.why)
                else -> attempt.receive(before, received)
            }
            val profiles = if (next.progress == AgentLoginProgress.Succeeded) {
                current.agentLoginProfiles?.map { if (it.id == next.profile) it.copy(loggedOut = false) else it }
            } else current.agentLoginProfiles
            current.copy(loginAttempts = current.loginAttempts + (next.machine to next), agentLoginProfiles = profiles)
        }
        if (received == AgentLoginProgress.Succeeded) refreshAgentLoginProfiles()
    }

    fun downloadUpdate() {
        val watch = watching ?: return
        val before = state.value
        val offer = before.updateOffer ?: return
        val revision = displayRevision
        if (!connection.foreground || before.updateTransfer != UpdateTransfer.Idle) return
        state.update { it.copy(updateTransfer = UpdateTransfer.Downloading) }
        viewModelScope.launch {
            var downloaded: File? = null
            try {
                val app = getApplication<Application>()
                withContext(Dispatchers.IO) {
                    val file = File.createTempFile("update-", ".apk", app.cacheDir)
                    downloaded = file
                    phone.downloadUpdate(watch, revision, offer, file.path)
                    verifyUpdate(app, file, offer.versionCode.toLong())
                }
                if (displayRevision != revision || state.value.watchId != before.watchId) return@launch
                readyUpdate = downloaded
                downloaded = null
                state.update { it.copy(updateTransfer = UpdateTransfer.Ready) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state.update {
                    if (displayRevision == revision && it.watchId == before.watchId) {
                        it.copy(updateTransfer = UpdateTransfer.Idle, problem = error.message ?: "Could not download the update")
                    } else it
                }
            } finally {
                downloaded?.delete()
            }
        }
    }

    fun installUpdate() {
        val apk = readyUpdate ?: return
        if (state.value.updateTransfer != UpdateTransfer.Ready) return
        state.update { it.copy(updateTransfer = UpdateTransfer.Installing) }
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { updateInstaller.commit(apk) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                if (!apk.isFile) discardUpdate()
                state.update {
                    it.copy(
                        updateTransfer = if (readyUpdate == null) UpdateTransfer.Idle else UpdateTransfer.Ready,
                        problem = error.message ?: "Could not start the installation",
                    )
                }
            }
        }
    }

    fun takeInstallConfirmation(): Intent? {
        val intent = confirmation.value
        confirmation.value = null
        return intent
    }

    fun installConfirmationFailed() {
        updateInstaller.abandon()
        state.update { it.copy(updateTransfer = UpdateTransfer.Ready, problem = "Could not open Android's installation confirmation") }
    }

    private fun installStatus(intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val action = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                if (action != null) confirmation.value = action else installConfirmationFailed()
            }
            PackageInstaller.STATUS_SUCCESS -> discardUpdate()
            PackageInstaller.STATUS_FAILURE_ABORTED -> state.update { it.copy(updateTransfer = UpdateTransfer.Ready) }
            else -> state.update {
                it.copy(
                    updateTransfer = UpdateTransfer.Ready,
                    problem = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "Android could not install the update",
                )
            }
        }
    }

    private fun discardUpdate() {
        readyUpdate?.delete()
        readyUpdate = null
        state.update { it.copy(updateTransfer = UpdateTransfer.Idle) }
    }

    internal fun recentPromptCommands(): List<String> = recentCommands.read()

    internal fun pickPrompt(source: PromptPickerSource, text: String, command: String?) {
        draftFields.update(source.session) { before ->
            val picked = state.value.pickedPrompt(source, text, command, before)
            if (before !== picked && command != null) recentCommands.used(command)
            picked
        }
    }

    private fun Screen.showsReview(source: ReviewSource): Boolean =
        reviewSupported && standing == Standing.Live && machine == source.session.machine &&
            generation == source.generation && session == source.session.session &&
            sessions.any { it.session == session && it.cwd == source.directory }

    private suspend fun <T> reviewRead(source: ReviewSource, read: (WorkWatch) -> T): Result<T> {
        val watch = watching
        if (watch == null || !state.value.showsReview(source)) {
            return Result.failure(IllegalStateException("Review connection changed"))
        }
        val result = withContext(Dispatchers.IO) { runCatching { read(watch) } }
        return if (watching === watch && state.value.showsReview(source)) result
        else Result.failure(IllegalStateException("Review connection changed"))
    }

    /** What was last read of merge readiness, kept for as long as the app runs. */
    internal val readiness = ReadinessHub(
        scope = viewModelScope,
        read = ::readReadiness,
        create = { path -> NativeReadiness(ReadinessModel(path)) },
    )

    private suspend fun readReadiness(generation: String, path: String): ReadinessOutcome {
        val watch = watching ?: return ReadinessOutcome.Failed("The work machine is disconnected")
        return withContext(Dispatchers.IO) { phone.readReadiness(watch, generation, path) }
    }

    internal val reviewActions = ReviewActions(
        count = { source -> reviewRead(source) { phone.reviewCount(it, source.generation, source.session.session) } },
        overview = { source -> reviewRead(source) { phone.reviewOverview(it, source.generation, source.session.session, source.uncommittedOnly) } },
        patch = { source, target, path ->
            reviewRead(source) { phone.reviewPatch(it, source.generation, source.session.session, target, path) }
        },
        resume = { source -> reviewRead(source) { phone.reviewResume(it, source.generation, source.session.session, source.uncommittedOnly) } },
        moveTo = { source, target, to ->
            reviewRead(source) { phone.reviewMoveTo(it, source.generation, source.session.session, target, to) }
        },
        since = { source -> reviewRead(source) { phone.reviewSince(it, source.generation, source.session.session, source.uncommittedOnly) } },
        confirm = { source, target, token ->
            reviewRead(source) { phone.reviewConfirm(it, source.generation, source.session.session, target, token) }
        },
        history = { source ->
            reviewRead(source) { phone.reviewCommentHistory(it, source.generation, source.session.session, source.uncommittedOnly) }
        },
        chooseRange = { session, uncommitted ->
            state.update {
                val chosen = if (uncommitted) it.reviewUncommitted + session else it.reviewUncommitted - session
                it.copy(reviewUncommitted = chosen)
            }
        },
        edit = { line, words -> state.update { it.copy(reviewDrafts = it.reviewDrafts.edited(line, words)) } },
        apply = ::applyReview,
    )

    private fun applyReview(
        source: ReviewSource,
        target: ReviewTarget,
        action: ReviewAction,
        draft: ReviewDraftLine?,
        done: (ReplyOutcome) -> Unit,
    ) {
        val watch = watching
        val before = state.value
        if (watch == null || !before.showsReview(source) || source.session in before.reviewBusy) return
        state.update { it.copy(reviewBusy = it.reviewBusy + source.session) }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    phone.changeReview(watch, source.generation, source.session.session, target, action)
                } catch (_: IllegalStateException) {
                    ReplyOutcome.NotSent("The review connection closed before sending")
                }
            }
            state.update {
                val drafts = if (outcome == ReplyOutcome.Sent && draft != null && action is ReviewAction.Add) {
                    it.reviewDrafts.saved(draft, action.text)
                } else it.reviewDrafts
                it.copy(reviewBusy = it.reviewBusy - source.session, reviewDrafts = drafts)
            }
            done(outcome)
        }
    }

    internal suspend fun promptHistory(source: PromptPickerSource): PromptHistory {
        val watch = watching ?: return PromptHistory.Offline
        val generation = source.generation ?: return PromptHistory.Offline
        if (state.value.promptPickerSource() != source) return PromptHistory.Offline
        val history = withContext(Dispatchers.IO) {
            runCatching { phone.promptHistory(watch, generation, source.session.session) }
        }
        val current = state.value
        if (watching !== watch || current.promptPickerSource() != source) return PromptHistory.Offline
        return history.fold(
            onSuccess = { PromptHistory.Ready(historyEntries(it, current.detail, source.session)) },
            onFailure = { PromptHistory.Failed(it.message ?: "Could not read history") },
        )
    }

    /** Keep the drafts as they are now; the words typed change no [Screen], so leaving the app asks for this. */
    internal fun keepDrafts() {
        draftWrites.trySend(keptDrafts(state.value, draftFields.words()))
    }

    /**
     * Every photo and video picked at once is taken in together, in the order picked; a video as the
     * contact sheet of its frames. One that cannot be read leaves the others.
     */
    internal fun importMedia(target: ImageTarget, sources: List<PickedMedia>, temporary: File? = null) {
        if (!state.value.canAttach(target)) {
            temporary?.delete()
            return
        }
        state.update { it.preparingImage(target, video = sources.firstOrNull() is PickedMedia.Recording) }
        val resolver = getApplication<Application>().contentResolver
        viewModelScope.launch {
            val images = mutableListOf<DraftImage>()
            var problem: String? = null
            val room = MaxPromptImages - (state.value.attachments(target)?.images?.size ?: 0)
            try {
                for (source in sources) {
                    try {
                        val video = when (source) {
                            is PickedMedia.Recording -> true
                            is PickedMedia.Photo -> false
                            is PickedMedia.Content -> withContext(Dispatchers.IO) { isVideo(resolver.getType(source.uri), null) }
                        }
                        // Nothing is prepared for a draft that has been discarded.
                        if (state.value.attachments(target)?.preparing != true) return@launch
                        if (video && images.size >= room) {
                            problem = problem ?: TooManyImages
                            continue
                        }
                        state.update { it.preparingImage(target, video) }
                        images += if (video) {
                            videoSheet(target) {
                                when (source) {
                                    is PickedMedia.Content -> setDataSource(getApplication<Application>(), source.uri)
                                    is PickedMedia.Recording -> setDataSource(source.file.absolutePath)
                                    is PickedMedia.Photo -> error("not a video")
                                }
                            }
                        } else {
                            withContext(Dispatchers.IO) {
                                val still = when (source) {
                                    is PickedMedia.Content -> ImageDecoder.createSource(resolver, source.uri)
                                    is PickedMedia.Photo -> ImageDecoder.createSource(source.file)
                                    is PickedMedia.Recording -> error("not a photo")
                                }
                                preparePromptImage(still, maxPromptImageBytes().toInt())
                            }
                        }
                    } catch (error: VideoUnreadable) {
                        problem = error.message
                    } catch (_: IOException) {
                        problem = if (sources.size == 1) "Could not prepare this image" else "Could not prepare every image"
                    } catch (_: SecurityException) {
                        problem = if (sources.size == 1) "Android could not read this image" else "Android could not read every image"
                    }
                }
                state.update { it.attached(target, images, problem) }
            } finally {
                temporary?.delete()
            }
        }
    }

    /** A video read off the main thread, given up between frames once its draft no longer waits for it. */
    private suspend fun videoSheet(target: ImageTarget, open: MediaMetadataRetriever.() -> Unit): DraftImage =
        withContext(Dispatchers.IO) {
            val check = {
                ensureActive()
                if (state.value.attachments(target)?.preparing != true) throw CancellationException()
            }
            videoContactSheet(maxPromptImageBytes().toInt(), check, open)
        }

    /**
     * What the system's document picker chose: an image goes the way a photo does, any other file is read
     * as it is unless it is more than the work machine takes, which is said at once and attaches nothing.
     */
    internal fun importDocument(target: ImageTarget, resolver: ContentResolver, uri: Uri) {
        if (!state.value.canChoose(target)) return
        state.update { it.preparingImage(target) }
        viewModelScope.launch {
            try {
                val picked = withContext(Dispatchers.IO) {
                    var name: String? = null
                    var size: Long? = null
                    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
                        ?.use { cursor ->
                            if (cursor.moveToFirst()) {
                                cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 }
                                    ?.let { name = cursor.getString(it) }
                                cursor.getColumnIndex(OpenableColumns.SIZE).takeIf { it >= 0 && !cursor.isNull(it) }
                                    ?.let { size = cursor.getLong(it) }
                            }
                        }
                    val mime = resolver.getType(uri)
                    if (isPromptImageMime(mime)) {
                        PickedDocument.Picture(
                            preparePromptImage(ImageDecoder.createSource(resolver, uri), maxPromptImageBytes().toInt()),
                        )
                    } else if (isVideo(mime, name)) {
                        // Reading a video takes a while, so a full draft is told before it.
                        if ((state.value.attachments(target)?.images?.size ?: 0) >= MaxPromptImages) {
                            throw VideoUnreadable(TooManyImages)
                        }
                        state.update { it.preparingImage(target, video = true) }
                        val context = getApplication<Application>()
                        PickedDocument.Picture(videoSheet(target) { setDataSource(context, uri) })
                    } else {
                        PickedDocument.Other(
                            readPickedFile(name, size, maxPromptFileBytes().toInt()) { resolver.openInputStream(uri) },
                        )
                    }
                }
                state.update {
                    when (picked) {
                        is PickedDocument.Picture -> it.attached(target, picked.image)
                        is PickedDocument.Other -> it.attachedFile(target, picked.file)
                    }
                }
            } catch (error: VideoUnreadable) {
                imageFailed(target, error.message ?: "Could not read frames from this video")
            } catch (error: PickedFileTooLarge) {
                imageFailed(target, error.message ?: "This file is too large to attach")
            } catch (_: IOException) {
                imageFailed(target, "Could not read this file")
            } catch (_: SecurityException) {
                imageFailed(target, "Android could not read this file")
            }
        }
    }

    internal fun imageFailed(target: ImageTarget, message: String) {
        state.update { it.imageFailed(target, message) }
    }

    internal fun replaceImage(target: ImageTarget, old: DraftImage, new: DraftImage) {
        state.update { it.replaceImage(target, old, new) }
    }

    fun removeAttachment(session: SessionKey, attachment: DraftAttachment) {
        state.update { it.copy(drafts = it.drafts.remove(session, attachment)) }
    }

    internal fun removeIssueAttachment(slot: IssueSlot, attachment: DraftAttachment) {
        val machine = state.value.machine ?: return
        state.update { it.copy(issueDrafts = it.issueDrafts.remove(slot.key(machine), attachment)) }
    }

    /** A picture a message carried, as the work machine keeps it: whole, or as the small copy a list draws. */
    private suspend fun picture(key: PictureKey): ByteArray? {
        val screen = state.value
        if (screen.machine != key.machine || screen.session != key.session) return null
        val watch = watching ?: return null
        val generation = screen.generation ?: return null
        return withContext(Dispatchers.IO) {
            runCatching { phone.picture(watch, generation, key.path, key.whole) }.getOrNull()
        }
    }

    internal fun holdQueued(key: SessionKey, item: ULong): (String) -> Unit {
        val screen = state.value
        val watch = watching
        val generation = screen.generation
        val agent = screen.sessions.firstOrNull { it.session == key.session }?.agentKey
        val pending = viewModelScope.async(Dispatchers.IO) {
            runCatching {
                check(watch != null && generation != null && agent != null &&
                    screen.machine == key.machine && screen.session == key.session &&
                    key !in screen.sideChatsStarting && !screen.queueSends[key].sending &&
                    item in screen.detail?.editableIds.orEmpty()) { "The message is no longer waiting" }
                phone.holdQueued(watch, generation, key.session, agent, item)
            }
        }
        return { text ->
            viewModelScope.launch {
                val result = withContext(Dispatchers.IO) {
                    pending.await().mapCatching { edit ->
                        try {
                            phone.finishQueued(edit, text)
                        } finally {
                            edit.close()
                        }
                    }
                }
                result.onFailure { error ->
                    if (text.isNotEmpty()) draftFields.update(key) { it.append(key, text) }
                    state.update { it.copy(problem = error.message ?: "Could not save the queued message") }
                }
            }
            Unit
        }
    }

    internal fun cancelQueued(key: SessionKey, item: ULong) {
        val screen = state.value
        val watch = watching ?: return
        val generation = screen.generation ?: return
        val agent = screen.sessions.firstOrNull { it.session == key.session }?.agentKey ?: return
        if (screen.machine != key.machine || screen.session != key.session || screen.standing != Standing.Live ||
            key in screen.sideChatsStarting || screen.queueSends[key].sending || item !in screen.detail?.editableIds.orEmpty()
        ) return
        state.update { it.copy(queueSends = it.queueSends.sending(key)) }
        viewModelScope.launch {
            val error = withContext(Dispatchers.IO) {
                runCatching { phone.cancelQueued(watch, generation, key.session, agent, item) }.exceptionOrNull()
            }
            state.update { it.copy(queueSends = it.queueSends.settled(key, null), problem = error?.message ?: it.problem) }
        }
    }

    /** Send what waits in the session's queue now, which makes the agent leave what it is doing. */
    fun sendQueuedNow(session: SessionKey) {
        val watch = watching ?: return
        val screen = state.value
        val generation = screen.generation ?: return
        val entry = screen.sessions.firstOrNull { it.session == session.session } ?: return
        val queued = screen.detail?.takeIf { it.session == session.session }?.queued.orEmpty()
        if (screen.machine != session.machine || screen.session != session.session ||
            session in screen.sideChatsStarting || !screen.queueSends.canSend(session, queued, screen.standing == Standing.Live)
        ) return
        state.update { it.copy(queueSends = it.queueSends.sending(session)) }
        viewModelScope.launch {
            val note = withContext(Dispatchers.IO) {
                try {
                    choiceNote(phone.sendQueuedNow(watch, generation, session.session, entry.agentKey))
                } catch (_: IllegalStateException) {
                    "Not sent. The connection closed before sending"
                }
            }
            state.update { current ->
                val wanted = current.machine == session.machine && current.workGeneration == screen.workGeneration &&
                    current.sessions.any { it.session == session.session } &&
                    current.detail?.takeIf { it.session == session.session }?.queued?.isEmpty() != true
                current.copy(queueSends = current.queueSends.settled(session, note.takeIf { wanted }))
            }
        }
    }

    /** Stop the turn the session works on with its agent's own key. Asked once at a time. */
    fun pauseSession(session: SessionKey) {
        val watch = watching ?: return
        val screen = state.value
        val generation = screen.generation ?: return
        val entry = screen.sessions.firstOrNull { it.session == session.session } ?: return
        if (screen.standing != Standing.Live || !screen.consoleSupported || screen.machine != session.machine ||
            !screen.pauses.canPause(session) || !canInterruptSession(entry.agentKey, entry.state)
        ) return
        state.update { it.copy(pauses = it.pauses.sending(session)) }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    phone.interruptSession(watch, generation, session.session)
                } catch (_: IllegalStateException) {
                    ConsoleSendOutcome.NotSent("The connection closed before sending")
                }
            }
            state.update { it.copy(pauses = it.pauses.settled(session, outcome)) }
        }
    }

    /** Ask the session's work machine, while it is the one connected, for dictated words corrected. */
    private suspend fun correctDictation(session: SessionKey, heard: String, before: String): VoiceInputOutcome {
        val watch = watching
        val screen = state.value
        val generation = screen.generation
        if (watch == null || generation == null || screen.standing != Standing.Live || screen.machine != session.machine) {
            return VoiceInputOutcome.Kept("The work machine is disconnected")
        }
        return withContext(Dispatchers.IO) {
            try {
                phone.refineVoiceInput(watch, generation, session.session, heard, before)
            } catch (_: IllegalStateException) {
                VoiceInputOutcome.Kept("The connection closed before the words were corrected")
            }
        }
    }

    private fun Screen.showsConsole(source: ConsoleSource): Boolean =
        standing == Standing.Live && machine == source.session.machine && generation == source.generation &&
            if (source.terminal) terminalSupported && terminals.any { it.id == source.session.session }
            else consoleSupported && sessions.any { it.session == source.session.session }

    /** Run one console ask only while the connection it was made for is still the live one. */
    private suspend fun <T> consoleCall(
        source: ConsoleSource,
        unavailable: (String) -> T,
        call: (WorkWatch) -> T,
    ): T {
        val watch = watching
        if (watch == null || !state.value.showsConsole(source)) return unavailable("The work machine is disconnected")
        val result = withContext(Dispatchers.IO) {
            try {
                call(watch)
            } catch (_: IllegalStateException) {
                unavailable("The connection closed before the console answered")
            }
        }
        return result
    }

    internal val consoleActions = ConsoleActions(
        keyAllowed = ::consoleKeyAllowed,
        textAllowed = ::consoleTextAllowed,
        sendText = { source, text, submit ->
            consoleCall(source, { ConsoleSendOutcome.NotSent(it) }) {
                if (source.terminal) phone.sendTerminalText(it, source.generation, source.session.session, text, submit)
                else phone.sendSessionText(it, source.generation, source.session.session, text, submit)
            }
        },
        read = { source ->
            consoleCall(source, { ConsoleReadOutcome.Failed(it) }) {
                if (source.terminal) phone.readTerminalScreen(it, source.generation, source.session.session)
                else phone.readSessionScreen(it, source.generation, source.session.session)
            }
        },
        send = { source, keys ->
            consoleCall(source, { ConsoleSendOutcome.NotSent(it) }) {
                if (source.terminal) phone.sendTerminalKeys(it, source.generation, source.session.session, keys)
                else phone.sendSessionKeys(it, source.generation, source.session.session, keys)
            }
        },
    )

    fun allowAnotherSend(session: SessionKey) {
        state.update { it.copy(drafts = it.drafts.allowAnotherSend(session)) }
    }

    private fun Draft.outgoing(target: PromptTarget, agentKey: String) = OutgoingPrompt(
        generation = target.generation,
        session = target.session.session,
        agent = agentKey,
        wait = target.wait,
        text = text,
        images = images.map { PromptImage(it.mime, it.bytes) },
        files = files.map { PromptFile(it.name, it.bytes) },
    )

    fun setAutoNudge(session: String, enabled: Boolean, onFailure: (String) -> Unit) {
        val watch = watching
        val generation = state.value.generation
        if (watch == null || generation == null) {
            onFailure("The work machine is disconnected")
            return
        }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.setSessionAutoNudge(watch, generation, session, enabled, 10u, 3u) }
            }
            result.onFailure { onFailure(it.message ?: "Could not change Auto-nudge") }
        }
    }

    fun cancelWake(id: String, onFailure: (String) -> Unit) {
        val watch = watching
        val generation = state.value.generation
        if (watch == null || generation == null) {
            onFailure("The work machine is disconnected")
            return
        }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.deleteSchedule(watch, generation, id) }
            }
            result.onFailure { onFailure(it.message ?: "Could not remove the schedule") }
        }
    }

    fun dismissReplyWait(session: String, onFailure: (String) -> Unit) {
        val watch = watching
        val generation = state.value.generation
        if (watch == null || generation == null) {
            onFailure("The work machine is disconnected")
            return
        }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.dismissReplyWait(watch, generation, session) }
            }
            result.onFailure { onFailure(it.message ?: "Could not dismiss the reply wait") }
        }
    }

    fun startSideChat(key: SessionKey, item: ULong?, completed: (Result<String>) -> Unit) {
        val watch = watching ?: return
        val screen = state.value
        if (!screen.canStartSideChat(key, item)) return
        val session = screen.sessions.firstOrNull { it.session == key.session } ?: return
        val target = session.target(key, screen.generation) ?: return
        val draft = if (item == null) {
            draftFields.forSend(target) ?: return
        } else null
        val prompt = (draft ?: Draft()).outgoing(target, session.agentKey)
        state.update { it.copy(sideChatsStarting = it.sideChatsStarting + key) }
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching { phone.startSideChat(watch, prompt, item) }
            }
            state.update { it.copy(sideChatsStarting = it.sideChatsStarting - key) }
            if (draft != null) draftFields.finishSideChat(target, draft, result.isSuccess)
            if (watching === watch && state.value.generation == target.generation && state.value.session == key.session) {
                completed(result)
            }
        }
    }

    fun send(target: PromptTarget) {
        val watch = watching ?: return
        val screen = state.value
        if (target.session in screen.sideChatsStarting || screen.standing != Standing.Live || screen.machine != target.session.machine ||
            screen.session != target.session.session
        ) return
        val session = screen.sessions.firstOrNull { it.session == target.session.session } ?: return
        if (session.target(target.session, screen.generation) != target) return
        val draft = draftFields.forSend(target) ?: return
        val prompt = draft.outgoing(target, session.agentKey)
        state.update { it.copy(drafts = it.drafts.sending(target)) }
        viewModelScope.launch {
            val delivery = withContext(Dispatchers.IO) {
                try {
                    when (val outcome = phone.sendPrompt(watch, prompt)) {
                        ReplyOutcome.Sent -> Delivery.Sent
                        is ReplyOutcome.NotSent -> Delivery.NotSent(outcome.why)
                        is ReplyOutcome.Refused -> Delivery.Refused(outcome.why)
                        is ReplyOutcome.Unknown -> Delivery.Unknown(outcome.why)
                        is ReplyOutcome.Held -> Delivery.Held(outcome.why)
                    }
                } catch (_: IllegalStateException) {
                    Delivery.NotSent("The connection closed before sending")
                }
            }
            draftFields.update(target.session) { it.settled(target, delivery) }
            if (delivery is Delivery.NotSent && connection.foreground && watching === watch &&
                state.value.generation == target.generation && state.value.session == session.session
            ) {
                restartWatch(resetRoute = false)
            }
        }
    }

    /**
     * Answer the questions `session` waits on, once, by what was chosen or written for each. A held start is
     * answered by its id wherever it is shown, with no session open.
     */
    fun choose(session: SessionKey, wait: ULong, choices: List<QuestionChoice>, typed: List<String>? = null) {
        val watch = watching ?: return
        val screen = state.value
        val generation = screen.generation ?: return
        val agent = if (isHeldStart(session.session)) {
            screen.heldStarts.firstOrNull { it.id == session.session && it.wait == wait }?.agentKey
        } else {
            screen.sessions.firstOrNull { it.session == session.session }
                ?.takeIf { screen.session == session.session && (it.prompt as? Prompt.Question)?.wait == wait }
                ?.agentKey
        }
        if (screen.standing != Standing.Live || screen.machine != session.machine || agent == null ||
            screen.choices[session].sendingFor(wait)
        ) return
        val pending = ChoiceStatus(wait, sending = true)
        state.update { it.copy(choices = it.choices + (session to pending)) }
        val outgoing = OutgoingChoice(generation, session.session, agent, wait, choices)
        viewModelScope.launch {
            val note = withContext(Dispatchers.IO) {
                try {
                    val outcome = if (typed == null) phone.sendChoice(watch, outgoing)
                    else phone.answerSecrets(watch, outgoing, typed)
                    choiceNote(outcome)
                } catch (_: IllegalStateException) {
                    "Not sent. The connection closed before sending"
                }
            }
            state.update {
                if (it.choices[session] !== pending) it
                else {
                    val result = ChoiceStatus(wait, sending = note == null, note = note, sent = note == null)
                    it.copy(choices = it.choices + (session to result))
                }
            }
        }
    }

    /** Answer the permission dialog `session` waits on, once, by [choice]; [request] is the one the work machine numbered. */
    fun answerPermission(session: SessionKey, wait: ULong, request: ULong, choice: PermissionChoice) {
        val watch = watching ?: return
        val screen = state.value
        val entry = screen.sessions.firstOrNull { it.session == session.session } ?: return
        val generation = screen.generation ?: return
        val asked = entry.prompt as? Prompt.Permission
        if (screen.standing != Standing.Live || screen.machine != session.machine ||
            screen.session != session.session || asked == null || asked.wait != wait ||
            asked.request.request != request || screen.choices[session].sendingFor(wait)
        ) return
        val pending = ChoiceStatus(wait, sending = true)
        state.update { it.copy(choices = it.choices + (session to pending)) }
        val outgoing = OutgoingPermission(generation, entry.session, entry.agentKey, wait, request, choice)
        viewModelScope.launch {
            val note = withContext(Dispatchers.IO) {
                try {
                    choiceNote(phone.sendPermission(watch, outgoing))
                } catch (_: IllegalStateException) {
                    "Not sent. The connection closed before sending"
                }
            }
            state.update {
                if (it.choices[session] !== pending) it
                else it.copy(choices = it.choices + (session to ChoiceStatus(wait, sending = note == null, note = note)))
            }
        }
    }

    /** Start, or go on with, what is written for `slot`: a new issue of its group, or the changes to its issue. */
    internal fun openIssueDraft(slot: IssueSlot) {
        val machine = state.value.machine ?: return
        val key = slot.key(machine)
        state.update {
            it.copy(
                issueDrafts = slot.issue?.let { issue -> it.issueDrafts.openedEdit(key, issue.id, issue.title, issue.body) }
                    ?: it.issueDrafts.opened(key, ::newIssueId),
            )
        }
    }

    internal fun editIssue(machine: String, slot: IssueSlot, title: String?, body: String?) {
        state.update { it.copy(issueDrafts = it.issueDrafts.edited(slot.key(machine), title, body)) }
    }

    /** Take `issue` off the lists, once, and tell `done` how it came out. */
    internal fun hideIssue(issue: IssueEntry, done: (IssueOutcome) -> Unit) {
        val watch = watching ?: return
        val screen = state.value
        val generation = screen.generation?.takeIf { screen.standing == Standing.Live } ?: return
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    phone.hideIssue(watch, generation, issue.id)
                } catch (_: IllegalStateException) {
                    IssueOutcome.NotSaved("The connection closed before it was sent")
                }
            }
            done(outcome)
        }
    }

    /** Move `issue` to the state chosen in its menu, once, and tell `done` how it came out. */
    internal fun moveIssue(issue: IssueEntry, to: IssueMove, done: (IssueOutcome) -> Unit) {
        val watch = watching ?: return
        val screen = state.value
        val generation = screen.generation?.takeIf { screen.standing == Standing.Live } ?: return
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    phone.moveIssue(watch, generation, issue.id, to)
                } catch (_: IllegalStateException) {
                    IssueOutcome.NotSaved("The connection closed before it was sent")
                }
            }
            done(outcome)
        }
    }

    /**
     * Replace the issues `issue` follows with the draft's, checked against the list the draft began from,
     * and tell `done` how it came out. Nothing is asked on a connection that is not live.
     */
    internal fun setPredecessors(issue: IssueEntry, draft: PredecessorDraft, done: (IssueOutcome) -> Unit) {
        val watch = watching
        val screen = state.value
        val generation = screen.generation?.takeIf { screen.standing == Standing.Live }
        if (watch == null || generation == null) {
            done(IssueOutcome.NotSaved("The connection was lost before it was sent"))
            return
        }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    phone.setPredecessors(watch, generation, issue.id, draft.current, draft.original)
                } catch (_: IllegalStateException) {
                    IssueOutcome.NotSaved("The connection closed before it was sent")
                }
            }
            done(outcome)
        }
    }

    /**
     * Ask `action` of each of `targets` in turn, on the connection it began on and each at most once,
     * and tell `done` how every one came out. `progress` counts the issues dealt with.
     */
    internal fun bulkIssues(
        action: BulkAction,
        targets: List<BulkTarget>,
        progress: (Int) -> Unit,
        done: (List<BulkReport>) -> Unit,
    ) {
        val watch = watching
        val screen = state.value
        val generation = screen.generation?.takeIf { screen.standing == Standing.Live }
        if (watch == null || generation == null) {
            done(targets.map { BulkReport(it, BulkResult.Skipped("the connection was lost")) })
            return
        }
        val machine = screen.machine
        val connected = {
            val now = state.value
            watching === watch && now.machine == machine && now.standing == Standing.Live && now.generation == generation
        }
        val live = { id: String ->
            state.value.board?.groups?.firstNotNullOfOrNull { group -> group.issues.firstOrNull { it.id == id } }
        }
        val send = { asked: BulkAction, issue: IssueEntry ->
            try {
                when (asked) {
                    BulkAction.Hide -> phone.hideIssue(watch, generation, issue.id)
                    is BulkAction.Priority -> phone.orderIssue(watch, generation, issue.id, asked.priority)
                    BulkAction.Done -> phone.moveIssue(watch, generation, issue.id, IssueMove.DONE)
                    BulkAction.Close -> phone.moveIssue(watch, generation, issue.id, IssueMove.CLOSE)
                }
            } catch (_: IllegalStateException) {
                IssueOutcome.NotSaved("The connection closed before it was sent")
            }
        }
        viewModelScope.launch {
            val reports = withContext(Dispatchers.IO) {
                runBulk(action, targets, live, IssueRules.native, connected, send) { count ->
                    main.post { progress(count) }
                }
            }
            done(reports)
        }
    }

    internal fun discardIssue(slot: IssueSlot) {
        val machine = state.value.machine ?: return
        state.update { it.copy(issueDrafts = it.issueDrafts.discarded(slot.key(machine))) }
    }

    /** Ask again with the same id, an issue that may already be saved, as one of its own with a new id. */
    internal fun saveIssueAsNew(slot: IssueSlot) {
        val machine = state.value.machine ?: return
        if (slot.issue != null) return
        state.update { it.copy(issueDrafts = it.issueDrafts.savedAsNew(slot.key(machine), ::newIssueId)) }
    }

    /** Save what is written for `slot`, once, whatever happens to the connection while asking. */
    internal fun saveIssue(slot: IssueSlot) {
        val watch = watching ?: return
        val screen = state.value
        val machine = screen.machine ?: return
        val generation = screen.generation ?: return
        val group = slot.group
        val key = slot.key(machine)
        val draft = screen.issueDrafts[key] ?: return
        if (screen.standing != Standing.Live ||
            !screen.issueDrafts.canSave(key, group.kind, maxTaskTitleChars().toInt())
        ) return
        val images = draft.attachments.images.map { PromptImage(it.mime, it.bytes) }
        val files = draft.attachments.files.map { PromptFile(it.name, it.bytes) }
        val save: () -> IssueOutcome = if (slot.issue != null) {
            { phone.editIssue(watch, generation, IssueChange(slot.issue.id, draft.title, draft.body, images, files)) }
        } else {
            val target = when (group.kind) {
                GroupKind.PROJECT -> IssueTarget.Project(group.project ?: return)
                GroupKind.DIRECTORY -> IssueTarget.Directory(group.directory ?: return)
            }
            { phone.createIssue(watch, generation, NewIssue(draft.id, target, draft.title, draft.body, images, files)) }
        }
        state.update { it.copy(issueDrafts = it.issueDrafts.sending(key)) }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                try {
                    save()
                } catch (_: IllegalStateException) {
                    IssueOutcome.NotSaved("The connection closed before saving")
                }
            }
            state.update { it.copy(issueDrafts = it.issueDrafts.settled(key, outcome)) }
        }
    }

    suspend fun discover(): Result<List<DiscoveredMachine>> = withContext(Dispatchers.IO) {
        try {
            Result.success(phone.discover(multicast))
        } catch (error: PhoneException) {
            Result.failure(error)
        }
    }

    fun pair(address: String, machineName: String?) {
        cancelPairing()
        state.update { it.copy(pairing = Pairing.Asking) }
        val listener = object : PairListener {
            override fun step(step: PairStep) {
                state.update {
                    val shown = it.pairing as? Pairing.Shown
                    it.copy(
                        pairing = when (step) {
                            is PairStep.NotAccepting -> Pairing.NotAccepting
                            is PairStep.Shown -> Pairing.Shown(step.code, mismatched = shown?.mismatched == true)
                            is PairStep.Mismatched -> Pairing.Shown(shown?.code ?: "", mismatched = true)
                        },
                    )
                }
            }

            override fun paired(machine: MachineEntry) {
                viewModelScope.launch {
                    val current = loadMachines()
                    val changed = state.value.machine != machine.key
                    state.update { it.showMachine(machine.key).copy(pairing = null, machines = current) }
                    restartWatch(machineChanged = changed)
                }
            }

            override fun failed(why: String) {
                state.update { it.copy(pairing = Pairing.Failed(pairingFailure(address, why))) }
            }
        }
        pairingTask = try {
            phone.pair(address, Build.MODEL ?: "Android", machineName, listener)
        } catch (error: PhoneException) {
            state.update { it.copy(pairing = Pairing.Failed(pairingFailure(address, error.message ?: ""))) }
            null
        }
    }

    fun cancelPairing() {
        pairingTask?.stop()
        pairingTask?.close()
        pairingTask = null
        state.update { it.copy(pairing = null) }
    }

    fun readdress(key: String, address: String) {
        val previous = state.value.machines.firstOrNull { it.key == key }?.address
        if (address.isBlank()) return
        change({ phone.readdress(key, address) }) {
            val current = state.value.machines.firstOrNull { it.key == key }?.address
            if (state.value.machine == key && previous != current) restartWatch()
        }
    }

    /** `edited` follows the change of machines.json, and so every change asked before it. */
    fun setTailcat(key: String, address: String, edited: () -> Unit = {}) {
        change({ if (address.isNotBlank()) phone.setTailcat(key, address) }, edited) {
            if (address.isNotBlank() && state.value.machine == key) restartWatch()
        }
    }

    fun rename(key: String, name: String) = change({ phone.rename(key, name) })

    fun forget(key: String, edited: () -> Unit = {}) {
        change({ phone.forget(key) }, edited) {
            if (state.value.machine == key && state.value.machines.none { it.key == key }) {
                state.update { it.showMachine(it.machines.firstOrNull()?.key) }
                restartWatch(machineChanged = true)
            }
            if (state.value.machines.none { it.key == key }) {
                draftFields.forget(key)
                work.botPictures.forget(key)
                state.update { it.copy(drafts = it.drafts.without(key), issueDrafts = it.issueDrafts.without(key)) }
            }
        }
    }

    /**
     * Change machines.json and show the machines it then holds; `then` follows only a change that was made,
     * `edited` any.
     */
    private fun change(change: () -> Unit, edited: () -> Unit = {}, then: () -> Unit = {}) {
        viewModelScope.launch {
            withContext(machinesIo) { runCatching { change(); phone.machines() } }.fold(
                onSuccess = { machines ->
                    state.update { it.copy(machines = machines, problem = null) }
                    then()
                },
                onFailure = { error ->
                    if (error !is PhoneException) throw error
                    state.update { it.copy(problem = error.message) }
                },
            )
            edited()
        }
    }

    fun dismissProblem() = state.update { it.copy(problem = null) }

    override fun onCleared() {
        cancelExpiry()
        connection.invalidate()
        networkCallback?.let(connectivity::unregisterNetworkCallback)
        networkCallback = null
        clearWatch()
        route.close()
        cancelPairing()
        updateInstaller.close()
        discardUpdate()
    }
}
