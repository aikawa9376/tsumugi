package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ContactSheetTest {
    private fun grids(width: Int, height: Int) = (1..9).joinToString(" ") { count ->
        val layout = sheetLayout(count, width, height)
        assertTrue("$count frames of $width×$height", maxOf(layout.width, layout.height) <= 2048)
        "${layout.columns}x${layout.rows}"
    }

    @Test
    fun the_grid_shows_the_frames_of_every_shape_as_large_as_it_can() {
        val table = listOf(
            (9000 to 19500) to "1x1 2x1 3x1 4x1 3x2 3x2 4x2 4x2 5x2",
            (16000 to 10000) to "1x1 1x2 2x2 2x2 2x3 2x3 2x4 2x4 3x3",
            (30000 to 10000) to "1x1 1x2 1x3 1x4 1x5 2x3 2x4 2x4 2x5",
            (10000 to 10000) to "1x1 2x1 2x2 2x2 3x2 3x2 3x3 3x3 3x3",
        )
        for ((size, grid) in table) assertEquals("$size", grid, grids(size.first, size.second))
    }

    @Test
    fun a_wider_strip_than_three_to_one_still_fits() {
        grids(50000, 1000)
        grids(1000, 50000)
    }

    @Test
    fun tiles_are_sized_to_the_sheet_in_whole_pixels() {
        val layout = sheetLayout(6, 1080, 2340)
        assertEquals(3 to 2, layout.columns to layout.rows)
        assertEquals(442 to 957, layout.tileWidth to layout.tileHeight)
        assertEquals(1382 to 2046, layout.width to layout.height)
        assertEquals(16 to 48, layout.tileLeft(0) to layout.tileTop(0))
        assertEquals(16 + 442 + 12 to 48 + 28 + 957 + 12, layout.tileLeft(4) to layout.tileTop(4))
    }

    @Test
    fun a_frame_is_never_enlarged_beyond_its_source() {
        val layout = sheetLayout(4, 320, 240)
        assertEquals(320 to 240, layout.tileWidth to layout.tileHeight)
    }

    @Test
    fun a_smaller_sheet_keeps_within_its_edge() {
        for (edge in listOf(1600, 1280)) {
            val layout = sheetLayout(6, 1080, 2340, edge)
            assertTrue(maxOf(layout.width, layout.height) <= edge)
        }
    }

    @Test
    fun a_time_is_told_in_minutes_seconds_and_tenths() {
        assertEquals("00:00.0", frameStamp(0))
        assertEquals("00:01.2", frameStamp(1299))
        assertEquals("00:08.4", frameStamp(8400))
        assertEquals("01:00.0", frameStamp(60_000))
        assertEquals("100:00.0", frameStamp(6_000_000))
    }

    @Test
    fun a_short_video_is_sampled_less_often_than_a_long_one_from_its_start_to_its_end() {
        assertEquals(12, candidateTimes(1000).size)
        assertEquals(18, candidateTimes(10_000).size)
        assertEquals(24, candidateTimes(60_000).size)
        val times = candidateTimes(60_000)
        assertEquals(0L, times.first())
        assertEquals(59_900L, times.last())
        assertEquals(times.sorted(), times)
        assertEquals(listOf(0L), candidateTimes(50))
    }

    @Test
    fun a_shorter_video_gets_fewer_frames() {
        assertEquals(4, mostFrames(1500))
        assertEquals(6, mostFrames(3000))
        assertEquals(9, mostFrames(8000))
        assertEquals(9, mostFrames(600_000))
    }

    private fun shade(value: Int) = IntArray(16) { (0xFF shl 24) or (value shl 16) or (value shl 8) or value }

    @Test
    fun a_change_of_a_part_of_the_screen_counts_and_a_blinking_cursor_does_not() {
        val still = IntArray(32 * 32) { 0x141414 }
        val menu = still.copyOf().also { it.fill(0x202020, 0, 64) }
        val cursor = still.copyOf().also { it[0] = 0x3C3C3C }

        assertEquals(12.0, frameDifference(still, menu), 0.0)
        assertEquals(listOf(0), chooseFrames(listOf(still, cursor, still), 9))
    }

    @Test
    fun frames_differ_by_the_mean_of_their_channels() {
        assertEquals(0.0, frameDifference(shade(10), shade(10)), 0.0)
        assertEquals(20.0, frameDifference(shade(10), shade(30)), 0.0)
        assertEquals(255.0, frameDifference(shade(0), IntArray(4)), 0.0)
    }

    @Test
    fun frames_that_look_the_same_appear_once() {
        assertEquals(listOf(0), chooseFrames(List(12) { shade(50) }, 9))
        assertEquals(listOf(0, 3), chooseFrames(listOf(shade(0), shade(0), shade(1), shade(90), shade(90)), 9))
        assertEquals(emptyList<Int>(), chooseFrames(emptyList(), 9))
    }

    @Test
    fun a_slow_change_is_not_dropped_as_sameness() {
        assertEquals(listOf(0, 3), chooseFrames((0..4).map { shade(it) }, 9))
    }

    @Test
    fun the_first_the_last_and_the_largest_changes_are_kept_in_order() {
        // Steps of 10, with jumps into frames 3 and 8.
        val values = listOf(0, 10, 20, 100, 110, 120, 130, 140, 220, 230, 240)
        val chosen = chooseFrames(values.map(::shade), 4)
        assertEquals(listOf(0, 3, 8, 10), chosen)
    }

    @Test
    fun no_more_frames_are_chosen_than_asked_for() {
        val chosen = chooseFrames((0 until 24).map { shade(it * 10) }, 9)
        assertEquals(9, chosen.size)
        assertEquals(0, chosen.first())
        assertEquals(23, chosen.last())
        assertEquals(chosen.sorted().distinct(), chosen)
    }

    @Test
    fun a_caption_is_never_smaller_than_fourteen_pixels_and_drops_its_number_when_narrow() {
        assertEquals(14, captionTextSize(100))
        assertEquals(15, captionTextSize(400))
        assertEquals(16, captionTextSize(800))
        assertEquals("#2" to "00:01.0", frameCaption(1, 1000, 170))
        assertEquals(null to "00:01.0", frameCaption(1, 1000, 169))
    }

    @Test
    fun the_summary_drops_the_size_on_a_narrow_sheet() {
        assertEquals("6 frames · 00:08.4" to "1080×2340 · left → right", sheetSummary(6, 8400, 1080, 2340, 480))
        assertNull(sheetSummary(6, 8400, 1080, 2340, 479).second)
    }

    @Test
    fun the_sheet_is_encoded_smaller_step_by_step_until_it_fits() {
        val tried = mutableListOf<SheetEncoding>()
        val found = firstFitting(10) { step ->
            tried += step
            ByteArray(if (step == SheetEncoding(1600, 86)) 10 else 11)
        }
        assertEquals(SheetEncoding(1600, 86), found?.first)
        assertEquals(
            listOf(null, 86, 80, 74).map { SheetEncoding(2048, it) } +
                listOf(null, 86).map { SheetEncoding(1600, it) },
            tried,
        )
    }

    @Test
    fun a_sheet_that_never_fits_is_given_up() {
        var tries = 0
        assertNull(firstFitting(1) { tries++; ByteArray(2) })
        assertEquals(12, tries)
    }

    @Test
    fun a_sheet_that_fits_at_once_is_png() {
        val found = firstFitting(5) { ByteArray(5) { 1 } }
        assertEquals(SheetEncoding(2048, null), found?.first)
        assertArrayEquals(ByteArray(5) { 1 }, found?.second)
    }
}
