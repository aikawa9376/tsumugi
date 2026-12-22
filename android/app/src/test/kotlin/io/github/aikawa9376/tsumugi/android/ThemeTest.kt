package io.github.aikawa9376.tsumugi.android

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeTest {
    private val themes = listOf(
        Triple("light", light, lightKindColors),
        Triple("dark", dark, darkKindColors),
    )

    private fun contrast(a: Color, b: Color): Float {
        val (low, high) = listOf(a.luminance(), b.luminance()).sorted()
        return (high + 0.05f) / (low + 0.05f)
    }

    private fun surfaces(colors: ColorScheme) = mapOf(
        "background" to colors.background,
        "surface" to colors.surface,
        "surfaceContainerLow" to colors.surfaceContainerLow,
        "surfaceContainer" to colors.surfaceContainer,
        "surfaceContainerHigh" to colors.surfaceContainerHigh,
        "secondaryContainer" to colors.secondaryContainer,
    )

    @Test
    fun every_kind_has_a_colour_of_its_own_in_both_themes() {
        for ((name, _, kinds) in themes) {
            assertEquals(name, Kind.entries.size, Kind.entries.map(kinds::of).toSet().size)
        }
    }

    @Test
    fun a_kind_s_icon_stands_out_three_to_one_from_every_surface_it_lies_on() {
        for ((name, colors, kinds) in themes) for (kind in Kind.entries) {
            val hue = kinds.of(kind)
            for ((surface, color) in surfaces(colors)) {
                assertTrue("$name $kind on $surface: ${contrast(hue, color)}", contrast(hue, color) >= 3f)
            }
        }
    }

    @Test
    fun a_kind_s_icon_stands_out_three_to_one_from_its_own_tile() {
        for ((name, colors, kinds) in themes) for (kind in Kind.entries) {
            val hue = kinds.of(kind)
            for (under in listOf(colors.background, colors.surface)) {
                val tile = hue.copy(alpha = KIND_TINT).compositeOver(under)
                assertTrue("$name $kind on its tile: ${contrast(hue, tile)}", contrast(hue, tile) >= 3f)
            }
        }
    }

    @Test
    fun a_count_reads_on_the_colour_of_its_badge() {
        for ((name, colors, kinds) in themes) for (kind in Kind.entries) {
            assertTrue("$name $kind", contrast(colors.surface, kinds.of(kind)) >= 3f)
        }
    }
}
