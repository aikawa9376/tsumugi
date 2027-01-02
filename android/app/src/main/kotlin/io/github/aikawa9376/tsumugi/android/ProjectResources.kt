package io.github.aikawa9376.tsumugi.android

import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.aikawa9376.tsumugi.core.ProjectResource
import io.github.aikawa9376.tsumugi.core.ResourceKind
import io.github.aikawa9376.tsumugi.core.ResourceOutcome

/** Reads a file a project keeps from the work machine. */
internal val LocalResourceReader = staticCompositionLocalOf<(suspend (String) -> ResourceOutcome)?> { null }

@DrawableRes
internal fun resourceIcon(kind: ResourceKind): Int = when (kind) {
    ResourceKind.WEB, ResourceKind.ADDRESS -> R.drawable.ic_world
    ResourceKind.MEMO -> R.drawable.ic_file_pencil
    ResourceKind.PICTURE -> R.drawable.ic_photo
    ResourceKind.FILE -> R.drawable.ic_file
}

/** The kind of work whose colour a resource borrows, so that a list of them is told apart at a glance. */
internal fun resourceHue(kind: ResourceKind): Kind = when (kind) {
    ResourceKind.WEB, ResourceKind.ADDRESS -> Kind.Port
    ResourceKind.MEMO -> Kind.Issue
    ResourceKind.PICTURE -> Kind.Bot
    ResourceKind.FILE -> Kind.Session
}

internal fun LazyListScope.resources(
    rows: List<ProjectResource>,
    expanded: List<String>,
    toggle: (String) -> Unit,
    open: (ProjectResource) -> Unit,
) {
    val name = "Pinned resources"
    heading(name, "${rows.size} pinned".takeIf { name !in expanded || rows.isEmpty() }, name in expanded, toggle) {
        WorkspaceIcon(
            R.drawable.ic_paperclip, Modifier.size(18.dp), tint = LocalKindColors.current.project,
        )
    }
    if (name in expanded) items(rows, key = { "$name/${it.id}" }) { row ->
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open(row) }.padding(vertical = TsumugiSpacing.md),
            horizontalArrangement = Arrangement.spacedBy(TsumugiSpacing.lg),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            HueTile(resourceIcon(row.kind), resourceHue(row.kind), BOT_ICON_LIST_DP.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(row.title, style = MaterialTheme.typography.titleSmall)
                row.note?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                Text(
                    row.target, maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/** A resource opened: a page in the phone's browser, a picture over the screen, or the words of a file. */
@Composable
internal fun OpenResource(resource: ProjectResource, live: Boolean, onClose: () -> Unit) {
    val uri = LocalUriHandler.current
    val pictures = LocalPictures.current
    var refused by remember(resource.id) { mutableStateOf(false) }
    when (resource.kind) {
        ResourceKind.WEB, ResourceKind.ADDRESS -> {
            LaunchedEffect(resource.id) {
                if (runCatching { uri.openUri(resource.target) }.isSuccess) onClose() else refused = true
            }
            if (refused) ResourcePage(resource, onClose) {
                StatusWords("No app on this phone opens this address.", StatusTone.Error, maxLines = Int.MAX_VALUE)
            }
        }
        ResourceKind.PICTURE -> if (pictures != null) PictureViewer(resource.target, null, pictures, onClose)
        ResourceKind.MEMO, ResourceKind.FILE -> ResourceWords(resource, live, onClose)
    }
}

@Composable
private fun ResourceWords(resource: ProjectResource, live: Boolean, onClose: () -> Unit) {
    val read = LocalResourceReader.current
    var outcome by remember(resource.target) { mutableStateOf<ResourceOutcome?>(null) }
    var tries by remember(resource.target) { mutableIntStateOf(0) }
    LaunchedEffect(resource.target, live, tries) {
        if (live && read != null && outcome !is ResourceOutcome.Read) {
            outcome = null
            outcome = read(resource.target)
        }
    }
    ResourcePage(resource, onClose) {
        when (val shown = outcome) {
            is ResourceOutcome.Read -> {
                if (shown.cut) StatusWords("Only the start of this long file is shown.", StatusTone.Attention, maxLines = 2)
                when {
                    shown.text.isBlank() -> Quiet("This file is empty.")
                    shown.markdown -> MarkdownText(shown.text)
                    else -> CodeBlock(shown.text, shown.language, MaterialTheme.colorScheme.onSurface)
                }
            }
            is ResourceOutcome.Failed -> {
                StatusWords(shown.why, StatusTone.Error, maxLines = Int.MAX_VALUE)
                TextButton(enabled = live, onClick = { tries += 1 }) { Text("Try again") }
            }
            null -> Quiet(if (live) "Reading the file…" else "Connect to the work machine to read the file.")
        }
    }
}

@Composable
private fun ResourcePage(resource: ProjectResource, onClose: () -> Unit, content: @Composable () -> Unit) {
    val context = LocalContext.current
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding().padding(horizontal = 16.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    HueTile(resourceIcon(resource.kind), resourceHue(resource.kind), BOT_ICON_LIST_DP.dp)
                    Text(
                        resource.title, Modifier.weight(1f).semantics { heading() },
                        maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge,
                    )
                    TextButton(onClick = onClose) { Text("Back") }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        resource.target, Modifier.weight(1f),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    TextButton(onClick = { copyToClipboard(context, resource.target, "Resource") }) { Text("Copy") }
                }
                HorizontalDivider()
                Column(
                    Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()).padding(vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) { content() }
            }
        }
    }
}
