package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotChoices
import io.github.aikawa9376.tsumugi.core.BotConnectorState
import io.github.aikawa9376.tsumugi.core.CallbackReply
import io.github.aikawa9376.tsumugi.core.ConnectorGuide
import io.github.aikawa9376.tsumugi.core.ConnectorLoginOutcome
import io.github.aikawa9376.tsumugi.core.ConnectorLoginStart
import io.github.aikawa9376.tsumugi.core.RedirectCheck
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private fun connector(client: Boolean, signedIn: Boolean) =
    BotConnectorState(id = "slack", label = "Slack", enabled = true, client = client, signedIn = signedIn)

private fun choices(connectorLogin: Boolean) = BotChoices(
    editable = true,
    connectorLogin = connectorLogin,
    effortEditable = true,
    defaultProfile = "claude",
    profiles = emptyList(),
    roles = emptyList(),
)

private val started = ConnectorLoginStart(
    authorizeUrl = "https://auth.example/a?state=s1",
    redirectUri = "http://localhost:47293/callback",
    state = "s1",
)

private class Calls {
    val kept = mutableListOf<Pair<String, String>>()
    var starts = 0
    val finished = mutableListOf<String>()
    val opened = mutableListOf<String>()
    var signed = 0
    var keepOutcome: ConnectorLoginOutcome = ConnectorLoginOutcome.Done
    var startResult: Result<ConnectorLoginStart> = Result.success(started)
    var finishOutcome: ConnectorLoginOutcome = ConnectorLoginOutcome.Done
    var finishGate: CompletableDeferred<Unit>? = null
    var browserWorks = true
    var listener: RedirectListener? = null
    var heard: String? = null
    var check: (String) -> RedirectCheck = { RedirectCheck.Ready(it) }

    fun flow(scope: CoroutineScope, kept: Boolean, waitMillis: Long = 1_000) = ConnectorSignInFlow(
        kept = kept,
        steps = SignInSteps(
            keepClient = { id, secret -> this.kept += id to secret; keepOutcome },
            start = { starts += 1; startResult },
            finish = { finished += it; finishGate?.await(); finishOutcome },
        ),
        rules = SignInRules(
            guide = { id, label -> ConnectorGuide(label, null, "http://localhost:47293/callback", id) },
            check = { check(it) },
            reply = { _, _ -> CallbackReply("", null) },
        ),
        scope = scope,
        listen = { state -> heard = state; listener },
        openBrowser = { opened += it; browserWorks },
        onSigned = { signed += 1 },
        waitMillis = waitMillis,
    )
}

private class Caught(private val address: String?) : RedirectListener {
    var closed = false
    override suspend fun redirected(timeoutMillis: Long) = address
    override fun close() { closed = true }
}

class ConnectorSignInTest {
    @Test
    fun aHostThatDoesNotSpeakTheSignInKeepsTheOldWordsAndOffersNoButton() {
        val old = connectorRowUi(connector(client = true, signedIn = true), loginSupported = false)
        assertEquals(ConnectorRowUi("Signed in", emptyList()), old)
        assertEquals(ConnectorRowUi("Signed out", emptyList()), connectorRowUi(connector(false, false), false))
        assertTrue(connectorsNote(choices(false)).contains("too old to sign in from the phone"))
        assertEquals("Changes apply immediately.", connectorsNote(choices(true)))
        assertEquals("Changes apply immediately.", connectorsNote(null))
    }

    @Test
    fun aHostThatSpeaksItShowsThreeStatesAndTheButtonsOfEach() {
        assertEquals(
            ConnectorRowUi("Signed in", listOf(ConnectorAction.SignInAgain, ConnectorAction.SignOut)),
            connectorRowUi(connector(client = true, signedIn = true), true),
        )
        assertEquals(
            ConnectorRowUi("Not signed in", listOf(ConnectorAction.SignIn)),
            connectorRowUi(connector(client = true, signedIn = false), true),
        )
        assertEquals(
            ConnectorRowUi("No client", listOf(ConnectorAction.SignIn)),
            connectorRowUi(connector(client = false, signedIn = false), true),
        )
        assertEquals("Sign in…", connectorActionLabel(ConnectorAction.SignIn))
        assertEquals("Sign in again…", connectorActionLabel(ConnectorAction.SignInAgain))
        assertEquals("Sign out", connectorActionLabel(ConnectorAction.SignOut))
    }

    @Test
    fun theSecretLeavesTheStateWhenTheSignInStartsAndIsNeverPrinted() {
        val typed = SignInState(clientId = "id", clientSecret = "hush")
        assertFalse(typed.toString().contains("hush"))
        val starting = typed.starting()
        assertEquals("", starting.clientSecret)
        assertEquals("id", starting.clientId)
        assertEquals(SignInStage.Starting, starting.stage)
        assertTrue(typed.asksClient(kept = false))
        assertFalse(typed.asksClient(kept = true))
        assertTrue(typed.copy(replace = true).asksClient(kept = true))
    }

    @Test
    fun aFailureAfterAPasteWaitsForAnotherPasteAndOneAfterACaughtRedirectStartsOver() {
        val waiting = SignInState().waiting("https://auth.example/a", listening = true)
        assertEquals(
            SignInState(stage = SignInStage.Waiting, authorizeUrl = "https://auth.example/a", error = "bad"),
            waiting.finishing().finishFailed("bad", fromPaste = true),
        )
        val again = waiting.finishing().finishFailed("bad", fromPaste = false)
        assertEquals(SignInStage.Guide, again.stage)
        assertEquals("bad", again.error)
        assertNull(again.authorizeUrl)
    }

    @Test
    fun aNewClientIsKeptThenTheLoginBeginsAndTheBrowserOpensWithPasteAsTheFallback() = runBlocking {
        val calls = Calls()
        val flow = calls.flow(this, kept = false)
        flow.edit { it.copy(clientId = "id", clientSecret = "hush") }
        flow.start()!!.join()
        assertEquals(listOf("id" to "hush"), calls.kept)
        assertEquals(1, calls.starts)
        assertEquals(listOf(started.authorizeUrl), calls.opened)
        val ui = flow.state.value
        assertEquals(SignInStage.Waiting, ui.stage)
        assertFalse(ui.listening)
        assertEquals("", ui.clientSecret)
        assertNull(ui.error)
    }

    @Test
    fun aKeptClientIsUsedWithoutSendingAnyClientUnlessReplaced() = runBlocking {
        val calls = Calls()
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        assertTrue(calls.kept.isEmpty())
        assertEquals(1, calls.starts)

        val replacing = Calls()
        val second = replacing.flow(this, kept = true)
        second.edit { it.copy(replace = true, clientId = "new", clientSecret = "s") }
        second.start()!!.join()
        assertEquals(listOf("new" to "s"), replacing.kept)
    }

    @Test
    fun aClientTheHostRefusesStopsBeforeTheBrowserAndLeavesNoSecret() = runBlocking {
        val calls = Calls().apply { keepOutcome = ConnectorLoginOutcome.Failed("Enter both the Client ID and the Client Secret") }
        val flow = calls.flow(this, kept = false)
        flow.edit { it.copy(clientId = "id", clientSecret = "hush") }
        flow.start()!!.join()
        assertEquals(0, calls.starts)
        assertTrue(calls.opened.isEmpty())
        val ui = flow.state.value
        assertEquals(SignInStage.Guide, ui.stage)
        assertEquals("Enter both the Client ID and the Client Secret", ui.error)
        assertEquals("", ui.clientSecret)
    }

    @Test
    fun aLoginTheHostWillNotBeginIsShownInTheDialog() = runBlocking {
        val calls = Calls().apply { startResult = Result.failure(IllegalStateException("Keep a client first")) }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        assertEquals("Keep a client first", flow.state.value.error)
        assertEquals(SignInStage.Guide, flow.state.value.stage)
        assertTrue(calls.opened.isEmpty())
    }

    @Test
    fun aRedirectCaughtOnThePhoneFinishesTheLoginAndTheListenerIsClosed() = runBlocking {
        val caught = Caught("http://localhost:47293/callback?code=c&state=s1")
        val calls = Calls().apply { listener = caught }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        assertEquals("s1", calls.heard)
        assertEquals(listOf("http://localhost:47293/callback?code=c&state=s1"), calls.finished)
        assertEquals(1, calls.signed)
        assertTrue(caught.closed)
    }

    @Test
    fun aFinishThatFailsOrIsNotConfirmedIsNeverASignIn() = runBlocking {
        val calls = Calls().apply {
            listener = Caught("http://localhost:47293/callback?code=c&state=s1")
            finishOutcome = ConnectorLoginOutcome.Failed("The work machine did not confirm it")
        }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        assertEquals(0, calls.signed)
        assertEquals(SignInStage.Guide, flow.state.value.stage)
        assertEquals("The work machine did not confirm it", flow.state.value.error)
    }

    @Test
    fun noRedirectWithinTheWaitEndsTheSignInWithAWordAndClosesThePort() = runBlocking {
        val silent = Caught(null)
        val calls = Calls().apply { listener = silent }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        assertEquals(SignInStage.Guide, flow.state.value.stage)
        assertNotNull(flow.state.value.error)
        assertTrue(silent.closed)
        assertEquals(0, calls.signed)
    }

    @Test
    fun aBrowserThatCannotOpenLeavesTheAddressToCopyAndWaiting() = runBlocking {
        val calls = Calls().apply { browserWorks = false }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        val ui = flow.state.value
        assertEquals(SignInStage.Waiting, ui.stage)
        assertEquals(started.authorizeUrl, ui.authorizeUrl)
        assertNotNull(ui.error)
    }

    @Test
    fun aPastedAddressTheRulesRejectNeverReachesTheHostAndTheWaitGoesOn() = runBlocking {
        val calls = Calls().apply {
            check = { RedirectCheck.Invalid("The address has no sign-in code") }
        }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        flow.edit { it.copy(pasted = "http://localhost:47293/callback") }
        assertNull(flow.paste())
        assertTrue(calls.finished.isEmpty())
        val ui = flow.state.value
        assertEquals(SignInStage.Waiting, ui.stage)
        assertEquals("The address has no sign-in code", ui.error)
    }

    @Test
    fun aPastedAddressWithACodeFinishesAndOneThatFailsLeavesTheWaitForAnotherPaste() = runBlocking {
        val calls = Calls().apply { finishOutcome = ConnectorLoginOutcome.Failed("state mismatch") }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        flow.edit { it.copy(pasted = "  http://localhost:47293/callback?code=c  ") }
        flow.paste()!!.join()
        assertEquals(listOf("  http://localhost:47293/callback?code=c  "), calls.finished)
        var ui = flow.state.value
        assertEquals(SignInStage.Waiting, ui.stage)
        assertEquals("state mismatch", ui.error)
        assertEquals("", ui.pasted)
        assertEquals(0, calls.signed)

        calls.finishOutcome = ConnectorLoginOutcome.Done
        flow.edit { it.copy(pasted = "http://localhost:47293/callback?code=d") }
        flow.paste()!!.join()
        assertEquals(1, calls.signed)
    }

    @Test
    fun cancellingAPasteKeepsItsLateFailureOutOfTheNextLogin() = runBlocking {
        val gate = CompletableDeferred<Unit>()
        val calls = Calls().apply {
            finishGate = gate
            finishOutcome = ConnectorLoginOutcome.Failed("old failure")
        }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        flow.edit { it.copy(pasted = "http://localhost:47293/callback?code=c") }
        val paste = flow.paste()!!
        yield()
        assertEquals(SignInStage.Finishing, flow.state.value.stage)
        flow.cancel()
        flow.start()!!.join()
        gate.complete(Unit)
        paste.join()
        assertNull(flow.state.value.error)
        assertTrue(paste.isCancelled)
    }

    @Test
    fun aPastedAddressTheServiceRefusedOnEndsTheAttemptWithItsWords() = runBlocking {
        val calls = Calls().apply { check = { RedirectCheck.Refused("The service refused it: access_denied") } }
        val flow = calls.flow(this, kept = true)
        flow.start()!!.join()
        flow.edit { it.copy(pasted = "http://localhost:47293/callback?error=access_denied") }
        flow.paste()
        assertTrue(calls.finished.isEmpty())
        assertEquals(SignInStage.Guide, flow.state.value.stage)
        assertEquals("The service refused it: access_denied", flow.state.value.error)
    }

    @Test
    fun aPasteBeforeTheBrowserWasSentIsIgnored() = runBlocking {
        val calls = Calls()
        val flow = calls.flow(this, kept = true)
        flow.edit { it.copy(pasted = "http://localhost:47293/callback?code=c") }
        assertNull(flow.paste())
        assertTrue(calls.finished.isEmpty())
    }

    @Test
    fun startingTwiceBeginsOneLoginAndCancellingForgetsWhatWasTyped() = runBlocking {
        val calls = Calls()
        val flow = calls.flow(this, kept = false)
        flow.edit { it.copy(clientId = "id", clientSecret = "hush") }
        val first = flow.start()
        assertNull(flow.start())
        first!!.join()
        assertEquals(1, calls.starts)
        flow.cancel()
        assertEquals(SignInState(), flow.state.value)

        val typing = calls.flow(this, kept = false)
        typing.edit { it.copy(clientSecret = "hush") }
        typing.cancel()
        assertEquals("", typing.state.value.clientSecret)
    }

    @Test
    fun theLoopbackListenerAnswersTheBrowserAndReturnsTheRedirectOfItsLogin() = runBlocking {
        val listener = LoopbackListener.bind(port = 0) { head ->
            if (head.startsWith("GET /callback")) {
                CallbackReply("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok", "http://localhost:47293/callback")
            } else CallbackReply("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", null)
        }!!
        val port = listener.port
        val waiting = async(Dispatchers.Default) { listener.redirected(5_000) }
        val seen = withContext(Dispatchers.IO) {
            fun get(path: String) = Socket("127.0.0.1", port).use { socket ->
                socket.getOutputStream().write("GET $path HTTP/1.1\r\nHost: localhost\r\n\r\n".toByteArray())
                socket.getInputStream().readBytes().toString(Charsets.UTF_8)
            }
            get("/other") to get("/callback?code=c&state=s1")
        }
        assertTrue(seen.first.startsWith("HTTP/1.1 404"))
        assertTrue(seen.second.endsWith("ok"))
        assertEquals("http://localhost:47293/callback", waiting.await())
        // The port is free again once the wait ended.
        assertNotNull(LoopbackListener.bind(port = port) { CallbackReply("", null) })
    }

    @Test
    fun cancellingReleasesTheLoopbackPortBeforeTheListenerReturns() = runBlocking {
        val serving = CountDownLatch(1)
        val release = CountDownLatch(1)
        val listener = LoopbackListener.bind(port = 0) {
            serving.countDown()
            release.await(10, TimeUnit.SECONDS)
            CallbackReply("", null)
        }!!
        val port = listener.port
        val waiting = async(Dispatchers.Default) { listener.redirected(5_000) }
        try {
            Socket("127.0.0.1", port).use { client ->
                client.getOutputStream().write("GET / HTTP/1.1\r\n\r\n".toByteArray())
                assertTrue(serving.await(5, TimeUnit.SECONDS))
                waiting.cancel()
                LoopbackListener.bind(port) { CallbackReply("", null) }.use { assertNotNull(it) }
            }
        } finally {
            release.countDown()
            waiting.cancel()
            listener.close()
        }
    }

    @Test
    fun theLoopbackListenerGivesUpAtTheDeadlineAndAPortInUseGivesNoListener() = runBlocking {
        val first = LoopbackListener.bind(port = 0) { CallbackReply("", null) }!!
        assertNull(LoopbackListener.bind(port = first.port) { CallbackReply("", null) })
        assertNull(first.redirected(300))
        assertFalse(CompletableDeferred<Unit>().isCompleted)
    }
}
