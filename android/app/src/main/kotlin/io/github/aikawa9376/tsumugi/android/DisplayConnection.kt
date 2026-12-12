package io.github.aikawa9376.tsumugi.android

internal class DisplayConnection<N> {
    class Pause(val until: Long)

    var foreground = false
        private set
    private var network: N? = null
    private var pause: Pause? = null

    val canConnect: Boolean get() = foreground && network != null

    fun sample(active: N?): Boolean {
        if (active == network) return false
        network = active
        invalidate()
        return true
    }

    fun available(announced: N, active: N?, initial: Boolean): Boolean {
        val changed = sample(active)
        if (!initial && announced != active && !changed) {
            // A queued change can outlive a switch back to the previous default.
            invalidate()
            return true
        }
        return changed
    }

    fun lost(lost: N): Boolean = lost == network && sample(null)

    fun start(now: Long): Boolean {
        foreground = true
        val retained = pause?.let { now < it.until } == true
        invalidate()
        return retained
    }

    fun stop(now: Long, healthy: Boolean): Pause? {
        foreground = false
        return (if (healthy && network != null) Pause(now + RETENTION_MS) else null).also { pause = it }
    }

    fun expire(expected: Pause, now: Long): Boolean {
        if (pause !== expected || now < expected.until) return false
        invalidate()
        return true
    }

    fun invalidate() {
        pause = null
    }

    private companion object {
        const val RETENTION_MS = 60_000L
    }
}
