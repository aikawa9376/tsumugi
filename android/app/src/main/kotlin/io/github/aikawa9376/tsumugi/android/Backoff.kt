package io.github.aikawa9376.tsumugi.android

internal class Backoff(private val first: Long, private val longest: Long) {
    private var interval = first

    fun next(changed: Boolean): Long {
        if (changed) interval = first
        val wait = interval
        interval = (interval * 2).coerceAtMost(longest)
        return wait
    }
}
