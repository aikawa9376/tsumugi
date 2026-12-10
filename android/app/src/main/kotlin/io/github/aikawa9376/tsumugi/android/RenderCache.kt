package io.github.aikawa9376.tsumugi.android

/** A least-recently-used cache bounded by the estimated bytes retained by its entries. */
internal class RenderCache<Key, Value : Any>(
    private val maxBytes: Long,
    private val sizeOf: (Key, Value) -> Long,
) {
    private data class Entry<Value>(val value: Value, val bytes: Long)

    private val entries = LinkedHashMap<Key, Entry<Value>>(16, 0.75f, true)
    private var usedBytes = 0L

    @Synchronized
    operator fun get(key: Key): Value? = entries[key]?.value

    fun put(key: Key, value: Value) {
        // Sizing a large result must not hold up reads from composition.
        val bytes = sizeOf(key, value)
        synchronized(this) {
            usedBytes -= entries.remove(key)?.bytes ?: 0
            if (bytes > maxBytes) return

            val oldest = entries.entries.iterator()
            while (usedBytes > maxBytes - bytes) {
                usedBytes -= oldest.next().value.bytes
                oldest.remove()
            }
            entries[key] = Entry(value, bytes)
            usedBytes += bytes
        }
    }
}
