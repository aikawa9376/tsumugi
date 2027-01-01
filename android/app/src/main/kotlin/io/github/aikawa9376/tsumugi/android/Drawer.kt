package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.aikawa9376.tsumugi.core.MachineEntry

/** What a row of the drawer does. A section of a later screen adds its own. */
internal sealed interface DrawerDestination {
    data object Sessions : DrawerDestination
    data object Overview : DrawerDestination
    data object Projects : DrawerDestination
    data object Issues : DrawerDestination
    data object Bots : DrawerDestination
    data object Settings : DrawerDestination
    data class Machine(val key: String) : DrawerDestination
    data object PairMachine : DrawerDestination
}

internal data class DrawerItem(
    val destination: DrawerDestination,
    val label: String,
    val icon: Int,
    val selected: Boolean = false,
    val enabled: Boolean = true,
    val detail: String? = null,
    /** What it lists, whose colour its icon takes; none for what lists no one kind of thing. */
    val kind: Kind? = null,
)

/** Rows under an optional heading. */
internal data class DrawerSection(val title: String?, val items: List<DrawerItem>)

/** The drawer's sections, top to bottom; a screen is added by adding a section or a row here. */
internal fun drawerSections(
    machines: List<MachineEntry>,
    machine: String?,
    connected: Boolean,
    connectedDetail: String,
    view: WorkView = WorkView.Sessions,
    needsYou: Int = 0,
): List<DrawerSection> = listOf(
    DrawerSection(
        null,
        listOf(
            DrawerItem(
                DrawerDestination.Sessions, "Sessions", R.drawable.ic_message,
                selected = view == WorkView.Sessions, kind = Kind.Session,
            ),
            DrawerItem(
                DrawerDestination.Overview, "Overview", R.drawable.ic_layout_dashboard,
                selected = view == WorkView.Overview,
                detail = when (needsYou) {
                    0 -> null
                    1 -> "1 needs you"
                    else -> "$needsYou need you"
                },
            ),
            DrawerItem(
                DrawerDestination.Projects, "Projects", kindIcon(Kind.Project),
                selected = view == WorkView.Projects, kind = Kind.Project,
            ),
            DrawerItem(
                DrawerDestination.Issues, "Issues", R.drawable.ic_list_check,
                selected = view == WorkView.Issues, kind = Kind.Issue,
            ),
            DrawerItem(DrawerDestination.Bots, "Bots", R.drawable.ic_bot, enabled = connected, kind = Kind.Bot),
            DrawerItem(
                DrawerDestination.Settings, "Settings", R.drawable.ic_settings,
                selected = view == WorkView.Settings,
            ),
        ),
    ),
    DrawerSection(
        "Work machines",
        machines.map {
            val current = it.key == machine
            DrawerItem(
                DrawerDestination.Machine(it.key), it.name, R.drawable.ic_device_desktop,
                selected = current, detail = if (current) connectedDetail else null,
            )
        } + DrawerItem(DrawerDestination.PairMachine, "Pair another machine…", R.drawable.ic_arrow_right),
    ),
)

/** How far a drawer item's icon stands in: the item's own margin and the padding inside it, which Material fixes. */
private val DrawerInset = 12.dp + 16.dp

/** The content of the drawer sheet. */
@Composable
internal fun DrawerContent(sections: List<DrawerSection>, onOpen: (DrawerDestination) -> Unit) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(vertical = 12.dp)) {
        Row(
            Modifier.padding(horizontal = DrawerInset, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            WeaveMark(32.dp)
            Text("Tsumugi", style = MaterialTheme.typography.titleLarge)
        }
        sections.forEachIndexed { index, section ->
            if (index > 0) HorizontalDivider(Modifier.padding(horizontal = DrawerInset, vertical = 8.dp))
            section.title?.let {
                Text(
                    it, Modifier.padding(horizontal = DrawerInset, vertical = 8.dp).semantics { heading() },
                    style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            for (item in section.items) {
                NavigationDrawerItem(
                    label = {
                        Column {
                            Text(item.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            item.detail?.let {
                                Text(it, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    },
                    icon = {
                        val hue = item.kind?.takeIf { item.enabled }?.let { LocalKindColors.current.of(it) }
                        WorkspaceIcon(item.icon, Modifier.size(20.dp), tint = hue ?: LocalContentColor.current)
                    },
                    selected = item.selected,
                    onClick = { if (item.enabled) onOpen(item.destination) },
                    modifier = Modifier.padding(NavigationDrawerItemDefaults.ItemPadding),
                )
            }
        }
    }
}
