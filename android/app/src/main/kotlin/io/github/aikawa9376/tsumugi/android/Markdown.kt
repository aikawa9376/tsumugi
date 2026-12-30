package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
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
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.aikawa9376.tsumugi.core.AlertKind
import io.github.aikawa9376.tsumugi.core.BlockKind
import io.github.aikawa9376.tsumugi.core.ColumnAlign
import io.github.aikawa9376.tsumugi.core.MarkdownBlock
import io.github.aikawa9376.tsumugi.core.SessionCodes
import io.github.aikawa9376.tsumugi.core.SessionDetail
import io.github.aikawa9376.tsumugi.core.SessionEntry
import io.github.aikawa9376.tsumugi.core.Span
import io.github.aikawa9376.tsumugi.core.TableRow
import io.github.aikawa9376.tsumugi.core.sessionLinks
import kotlinx.coroutines.delay

private val ListMarkerWidth = 24.dp
private val ListIndent = 16.dp

internal class IssueLinks(val numbers: Set<ULong>, val open: (ULong) -> Unit)

internal val LocalIssueLinks = compositionLocalOf { IssueLinks(emptySet()) {} }

/** The sessions whose codes link in the text drawn here, and what a tap on one's code does. */
internal class SessionLinks(val codes: SessionCodes, val open: (String) -> Unit)

internal val LocalSessionLinks = compositionLocalOf { SessionLinks(SessionCodes(emptyList(), emptyList())) {} }

/** The codes of the sessions listed, and those `detail`'s conversation quotes of sessions that ended. */
internal fun sessionCodes(sessions: List<SessionEntry>, detail: SessionDetail?): SessionCodes {
    val running = sessions.mapNotNull { it.code }
    return SessionCodes(running, detail?.endedCodes.orEmpty() - running.toSet())
}

/** Whether a code of `codes` is written anywhere in `spans`: most text has none and need not be looked through. */
internal fun mayLink(spans: List<Span>, codes: SessionCodes): Boolean =
    spans.any { span -> codes.running.any(span.text::contains) || codes.ended.any(span.text::contains) }

/** Whether tapping `url` can be handed to Android: a page or a mail address. */
internal fun isOpenable(url: String): Boolean {
    val scheme = url.substringBefore(':', "").lowercase()
    return url.contains(':') && scheme in setOf("http", "https", "mailto")
}

internal fun headingColor(level: Int, kinds: KindColors, muted: Color) = when (level) {
    1 -> kinds.session
    2 -> kinds.port
    3 -> kinds.repo
    4 -> kinds.project
    else -> muted
}

internal fun inlineColor(kinds: KindColors, linked: Boolean, code: Boolean) = when {
    linked -> kinds.session
    code -> kinds.project
    else -> Color.Unspecified
}

internal fun linkDecoration(strike: Boolean) =
    if (strike) TextDecoration.Underline + TextDecoration.LineThrough else TextDecoration.Underline

/** `spans` as one string, links tappable. */
@Composable
internal fun rememberSpans(spans: List<Span>): AnnotatedString {
    val kinds = LocalKindColors.current
    val codeBackground = MaterialTheme.colorScheme.surfaceContainerHigh
    val uri = LocalUriHandler.current
    val issueLinks = LocalIssueLinks.current
    val openIssue = rememberUpdatedState(issueLinks.open)
    val sessionLinks = LocalSessionLinks.current
    val openSession = rememberUpdatedState(sessionLinks.open)
    val endedColor = MaterialTheme.colorScheme.onSurfaceVariant
    return remember(spans, kinds, codeBackground, endedColor, uri, issueLinks.numbers, sessionLinks.codes) {
        val linkColor = inlineColor(kinds, linked = true, code = false)
        val normal = TextLinkStyles(SpanStyle(color = linkColor, textDecoration = linkDecoration(false)))
        val struck = TextLinkStyles(SpanStyle(color = linkColor, textDecoration = linkDecoration(true)))
        // Its underline is dotted, which no text decoration is: [SpansText] draws it.
        val endedStyles = TextLinkStyles(SpanStyle(color = endedColor))
        val codes = sessionLinks.codes
        val linked = if (mayLink(spans, codes)) sessionLinks(spans, codes) else spans
        buildAnnotatedString {
            for (span in linked) {
                val styles = if (span.strike) struck else normal
                val style = SpanStyle(
                    color = inlineColor(kinds, linked = false, code = span.code),
                    fontWeight = if (span.bold) FontWeight.SemiBold else null,
                    fontStyle = if (span.italic) FontStyle.Italic else null,
                    textDecoration = if (span.strike) TextDecoration.LineThrough else null,
                    fontFamily = if (span.code) FontFamily.Monospace else null,
                    fontSize = if (span.code) 13.sp else TextUnit.Unspecified,
                    background = if (span.code) codeBackground else Color.Unspecified,
                )
                val link = span.link?.takeIf(::isOpenable)
                val number = span.issueNumber?.takeIf { it in issueLinks.numbers }
                val session = span.session
                val annotation = when {
                    link != null -> LinkAnnotation.Url(link, styles) {
                        try {
                            uri.openUri(link)
                        } catch (_: Exception) {
                            // No program takes the address; the text stays as it is.
                        }
                    }
                    number != null -> LinkAnnotation.Clickable("issue/$number", styles) { openIssue.value(number) }
                    session != null -> LinkAnnotation.Clickable(
                        (if (session.ended) ENDED_LINK else "session/") + session.code,
                        if (session.ended) endedStyles else styles,
                    ) { openSession.value(session.code) }
                    else -> null
                }
                withStyle(style) {
                    when {
                        span.math && span.text.isNotEmpty() -> appendInlineContent(span.text, span.text)
                        annotation == null -> append(span.text)
                        else -> withLink(annotation) { append(span.text) }
                    }
                }
            }
        }
    }
}

private const val ENDED_LINK = "ended-session/"

/** The spans of [rememberSpans] drawn, the codes of sessions that ended underlined with dots. */
@Composable
private fun SpansText(
    spans: List<Span>,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    textAlign: TextAlign? = null,
) {
    val text = rememberSpans(spans)
    val inline = mutableMapOf<String, InlineTextContent>()
    for (span in spans) {
        if (span.math) mathInline(span.text)?.let { inline[span.text] = it }
    }
    val ended = remember(text) {
        text.getLinkAnnotations(0, text.length).filter { range ->
            (range.item as? LinkAnnotation.Clickable)?.tag?.startsWith(ENDED_LINK) == true
        }
    }
    if (ended.isEmpty()) {
        Text(text, modifier, style = style, color = color, inlineContent = inline, textAlign = textAlign)
        return
    }
    val dots = MaterialTheme.colorScheme.onSurfaceVariant
    var laid by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    val underlined = modifier.drawWithContent {
        drawContent()
        val layout = laid ?: return@drawWithContent
        val dot = 1.5.dp.toPx()
        for (range in ended) {
            val last = layout.getLineForOffset(range.end - 1)
            for (line in layout.getLineForOffset(range.start)..last) {
                val from = maxOf(range.start, layout.getLineStart(line))
                val to = minOf(range.end, layout.getLineEnd(line, visibleEnd = true))
                if (from >= to) continue
                val y = layout.getLineBaseline(line) + 2.dp.toPx()
                drawLine(
                    dots, Offset(layout.getBoundingBox(from).left, y), Offset(layout.getBoundingBox(to - 1).right, y),
                    strokeWidth = dot, pathEffect = PathEffect.dashPathEffect(floatArrayOf(dot, dot)),
                )
            }
        }
    }
    Text(text, underlined, style = style, color = color, inlineContent = inline, textAlign = textAlign, onTextLayout = { laid = it })
}

/** What was said, read as Markdown, whose text can be selected across its blocks. */
@Composable
internal fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = LocalContentColor.current,
) {
    val blocks = rememberMarkdown(text)
    SelectionContainer(modifier) {
        Column(Modifier.fillMaxWidth()) {
            if (blocks == null) {
                Text(text, style = style, color = color)
            } else {
                var index = 0
                while (index < blocks.size) {
                    val block = blocks[index]
                    if (index > 0) {
                        val gap = when {
                            block.kind is BlockKind.Heading -> TsumugiSpacing.xl
                            block.kind is BlockKind.Code || blocks[index - 1].kind is BlockKind.Code -> TsumugiSpacing.lg
                            block.indent.toInt() > 0 -> TsumugiSpacing.sm
                            else -> TsumugiSpacing.blockGap
                        }
                        Spacer(Modifier.height(gap))
                    }
                    val alert = block.alert
                    if (alert == null) {
                        MarkdownBlockView(block, style, color)
                        index++
                    } else {
                        val end = index + alert.blocks.toInt()
                        val group = blocks.subList(index, end)
                        AlertCard(alert.kind) {
                            for (part in group) MarkdownBlockView(part, style, color, inAlert = true)
                        }
                        index = end
                    }
                }
            }
        }
    }
}

internal class AlertStyle(val title: String, val icon: Int, val palette: StatusPalette)

internal fun alertStyle(kind: AlertKind, status: StatusColors, kinds: KindColors) = when (kind) {
    AlertKind.NOTE -> AlertStyle("Note", R.drawable.ic_info_circle, status.working)
    AlertKind.TIP -> AlertStyle("Tip", R.drawable.ic_check, status.done)
    AlertKind.IMPORTANT -> AlertStyle(
        "Important", R.drawable.ic_message_question, StatusPalette(kinds.bot.copy(alpha = 0.1f), kinds.bot),
    )
    AlertKind.WARNING -> AlertStyle("Warning", R.drawable.ic_alert_triangle, status.attention)
    AlertKind.CAUTION -> AlertStyle("Caution", R.drawable.ic_alert_triangle, status.error)
}

@Composable
private fun AlertCard(kind: AlertKind, content: @Composable () -> Unit) {
    val alert = alertStyle(kind, LocalStatusColors.current, LocalKindColors.current)
    val accent = alert.palette.content
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(alert.palette.container)
            .drawBehind { drawRect(accent, size = Size(3.dp.toPx(), size.height)) }
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WorkspaceIcon(alert.icon, Modifier.size(18.dp), tint = accent)
            Text(alert.title, color = accent, style = MaterialTheme.typography.titleSmall)
        }
        content()
    }
}

@Composable
private fun MarkdownBlockView(block: MarkdownBlock, style: TextStyle, base: Color, inAlert: Boolean = false) {
    val colors = MaterialTheme.colorScheme
    val level = block.quote.toInt() - if (inAlert) 1 else 0
    val color = if (level > 0 || block.checked == true) colors.onSurfaceVariant else base
    val indent = block.indent.toInt()
    val bar = colors.outlineVariant
    val quote = if (level <= 0) Modifier else Modifier.drawBehind {
        repeat(level) { drawRect(bar, Offset(it * 12.dp.toPx(), 0f), Size(3.dp.toPx(), size.height)) }
    }.padding(start = 12.dp * level)
    Column(quote) {
        if (indent == 0) {
            MarkdownBody(block.kind, style, color)
        } else {
            Row(Modifier.padding(start = ListIndent * (indent - 1))) {
                Box(Modifier.width(ListMarkerWidth)) {
                    block.marker?.let {
                        val markerColor = if (block.checked == true) LocalStatusColors.current.done.content else colors.onSurfaceVariant
                        Text(it, style = style, color = markerColor)
                    }
                }
                Box(Modifier.weight(1f)) { MarkdownBody(block.kind, style, color) }
            }
        }
    }
}

@Composable
private fun MarkdownBody(kind: BlockKind, style: TextStyle, color: Color) {
    val colors = MaterialTheme.colorScheme
    when (kind) {
        is BlockKind.Paragraph ->
            SpansText(kind.spans, style = style, color = color)
        is BlockKind.Heading -> {
            val heading = when (kind.level.toInt()) {
                1 -> MaterialTheme.typography.titleLarge
                2 -> MaterialTheme.typography.titleMedium
                else -> MaterialTheme.typography.titleSmall
            }
            SpansText(
                kind.spans,
                style = heading,
                color = headingColor(kind.level.toInt(), LocalKindColors.current, colors.onSurfaceVariant),
            )
            if (kind.level.toInt() <= 2) HorizontalDivider(color = colors.outlineVariant)
        }
        is BlockKind.Code -> if (kind.language == "mermaid") {
            DiagramBlock(kind.text) { CodeBlock(kind.text, kind.language, color) }
        } else {
            CodeBlock(kind.text, kind.language, color)
        }
        is BlockKind.Math -> MathBlock(kind.tex) { CodeBlock(kind.tex, "math", color) }
        is BlockKind.Table -> MarkdownTable(kind, style, color)
        BlockKind.Rule -> HorizontalDivider(Modifier.padding(vertical = 4.dp), color = colors.outlineVariant)
    }
}

/** Code in monospace, coloured by its language, scrolled sideways rather than wrapped. */
@Composable
internal fun CodeBlock(text: String, language: String?, color: Color, modifier: Modifier = Modifier) {
    val code = rememberCode(text, language)
    val colors = MaterialTheme.colorScheme
    val context = LocalContext.current
    val shape = RoundedCornerShape(8.dp)
    var copies by remember(text) { mutableStateOf(0) }
    LaunchedEffect(copies, text) {
        if (copies > 0) {
            delay(1500)
            copies = 0
        }
    }
    Column(modifier.fillMaxWidth().clip(shape).background(colors.surfaceContainerLowest)
        .border(1.dp, colors.outlineVariant, shape)) {
        DisableSelection {
            Row(
                Modifier.fillMaxWidth().background(colors.surfaceContainerHigh).padding(start = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(language.orEmpty(), Modifier.weight(1f), style = MaterialTheme.typography.labelSmall,
                    color = colors.onSurfaceVariant)
                TextButton(
                    onClick = {
                        copyToClipboard(context, text, "Code")
                        copies++
                    },
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    if (copies > 0) Text("Copied", color = LocalStatusColors.current.done.content)
                    else Text("Copy")
                }
            }
        }
        HorizontalDivider(color = colors.outlineVariant)
        Text(
            code,
            modifier = Modifier.horizontalScroll(rememberScrollState()).padding(12.dp),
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
                        val background = when {
                            row == 0 -> colors.surfaceContainerHigh
                            row % 2 == 0 -> colors.surfaceContainerLow
                            else -> Color.Transparent
                        }
                        val divider = if (row == 0) colors.outline else border
                        SpansText(
                            spans,
                            modifier = Modifier.background(background)
                                .drawBehind {
                                    val w = 1.dp.toPx()
                                    drawRect(divider, Offset(0f, size.height - w), Size(size.width, w))
                                }
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            style = style.copy(fontWeight = if (row == 0) FontWeight.SemiBold else null),
                            color = color,
                            textAlign = align,
                        )
                    }
                }
            },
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
