package io.github.bebhuvan.yawp.core

import java.util.Locale

/** The [word] the user put in, and what had been [heard] instead. */
data class Correction(val heard: String, val word: String)

/** A page as it was when words were [spoken] into it: the text around them, and them. */
data class Passage(val before: String, val spoken: String, val after: String)

/**
 * Finds a misheard name in what the user changed after dictating, so that it can be offered for
 * the word list (DECISIONS.md D85). The same rules as `core/src/correction.rs`.
 */
object Corrections {
    /** How alike two words must sound, by their spelling. "EAP" and "Yawp" are at 0.72. */
    private const val ALIKE = 0.64

    /** Longer changes than this are rewriting, not correcting, and slow to compare. */
    private const val MOST_CELLS = 300_000L

    /**
     * Words that are never offered, on either side: replacing them everywhere would spoil
     * ordinary sentences.
     */
    private val COMMON = (
        "a about after all also always am an and any are as at back be because been " +
            "before being but by can could day did do does down each even every few first for from get go " +
            "going good got had has have he hello her here hers hi him his how i if in into is it its just " +
            "know last let like little look made make many may me mean might mine more most much must my " +
            "need new next no not now of off ok okay old on once one only or other our ours out over own " +
            "people please put really right said same say see she should so some still such sure take than " +
            "thank thanks that the their theirs them then there these they thing think this those though " +
            "through time to today too two under up us use used very want was way we well were what when " +
            "where which while who whom whose why will with work would yes yet you your yours"
        ).split(' ').toSet()

    /**
     * The names and terms the user has corrected in [passage], which now reads [now], in reading
     * order.
     *
     * Only a single word that looks like a name counts, one with a capital or a digit, in place of
     * one or two that sound like it. A sentence that was reworded gives nothing.
     */
    fun find(passage: Passage, now: String): List<Correction> {
        val before = words(passage.before)
        val spoken = words(passage.spoken)
        val old = before + spoken + words(passage.after)
        val new = words(now)
        val found = LinkedHashSet<Correction>()
        for ((was, by) in changes(old, new)) {
            // A change that reaches beyond the spoken words is not about them.
            if (was.first < before.size || was.last >= before.size + spoken.size) continue
            val heard = old.slice(was)
            val put = new.slice(by)
            if (heard.size == put.size) {
                heard.zip(put).mapNotNullTo(found) { (from, to) -> correction(listOf(from), to) }
            } else if (heard.size == 2 && put.size == 1) {
                correction(heard, put[0])?.let(found::add)
            }
        }
        return found.toList()
    }

    /** The words of [text] without the punctuation around them, as replacements match them. */
    private fun words(text: String): List<String> =
        TextProcessor.splitWhitespace(text).map(TextProcessor::trimmed).filter { it.isNotEmpty() }

    /** The runs of words that differ, as places in [before] and in [after]. */
    private fun changes(before: List<String>, after: List<String>): List<Pair<IntRange, IntRange>> {
        val shorter = minOf(before.size, after.size)
        var head = 0
        while (head < shorter && before[head] == after[head]) head++
        var tail = 0
        while (tail < shorter - head && before[before.lastIndex - tail] == after[after.lastIndex - tail]) tail++
        val old = before.subList(head, before.size - tail)
        val new = after.subList(head, after.size - tail)
        if ((old.size + 1L) * (new.size + 1L) > MOST_CELLS) return emptyList()

        // The longest common run of words from each place to the end.
        val common = Array(old.size + 1) { IntArray(new.size + 1) }
        for (i in old.indices.reversed()) {
            for (j in new.indices.reversed()) {
                common[i][j] =
                    if (old[i] == new[j]) common[i + 1][j + 1] + 1 else maxOf(common[i + 1][j], common[i][j + 1])
            }
        }

        val found = ArrayList<Pair<IntRange, IntRange>>()
        var i = 0
        var j = 0
        var fromI = 0
        var fromJ = 0
        while (true) {
            val ended = i == old.size && j == new.size
            if (ended || (i < old.size && j < new.size && old[i] == new[j])) {
                if (fromI < i && fromJ < j) {
                    found.add((head + fromI until head + i) to (head + fromJ until head + j))
                }
                if (ended) return found
                i++
                j++
                fromI = i
                fromJ = j
            } else if (j == new.size || (i < old.size && common[i + 1][j] >= common[i][j + 1])) {
                i++
            } else {
                j++
            }
        }
    }

    /** [parts] corrected to [put], if that is worth remembering. */
    private fun correction(parts: List<String>, put: String): Correction? {
        val said = parts.joinToString(" ")
        val owner = possessive(said)
        val owned = possessive(put)
        if ((owner == null) != (owned == null)) return null
        val heard = owner ?: said
        val word = owned ?: put
        val sounded = fold(heard).replace(" ", "")
        val meant = fold(word)
        if (sounded.codePointCount(0, sounded.length) < 2 || meant.codePointCount(0, meant.length) < 2) return null
        val worthIt = if (sounded == meant) {
            // "github" to "GitHub". A capital at the front alone is mostly a sentence that now
            // starts there. "Git Hub" to "Github" joins two words, which is always worth it.
            ' ' in heard || word.drop(1).any { it.isUpperCase() }
        } else {
            word.any { it.isLetter() } &&
                word.any { it.isUpperCase() || it.isDigit() } &&
                meant !in COMMON &&
                heard.split(' ').none { fold(it) in COMMON } &&
                alike(sounded, meant) >= ALIKE
        }
        return if (worthIt) Correction(heard, word) else null
    }

    /** Whether [word], in lowercase, is too ordinary to be taken for a name. */
    internal fun isCommon(word: String): Boolean = word in COMMON

    private fun fold(word: String) = TextProcessor.trimmed(word).lowercase(Locale.ROOT)

    /** [word] without its "'s"; null when it has none. */
    private fun possessive(word: String): String? =
        if (word.length > 2 && (word.endsWith("'s") || word.endsWith("’s"))) word.dropLast(2) else null

    /**
     * Jaro-Winkler similarity, 0 to 1: shared letters in nearly the same order, with more weight
     * on how the words begin.
     */
    internal fun alike(first: String, second: String): Double {
        val a = first.codePoints().toArray()
        val b = second.codePoints().toArray()
        val reach = (maxOf(a.size, b.size) / 2 - 1).coerceAtLeast(0)
        val taken = BooleanArray(b.size)
        val fromA = ArrayList<Int>()
        for ((i, letter) in a.withIndex()) {
            val near = (i - reach).coerceAtLeast(0) until minOf(b.size, i + reach + 1)
            val j = near.firstOrNull { !taken[it] && b[it] == letter } ?: continue
            taken[j] = true
            fromA.add(letter)
        }
        if (fromA.isEmpty()) return 0.0
        val fromB = b.filterIndexed { j, _ -> taken[j] }
        val moved = fromA.zip(fromB).count { (x, y) -> x != y }
        val start = a.zip(b).take(4).takeWhile { (x, y) -> x == y }.size
        val shared = fromA.size.toDouble()
        val jaro = (shared / a.size + shared / b.size + (shared - moved / 2.0) / shared) / 3.0
        return jaro + start * 0.1 * (1.0 - jaro)
    }
}
