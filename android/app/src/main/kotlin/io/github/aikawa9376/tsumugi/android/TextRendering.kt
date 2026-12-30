package io.github.aikawa9376.tsumugi.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import io.github.aikawa9376.tsumugi.core.BlockKind
import io.github.aikawa9376.tsumugi.core.DiffKind
import io.github.aikawa9376.tsumugi.core.DiffLine
import io.github.aikawa9376.tsumugi.core.MarkdownBlock
import io.github.aikawa9376.tsumugi.core.Span
import io.github.aikawa9376.tsumugi.core.TableRow
import io.github.aikawa9376.tsumugi.core.Token
import io.github.aikawa9376.tsumugi.core.TokenKind
import io.github.aikawa9376.tsumugi.core.highlight
import io.github.aikawa9376.tsumugi.core.markdown
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

private const val MiB = 1024L * 1024L

private data class CodeKey(val text: String, val language: String?, val colors: ConversationColors)
private data class DiffKey(val lines: List<DiffLine>, val colors: ConversationColors)

private val markdownCache = RenderCache<String, List<MarkdownBlock>>(4 * MiB) { text, blocks ->
    128 + text.estimatedBytes() + blocks.sumOf { block ->
        128 + block.marker.estimatedBytes() + when (val kind = block.kind) {
            is BlockKind.Paragraph -> kind.spans.sumOf(Span::estimatedBytes)
            is BlockKind.Heading -> kind.spans.sumOf(Span::estimatedBytes)
            is BlockKind.Math -> kind.tex.estimatedBytes()
            is BlockKind.Code -> kind.text.estimatedBytes() + kind.language.estimatedBytes()
            is BlockKind.Table -> 8L * kind.align.size + kind.header.estimatedBytes() +
                kind.rows.sumOf(TableRow::estimatedBytes)
            BlockKind.Rule -> 0L
        }
    }
}

private val codeCache = RenderCache<CodeKey, AnnotatedString>(2 * MiB) { key, code ->
    128 + key.text.estimatedBytes() + key.language.estimatedBytes() + code.estimatedBytes()
}

private val diffCache = RenderCache<DiffKey, List<AnnotatedString>>(2 * MiB) { key, code ->
    128 + key.lines.sumOf { 64 + it.text.estimatedBytes() + it.language.estimatedBytes() } +
        code.sumOf(AnnotatedString::estimatedBytes)
}

private fun String?.estimatedBytes(): Long = if (this == null) 0 else 32 + 2L * length
private fun Span.estimatedBytes(): Long = 64 + text.estimatedBytes() + link.estimatedBytes()
private fun TableRow.estimatedBytes(): Long = 64 + cells.sumOf { 64 + it.spans.sumOf(Span::estimatedBytes) }
private fun AnnotatedString.estimatedBytes(): Long = 64 + text.estimatedBytes() + 256L * spanStyles.size

@Composable
private fun <Key, Value : Any> rememberRendered(
    cache: RenderCache<Key, Value>,
    key: Key,
    render: suspend CoroutineScope.() -> Value,
): Value? {
    // Fresh state prevents a previous result from appearing when the input changes.
    val result = remember(cache, key) { mutableStateOf(cache[key]) }
    if (result.value == null) {
        LaunchedEffect(result) {
            result.value = withContext(Dispatchers.Default) {
                cache[key] ?: render().also { cache.put(key, it) }
            }
        }
    }
    return result.value
}

@Composable
internal fun rememberMarkdown(text: String): List<MarkdownBlock>? =
    rememberRendered(markdownCache, text) { markdown(text) }

/** `tokens` as one string, each coloured by `colors`; their text is the code unchanged. */
internal fun codeString(tokens: List<Token>, colors: ConversationColors): AnnotatedString =
    buildAnnotatedString {
        for (token in tokens) {
            val color = colors.of(token.kind)
            if (color == null) append(token.text) else withStyle(SpanStyle(color = color)) { append(token.text) }
        }
    }

private fun renderCode(key: CodeKey): AnnotatedString =
    codeString(highlight(key.text, key.language), key.colors)

@Composable
internal fun rememberCode(text: String, language: String?): AnnotatedString {
    val key = CodeKey(text, language, LocalConversationColors.current)
    return rememberRendered(codeCache, key) { renderCode(key) } ?: remember(text) { AnnotatedString(text) }
}

internal fun DiffLine.displayText(): String =
    if (kind == DiffKind.GAP) text.ifEmpty { "⋯" } else text

/** Coloured strings in diff order, or null while the plain lines should be shown. */
@Composable
internal fun rememberDiffCode(lines: List<DiffLine>): List<AnnotatedString>? {
    val colors = LocalConversationColors.current
    return rememberRendered(diffCache, DiffKey(lines, colors)) {
        lines.map { line ->
            ensureActive()
            if (line.kind == DiffKind.GAP) {
                codeString(listOf(Token(TokenKind.COMMENT, line.displayText())), colors)
            } else {
                val key = CodeKey(line.text, line.language, colors)
                codeCache[key] ?: renderCode(key).also { codeCache.put(key, it) }
            }
        }
    }
}
