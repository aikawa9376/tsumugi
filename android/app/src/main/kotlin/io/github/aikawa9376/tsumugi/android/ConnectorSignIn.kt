package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotConnectorState
import io.github.aikawa9376.tsumugi.core.CallbackReply
import io.github.aikawa9376.tsumugi.core.ConnectorGuide
import io.github.aikawa9376.tsumugi.core.ConnectorLoginOutcome
import io.github.aikawa9376.tsumugi.core.ConnectorLoginStart
import io.github.aikawa9376.tsumugi.core.RedirectCheck
import io.github.aikawa9376.tsumugi.core.checkRedirectedAddress
import io.github.aikawa9376.tsumugi.core.connectorCallbackReply
import io.github.aikawa9376.tsumugi.core.connectorGuide
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.SocketTimeoutException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/** What a bot's connector row offers, as the work host's protocol allows. */
internal enum class ConnectorAction { SignIn, SignInAgain, SignOut }

internal data class ConnectorRowUi(val detail: String, val actions: List<ConnectorAction>)

/**
 * A connector row's words and buttons. A work host that does not speak the sign-in (`loginSupported`
 * false) keeps the two-state words and offers no button.
 */
internal fun connectorRowUi(connector: BotConnectorState, loginSupported: Boolean): ConnectorRowUi = when {
    !loginSupported -> ConnectorRowUi(if (connector.signedIn) "Signed in" else "Signed out", emptyList())
    connector.signedIn -> ConnectorRowUi("Signed in", listOf(ConnectorAction.SignInAgain, ConnectorAction.SignOut))
    connector.client -> ConnectorRowUi("Not signed in", listOf(ConnectorAction.SignIn))
    else -> ConnectorRowUi("No client", listOf(ConnectorAction.SignIn))
}

internal fun connectorActionLabel(action: ConnectorAction): String = when (action) {
    ConnectorAction.SignIn -> "Sign in…"
    ConnectorAction.SignInAgain -> "Sign in again…"
    ConnectorAction.SignOut -> "Sign out"
}

/** The line above the connectors; none is said of the sign-in until the work host's choices are read. */
internal fun connectorsNote(choices: io.github.aikawa9376.tsumugi.core.BotChoices?): String = when {
    choices == null -> "Changes apply immediately."
    choices.connectorLogin -> "Changes apply immediately."
    else -> "Changes apply immediately. The work host is too old to sign in from the phone; sign in on the work machine."
}

/** The rules the work host's Rust code owns, as functions so a test can stand in for them. */
internal class SignInRules(
    val guide: (id: String, label: String) -> ConnectorGuide = ::connectorGuide,
    val check: (String) -> RedirectCheck = ::checkRedirectedAddress,
    val reply: (head: String, state: String) -> CallbackReply = ::connectorCallbackReply,
)

/** The steps of a sign-in that go to the work host, bound to one bot's connector. */
internal class SignInSteps(
    val keepClient: suspend (id: String, secret: String) -> ConnectorLoginOutcome,
    val start: suspend () -> Result<ConnectorLoginStart>,
    val finish: suspend (redirected: String) -> ConnectorLoginOutcome,
)

/** The sign-in asks of the bot editor, before they are bound to a connector. */
internal class ConnectorSignInActions(
    val keepClient: suspend (BotEditorSource, connector: String, id: String, secret: String) -> ConnectorLoginOutcome,
    val start: suspend (BotEditorSource, connector: String) -> Result<ConnectorLoginStart>,
    val finish: suspend (BotEditorSource, connector: String, redirected: String) -> ConnectorLoginOutcome,
    val signOut: suspend (BotEditorSource, connector: String) -> ConnectorLoginOutcome,
) {
    fun steps(source: BotEditorSource, connector: String) = SignInSteps(
        keepClient = { id, secret -> keepClient(source, connector, id, secret) },
        start = { start(source, connector) },
        finish = { finish(source, connector, it) },
    )
}

internal enum class SignInStage { Guide, Starting, Waiting, Finishing }

internal data class SignInState(
    val stage: SignInStage = SignInStage.Guide,
    val replace: Boolean = false,
    val clientId: String = "",
    val clientSecret: String = "",
    val pasted: String = "",
    val authorizeUrl: String? = null,
    val listening: Boolean = false,
    val error: String? = null,
    val externalRevision: Long = 0L,
) {
    /** Whether the user types a client: always when none is kept, else when replacing the one kept. */
    fun asksClient(kept: Boolean) = !kept || replace

    /** The browser is about to be sent: the secret is out of the state from here on. */
    fun starting() = copy(stage = SignInStage.Starting, clientSecret = "", error = null, externalRevision = externalRevision + 1)

    fun waiting(url: String, listening: Boolean, error: String? = null) =
        copy(stage = SignInStage.Waiting, authorizeUrl = url, listening = listening, error = error)

    fun startFailed(why: String) = copy(stage = SignInStage.Guide, authorizeUrl = null, listening = false, error = why)

    fun finishing() = copy(stage = SignInStage.Finishing, error = null)

    /**
     * Where the dialog goes back to when finishing failed: for a pasted address, to the wait, which the paste
     * ended the listening of; for a caught redirect, to the start.
     */
    fun finishFailed(why: String, fromPaste: Boolean) =
        if (fromPaste && authorizeUrl != null) copy(stage = SignInStage.Waiting, listening = false, error = why)
        else startFailed(why)

    override fun toString() = "SignInState(stage=$stage)"
}

/** The one redirect a short-lived loopback listener waits for. */
internal interface RedirectListener : AutoCloseable {
    /** The address redirected to, or none within `timeoutMillis` or once cancelled. The port is freed on return. */
    suspend fun redirected(timeoutMillis: Long): String?
}

/**
 * One sign-in of a connector, from the guide to the finished login. The listener and the paste field both end
 * it; whichever comes first finishes, and the other is dropped.
 */
internal class ConnectorSignInFlow(
    private val kept: Boolean,
    private val steps: SignInSteps,
    private val rules: SignInRules,
    private val scope: CoroutineScope,
    private val listen: (state: String?) -> RedirectListener?,
    private val openBrowser: (String) -> Boolean,
    private val onSigned: () -> Unit,
    private val waitMillis: Long = REDIRECT_WAIT_MILLIS,
) {
    private val shown = MutableStateFlow(SignInState())
    val state: StateFlow<SignInState> = shown.asStateFlow()
    private var running: Job? = null

    fun edit(change: (SignInState) -> SignInState) = shown.update(change)

    /** Send the client typed, if any, begin the login, open the browser and wait for the redirect. */
    fun start(): Job? {
        val before = shown.value
        if (before.stage != SignInStage.Guide || running?.isActive == true) return null
        val keep = before.asksClient(kept)
        if (!shown.compareAndSet(before, before.starting())) return null
        return scope.launch {
            if (keep) {
                val outcome = steps.keepClient(before.clientId, before.clientSecret)
                if (outcome is ConnectorLoginOutcome.Failed) return@launch fail(outcome.why)
            }
            val begun = steps.start().getOrElse { return@launch fail(it.message ?: "The work machine did not start the sign-in.") }
            val listener = listen(begun.state)
            val opened = openBrowser(begun.authorizeUrl)
            shown.update {
                it.waiting(
                    begun.authorizeUrl,
                    listening = listener != null,
                    error = if (opened) null else "Could not open the browser. Copy the address below and open it yourself.",
                )
            }
            val redirected = listener.use { it?.redirected(waitMillis) }
            if (redirected != null) finish(redirected, fromPaste = false)
            else if (listener != null && isActive) {
                shown.update { it.startFailed("No redirect came within five minutes. Sign in again to retry.") }
            }
        }.also { running = it }
    }

    /** Finish with the address pasted, once the rules take it. */
    fun paste(): Job? {
        val before = shown.value
        if (before.stage != SignInStage.Waiting) return null
        return when (val checked = rules.check(before.pasted)) {
            is RedirectCheck.Invalid -> { shown.update { it.copy(error = checked.why) }; null }
            is RedirectCheck.Refused -> {
                running?.cancel()
                shown.update { it.startFailed(checked.why).copy(pasted = "", externalRevision = it.externalRevision + 1) }
                null
            }
            is RedirectCheck.Ready -> {
                running?.cancel()
                scope.launch { finish(checked.url, fromPaste = true) }.also { running = it }
            }
        }
    }

    private suspend fun finish(redirected: String, fromPaste: Boolean) {
        val before = shown.value
        if (before.stage != SignInStage.Waiting ||
            !shown.compareAndSet(before, before.finishing().copy(pasted = "", externalRevision = before.externalRevision + 1))
        ) return
        when (val outcome = steps.finish(redirected)) {
            ConnectorLoginOutcome.Done -> onSigned()
            is ConnectorLoginOutcome.Failed -> shown.update { it.finishFailed(outcome.why, fromPaste) }
        }
    }

    private fun fail(why: String) = shown.update { it.startFailed(why) }

    /** Stop listening and forget what was typed, the secret above all. */
    fun cancel() {
        running?.cancel()
        shown.value = SignInState()
    }

    companion object {
        const val REDIRECT_WAIT_MILLIS = 300_000L
    }
}

/**
 * A listener on 127.0.0.1 for the redirect of one login, best effort: where the port is taken, [bind] gives
 * none and the address is pasted. It answers each request with the page the rules give and returns on the
 * first redirect of the login. The port is closed when the wait ends, however it ends.
 */
internal class LoopbackListener private constructor(
    private val socket: ServerSocket,
    private val reply: (head: String) -> CallbackReply,
) : RedirectListener {
    val port: Int get() = socket.localPort

    override fun close() {
        runCatching { socket.close() }
    }

    override suspend fun redirected(timeoutMillis: Long): String? = coroutineScope {
        suspendCancellableCoroutine { waiting ->
            // Cancelling the IO job alone cannot wake a blocking accept.
            waiting.invokeOnCancellation { close() }
            launch(Dispatchers.IO) {
                waiting.resume(socket.use { awaitRedirect(timeoutMillis) })
            }
        }
    }

    private fun awaitRedirect(timeoutMillis: Long): String? {
        val deadline = System.nanoTime() + timeoutMillis * 1_000_000
        try {
            while (!socket.isClosed) {
                val left = (deadline - System.nanoTime()) / 1_000_000
                if (left <= 0) return null
                socket.soTimeout = left.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
                val found = try {
                    socket.accept().use(::serve)
                } catch (_: SocketTimeoutException) {
                    null
                }
                if (found != null) return found
            }
        } catch (_: IOException) {
            return null
        }
        return null
    }

    private fun serve(client: java.net.Socket): String? {
        client.soTimeout = READ_MILLIS
        val head = StringBuilder()
        try {
            val input = client.getInputStream()
            val buffer = ByteArray(1024)
            while (!head.contains("\r\n\r\n") && head.length < MAX_HEAD) {
                val n = input.read(buffer)
                if (n < 0) break
                head.append(String(buffer, 0, n, Charsets.ISO_8859_1))
            }
        } catch (_: IOException) {
            return null
        }
        val answer = reply(head.toString())
        runCatching {
            client.getOutputStream().write(answer.response.toByteArray(Charsets.UTF_8))
            client.getOutputStream().flush()
        }
        return answer.redirected
    }

    companion object {
        const val PORT = 47293
        private const val READ_MILLIS = 2_000
        private const val MAX_HEAD = 16 * 1024

        fun bind(port: Int = PORT, reply: (head: String) -> CallbackReply): LoopbackListener? = try {
            LoopbackListener(ServerSocket(port, 4, InetAddress.getByName("127.0.0.1")), reply)
        } catch (_: IOException) {
            null
        }
    }
}
