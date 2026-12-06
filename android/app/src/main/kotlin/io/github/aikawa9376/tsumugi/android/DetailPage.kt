package io.github.aikawa9376.tsumugi.android

/** The two pages of a session's detail: swiped between, or chosen by the icons at the end of the workers row. */
internal enum class DetailPage(val label: String) {
    Conversation("Conversation"),
    Timeline("Timeline");

    companion object {
        /** The page at a pager index; an index outside the pages keeps the nearest one. */
        fun at(index: Int): DetailPage = entries[index.coerceIn(0, entries.lastIndex)]
    }
}
