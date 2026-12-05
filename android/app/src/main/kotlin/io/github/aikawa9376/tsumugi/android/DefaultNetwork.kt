package io.github.aikawa9376.tsumugi.android

/** Ignore duplicate announcements and the late loss of an earlier default. */
internal class DefaultNetwork<T> {
    private var current: T? = null
    val connected: Boolean get() = current != null

    fun available(network: T): Boolean {
        if (current == network) return false
        current = network
        return true
    }

    fun lost(network: T): Boolean {
        if (current != network) return false
        current = null
        return true
    }
}
