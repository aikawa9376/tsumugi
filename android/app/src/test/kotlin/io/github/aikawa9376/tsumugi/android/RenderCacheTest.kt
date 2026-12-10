package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RenderCacheTest {
    @Test
    fun the_least_recently_used_results_are_evicted_until_a_new_result_fits() {
        val cache = RenderCache<String, String>(maxBytes = 9) { _, value -> value.length.toLong() }
        cache.put("old", "abc")
        cache.put("recent", "def")
        cache.put("newer", "ghi")
        assertEquals("def", cache["recent"])

        cache.put("large", "jklmno")

        assertNull(cache["old"])
        assertNull(cache["newer"])
        assertEquals("def", cache["recent"])
        assertEquals("jklmno", cache["large"])
    }

    @Test
    fun a_result_larger_than_the_budget_leaves_other_results_cached() {
        val cache = RenderCache<String, String>(maxBytes = 5) { _, value -> value.length.toLong() }
        cache.put("small", "abc")
        cache.put("too large", "defghi")

        assertNull(cache["too large"])
        assertEquals("abc", cache["small"])
    }

    @Test
    fun an_equal_key_can_read_and_replace_the_cached_result() {
        val cache = RenderCache<List<String>, String>(maxBytes = 6) { _, value -> value.length.toLong() }
        cache.put(listOf("text", "language"), "abcd")
        assertEquals("abcd", cache[listOf("text", "language")])

        cache.put(listOf("text", "language"), "ef")
        cache.put(listOf("other"), "ghij")

        assertEquals("ef", cache[listOf("text", "language")])
        assertEquals("ghij", cache[listOf("other")])
    }
}
