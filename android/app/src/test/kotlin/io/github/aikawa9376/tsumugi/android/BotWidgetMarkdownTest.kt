package io.github.aikawa9376.tsumugi.android

import android.text.ParcelableSpan
import io.github.aikawa9376.tsumugi.core.BlockKind
import io.github.aikawa9376.tsumugi.core.MarkdownBlock
import io.github.aikawa9376.tsumugi.core.Span
import io.github.aikawa9376.tsumugi.core.TableCell
import io.github.aikawa9376.tsumugi.core.TableRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BotWidgetMarkdownTest {
    private val cache = WidgetCache(WidgetConfig("", "", "", "", ""), WidgetState.Idle, "plain", 0, markdown = "raw")
    private fun span(text: String) = Span(text, false, false, false, false, null, null)
    private fun block(kind: BlockKind) = MarkdownBlock(0u, 0u, null, kind)
    private fun lines(vararg blocks: MarkdownBlock) = widgetLines(cache, "empty") {
        assertEquals("raw", it)
        blocks.toList()
    }

    @Test
    fun missing_replies_and_old_caches_never_parse() {
        fun plain(value: WidgetCache, fallback: String) =
            widgetLines(value, fallback) { error("unexpected parse") }.single().text
        assertEquals("empty", plain(cache.copy(reply = null), "empty"))
        assertEquals("offline", plain(cache.copy(reply = null), "offline"))
        assertEquals("plain", plain(cache.copy(markdown = null), "empty"))
    }

    @Test
    fun headings_and_inline_styles_survive_inside_nested_quoted_lists() {
        val rich = Span("link", true, true, true, true, "https://example.org", null)
        val heading = MarkdownBlock(2u, 3u, "1.", BlockKind.Heading(2u, listOf(rich)))
        val paragraph = MarkdownBlock(0u, 1u, "•", BlockKind.Paragraph(listOf(span("item"))))
        val (first, second) = lines(heading, paragraph)
        assertEquals("1. link", first.text)
        assertEquals(2, first.heading)
        assertEquals(2, first.quote)
        assertEquals(3, first.indent)
        assertEquals(rich, first.parts.last())
        assertEquals("• item", second.text)
    }

    @Test
    fun code_keeps_spaces_and_tables_separate_columns_and_emphasize_headers() {
        fun row(vararg cells: String) = TableRow(cells.map { TableCell(listOf(span(it))) })
        val (code, table, rule) = lines(
            block(BlockKind.Code("kt", "  val x")),
            block(BlockKind.Table(emptyList(), row("A", "B"), listOf(row("1", "2")))),
            block(BlockKind.Rule),
        )
        assertTrue(code.code)
        assertEquals("  val x", code.text)
        assertEquals("A │ B\n1 │ 2", table.text)
        assertTrue(table.parts.first().bold)
        assertTrue(!table.parts.last().bold)
        assertTrue(rule.rule)
    }

    @Test
    fun the_last_line_reports_omitted_blocks_and_large_blocks_are_bounded() {
        val rules = List(65) { block(BlockKind.Rule) }
        val result = lines(*rules.toTypedArray())
        assertEquals(64, result.size)
        assertEquals("…", result.last().text)
        assertTrue(lines(*rules.take(64).toTypedArray()).last().rule)
        val huge = "x".repeat(5000)
        val header = TableRow(listOf(TableCell(listOf(span(huge)))))
        for (kind in listOf(BlockKind.Code(null, huge), BlockKind.Table(emptyList(), header, emptyList()))) {
            val text = lines(block(kind)).single().text
            assertEquals(4000, text.length)
            assertTrue(text.endsWith("…"))
        }
    }

    @Test
    fun every_widget_decoration_can_cross_the_launcher_boundary() {
        val widgetSpanTypes = java.io.File("src/main/kotlin").walk().single { it.name == "BotWidgetSpans.kt" }
            .readLines().filter { it.startsWith("import android.text.style.") }
            .map { Class.forName(it.removePrefix("import ").replace("LeadingMarginSpan", "LeadingMarginSpan\$Standard")) }
        assertTrue(widgetSpanTypes.isNotEmpty())
        for (type in widgetSpanTypes) assertTrue(type.name, ParcelableSpan::class.java.isAssignableFrom(type))
    }
}
