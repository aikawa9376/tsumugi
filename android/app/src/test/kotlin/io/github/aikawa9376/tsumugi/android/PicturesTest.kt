package io.github.aikawa9376.tsumugi.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PicturesTest {
    @Test
    fun replacingAPictureFetchesBothSizesOnceAndDropsOldBytes() = kotlinx.coroutines.runBlocking {
        val store = PictureStore()
        var calls = 0
        val loader = PictureLoader("m", "s", store) { byteArrayOf((++calls).toByte()) }
        for (whole in listOf(false, true)) {
            val first = PictureKey("m", "s", "s.png", whole, 1uL)
            val next = first.copy(stamp = 2uL)
            val old = loader.bytes(first)
            assertArrayEquals(old, loader.bytes(first))
            val fresh = loader.bytes(next)
            assertArrayEquals(fresh, loader.bytes(next))
            assertNull(store.bytes[first])
        }
        assertEquals(4, calls)
    }

    @Test
    fun the_bytes_of_pictures_are_kept_until_they_outgrow_the_cache_and_the_oldest_go_first() {
        val cache = BytesCache<String, ByteArray>(maxBytes = 10) { it.size }
        cache.put("a", ByteArray(4))
        cache.put("b", ByteArray(4))
        assertArrayEquals(ByteArray(4), cache["a"]) // a is read again, so b is now the oldest
        cache.put("c", ByteArray(4))
        assertNull(cache["b"])
        assertArrayEquals(ByteArray(4), cache["a"])
        assertArrayEquals(ByteArray(4), cache["c"])
        // A picture larger than the whole cache is not kept at all.
        cache.put("big", ByteArray(11))
        assertNull(cache["big"])
        assertArrayEquals(ByteArray(4), cache["a"])
    }

    @Test
    fun a_zoomed_picture_can_be_moved_only_as_far_as_its_edges() {
        val view = Size(100f, 200f)
        assertEquals(Offset.Zero, clampPan(Offset(30f, 30f), view, scale = 1f))
        assertEquals(Offset(50f, 100f), clampPan(Offset(80f, 500f), view, scale = 2f))
        assertEquals(Offset(-50f, -100f), clampPan(Offset(-80f, -500f), view, scale = 2f))
        assertEquals(Offset(10f, -20f), clampPan(Offset(10f, -20f), view, scale = 2f))
    }

    @Test
    fun a_picture_is_decoded_no_larger_than_the_screen_asks_for() {
        assertEquals(1, sampleSizeFor(width = 1000, height = 800, maxEdge = 2048))
        assertEquals(2, sampleSizeFor(width = 4096, height = 3000, maxEdge = 2048))
        assertEquals(4, sampleSizeFor(width = 8192, height = 3000, maxEdge = 2048))
        assertEquals(1, sampleSizeFor(width = 0, height = 0, maxEdge = 2048))
    }

    @Test
    fun a_draft_thumbnail_is_decoded_near_its_box_and_a_small_picture_is_not_shrunk() {
        assertEquals(1, thumbnailSampleSize(width = 200, height = 120))
        assertEquals(1, thumbnailSampleSize(width = 511, height = 300))
        assertEquals(2, thumbnailSampleSize(width = 512, height = 300))
        assertEquals(8, thumbnailSampleSize(width = 1080, height = 2400))
        assertEquals(8, thumbnailSampleSize(width = 4032, height = 3024))
        assertEquals(32, thumbnailSampleSize(width = 8192, height = 3000))
        assertEquals(1, thumbnailSampleSize(width = -1, height = -1)) // a picture that cannot be read
    }

    @Test
    fun decodedThumbnailsEvictTheLeastRecentlyViewedByPixelBytes() {
        val cache = BytesCache<String, Pair<Int, Int>>(24) { (width, height) -> width * height * 4 }
        cache.put("a", 2 to 2)
        cache.put("b", 1 to 2)
        assertEquals(2 to 2, cache["a"])
        cache.put("c", 2 to 1)
        assertNull(cache["b"])
        assertEquals(2 to 2, cache["a"])
        cache.put("large", 3 to 3)
        assertNull(cache["large"])
        assertEquals(2 to 1, cache["c"])
    }

    @Test
    fun duplicateRowsShareOneEntryPerConversationAndSize() {
        val cache = BytesCache<PictureKey, Int>(8) { it }
        val key = PictureKey("m", "s", "path")
        cache.put(key, 4)
        cache.put(key.copy(session = "other"), 4)
        cache.put(key, 4)
        assertEquals(4, cache[key])
        assertEquals(4, cache[key.copy(session = "other")])
        assertNull(cache[key.copy(machine = "other")])
        assertNull(cache[key.copy(whole = true)])
    }
}
