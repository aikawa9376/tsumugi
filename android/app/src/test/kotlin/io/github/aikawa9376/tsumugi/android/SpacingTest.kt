package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.unit.dp
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The steps every gap, padding and margin of the app is taken from: the desktop's, and one wider for a phone's sections. */
private val SCALE = setOf(0, 1, 2, 4, 6, 8, 12, 16, 24)

/** The sizes an icon is drawn at. */
private val ICONS = setOf(16, 18, 20, 24)

class SpacingTest {
    @Test
    fun session_tabs_keep_a_full_width_and_fit_the_phone_bar() {
        with(TsumugiSpacing) {
            assertEquals(48.dp, touchTarget)
            assertEquals(44.dp, sessionBarHeight + tight)
            assertEquals(4.dp, (sessionBarHeight - pageSelectionSize) / 2)
        }
    }

    private val sources = File("src/main/kotlin").walk().filter { it.extension == "kt" }.toList()

    /** Every `N.dp` within the brackets that follow [call], with where it stands. */
    private fun sizes(call: Regex): List<Pair<String, Double>> = sources.flatMap { file ->
        val text = file.readText()
        call.findAll(text).flatMap { found ->
            var depth = 1
            var end = found.range.last + 1
            while (depth > 0) {
                when (text[end++]) {
                    '(' -> depth++
                    ')' -> depth--
                }
            }
            val line = text.take(found.range.first).count { it == '\n' } + 1
            Regex("""([\d.]+)\.dp""").findAll(text.substring(found.range.last + 1, end - 1))
                .map { "${file.name}:$line" to it.groupValues[1].toDouble() }
        }
    }

    @Test
    fun every_gap_and_padding_is_a_step_of_the_one_scale() {
        val found = sizes(Regex("""\b(?:padding|spacedBy|PaddingValues)\("""))
        assertTrue("sources not found", found.size > 100)
        assertEquals(emptyList<Any>(), found.filter { (_, size) -> size !in SCALE.map(Int::toDouble) })
    }

    @Test
    fun every_icon_is_drawn_at_one_of_a_few_sizes() {
        val found = sizes(Regex("""\bWorkspaceIcon\([^\n]*?\bsize\("""))
        assertTrue("sources not found", found.size > 20)
        assertEquals(emptyList<Any>(), found.filter { (_, size) -> size !in ICONS.map(Int::toDouble) })
    }
}
