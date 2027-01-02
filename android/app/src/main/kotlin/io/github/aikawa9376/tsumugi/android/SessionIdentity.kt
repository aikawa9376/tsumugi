package io.github.aikawa9376.tsumugi.android

import androidx.annotation.DrawableRes
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.Consumption
import io.github.aikawa9376.tsumugi.core.SessionEntry
import kotlinx.coroutines.delay

/** How much of a long id stands in for a code the session never had. */
private const val SHORT_ID = 8

private val ID_LIKE = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}|[0-9a-fA-F]{32}")

/** What the user calls the session: its code, or the start of its id for one started before codes were. */
internal fun sessionCode(session: SessionEntry): String = session.code ?: session.session.take(SHORT_ID)

/**
 * What a session's second line says: its project, the model it runs, the bot it runs as, its code, and the workspace when that is a name.
 * The bot is left out where the session is named as the bot already, as a Home Chat is, which its title says.
 */
internal data class SessionLine(val model: String?, val bot: String?, val code: String, val workspace: String?, val project: String? = null)

internal val SessionEntry.projectLabel: String?
    get() = projectName?.let { if (projectArchived) "$it · archived" else it }

/** [liveModel] is what the conversation reports, which beats the model the session was listed with. */
internal fun sessionLine(session: SessionEntry, liveModel: String?): SessionLine = SessionLine(
    model = liveModel?.takeIf(String::isNotBlank) ?: session.model?.takeIf(String::isNotBlank),
    bot = session.bot?.takeIf { it.isNotBlank() && !it.equals(session.name.trim(), ignoreCase = true) },
    code = sessionCode(session),
    project = session.projectLabel,
    workspace = session.workspace.takeIf { it.isNotBlank() && !ID_LIKE.matches(it) },
)

/** The icon of an agent's own mark, or none for an agent that is drawn as its initial. */
@DrawableRes
internal fun agentIcon(agentKey: String): Int? = when (agentKey) {
    "claude" -> R.drawable.ic_agent_claude
    "codex" -> R.drawable.ic_agent_codex
    "opencode" -> R.drawable.ic_agent_opencode
    "pi" -> R.drawable.ic_agent_pi
    "cursor" -> R.drawable.ic_agent_cursor
    "antigravity" -> R.drawable.ic_agent_antigravity
    else -> null
}

internal fun agentInitial(label: String): String = label.trim().firstOrNull()?.uppercase() ?: "?"

/** What the details sheet lists of a session, in order, without what is not known. */
internal fun sessionFacts(session: SessionEntry, liveModel: String?, liveEffort: String? = null): List<Pair<String, String>> = listOf(
    "Project" to session.projectLabel.orEmpty(),
    "Directory" to session.cwd,
    "Code" to session.code.orEmpty(),
    "ID" to session.session,
    "Agent" to session.agent,
    "Profile" to session.profile,
    "Model" to sessionLine(session, liveModel).model.orEmpty(),
    "Effort" to (liveEffort?.takeIf(String::isNotBlank) ?: session.effort.orEmpty()),
    "Bot" to session.bot.orEmpty(),
).filter { it.second.isNotBlank() }

/** An agent's mark: its icon where it has one, else its initial on a rounded square. */
@Composable
internal fun AgentGlyph(agentKey: String, agentLabel: String, size: Dp = 16.dp) {
    val icon = agentIcon(agentKey)
    if (icon != null) {
        // Claude's mark keeps its own colour; the others are one colour and follow the text.
        WorkspaceIcon(
            icon, Modifier.size(size), description = agentLabel,
            tint = if (agentKey == "claude") Color.Unspecified else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    } else {
        Surface(
            Modifier.size(size), shape = MaterialTheme.shapes.extraSmall,
            color = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
        ) {
            Box(Modifier.size(size), contentAlignment = Alignment.Center) {
                Text(
                    agentInitial(agentLabel), Modifier.semantics { contentDescription = agentLabel },
                    // A line as tall as the letter, centred, so the initial sits inside the square and is not cut.
                    style = TextStyle(
                        fontSize = (size.value * 0.62f).sp, lineHeight = (size.value * 0.62f).sp,
                        fontWeight = FontWeight.Bold, textAlign = TextAlign.Center,
                        platformStyle = PlatformTextStyle(includeFontPadding = false),
                        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both),
                    ),
                    maxLines = 1, softWrap = false,
                )
            }
        }
    }
}

/** What stands before a session in a list: its bot's picture, else its agent's mark on a tile. */
@Composable
internal fun SessionMark(machine: String?, session: SessionEntry?, sizeDp: Int) {
    val bot = session?.botId
    when {
        session == null -> KindTile(Kind.Session, sizeDp.dp)
        bot != null -> BotMark(machine, bot, sizeDp)
        else -> Surface(
            shape = MaterialTheme.shapes.small,
            color = LocalKindColors.current.session.copy(alpha = KIND_TINT),
        ) {
            Box(Modifier.size(sizeDp.dp), contentAlignment = Alignment.Center) { AgentGlyph(session, 20.dp) }
        }
    }
}

@Composable
internal fun AgentGlyph(session: SessionEntry, size: Dp = 16.dp) {
    AgentGlyph(session.agentKey, session.agent, size)
}

/** A session's second line: its agent's mark, its project, the model it runs, the bot it runs as, its code and where it works. */
@Composable
internal fun SessionContext(
    session: SessionEntry,
    liveModel: String? = null,
    scrolls: Boolean = false,
    lead: (@Composable () -> Unit)? = null,
) {
    val line = sessionLine(session, liveModel)
    Row(
        if (scrolls) Modifier.horizontalScroll(rememberScrollState()) else Modifier,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        lead?.invoke()
        AgentGlyph(session)
        Text(
            buildAnnotatedString {
                line.project?.let { append("$it  ·  ") }
                line.model?.let {
                    withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)) { append(it) }
                    append("  ·  ")
                }
                line.bot?.let { append("as $it  ·  ") }
                withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(line.code) }
                line.workspace?.let { append("  ·  $it") }
            },
            if (scrolls) Modifier else Modifier.weight(1f, fill = false),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1, softWrap = !scrolls,
            overflow = if (scrolls) TextOverflow.Clip else TextOverflow.Ellipsis,
        )
    }
}

/** The button at the header's right that opens the session's details in a sheet. */
@Composable
internal fun SessionDetailsButton(session: SessionEntry, liveModel: String?, liveEffort: String?, consumption: Consumption?) {
    var open by rememberSaveable(session.session) { mutableStateOf(false) }
    var console by remember(session.session) { mutableStateOf(false) }
    IconButton(onClick = { open = true }, modifier = Modifier.size(TsumugiSpacing.touchTarget)) {
        WorkspaceIcon(R.drawable.ic_info_circle, description = "Session details")
    }
    val editBot = LocalEditBot.current
    val address = session.homeChat
    val edit = if (editBot == null || address == null) null else {
        {
            open = false
            editBot(address)
        }
    }
    if (open) {
        SessionDetailsSheet(session, liveModel, liveEffort, consumption, edit, onOpenConsole = {
            open = false
            console = true
        }) { open = false }
    }
    if (console) ConsoleDialog(ConsoleTarget(session.session, session.name)) { console = false }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SessionDetailsSheet(
    session: SessionEntry,
    liveModel: String?,
    liveEffort: String?,
    consumption: Consumption?,
    onEditBot: (() -> Unit)?,
    onOpenConsole: () -> Unit,
    onClose: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp).padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                AgentGlyph(session, 20.dp)
                Text(session.name, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            }
            onEditBot?.let { TextButton(onClick = it) { Text("Edit Bot") } }
            ReadinessEntryRow(sessionReadinessPlace(session), beforeOpen = onClose)
            SessionTerminals(session.session)
            ConsoleEntryRow(onOpenConsole)
            AutoNudgeRow(session)
            SessionSchedules(session.session, session.schedules, onEditBot)
            SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    for ((label, value) in sessionFacts(session, liveModel, liveEffort)) {
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(
                                value,
                                style = MaterialTheme.typography.bodyMedium,
                                fontFamily = if (label in MONOSPACE) FontFamily.Monospace else null,
                            )
                        }
                    }
                }
            }
            consumption?.let { ConsumptionFacts(it) }
            SessionUsageSection(session)
        }
    }
}

/** The usage of the login the session runs in, as the Overview lists it; nothing for an agent without limits. */
@Composable
private fun SessionUsageSection(session: SessionEntry) {
    val source = LocalSessionUsage.current ?: return
    // The work machine reads the login's limits only while the sheet is open.
    DisposableEffect(Unit) {
        source.show(true)
        onDispose { source.show(false) }
    }
    val live = source.account != null
    ForegroundPolling(live) {
        while (live) {
            source.refresh()
            delay(PROFILES_REFRESH_MS)
        }
    }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    ForegroundPolling(Unit) {
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(CLOCK_MS)
        }
    }
    val entry = sessionUsageEntry(session, source.account, source.profiles) ?: return
    val row = sessionUsageRow(entry, source.accounts, nowMs)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Usage", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        ProfileUsageRow(row, nowMs)
    }
}

private val MONOSPACE = setOf("Directory", "Code", "ID")
