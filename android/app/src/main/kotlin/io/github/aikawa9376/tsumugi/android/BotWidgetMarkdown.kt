package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BlockKind
import io.github.aikawa9376.tsumugi.core.MarkdownBlock
import io.github.aikawa9376.tsumugi.core.Span
import io.github.aikawa9376.tsumugi.core.TableRow

private const val MAX_LINES = 64

internal data class WidgetLine(
    val parts: List<Span>,
    val heading: Int = 0,
    val quote: Int = 0,
    val indent: Int = 0,
    val code: Boolean = false,
    val rule: Boolean = false,
) {
    val text get() = parts.joinToString("") { it.text }
}

private fun plain(text: String) = Span(text, false, false, false, false, null, null)

private fun MarkdownBlock.line(limit: Int): WidgetLine {
    val parts = mutableListOf<Span>()
    var left = limit
    fun add(span: Span) {
        if (left <= 0 || span.text.isEmpty()) return
        val text = span.text
        parts += if (text.length <= left) span else {
            val end = (left - 1).let { if (it > 0 && text[it - 1].isHighSurrogate()) it - 1 else it }
            span.copy(text = text.take(end) + "…")
        }
        left -= text.length
    }
    fun row(row: TableRow, header: Boolean) {
        for ((index, cell) in row.cells.withIndex()) {
            if (left <= 0) break
            if (index > 0) add(plain(" │ "))
            for (span in cell.spans) add(if (header) span.copy(bold = true) else span)
        }
    }
    marker?.let { add(plain("$it ")) }
    when (val body = kind) {
        is BlockKind.Paragraph -> body.spans.forEach(::add)
        is BlockKind.Heading -> body.spans.forEach(::add)
        is BlockKind.Math -> add(plain(body.tex))
        is BlockKind.Code -> add(plain(body.text.trimEnd('\n')))
        is BlockKind.Table -> {
            row(body.header, true)
            for (cells in body.rows) {
                if (left <= 0) break
                add(plain("\n"))
                row(cells, false)
            }
        }
        BlockKind.Rule -> add(plain("────────"))
    }
    return WidgetLine(
        parts, (kind as? BlockKind.Heading)?.level?.toInt() ?: 0, quote.toInt(), indent.toInt(),
        code = kind is BlockKind.Code, rule = kind == BlockKind.Rule,
    )
}

internal fun widgetLines(cache: WidgetCache, fallback: String, parse: (String) -> List<MarkdownBlock>): List<WidgetLine> {
    fun single(text: String) = listOf(WidgetLine(listOf(plain(text.take(REPLY_MOST)))))
    val reply = cache.reply ?: cache.previous?.let(::widgetReply) ?: return single(fallback)
    val source = (cache.markdown ?: cache.previous)?.takeIf { it.isNotBlank() } ?: return single(reply)
    val blocks = parse(source.take(REPLY_MOST))
    if (blocks.isEmpty()) return single(reply)
    var left = REPLY_MOST
    return buildList {
        for ((index, block) in blocks.withIndex()) {
            if (index == MAX_LINES - 1 && blocks.size > MAX_LINES) {
                add(WidgetLine(listOf(plain("…"))))
                break
            }
            val line = block.line(left)
            add(line)
            left -= line.text.length + 1
            if (left <= 0) break
        }
    }
}
