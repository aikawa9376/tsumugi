package io.github.aikawa9376.tsumugi.android

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.ConsoleScreen
import io.github.aikawa9376.tsumugi.core.ConsoleSendOutcome
import io.github.aikawa9376.tsumugi.core.SessionEntry
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch

private enum class ConsoleRefresh { Open, Manual, Input }

/** A terminal's own colours, which the console keeps whatever the app's theme is. */
private const val CONSOLE_FOREGROUND = 0xD8D8DCu
private const val CONSOLE_BACKGROUND = 0x1B1B1Fu

private fun rgb(value: UInt): Color = Color(0xFF000000L or value.toLong())

internal fun consoleText(screen: ConsoleScreen): AnnotatedString = buildAnnotatedString {
    screen.lines.forEachIndexed { index, line ->
        if (index > 0) append('\n')
        for (span in line.spans) {
            val colors = spanColors(span, CONSOLE_FOREGROUND, CONSOLE_BACKGROUND)
            val foreground = rgb(colors.foreground).let { if (span.dim) it.copy(alpha = 0.6f) else it }
            val style = SpanStyle(
                color = foreground,
                background = colors.background?.let(::rgb) ?: Color.Unspecified,
                fontWeight = if (span.bold) FontWeight.Bold else null,
                fontStyle = if (span.italic) FontStyle.Italic else null,
                textDecoration = if (span.underline) TextDecoration.Underline else null,
            )
            withStyle(style) { append(span.text) }
        }
    }
}

/** The row in a session's sheet that opens its console; says why when it cannot be opened. */
@Composable
internal fun ConsoleEntryRow(onOpen: () -> Unit) {
    val console = LocalSessionConsole.current ?: return
    val unavailable = consoleUnavailable(console.live, console.supported)
    Surface(
        onClick = onOpen,
        enabled = unavailable == null,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            WorkspaceIcon(R.drawable.ic_terminal_2, Modifier.size(20.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Console", style = MaterialTheme.typography.titleSmall)
                Text(
                    unavailable ?: "The screen of the work machine's terminal",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            WorkspaceIcon(R.drawable.ic_chevron_right, Modifier.size(18.dp))
        }
    }
}

/**
 * The terminal screen of a session, in the size the work machine draws it, and the few keys that
 * get a stuck session going again. It reads only while it is shown, the app is in the
 * foreground and the connection is live; leaving it, or the app, stops the reading at once.
 */
@Composable
internal fun ConsoleDialog(session: SessionEntry, onClose: () -> Unit) {
    val console = LocalSessionConsole.current
    val source = console?.source(session.session)
    val available = console != null && console.available && source != null
    val actions = console?.actions
    var view by remember(source?.session) { mutableStateOf(ConsoleView()) }
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("console", Context.MODE_PRIVATE) }
    var fontSize by remember(preferences) {
        mutableIntStateOf(consoleFontSize(preferences.getInt("fontSize", 11)))
    }
    fun resize(delta: Int) {
        fontSize = consoleFontSize(fontSize + delta)
        preferences.edit().putInt("fontSize", fontSize).apply()
    }
    val output = remember(view.screen?.lines) { view.screen?.let(::consoleText) }
    val refresh = remember(source) {
        MutableSharedFlow<ConsoleRefresh>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    }
    if (available && source != null && actions != null) {
        ForegroundPolling(source, actions) {
            refresh.onStart { emit(ConsoleRefresh.Open) }.collectLatest { reason ->
                val backoff = consoleBackoff(reason != ConsoleRefresh.Open, reason == ConsoleRefresh.Manual)
                if (reason == ConsoleRefresh.Input) delay(CONSOLE_KEY_SETTLE_MS)
                while (true) {
                    view = view.reading()
                    val outcome = try {
                        actions.read(source)
                    } finally {
                        view = view.copy(reading = false)
                    }
                    val changed = view.linesChanged(outcome)
                    view = view.read(outcome)
                    delay(backoff.next(changed))
                }
            }
        }
    }
    val scope = rememberCoroutineScope()
    var confirming by remember(source) { mutableStateOf<RescueKey?>(null) }
    var draft by remember(source) { mutableStateOf("") }
    fun send(key: RescueKey? = null, submit: Boolean = true) {
        if (source == null || console == null || !view.canSend(available)) return
        val text = draft
        if (key == null && !console.allows(text)) return
        if (key != null && !console.allows(key)) return
        view = view.sending()
        scope.launch {
            val outcome = if (key != null) console.actions.send(source, listOf(key.key))
            else console.actions.sendText(source, text, submit)
            view = view.sent(outcome)
            if (outcome == ConsoleSendOutcome.Sent || outcome is ConsoleSendOutcome.Unconfirmed) {
                if (key == null && draft == text) draft = ""
                refresh.tryEmit(ConsoleRefresh.Input)
            }
        }
    }

    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
            Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onClose) { WorkspaceIcon(R.drawable.ic_x, description = "Close the console") }
                    Column(Modifier.weight(1f)) {
                        Text("Console", style = MaterialTheme.typography.titleMedium, maxLines = 1)
                        Text(
                            session.name,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                        )
                    }
                    IconButton(onClick = { resize(-1) }, enabled = fontSize > consoleFontSize(fontSize - 1)) {
                        Text("A−")
                    }
                    IconButton(onClick = { resize(1) }, enabled = fontSize < consoleFontSize(fontSize + 1)) {
                        Text("A+")
                    }
                    TextButton(
                        onClick = { output?.let { copyToClipboard(context, it.text, "Console") } },
                        enabled = output != null,
                        contentPadding = PaddingValues(horizontal = 4.dp),
                    ) { Text("Copy all", maxLines = 1) }
                    if (view.reading) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                    IconButton(
                        onClick = { refresh.tryEmit(ConsoleRefresh.Manual) },
                        enabled = available && !view.reading,
                    ) { WorkspaceIcon(R.drawable.ic_refresh, description = "Refresh the console") }
                }
                HorizontalDivider()
                val status = view.status(consoleUnavailable(console?.live == true, console?.supported == true))
                val captured = view.screen?.capturedAtMs
                if (status != null) {
                    Text(
                        status,
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                } else if (captured != null) {
                    Text(
                        "Read at ${DateUtils.formatDateTime(LocalContext.current, captured.toLong(), DateUtils.FORMAT_SHOW_TIME)}",
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                ConsoleScreenView(output, fontSize, view.stale(available), Modifier.weight(1f).fillMaxWidth())
                view.keyNote?.let {
                    Text(
                        it,
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                HorizontalDivider()
                val enabled = view.canSend(available)
                RescueKeys(console, enabled) { key ->
                    if (key.confirms) confirming = key else send(key)
                }
                if (console?.inputSupported == true) {
                    val allowed = remember(console, draft) { console.allows(draft) }
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        OutlinedTextField(
                            value = draft,
                            onValueChange = { draft = it },
                            modifier = Modifier.weight(1f),
                            enabled = available,
                            readOnly = view.sending,
                            singleLine = true,
                            isError = draft.isNotEmpty() && !allowed,
                            placeholder = { Text("Input") },
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send, autoCorrectEnabled = false),
                            keyboardActions = KeyboardActions(onSend = { send() }),
                        )
                        Button(onClick = { send() }, enabled = enabled && allowed, contentPadding = PaddingValues(8.dp)) {
                            Text("Send + Enter")
                        }
                        FilledTonalButton(
                            onClick = { send(submit = false) },
                            enabled = enabled && allowed,
                            contentPadding = PaddingValues(8.dp),
                        ) { Text("Paste only") }
                    }
                    if (draft.isNotEmpty() && !allowed) {
                        Text(
                            "Use up to 4096 UTF-8 bytes. Only tabs and newlines may be control characters.",
                            Modifier.padding(horizontal = 16.dp),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                } else if (available) {
                    Text(
                        "Update the work machine for text and extra keys.",
                        Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
    }

    confirming?.let { key ->
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text("Send ${key.label}?") },
            text = {
                Text(
                    if (key == RescueKey.CtrlD) "This can signal the end of input and close the agent."
                    else "This interrupts the running program and can end the agent.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirming = null
                    send(key)
                }) { Text("Send ${key.label}", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text("Cancel") } },
        )
    }
}

/** The rows as drawn, small and monospace; wide screens scroll sideways rather than wrap. */
@Composable
private fun ConsoleScreenView(text: AnnotatedString?, fontSize: Int, stale: Boolean, modifier: Modifier) {
    val terminal = Modifier.background(rgb(CONSOLE_BACKGROUND))
    val vertical = rememberScrollState()
    val horizontal = rememberScrollState()
    val scope = rememberCoroutineScope()
    val shown = text != null
    LaunchedEffect(shown) {
        if (shown) {
            withFrameNanos { }
            vertical.scrollTo(vertical.maxValue)
        }
    }
    Box(modifier.then(terminal)) {
        if (text == null) return@Box
        Column(Modifier.fillMaxSize().verticalScroll(vertical).horizontalScroll(horizontal)) {
            SelectionContainer {
                Text(
                    text,
                    Modifier.padding(8.dp),
                    style = TextStyle(
                        fontFamily = FontFamily.Monospace,
                        fontSize = fontSize.sp,
                        lineHeight = (fontSize + 3).sp,
                        color = rgb(CONSOLE_FOREGROUND).copy(alpha = if (stale) 0.55f else 1f),
                    ),
                    softWrap = false,
                )
            }
        }
        if (vertical.canScrollForward) {
            FilledTonalButton(
                onClick = { scope.launch { vertical.scrollTo(vertical.maxValue) } },
                modifier = Modifier.align(Alignment.BottomEnd).padding(8.dp),
                contentPadding = PaddingValues(horizontal = 12.dp),
            ) { Text("Bottom") }
        }
    }
}

@Composable
private fun RescueKeys(console: SessionConsole?, enabled: Boolean, onKey: (RescueKey) -> Unit) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        for (key in RescueKey.entries) {
            FilledTonalButton(
                onClick = { onKey(key) },
                enabled = enabled && remember(console, key) { console?.allows(key) == true },
                modifier = Modifier.heightIn(min = 48.dp),
                contentPadding = PaddingValues(horizontal = 8.dp),
                colors = if (key.confirms) {
                    ButtonDefaults.filledTonalButtonColors(
                        containerColor = MaterialTheme.colorScheme.errorContainer,
                        contentColor = MaterialTheme.colorScheme.onErrorContainer,
                    )
                } else ButtonDefaults.filledTonalButtonColors(),
            ) { Text(key.label, maxLines = 1, style = MaterialTheme.typography.labelLarge) }
        }
    }
}
