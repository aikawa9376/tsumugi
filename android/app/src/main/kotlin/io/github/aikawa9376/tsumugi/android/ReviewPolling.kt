package io.github.aikawa9376.tsumugi.android

/** Whether the session's files may be changing. One that waits for the user's answer stands still too. */
internal fun reviewActive(state: String?, workRunning: Boolean): Boolean = when (state) {
    "idle", "waiting" -> workRunning
    null, "done", "failed", "exited", "sleeping" -> false
    else -> true
}

internal enum class ReviewRefresh(val delayMs: Long? = null) {
    Stop, OnWork, Periodic(8_000L);

    fun wakes(previous: Boolean, current: Boolean) = this != Stop && previous != current
}

internal data class ReviewPoll(val count: UInt?, val refresh: ReviewRefresh)

internal fun reviewPoll(previous: UInt?, result: Result<UInt?>, active: Boolean): ReviewPoll {
    val count = result.getOrElse { return ReviewPoll(previous, ReviewRefresh.Periodic) }
    return when {
        count == null -> ReviewPoll(null, ReviewRefresh.Stop)
        active -> ReviewPoll(count, ReviewRefresh.Periodic)
        else -> ReviewPoll(count, ReviewRefresh.OnWork)
    }
}
