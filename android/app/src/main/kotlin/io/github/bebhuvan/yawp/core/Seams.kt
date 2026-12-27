package io.github.bebhuvan.yawp.core

/**
 * The stop and the capital where two separately decoded passages meet, matching
 * `core/src/seam.rs` (D83).
 *
 * Decoded on its own, a passage often ends with a full stop and the next starts with a capital
 * right in the middle of a sentence. Unless both sides agree the sentence goes on (no stop, small
 * letter), what is heard when both are decoded together decides the stop and the capital.
 */
object Seams {
    private val space = Regex("\\s+")

    /** Whether a seam has a sentence stop or a capital that separate decoding may have invented. */
    fun looksWrong(before: CharSequence, after: CharSequence): Boolean {
        val last = lastWord(before) ?: return false
        val first = firstWord(after) ?: return false
        val letter = first.firstOrNull { it.isLetter() } ?: return false
        return when {
            letter.isLowerCase() -> endsSentence(last)
            letter.isUpperCase() -> endsSentence(last) || (first != "I" && !first.startsWith("I'"))
            else -> false
        }
    }

    /**
     * [before] and [after] with the punctuation and the capital between them taken from [heard], one
     * decode across both. Only if it has the same two words side by side: no word ever changes.
     */
    fun mend(before: String, after: String, heard: String): Pair<String, String> {
        val unchanged = before to after
        val last = lastWord(before) ?: return unchanged
        val first = firstWord(after) ?: return unchanged
        val words = heard.trim().split(space)
        val mid = words.size / 2
        val match = words.zipWithNext()
            .withIndex()
            .filter { (_, pair) -> sameWord(pair.first, last) && sameWord(pair.second, first) }
            .minByOrNull { (idx, _) -> kotlin.math.abs((idx + 1) - mid) }
            ?.value ?: return unchanged
        val (heardLast, heardFirst) = match
        val kept = before.trimEnd().length - last.length
        val start = after.length - after.trimStart().length
        val end = heardLast.drop(withoutEnd(heardLast).length)
        return before.replaceRange(kept, kept + last.length, withoutEnd(last) + end) to
            after.replaceRange(start, start + first.length, withFirstLetterOf(first, heardFirst))
    }

    /** [text] with [word] in place of its last one. */
    fun withLastWord(text: String, word: String): String = withoutLastWord(text) + word + " "

    /** [text] up to its last word, which a later mend may still change. */
    fun withoutLastWord(text: String): String = text.trimEnd().dropLastWhile { !it.isWhitespace() }

    fun lastWord(text: CharSequence): String? =
        text.trimEnd().takeLastWhile { !it.isWhitespace() }.toString().ifEmpty { null }

    private fun firstWord(text: CharSequence): String? =
        text.trimStart().takeWhile { !it.isWhitespace() }.toString().ifEmpty { null }

    private fun endsSentence(word: String): Boolean =
        word.trimEnd('"', '\'', '”', '’', ')').lastOrNull() in setOf('.', '?', '!')

    /** A word without the punctuation after it. */
    private fun withoutEnd(word: String): String = word.trimEnd { !it.isLetterOrDigit() }

    private fun sameWord(a: String, b: String): Boolean {
        val letters = a.filter { it.isLetterOrDigit() }
        return letters.isNotEmpty() && letters.equals(b.filter { it.isLetterOrDigit() }, ignoreCase = true)
    }

    /**
     * [word], with its first letter as large or small as that of [model], the same word. A word
     * whose other letters differ in size, such as NASA and nasa, is left as it is.
     */
    private fun withFirstLetterOf(word: String, model: String): String {
        val at = word.indexOfFirst { it.isLetter() }
        val letter = model.firstOrNull { it.isLetter() }
        val sameRest = word.filter { it.isLetter() }.drop(1) == model.filter { it.isLetter() }.drop(1)
        return if (at < 0 || letter == null || !sameRest) word else word.replaceRange(at, at + 1, letter.toString())
    }
}
