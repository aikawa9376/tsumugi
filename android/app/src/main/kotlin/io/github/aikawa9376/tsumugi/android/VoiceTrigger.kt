package io.github.aikawa9376.tsumugi.android

/** Marks between words, which a recognizer adds or leaves out as it likes. */
private fun Char.betweenWords(): Boolean = isWhitespace() || !isLetterOrDigit()

private fun Char.latinWord(): Boolean =
    isLetterOrDigit() && Character.UnicodeScript.of(code) == Character.UnicodeScript.LATIN

/**
 * The words to send when what was heard, a stretch to an item, ends with [phrase] after other words;
 * none when it does not. Case, spaces and punctuation are not told apart, and a phrase of Latin
 * letters is a word of its own.
 */
internal fun spokenTrigger(segments: List<String>, phrase: String): String? {
    val wanted = phrase.filterNot { it.betweenWords() }
    if (wanted.isEmpty()) return null
    val heard = segments.fold("", ::joinSpoken)
    var at = heard.length
    for (letter in wanted.reversed()) {
        do at-- while (at >= 0 && heard[at].betweenWords())
        if (at < 0 || !heard[at].equals(letter, ignoreCase = true)) return null
    }
    if (at > 0 && heard[at].latinWord() && heard[at - 1].latinWord()) return null
    val body = heard.substring(0, at).trimEnd { it.isWhitespace() || it in ",、，" }
    return body.takeIf { text -> text.any { !it.betweenWords() } }
}
