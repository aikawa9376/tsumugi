package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.BotPicture
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class BotPicturesTest {
    @get:Rule val folder = TemporaryFolder()
    private val first = "a".repeat(64)
    private val next = "b".repeat(64)

    @Test fun symbolsScaleWithThePicture() {
        val sizes = listOf(BOT_ICON_INLINE_DP, BOT_ICON_TITLE_DP, BOT_ICON_LIST_DP, BOT_ICON_PREVIEW_DP)
        assertEquals(listOf(24, 28, 36, 44), sizes)
        assertEquals(listOf(16, 18, 24, 29), sizes.map(::botSymbolDp))
    }

    @Test fun eachSurfaceUsesItsPictureSize() {
        val sources = File("src/main/kotlin").walk().filter { it.extension == "kt" }.associateBy { it.nameWithoutExtension }
        val sizes = Regex("BOT_ICON_([A-Z]+)_DP")
        for ((file, expected) in mapOf(
            "Sessions" to listOf("LIST", "INLINE", "TITLE"),
            "CatchUp" to listOf("INLINE", "LIST", "INLINE"),
            "BotWidgets" to listOf("INLINE"),
            "BotVoiceActivity" to listOf("TITLE"),
            "BotWidgetConfigActivity" to listOf("LIST"),
            "ProjectDetailScreen" to List(5) { "LIST" },
            "ProjectResources" to listOf("LIST", "LIST"),
            "Report" to listOf("LIST"),
            "BotEditor" to listOf("PREVIEW"),
        )) {
            assertEquals(file, expected, sizes.findAll(sources.getValue(file).readText()).map { it.groupValues[1] }.toList())
        }
        val picture = File("src/main/res/layout/widget_bot.xml").readText()
            .substringAfter("@+id/widget_picture").substringBefore("/>")
        for (axis in listOf("width", "height")) {
            assertTrue(picture.contains("""android:layout_$axis="${BOT_ICON_INLINE_DP}dp""""))
        }
    }

    @Test fun smallSymbolsMatchDesktopAtTheDisplayedSize() {
        assertEquals(listOf(12, 15, 14, 16, 24), listOf(16, 20, 21, 24, 36).map(::botSymbolDp))
    }

    @Test fun sharedPicturesSurviveRestartAndDisappearWhenNoBotNamesThem() {
        val root = folder.newFolder()
        val files = PictureFiles(root)
        val calls = mutableListOf<String>()
        fun read(hash: String) = byteArrayOf(1).also { calls.add(hash) }
        files.sync("one", "g", listOf(first, first), ::read)
        files.sync("one", "g", listOf(first), ::read)
        files.sync("two", "g", listOf(first), ::read)
        val restarted = PictureFiles(root)
        restarted.sync("one", "new", listOf(first)) { error("already saved") }
        restarted.sync("one", "new", listOf(next), ::read)
        assertEquals(listOf(first, first, next), calls)
        assertTrue(restarted.file("two", first).exists())
        assertTrue(!restarted.file("one", first).exists())
        restarted.sync("one", "new", emptyList(), ::read)
        assertTrue(!restarted.file("one", next).exists())
    }

    @Test fun aFailedReadWaitsForReconnectAndStorageIsBounded() {
        val files = PictureFiles(folder.newFolder(), limit = 3)
        files.sync("m", "old", listOf(first)) { null }
        files.sync("m", "old", listOf(first)) { error("no polling") }
        files.sync("m", "new", listOf(first)) { byteArrayOf(1, 2) }
        assertTrue(files.file("m", first).exists())
        files.sync("m", "new", listOf(first, next)) { byteArrayOf(3, 4) }
        assertTrue(files.file("m", first).length() + files.file("m", next).length() <= 3)
    }

    @Test fun widgetAndNotificationUseTheSameSmallSquareAndSuppliedThemeColours() {
        val picture = BotPicture("👩‍💻", 0x010203u, 0x040506u, null)
        assertEquals(0xff010203.toInt(), picture.ink(false))
        assertEquals(0xff040506.toInt(), picture.ink(true))
        assertTrue(picture.paths.isEmpty())
        assertTrue(!picture.filled)
        assertTrue(PICTURE_PX in 1..128)
        assertTrue(PICTURE_PX * PICTURE_PX * 4 <= 65536)
        assertEquals(PictureCrop(512, 256, 128, 0), pictureCrop(4000, 2000))
        assertEquals(PictureCrop(256, 512, 0, 128), pictureCrop(2000, 4000))
        assertEquals(PictureCrop(256, 256, 0, 0), pictureCrop(20, 20))
    }

    @Test fun roleShapesMatchDesktopGeometryAndSurviveOfflineCacheIncludingLegacyEntries() {
        assertEquals(36, BOT_TILE_ALPHA)
        assertEquals(0.2f, BOT_TILE_CORNER_RATIO, 0.0001f)
        assertEquals(0.72f, BOT_ICON_RATIO, 0.0001f)
        val transform = shapeTransform(PICTURE_PX.toFloat())
        assertEquals(17.92f, transform.offset, 0.01f)
        assertEquals(3.84f, transform.scale, 0.01f)
        assertEquals(2f, transform.strokeWidth, 0.0001f)

        val filled = BotPicture("★", 0x80651cu, 0xd1bb7bu, first, paths = listOf("M8 7z"), filled = true)
        assertEquals(filled, filled.toSavedRecord().toBotPicture())

        val stroked = BotPicture("✓", 0x327054u, 0x85af9bu, null, paths = listOf("M5 12l5 5l10 -10"), filled = false)
        assertEquals(stroked, stroked.toSavedRecord().toBotPicture())

        val legacy = SavedPictureRecord("★", 0x80651c, 0xd1bb7b, "not-a-hash").toBotPicture()
        assertEquals(BotPicture("★", 0x80651cu, 0xd1bb7bu, null), legacy)
    }
}
