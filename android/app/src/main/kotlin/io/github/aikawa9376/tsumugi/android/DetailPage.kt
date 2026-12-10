package io.github.aikawa9376.tsumugi.android

/** The pages of a session's detail, swiped between or chosen beside the workers. */
internal enum class DetailPage(val label: String) {
    Conversation("Conversation"),
    Timeline("Timeline"),
    Review("Review");

    companion object {
        fun pages(review: Boolean): List<DetailPage> = if (review) entries else entries.dropLast(1)

        /** An index outside the available pages keeps the nearest one. */
        fun at(index: Int, review: Boolean = false): DetailPage {
            val pages = pages(review)
            return pages[index.coerceIn(0, pages.lastIndex)]
        }
    }
}
