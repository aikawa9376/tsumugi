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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.ConversationPart
import io.github.aikawa9376.tsumugi.core.Board
import io.github.aikawa9376.tsumugi.core.IssueEntry
import io.github.aikawa9376.tsumugi.core.IssueGroup
import io.github.aikawa9376.tsumugi.core.PromptCommand
import io.github.aikawa9376.tsumugi.core.SessionDetail

internal val PromptCommand.invocation: String
    get() = if (name.startsWith('$') || name.startsWith('/')) name else "/$name"

internal val PromptCommand.draftText: String
    get() = "$invocation "

internal data class CommandMatches(val recent: List<PromptCommand>, val remaining: List<PromptCommand>)

internal fun matchingCommands(
    catalogue: List<PromptCommand>,
    recent: List<String>,
    query: String,
): CommandMatches {
    val term = query.trim()
    if (term.isNotEmpty()) {
        val found = catalogue.filter {
            it.invocation.contains(term, ignoreCase = true) || it.description.contains(term, ignoreCase = true)
        }.distinctBy { it.invocation }
        return CommandMatches(emptyList(), found)
    }
    val byName = catalogue.associateBy { it.name }
    val recentCommands = recent.mapNotNull(byName::get).distinctBy { it.invocation }
    val recentInvocations = recentCommands.map { it.invocation }.toSet()
    val remaining = catalogue.filterNot { it.invocation in recentInvocations }.distinctBy { it.invocation }
    return CommandMatches(recentCommands, remaining)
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

/**
 * One list key a message, kept when the list is filtered. The same message can be in the history
 * more than once, so a repeat is told apart by how many came before it.
 */
internal fun historyKeys(messages: List<String>): List<String> {
    val seen = HashMap<String, Int>()
    return messages.map { message ->
        val earlier = seen.merge(message, 1, Int::plus)!! - 1
        "$earlier:$message"
    }
}

internal fun matchingHistory(entries: List<String>, query: String): List<String> {
    val term = query.trim()
    return entries.filter { it.contains(term, ignoreCase = true) }
}

internal data class PromptPickerSelection(val session: SessionKey, val revision: Long)

internal data class PromptPickerSource(
    val selection: PromptPickerSelection,
    val watchId: Long,
    val connectionRevision: Long,
    val generation: String?,
    val agent: String,
    val directory: String,
    val profile: String,
) {
    val session: SessionKey get() = selection.session
}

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
            matches.recent.isEmpty() && matches.remaining.isEmpty() -> PickerNote("No matching commands")
            else -> LazyColumn(Modifier.weight(1f, fill = false)) {
                if (matches.recent.isNotEmpty()) {
                    item(key = "recent-heading") {
                        Text(
                            "Recent",
                            Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { heading() },
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.titleSmall,
                        )
                    }
                    items(matches.recent, key = { it.invocation }) { CommandRow(it, onPick) }
                    if (matches.remaining.isNotEmpty()) {
                        item(key = "recent-divider") { HorizontalDivider(Modifier.padding(horizontal = 16.dp)) }
                    }
                }
                items(matches.remaining, key = { it.invocation }) { CommandRow(it, onPick) }
            }
        }
    }
}

@Composable
private fun CommandRow(command: PromptCommand, onPick: (PromptCommand) -> Unit) {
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
            Text(command.invocation, fontFamily = FontFamily.Monospace, maxLines = 1, overflow = TextOverflow.Ellipsis)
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

@Composable
internal fun HistoryPicker(
    source: PromptPickerSource,
    load: suspend (PromptPickerSource) -> PromptHistory,
    onDismiss: () -> Unit,
    onPick: (String) -> Unit,
) {
    val history = if (source.generation == null) {
        PromptHistory.Offline
    } else key(source) {
        // Restarting the producer alone would keep the previous read until the new one completes.
        produceState<PromptHistory>(PromptHistory.Loading) { value = load(source) }.value
    }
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
                val keys = remember(matches) { historyKeys(matches) }
                when {
                    result.entries.isEmpty() -> PickerNote("No messages in history")
                    matches.isEmpty() -> PickerNote("No matching messages")
                    else -> LazyColumn(Modifier.weight(1f, fill = false)) {
                        itemsIndexed(matches, key = { index, _ -> keys[index] }) { _, message ->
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
    val search = remember { TextFieldState() }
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
                state = search,
                label = { Text(searchLabel) },
                lineLimits = TextFieldLineLimits.SingleLine,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            )
            content(search.text.toString())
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

internal fun matchingIssues(
    groups: List<IssueGroup>,
    hidden: List<IssueGroup>,
    project: String?,
    directory: String?,
    query: String,
): List<IssueEntry> {
    val term = query.trim()
    val ranks = List(3) { mutableListOf<IssueEntry>() }
    fun collect(group: IssueGroup, invisible: Boolean) {
        val here = project != null && group.project == project || directory != null && group.directory == directory
        for (issue in group.issues) {
            val finished = invisible || issue.state == "done" || issue.state == "closed"
            if (term.isEmpty() && finished) continue
            if (!issue.title.contains(term, ignoreCase = true) &&
                (issue.number == 0uL || !issue.number.toString().contains(term.trimStart('#')))
            ) continue
            ranks[if (finished) 2 else if (here) 0 else 1].add(issue)
        }
    }
    groups.forEach { collect(it, false) }
    if (term.isNotEmpty()) hidden.forEach { collect(it, true) }
    return ranks.flatMap { entries -> entries.sortedByDescending { it.number } }
}

@Composable
internal fun IssuePicker(
    board: Board?,
    project: String?,
    directory: String?,
    onDismiss: () -> Unit,
    onPick: (IssueEntry) -> Unit,
) {
    PromptPickerSheet("Issue", "Search issues", onDismiss) { query ->
        val matches = remember(board, project, directory, query) {
            matchingIssues(board?.groups.orEmpty(), board?.hiddenGroups.orEmpty(), project, directory, query)
        }
        if (matches.isEmpty()) {
            PickerNote("No matching issues")
        } else {
            LazyColumn(Modifier.weight(1f, fill = false)) {
                items(matches, key = { it.id }) { issue ->
                    ListItem(
                        modifier = Modifier.clickable { onPick(issue) },
                        leadingContent = {
                            Column {
                                if (issue.number != 0uL) {
                                    Text("#${issue.number}", style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"))
                                }
                                StatusBadge(issue.state, issue.tone.toStatusTone())
                            }
                        },
                    ) {
                        Text(issue.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
