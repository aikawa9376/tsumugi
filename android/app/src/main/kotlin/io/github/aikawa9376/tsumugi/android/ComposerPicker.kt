package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.PromptCommand
import io.github.aikawa9376.tsumugi.core.SessionDetail

internal val PromptCommand.invocation: String
    get() = if (name.startsWith('$') || name.startsWith('/')) name else "/$name"

internal val PromptCommand.draftText: String
    get() = "$invocation "

internal fun matchingCommands(
    catalogue: List<PromptCommand>,
    recent: List<String>,
    query: String,
): List<PromptCommand> {
    val term = query.trim()
    if (term.isNotEmpty()) {
        return catalogue.filter {
            it.invocation.contains(term, ignoreCase = true) || it.description.contains(term, ignoreCase = true)
        }
    }
    val byName = catalogue.associateBy { it.name }
    return recent.mapNotNull(byName::get) + catalogue.filter { it.name !in recent }
}

internal class RecentCommands(
    private val readSlot: (Int) -> String?,
    private val save: (List<String>) -> Unit,
) {
    fun read(): List<String> = (0 until 5).mapNotNull(readSlot)

    fun used(name: String) {
        save((listOf(name) + read().filterNot { it == name }).take(5))
    }
}

internal fun historyEntries(host: List<String>, detail: SessionDetail?, session: SessionKey): List<String> {
    if (host.isNotEmpty()) return host
    return detail?.takeIf { it.session == session.session }?.conversation?.parts.orEmpty()
        .asReversed()
        .filterIsInstance<ConversationPart.Said>()
        .filter { it.user && it.text.isNotBlank() }
        .map { it.text }
        .distinct()
}

internal fun matchingHistory(entries: List<String>, query: String): List<String> {
    val term = query.trim()
    return entries.filter { it.contains(term, ignoreCase = true) }
}

internal data class PromptPickerSource(
    val session: SessionKey,
    val watchId: Long,
    val revision: Long,
    val generation: String?,
    val agent: String,
    val directory: String,
    val profile: String,
)

internal sealed interface PromptHistory {
    data object Loading : PromptHistory
    data object Offline : PromptHistory
    data class Failed(val message: String) : PromptHistory
    data class Ready(val entries: List<String>) : PromptHistory
}

internal class ComposerPickerActions(
    val recentCommands: () -> List<String>,
    val history: suspend (PromptPickerSource) -> PromptHistory,
    val pick: (PromptPickerSource, String, String?) -> Unit,
)

internal val LocalComposerPickerActions = staticCompositionLocalOf {
    ComposerPickerActions({ emptyList() }, { PromptHistory.Offline }, { _, _, _ -> })
}

@Composable
internal fun CommandPicker(
    commands: List<PromptCommand>,
    recent: List<String>,
    onDismiss: () -> Unit,
    onPick: (PromptCommand) -> Unit,
) {
    PromptPickerSheet("Slash command", "Search commands", onDismiss) { query ->
        val matches = remember(commands, recent, query) { matchingCommands(commands, recent, query) }
        when {
            commands.isEmpty() -> PickerNote("No slash commands available for this session")
            matches.isEmpty() -> PickerNote("No matching commands")
            else -> LazyColumn(Modifier.weight(1f, fill = false)) {
                items(matches) { command ->
                    ListItem(
                        supportingContent = command.description.takeIf { it.isNotBlank() }?.let { description ->
                            { Text(description, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                        },
                        modifier = Modifier.clickable { onPick(command) },
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                command.invocation,
                                fontFamily = FontFamily.Monospace,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (command.argumentHint.isNotBlank()) {
                                Text(
                                    command.argumentHint,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun HistoryPicker(
    source: PromptPickerSource,
    load: suspend (PromptPickerSource) -> PromptHistory,
    onDismiss: () -> Unit,
    onPick: (String) -> Unit,
) {
    val history by produceState<PromptHistory>(PromptHistory.Loading, source) { value = load(source) }
    PromptPickerSheet("History", "Search history", onDismiss) { query ->
        when (val result = history) {
            PromptHistory.Loading -> {
                LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = 16.dp))
                PickerNote("Loading history…")
            }
            PromptHistory.Offline -> PickerNote("Connect to the work machine to read history")
            is PromptHistory.Failed -> PickerNote(result.message)
            is PromptHistory.Ready -> {
                val matches = remember(result.entries, query) { matchingHistory(result.entries, query) }
                when {
                    result.entries.isEmpty() -> PickerNote("No messages in history")
                    matches.isEmpty() -> PickerNote("No matching messages")
                    else -> LazyColumn(Modifier.weight(1f, fill = false)) {
                        items(matches) { message ->
                            val lines = message.lineSequence().count()
                            ListItem(
                                supportingContent = if (lines > 1) ({ Text("$lines lines") }) else null,
                                modifier = Modifier.clickable { onPick(message) },
                            ) {
                                Text(message, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PromptPickerSheet(
    title: String,
    searchLabel: String,
    onDismiss: () -> Unit,
    content: @Composable ColumnScope.(String) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded),
        ),
    ) {
        Column(Modifier.fillMaxWidth().imePadding().padding(bottom = 8.dp)) {
            Text(title, Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.titleLarge)
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                label = { Text(searchLabel) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            )
            content(query)
        }
    }
}

@Composable
private fun PickerNote(message: String) {
    Text(
        message,
        Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}
