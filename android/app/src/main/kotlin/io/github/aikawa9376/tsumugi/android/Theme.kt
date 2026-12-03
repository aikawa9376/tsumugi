package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val light = lightColorScheme(
    primary = Color(0xFF075C56),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD5EFE9),
    onPrimaryContainer = Color(0xFF073D38),
    secondary = Color(0xFF455D59),
    secondaryContainer = Color(0xFFDFEEE9),
    onSecondaryContainer = Color(0xFF193631),
    tertiary = Color(0xFF785021),
    background = Color(0xFFFBFDFB),
    surface = Color(0xFFFBFDFB),
    surfaceContainerLow = Color(0xFFF0F5F2),
    surfaceContainer = Color(0xFFEAF1ED),
    surfaceContainerHigh = Color(0xFFE3ECE7),
    onSurface = Color(0xFF172B27),
    onSurfaceVariant = Color(0xFF425953),
    outline = Color(0xFF657B75),
    outlineVariant = Color(0xFFC7D8D1),
)

private val dark = darkColorScheme(
    primary = Color(0xFF87D6C8),
    onPrimary = Color(0xFF003731),
    primaryContainer = Color(0xFF204B43),
    onPrimaryContainer = Color(0xFFB7F1E6),
    secondary = Color(0xFFB3CCC5),
    secondaryContainer = Color(0xFF2B4942),
    onSecondaryContainer = Color(0xFFD6EEE7),
    tertiary = Color(0xFFE9BC85),
    background = Color(0xFF111C19),
    surface = Color(0xFF111C19),
    surfaceContainerLow = Color(0xFF172420),
    surfaceContainer = Color(0xFF1C2C26),
    surfaceContainerHigh = Color(0xFF243830),
    onSurface = Color(0xFFE1EFE9),
    onSurfaceVariant = Color(0xFFB4C9C1),
    outline = Color(0xFF8FA89E),
    outlineVariant = Color(0xFF41554D),
)

@Composable
fun TsumugiTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) dark else light, content = content)
}
