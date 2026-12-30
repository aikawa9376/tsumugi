package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DiagramRendererTest {
    @Test
    fun cachedPicturesDistinguishSourceLayoutAndTheme() {
        val key = DiagramKey("inline_math", "x", "light", "--fgColor-default:#112233;", 14f, 2f)
        val keys = setOf(
            key, key.copy(source = "y"), key.copy(kind = "display_math"), key.copy(kind = "mermaid"),
            key.copy(scheme = "dark"), key.copy(tokens = ""), key.copy(fontSize = 16f), key.copy(density = 3f),
        )
        assertEquals(8, keys.size)
    }

    @Test
    fun tinyPicturesAlsoEvictTheLeastRecentlyRead() {
        val cache = BytesCache<String, Int>(100, maxEntries = 2) { it }
        cache.put("a", 1)
        cache.put("b", 2)
        assertEquals(1, cache["a"])
        cache.put("c", 3)
        assertNull(cache["b"])
        assertEquals(1, cache["a"])
        cache.clear()
        assertNull(cache["c"])
    }
}
