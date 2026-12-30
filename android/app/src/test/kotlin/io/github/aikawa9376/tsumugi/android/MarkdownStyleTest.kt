package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextDecoration
import io.github.aikawa9376.tsumugi.core.AlertKind
import org.junit.Assert.assertEquals
import org.junit.Test

class MarkdownStyleTest {
    @Test
    fun headingsAndInlineCodeUseKindColorsInBothThemes() {
        for (kinds in listOf(lightKindColors, darkKindColors)) {
            val muted = Color.Unspecified
            assertEquals(
                listOf(kinds.session, kinds.port, kinds.repo, kinds.project, muted, muted),
                (1..6).map { headingColor(it, kinds, muted) },
            )
            assertEquals(kinds.session, inlineColor(kinds, linked = true, code = true))
            assertEquals(kinds.session, inlineColor(kinds, linked = true, code = false))
            assertEquals(kinds.project, inlineColor(kinds, linked = false, code = true))
        }
    }

    @Test
    fun struckLinksKeepBothDecorations() {
        val decoration = linkDecoration(true)
        assertEquals(true, decoration.contains(TextDecoration.LineThrough))
        assertEquals(true, decoration.contains(TextDecoration.Underline))
    }

    @Test
    fun alertsUseDistinctSemanticColors() {
        val status = lightStatusColors
        val kinds = lightKindColors
        assertEquals(
            listOf(status.working.content, status.done.content, kinds.bot, status.attention.content, status.error.content),
            listOf(AlertKind.NOTE, AlertKind.TIP, AlertKind.IMPORTANT, AlertKind.WARNING, AlertKind.CAUTION)
                .map { alertStyle(it, status, kinds).palette.content },
        )
    }
}
