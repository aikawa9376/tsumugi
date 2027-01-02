package io.github.aikawa9376.tsumugi.android

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Badge
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** How far what lies under a line's words stands in: past the line's icon and the gap after it. */
internal val IconIndent = 18.dp + 8.dp

@Composable
internal fun WeaveMark(size: Dp, modifier: Modifier = Modifier) {
    Image(
        painterResource(R.drawable.tsumugi_mark),
        contentDescription = null,
        modifier = modifier.size(size),
    )
}

@Composable
internal fun WorkspaceIcon(
    @DrawableRes icon: Int,
    modifier: Modifier = Modifier,
    description: String? = null,
    tint: Color = LocalContentColor.current,
) {
    Icon(painterResource(icon), contentDescription = description, modifier = modifier, tint = tint)
}

@DrawableRes
internal fun kindIcon(kind: Kind): Int = when (kind) {
    Kind.Project -> R.drawable.ic_briefcase
    Kind.Repo -> R.drawable.ic_git_branch
    Kind.Session -> R.drawable.ic_message
    Kind.Bot -> R.drawable.ic_bot
    Kind.Issue -> R.drawable.ic_list_check
    Kind.Port -> R.drawable.ic_world
}

/** The icon of a kind of thing in its colour; [enabled] is false where it stands on something that cannot be pressed. */
@Composable
internal fun KindIcon(kind: Kind, size: Dp, modifier: Modifier = Modifier, enabled: Boolean = true) {
    WorkspaceIcon(
        kindIcon(kind), modifier.size(size),
        tint = if (enabled) LocalKindColors.current.of(kind) else LocalContentColor.current,
    )
}

/** A kind's icon on a faint tile of its colour. */
@Composable
internal fun KindTile(kind: Kind, size: Dp = 40.dp) {
    val hue = LocalKindColors.current.of(kind)
    IconTile(kindIcon(kind), size, hue.copy(alpha = KIND_TINT), hue)
}

/** An icon that is of no kind of its own, on a tile in the colour of [like]. */
@Composable
internal fun HueTile(@DrawableRes icon: Int, like: Kind, size: Dp) {
    val hue = LocalKindColors.current.of(like)
    IconTile(icon, size, hue.copy(alpha = KIND_TINT), hue)
}

@Composable
internal fun IconTile(
    @DrawableRes icon: Int,
    size: Dp = 40.dp,
    container: Color = MaterialTheme.colorScheme.primaryContainer,
    content: Color = MaterialTheme.colorScheme.onPrimaryContainer,
) {
    Surface(shape = MaterialTheme.shapes.small, color = container, contentColor = content) {
        Box(Modifier.size(size), contentAlignment = Alignment.Center) {
            WorkspaceIcon(icon, Modifier.size(20.dp))
        }
    }
}

/** How many of something an icon stands for, in [color]; Material's own red is kept for what went wrong. */
@Composable
internal fun CountBadge(text: String, color: Color) {
    Badge(containerColor = color, contentColor = MaterialTheme.colorScheme.surface) { Text(text) }
}

@Composable
internal fun StatusBadge(text: String, background: Color, foreground: Color, modifier: Modifier = Modifier, pulse: Boolean = false) {
    Surface(modifier, color = background, contentColor = foreground, shape = CircleShape) {
        Row(
            Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StatusDot(foreground, pulse)
            // A badge never wraps: a long word is cut short, not set on two lines.
            Text(text, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
internal fun StatusBadge(text: String, tone: StatusTone, modifier: Modifier = Modifier) {
    val palette = LocalStatusColors.current.of(tone)
    StatusBadge(text, palette.container, palette.content, modifier, tone.pulses)
}

/**
 * A status as a dot and words in its colour, to stand at the end of a line. It stays on one line unless
 * `maxLines` lets a sentence run on, when the dot keeps to the first line.
 */
@Composable
internal fun StatusWords(text: String, tone: StatusTone, modifier: Modifier = Modifier, maxLines: Int = 1, pulse: Boolean = tone.pulses) {
    val color = LocalStatusColors.current.of(tone).content
    val oneLine = maxLines == 1
    Row(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = if (oneLine) Alignment.CenterVertically else Alignment.Top,
    ) {
        StatusDot(color, pulse, Modifier.padding(top = if (oneLine) 0.dp else 6.dp))
        Text(
            text,
            color = color,
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.SemiBold,
            maxLines = maxLines, overflow = TextOverflow.Ellipsis,
        )
    }
}

/** A page's name at its top, at one height whether or not [actions] stand beside it. */
@Composable
internal fun PageHeading(title: String, modifier: Modifier = Modifier, actions: @Composable () -> Unit = {}) {
    Row(
        modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 4.dp).heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.headlineMedium)
        actions()
    }
}

@Composable
internal fun WorkspaceEmpty(
    @DrawableRes icon: Int,
    title: String,
    modifier: Modifier = Modifier,
    detail: String? = null,
    kind: Kind? = null,
) {
    Column(
        modifier.widthIn(max = 340.dp).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (kind == null) IconTile(icon, size = 48.dp) else KindTile(kind, size = 48.dp)
        Text(
            title, Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            textAlign = TextAlign.Center,
        )
        if (detail != null) {
            Text(
                detail, style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
