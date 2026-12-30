package io.github.aikawa9376.tsumugi.android

import android.graphics.drawable.BitmapDrawable
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints

private fun Color.css() = "#" + (toArgb() and 0xffffff).toString(16).padStart(6, '0')

@Composable
private fun drawing(kind: String, source: String): DiagramResult? {
    val colors = MaterialTheme.colorScheme
    val metrics = LocalDensity.current
    val fontSize = MaterialTheme.typography.bodyMedium.fontSize
    val context = LocalContext.current
    val request = remember(kind, source, colors, metrics, fontSize) {
        val tokens = "--fgColor-default:${colors.onSurface.css()};" +
            "--bgColor-default:${colors.surface.css()};" +
            "--pele-surface:${colors.surfaceVariant.css()};" +
            "--pele-border:${colors.onSurfaceVariant.css()};" +
            "--pele-accent:${colors.primary.css()};"
        val scheme = if (colors.surface.luminance() < colors.onSurface.luminance()) "dark" else "light"
        DiagramKey(kind, source, scheme, tokens, with(metrics) { fontSize.toPx() / density }, metrics.density)
    }
    return key(request) {
        produceState(DiagramRenderer.cached(request), request) {
            if (value == null) value = DiagramRenderer.render(context, request)
        }.value
    }
}

@Composable
internal fun DiagramBlock(source: String, fallback: @Composable () -> Unit) =
    DrawingBlock("mermaid", source, fallback)

@Composable
internal fun MathBlock(tex: String, fallback: @Composable () -> Unit) =
    DrawingBlock("display_math", tex, fallback)

@Composable
private fun DrawingBlock(kind: String, source: String, fallback: @Composable () -> Unit) {
    val result = drawing(kind, source)
    val bitmap = result?.bitmap
    if (bitmap == null) {
        Column {
            fallback()
            result?.error?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error) }
        }
        return
    }
    var open by remember(source) { mutableStateOf(false) }
    Image(bitmap.asImageBitmap(), source, Modifier.clickable(onClickLabel = "Enlarge") { open = true })
    if (open) {
        val resources = LocalContext.current.resources
        val image = remember(bitmap) { BitmapDrawable(resources, bitmap) }
        PictureViewer(image, failed = false, source = source) { open = false }
    }
}

@Composable
internal fun mathInline(tex: String): InlineTextContent? {
    val result = drawing("inline_math", tex) ?: return null
    val density = LocalDensity.current
    val bitmap = result.bitmap
    if (bitmap != null) {
        val slot = with(density) {
            Placeholder(bitmap.width.toSp(), bitmap.height.toSp(), PlaceholderVerticalAlign.TextCenter)
        }
        return InlineTextContent(slot) { Image(bitmap.asImageBitmap(), tex, Modifier.fillMaxSize()) }
    }
    val message = "$tex (${result.error})"
    val style = MaterialTheme.typography.labelSmall
    val width = with(density) { (style.fontSize.toPx() * 16).toInt() }
    val size = rememberTextMeasurer().measure(message, style, constraints = Constraints(maxWidth = width)).size
    val slot = with(density) {
        Placeholder(size.width.toSp(), size.height.toSp(), PlaceholderVerticalAlign.TextCenter)
    }
    return InlineTextContent(slot) { Text(message, style = style, color = MaterialTheme.colorScheme.error) }
}
