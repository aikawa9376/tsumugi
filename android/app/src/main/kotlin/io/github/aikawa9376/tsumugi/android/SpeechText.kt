package io.github.aikawa9376.tsumugi.android

private val fence = Regex("^\\s*(`{3,}|~{3,})")
private val rule = Regex("^\\s*([-*_=|:]\\s*){3,}$")
private val lead = Regex("^\\s*(#{1,6}\\s+|>\\s?|[-*+]\\s+(\\[[ xX]]\\s+)?)+")
private val linked = Regex("!?\\[([^\\]]*)]\\([^)]*\\)")
private val address = Regex("https?://([^/?#\\s<>)]*[^/#\\s<>).,;:!?])[^\\s<>)]*?(?=[.,;:!?]?(?:[\\s<>)]|$))")
private val path = Regex("(?<![\\w/.])[~.]?/?(?:[\\w.-]+/){2,}([\\w.-]+(?::\\d+)*)")
private val emphasis = Regex("\\*+|~~|`+|(?<![\\p{L}\\p{N}])_+|_+(?![\\p{L}\\p{N}])")

/** [markdown] as it is read aloud: [code] in place of a fenced block and [link] after an address's host. */
internal fun speechText(markdown: String, code: String, link: String): String {
    val spoken = mutableListOf<String>()
    var fenced: String? = null
    for (line in markdown.lines()) {
        val mark = fence.find(line)?.groupValues?.get(1)
        if (fenced != null) {
            if (mark != null && mark.startsWith(fenced) && line.trim() == mark) fenced = null
            continue
        }
        if (mark != null) {
            fenced = mark
            spoken += code
            continue
        }
        if (rule.matches(line)) continue
        val words = line.replace(lead, "")
            .replace(linked, "$1")
            .replace(address) { "${it.groupValues[1].removePrefix("www.")} $link" }
            .replace(path, "$1")
            .replace(emphasis, "")
            .replace('|', ' ')
            .replace(Regex("\\s+"), " ")
            .trim()
        if (words.isNotEmpty()) spoken += words
    }
    return spoken.joinToString("\n")
}

/** [text] in pieces of at most [most] characters, cut at the end of a sentence or a word where it can. */
internal fun speechPieces(text: String, most: Int): List<String> {
    val pieces = mutableListOf<String>()
    var rest = text.trim()
    while (rest.length > most) {
        val window = rest.substring(0, most)
        val sentence = window.indexOfLast { it in "。.!?！？\n" } + 1
        val word = window.lastIndexOf(' ')
        val cut = when {
            sentence > most / 2 -> sentence
            word > 0 -> word
            else -> most
        }
        pieces += rest.substring(0, cut).trim()
        rest = rest.substring(cut).trim()
    }
    if (rest.isNotEmpty()) pieces += rest
    return pieces
}
