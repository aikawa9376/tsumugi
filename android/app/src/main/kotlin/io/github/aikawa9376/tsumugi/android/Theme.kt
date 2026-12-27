package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.CallKind
import io.github.aikawa9376.tsumugi.core.TokenKind

/** The Error status colours, which the theme's error tokens are drawn from so both read as one red. */
private val lightErrorStatus = StatusPalette(Color(0xFFF8DAD6), Color(0xFF8A1C13))
private val darkErrorStatus = StatusPalette(Color(0xFF5C211C), Color(0xFFFFB4AB))

internal val light = lightColorScheme(
    primary = Color(0xFF125B53),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD6ECE4),
    onPrimaryContainer = Color(0xFF113F38),
    secondary = Color(0xFF405D54),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFE0EBE5),
    onSecondaryContainer = Color(0xFF25453C),
    tertiary = Color(0xFF745021),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFF7E8CC),
    onTertiaryContainer = Color(0xFF604219),
    background = Color(0xFFF7F7F2),
    surface = Color(0xFFFFFEFA),
    surfaceVariant = Color(0xFFECEFE9),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFF5F6F0),
    surfaceContainer = Color(0xFFEEF0E9),
    surfaceContainerHigh = Color(0xFFE7EBE3),
    surfaceContainerHighest = Color(0xFFDFE6DD),
    onSurface = Color(0xFF1B2925),
    onSurfaceVariant = Color(0xFF4D6059),
    outline = Color(0xFF75867D),
    outlineVariant = Color(0xFFD4DED5),
    error = lightErrorStatus.content,
    onError = Color.White,
    errorContainer = lightErrorStatus.container,
    onErrorContainer = lightErrorStatus.content,
)

internal val dark = darkColorScheme(
    primary = Color(0xFF94D6C5),
    onPrimary = Color(0xFF113A32),
    primaryContainer = Color(0xFF244D43),
    onPrimaryContainer = Color(0xFFC3F0E2),
    secondary = Color(0xFFADCABC),
    onSecondary = Color(0xFF22382F),
    secondaryContainer = Color(0xFF30463D),
    onSecondaryContainer = Color(0xFFDAEAE1),
    tertiary = Color(0xFFF0C88C),
    onTertiary = Color(0xFF412B10),
    tertiaryContainer = Color(0xFF483820),
    onTertiaryContainer = Color(0xFFF5D59F),
    background = Color(0xFF131C19),
    surface = Color(0xFF1A2420),
    surfaceVariant = Color(0xFF25352E),
    surfaceContainerLowest = Color(0xFF0E1613),
    surfaceContainerLow = Color(0xFF18211D),
    surfaceContainer = Color(0xFF202C26),
    surfaceContainerHigh = Color(0xFF283831),
    surfaceContainerHighest = Color(0xFF32443A),
    onSurface = Color(0xFFE6EFE9),
    onSurfaceVariant = Color(0xFFB7C9C0),
    outline = Color(0xFF879D90),
    outlineVariant = Color(0xFF3B5146),
    error = darkErrorStatus.content,
    onError = Color(0xFF601410),
    errorContainer = darkErrorStatus.container,
    onErrorContainer = darkErrorStatus.content,
)

/** A badge's background and the colour of its text and dot. */
@Immutable
internal class StatusPalette(val container: Color, val content: Color)

/** How a session stands, one palette each; blue is working and amber is waiting on the user. */
@Immutable
internal class StatusColors(
    val working: StatusPalette,
    val attention: StatusPalette,
    val done: StatusPalette,
    val idle: StatusPalette,
    val error: StatusPalette,
    val dropped: StatusPalette,
) {
    fun of(tone: StatusTone): StatusPalette = when (tone) {
        StatusTone.Working -> working
        StatusTone.Attention -> attention
        StatusTone.Done -> done
        StatusTone.Idle -> idle
        StatusTone.Error -> error
        StatusTone.Dropped -> dropped
    }
}

internal val lightStatusColors = StatusColors(
    working = StatusPalette(Color(0xFFDCEAF8), Color(0xFF1B4F82)),
    attention = StatusPalette(Color(0xFFFBE7B8), Color(0xFF6B4300)),
    done = StatusPalette(Color(0xFFD6ECE4), Color(0xFF113F38)),
    idle = StatusPalette(Color(0xFFEEF0E9), Color(0xFF4D6059)),
    error = lightErrorStatus,
    dropped = StatusPalette(Color(0xFFF1E3E6), Color(0xFF75485A)),
)

internal val darkStatusColors = StatusColors(
    working = StatusPalette(Color(0xFF1F3A57), Color(0xFFB9D7F5)),
    attention = StatusPalette(Color(0xFF4D3A12), Color(0xFFF6D88B)),
    done = StatusPalette(Color(0xFF244D43), Color(0xFFC3F0E2)),
    idle = StatusPalette(Color(0xFF202C26), Color(0xFFB7C9C0)),
    error = darkErrorStatus,
    dropped = StatusPalette(Color(0xFF402E34), Color(0xFFDDB9C3)),
)

internal val LocalStatusColors = staticCompositionLocalOf { lightStatusColors }

/** What a thing is, told by the colour of its icon wherever it is listed. */
internal enum class Kind { Project, Repo, Session, Bot, Issue, Port }

/**
 * A colour for each kind of thing, the hue the desktop gives it. Only an icon or a small mark
 * takes one: text and surfaces stay neutral, and a state keeps its own colour.
 */
@Immutable
internal class KindColors(
    val project: Color,
    val repo: Color,
    val session: Color,
    val bot: Color,
    val issue: Color,
    val port: Color,
) {
    fun of(kind: Kind): Color = when (kind) {
        Kind.Project -> project
        Kind.Repo -> repo
        Kind.Session -> session
        Kind.Bot -> bot
        Kind.Issue -> issue
        Kind.Port -> port
    }
}

// The app has no theme to draw these from, so they are what the desktop's rule makes of its own
// light and dark defaults, Catppuccin Latte and Nightfox, against this app's surfaces.
internal val lightKindColors = KindColors(
    project = Color(0xFFBE692C),
    repo = Color(0xFF409131),
    session = Color(0xFF2565DE),
    bot = Color(0xFFAD649C),
    issue = Color(0xFFA67426),
    port = Color(0xFF1F8A8F),
)

internal val darkKindColors = KindColors(
    project = Color(0xFFD1AA7E),
    repo = Color(0xFF89B5A0),
    session = Color(0xFF7CA3D3),
    bot = Color(0xFFA185D3),
    issue = Color(0xFFD6C17F),
    port = Color(0xFF70CCCD),
)

internal val LocalKindColors = staticCompositionLocalOf { lightKindColors }

/** How much of a kind's colour the tile behind its icon takes. */
internal const val KIND_TINT = 0.14f

/** What the conversation colours: each kind of work, a diff's lines and the words of code. */
@Immutable
internal class ConversationColors(
    val command: Color,
    val read: Color,
    val edit: Color,
    val search: Color,
    val web: Color,
    val agent: Color,
    val plan: Color,
    val success: Color,
    val danger: Color,
    val added: Color,
    val removed: Color,
    val addedBackground: Color,
    val removedBackground: Color,
    val comment: Color,
    val string: Color,
    val number: Color,
    val keyword: Color,
    val type: Color,
) {
    fun of(kind: CallKind, other: Color): Color = when (kind) {
        CallKind.COMMAND -> command
        CallKind.READ -> read
        CallKind.EDIT -> edit
        CallKind.SEARCH, CallKind.LIST -> search
        CallKind.WEB -> web
        CallKind.AGENT -> agent
        CallKind.PLAN -> plan
        CallKind.OTHER -> other
    }

    fun of(kind: TokenKind): Color? = when (kind) {
        TokenKind.PLAIN -> null
        TokenKind.COMMENT -> comment
        TokenKind.STRING -> string
        TokenKind.NUMBER -> number
        TokenKind.KEYWORD -> keyword
        TokenKind.TYPE -> type
        TokenKind.ADDED -> added
        TokenKind.REMOVED -> removed
    }
}

internal val lightConversationColors = ConversationColors(
    command = Color(0xFF7A45D1),
    read = Color(0xFF0969DA),
    edit = Color(0xFF9A6700),
    search = Color(0xFF0550AE),
    web = Color(0xFF0B6B8A),
    agent = Color(0xFFBC4C00),
    plan = Color(0xFF1A7F37),
    success = Color(0xFF1A7F37),
    danger = Color(0xFFCF222E),
    added = Color(0xFF1A7F37),
    removed = Color(0xFFCF222E),
    addedBackground = Color(0x262DA44E),
    removedBackground = Color(0x1FFA4549),
    comment = Color(0xFF6E7781),
    string = Color(0xFF0A3069),
    number = Color(0xFF0550AE),
    keyword = Color(0xFFCF222E),
    type = Color(0xFF953800),
)

internal val darkConversationColors = ConversationColors(
    command = Color(0xFFC9A6FF),
    read = Color(0xFF79C0FF),
    edit = Color(0xFFE3B341),
    search = Color(0xFFA5D6FF),
    web = Color(0xFF7DD3E8),
    agent = Color(0xFFFFA657),
    plan = Color(0xFF56D364),
    success = Color(0xFF56D364),
    danger = Color(0xFFFFB4AB),
    added = Color(0xFF56D364),
    removed = Color(0xFFFF9B94),
    addedBackground = Color(0x332EA043),
    removedBackground = Color(0x33F85149),
    comment = Color(0xFF9AA6AF),
    string = Color(0xFFA5D6FF),
    number = Color(0xFF79C0FF),
    keyword = Color(0xFFFF7B72),
    type = Color(0xFFFFA657),
)

internal val LocalConversationColors = staticCompositionLocalOf { lightConversationColors }

private val defaults = Typography()
private val typography = defaults.copy(
    headlineLarge = defaults.headlineLarge.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.9).sp),
    headlineMedium = defaults.headlineMedium.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.65).sp),
    headlineSmall = defaults.headlineSmall.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.4).sp),
    titleLarge = defaults.titleLarge.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.25).sp),
    titleMedium = defaults.titleMedium.copy(fontWeight = FontWeight.SemiBold, letterSpacing = 0.sp),
    labelLarge = defaults.labelLarge.copy(fontWeight = FontWeight.SemiBold),
    labelMedium = defaults.labelMedium.copy(fontWeight = FontWeight.Medium),
    bodyMedium = defaults.bodyMedium.copy(lineHeight = 21.sp),
)

private val shapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(22.dp),
    extraLarge = RoundedCornerShape(28.dp),
)

@Composable
fun TsumugiTheme(content: @Composable () -> Unit) {
    val darkTheme = isSystemInDarkTheme()
    CompositionLocalProvider(
        LocalStatusColors provides if (darkTheme) darkStatusColors else lightStatusColors,
        LocalKindColors provides if (darkTheme) darkKindColors else lightKindColors,
        LocalConversationColors provides if (darkTheme) darkConversationColors else lightConversationColors,
    ) {
        MaterialTheme(
            colorScheme = if (darkTheme) dark else light,
            typography = typography,
            shapes = shapes,
            content = { LiveStatus(content) },
        )
    }
}
