package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.BlockKind
import io.github.aikawa9376.tsumugi.core.ColumnAlign
import io.github.aikawa9376.tsumugi.core.MarkdownBlock
import io.github.aikawa9376.tsumugi.core.Span
import io.github.aikawa9376.tsumugi.core.TableRow
import io.github.aikawa9376.tsumugi.core.Token
import io.github.aikawa9376.tsumugi.core.highlight
import io.github.aikawa9376.tsumugi.core.markdown

private val ListMarkerWidth = 24.dp
private val ListIndent = 16.dp

internal class IssueLinks(val numbers: Set<ULong>, val open: (ULong) -> Unit)

internal val LocalIssueLinks = compositionLocalOf { IssueLinks(emptySet()) {} }

/** Whether tapping `url` can be handed to Android: a page or a mail address. */
internal fun isOpenable(url: String): Boolean {
    val scheme = url.substringBefore(':', "").lowercase()
    return url.contains(':') && scheme in setOf("http", "https", "mailto")
}

/** `tokens` as one string, each coloured by `colors`; their text is the code unchanged. */
internal fun codeString(tokens: List<Token>, colors: ConversationColors): AnnotatedString =
    buildAnnotatedString {
        for (token in tokens) {
            val color = colors.of(token.kind)
            if (color == null) append(token.text) else withStyle(SpanStyle(color = color)) { append(token.text) }
        }
    }

/** `text` as code of `language`, coloured; one string of its own colour when the language is not known. */
@Composable
internal fun rememberCode(text: String, language: String?): AnnotatedString {
    val colors = LocalConversationColors.current
    return remember(text, language, colors) { codeString(highlight(text, language), colors) }
}

/** `spans` as one string, links tappable. */
@Composable
internal fun rememberSpans(spans: List<Span>, linkColor: Color, codeBackground: Color): AnnotatedString {
    val uri = LocalUriHandler.current
    val issueLinks = LocalIssueLinks.current
    val openIssue = rememberUpdatedState(issueLinks.open)
    return remember(spans, linkColor, codeBackground, uri, issueLinks.numbers) {
        val styles = TextLinkStyles(SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline))
        buildAnnotatedString {
            for (span in spans) {
                val style = SpanStyle(
                    fontWeight = if (span.bold) FontWeight.SemiBold else null,
                    fontStyle = if (span.italic) FontStyle.Italic else null,
                    textDecoration = if (span.strike) TextDecoration.LineThrough else null,
                    fontFamily = if (span.code) FontFamily.Monospace else null,
                    fontSize = if (span.code) 13.sp else TextUnit.Unspecified,
                    background = if (span.code) codeBackground else Color.Unspecified,
                )
                val link = span.link?.takeIf(::isOpenable)
                val number = span.issueNumber?.takeIf { it in issueLinks.numbers }
                val annotation = when {
                    link != null -> LinkAnnotation.Url(link, styles) {
                        try {
                            uri.openUri(link)
                        } catch (_: Exception) {
                            // No program takes the address; the text stays as it is.
                        }
                    }
                    number != null -> LinkAnnotation.Clickable("issue/$number", styles) { openIssue.value(number) }
                    else -> null
                }
                withStyle(style) {
                    if (annotation == null) append(span.text) else withLink(annotation) { append(span.text) }
                }
            }
        }
    }
}

/** What was said, read as Markdown, whose text can be selected across its blocks. */
@Composable
internal fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = LocalContentColor.current,
) {
    val blocks = remember(text) { markdown(text) }
    SelectionContainer(modifier) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (block in blocks) MarkdownBlockView(block, style, color)
        }
    }
}

@Composable
private fun MarkdownBlockView(block: MarkdownBlock, style: TextStyle, color: Color) {
    val colors = MaterialTheme.colorScheme
    val level = block.quote.toInt()
    val indent = block.indent.toInt()
    Quoted(level) {
        if (indent == 0) {
            MarkdownBody(block.kind, style, color)
        } else {
            Row(Modifier.padding(start = ListIndent * (indent - 1))) {
                Box(Modifier.width(ListMarkerWidth)) {
                    block.marker?.let { Text(it, style = style, color = colors.onSurfaceVariant) }
                }
                Box(Modifier.weight(1f)) { MarkdownBody(block.kind, style, color) }
            }
        }
    }
}

/** `content` set inside `depth` quotes, each with a bar beside it. */
@Composable
private fun Quoted(depth: Int, content: @Composable () -> Unit) {
    if (depth <= 0) {
        content()
        return
    }
    Row(Modifier.height(IntrinsicSize.Min)) {
        Box(
            Modifier.width(3.dp).fillMaxHeight()
                .background(MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(2.dp)),
        )
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) { Quoted(depth - 1, content) }
    }
}

@Composable
private fun MarkdownBody(kind: BlockKind, style: TextStyle, color: Color) {
    val colors = MaterialTheme.colorScheme
    val codeBackground = color.copy(alpha = 0.1f)
    when (kind) {
        is BlockKind.Paragraph ->
            Text(rememberSpans(kind.spans, colors.primary, codeBackground), style = style, color = color)
        is BlockKind.Heading -> {
            val heading = when (kind.level.toInt()) {
                1 -> MaterialTheme.typography.titleLarge
                2 -> MaterialTheme.typography.titleMedium
                else -> MaterialTheme.typography.titleSmall
            }
            Text(
                rememberSpans(kind.spans, colors.primary, codeBackground),
                style = heading,
                color = color,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
        is BlockKind.Code -> CodeBlock(kind.text, kind.language, color)
        is BlockKind.Table -> MarkdownTable(kind, style, color)
        BlockKind.Rule -> HorizontalDivider(Modifier.padding(vertical = 4.dp), color = colors.outlineVariant)
    }
}

/** Code in monospace, coloured by its language, scrolled sideways rather than wrapped. */
@Composable
internal fun CodeBlock(text: String, language: String?, color: Color, modifier: Modifier = Modifier) {
    val code = rememberCode(text, language)
    Column(
        modifier.fillMaxWidth().background(color.copy(alpha = 0.08f), RoundedCornerShape(8.dp)).padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (language != null) {
            Text(language, style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
        }
        Text(
            code,
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            style = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.5.sp, lineHeight = 18.sp),
            color = color,
            softWrap = false,
        )
    }
}

@Composable
private fun MarkdownTable(table: BlockKind.Table, style: TextStyle, color: Color) {
    val colors = MaterialTheme.colorScheme
    val border = colors.outlineVariant
    val columns = table.align.size.coerceAtLeast(table.header.cells.size)
    if (columns == 0) return
    val rows: List<TableRow> = listOf(table.header) + table.rows
    val maxCell = 240.dp
    Box(Modifier.horizontalScroll(rememberScrollState())) {
        // Laid out row by row as a grid: each column as wide as its widest cell, up to
        // [maxCell], and each row as tall as its tallest cell, so a cell that wraps
        // keeps the rest of its row beside it.
        Layout(
            content = {
                rows.forEachIndexed { row, cells ->
                    for (column in 0 until columns) {
                        val align = when (table.align.getOrNull(column)) {
                            ColumnAlign.CENTER -> TextAlign.Center
                            ColumnAlign.END -> TextAlign.End
                            else -> TextAlign.Start
                        }
                        val spans = cells.cells.getOrNull(column)?.spans.orEmpty()
                        val lastRow = row == rows.lastIndex
                        val lastColumn = column == columns - 1
                        Text(
                            rememberSpans(spans, colors.primary, color.copy(alpha = 0.1f)),
                            modifier = Modifier
                                .then(if (row == 0) Modifier.background(color.copy(alpha = 0.06f)) else Modifier)
                                .drawBehind {
                                    val w = 1.dp.toPx()
                                    if (!lastRow) drawRect(border, Offset(0f, size.height - w), Size(size.width, w))
                                    if (!lastColumn) drawRect(border, Offset(size.width - w, 0f), Size(w, size.height))
                                }
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                            style = style.copy(fontWeight = if (row == 0) FontWeight.SemiBold else null),
                            color = color,
                            textAlign = align,
                        )
                    }
                }
            },
            modifier = Modifier.border(1.dp, border, RoundedCornerShape(6.dp)),
        ) { measurables, _ ->
            val cap = maxCell.roundToPx()
            val widths = IntArray(columns) { column ->
                rows.indices.maxOf { row -> measurables[row * columns + column].maxIntrinsicWidth(Int.MAX_VALUE) }
                    .coerceAtMost(cap)
            }
            val heights = IntArray(rows.size) { row ->
                (0 until columns).maxOf { column -> measurables[row * columns + column].minIntrinsicHeight(widths[column]) }
            }
            val placeables = measurables.mapIndexed { index, cell ->
                val (row, column) = index / columns to index % columns
                cell.measure(Constraints.fixed(widths[column], heights[row]))
            }
            layout(widths.sum(), heights.sum()) {
                var y = 0
                for (row in rows.indices) {
                    var x = 0
                    for (column in 0 until columns) {
                        placeables[row * columns + column].place(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                }
            }
        }
    }
}
