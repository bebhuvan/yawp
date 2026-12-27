package io.github.bebhuvan.yawp.core

import java.util.Locale

/**
 * Writes a word of the vocabulary where the model spelled it another way that sounds the same, in
 * English (DECISIONS.md D86). The same rules as `core/src/sound.rs`, which says where they come
 * from: adapted from Hex (https://github.com/anomalyco/hex, MIT, Copyright (c) 2026 Christopher
 * Langton; `licenses/hex.txt`).
 *
 * - A **name**, a capitalized word of three or more letters, replaces a word that the model
 *   capitalized in mid-sentence and that sounds the same with at most two edits ("Zeroda" for
 *   "Zerodha"), or that only differs in interchangeable spellings ("Karthick" for "Karthik").
 * - A **compound**, a word with a capital inside or a lowercase one of six or more letters,
 *   replaces two or three words that spell it when joined ("open code" for "OpenCode").
 *
 * Vocabulary with anything but the letters A to Z, or digits in a compound, is left out.
 */
class SoundAlike(vocabulary: List<String>) {
    /** Every entry in lowercase: what is spelled like one of them is right already. */
    private val listed = vocabulary.map { it.trim().lowercase(Locale.ROOT) }.toSet()
    private val byFolded = HashMap<String, ArrayList<Term>>()
    private val bySound = HashMap<Sound, ArrayList<Term>>()
    private val compounds = HashMap<String, String>()

    private class Term(val text: String) {
        val letters = text.lowercase(Locale.ROOT)
        val folded = folded(letters)
        val sound = Sound.of(letters)
    }

    init {
        for (text in vocabulary.map { it.trim() }) {
            val hasLower = text.any { it in 'a'..'z' }
            if (text.length >= 3 && text.all(::isLetter) && text[0] in 'A'..'Z' && hasLower) {
                val term = Term(text)
                byFolded.getOrPut(term.folded) { ArrayList() }.add(term)
                bySound.getOrPut(term.sound) { ArrayList() }.add(term)
            }
            val capitalInside = hasLower && text.drop(1).any { it in 'A'..'Z' }
            val longLowercase = text.length >= LONG_COMPOUND && text.none { it in 'A'..'Z' }
            if (text.length >= 4 && text.all { isLetter(it) || it in '0'..'9' } && (capitalInside || longLowercase)) {
                compounds.putIfAbsent(text.lowercase(Locale.ROOT), text)
            }
        }
    }

    /** [text] with the vocabulary's spelling where it sounds the same. */
    fun apply(text: String): String {
        if (byFolded.isEmpty() && compounds.isEmpty()) return text
        val words = words(text)
        val out = StringBuilder(text.length)
        var copied = 0
        var i = 0
        while (i < words.size) {
            val found = compoundAt(words, i, text) ?: nameAt(words, i, text)?.let { it to 1 }
            if (found == null) {
                i++
                continue
            }
            val (term, span) = found
            out.append(text, copied, words[i].start).append(term)
            // What follows the stem, such as "'s", stays.
            copied = words[i + span - 1].stemEnd
            i += span
        }
        return out.append(text, copied, text.length).toString()
    }

    /** The compound that the two or three words at [i] spell, and how many they are. */
    private fun compoundAt(words: List<Word>, i: Int, text: String): Pair<String, Int>? {
        for (span in MAX_SPAN downTo 2) {
            if (i + span > words.size) continue
            val group = words.subList(i, i + span)
            val joinable = group.none { it.locked } &&
                group.zipWithNext().all { (a, b) -> text.substring(a.stemEnd, b.start).let { it == " " || it == "-" } }
            if (!joinable) continue
            val glued = group.joinToString("") { it.stem.lowercase(Locale.ROOT) }
            compounds[glued]?.let { return it to span }
        }
        return null
    }

    /** The name that the word at [i] should be spelled as. */
    private fun nameAt(words: List<Word>, i: Int, text: String): String? {
        val word = words[i]
        val heard = word.stem.lowercase(Locale.ROOT)
        if (word.locked || word.stem.length < 3 || !word.stem.all(::isLetter) || !word.capitalized ||
            word.stem.none { it in 'a'..'z' } || heard in listed || Corrections.isCommon(heard)
        ) {
            return null
        }
        // A capital says nothing there: "Any" and "Grow" would become "Anna" and "Groww".
        if (opensSentence(word.start, text)) return null
        // Nor in a title, such as "A Study in Scarlet", but there the spelling still does.
        val inTitle = i > 0 && words[i - 1].capitalized && !opensSentence(words[i - 1].start, text)
        val spelling = folded(heard)
        byFolded[spelling]?.let { foldedMatches ->
            val first = foldedMatches.first().text
            return if (foldedMatches.all { it.text == first }) first else null
        }
        if (inTitle) return null
        val sound = Sound.of(heard)
        val soundMatches = bySound[sound] ?: return null

        var best: Term? = null
        var lowest = Int.MAX_VALUE
        var tied = false
        for (term in soundMatches) {
            val dist = edits(heard, term.letters, MAX_EDITS) ?: continue
            val rank = 1 + dist
            if (rank < lowest) {
                best = term
                lowest = rank
                tied = false
            } else if (rank == lowest && term.text != best?.text) {
                tied = true
            }
        }
        // Two different names that fit equally well leave the word alone.
        return best?.text?.takeUnless { tied }
    }

    private class Word(val start: Int, val stem: String, val locked: Boolean) {
        /** Before the "'s", if it has one. */
        val stemEnd = start + stem.length
        val capitalized = Character.isUpperCase(stem.codePointAt(0))
    }

    /**
     * Roughly how a word sounds: the consonants of Metaphone (Lawrence Philips, 1990) with "b" and
     * "p", "d" and "t" kept apart, the first vowel, whether a vowel ends it, and the number of
     * syllables.
     */
    private data class Sound(
        val consonants: String,
        val firstVowel: String,
        val endsOnVowel: Boolean,
        val syllables: Int,
    ) {
        companion object {
            fun of(letters: String): Sound {
                val all = letters.filter { it in 'a'..'z' }
                fun vowelAt(i: Int) = isVowel(all[i]) || (all[i] == 'y' && i > 0)
                val start = all.indices.firstOrNull(::vowelAt) ?: all.length
                val end = (start until all.length).firstOrNull { !vowelAt(it) } ?: all.length

                // A silent "h" at the end does not count.
                val silent = all.length > 2 && all.last() == 'h' && isVowel(all[all.length - 2])
                val w = if (silent) all.dropLast(1) else all
                var syllables = w.indices.count { vowelAt(it) && (it == 0 || !vowelAt(it - 1)) }
                var endsOnVowel = w.isNotEmpty() && w.last() in "aiouy"
                if (w.length >= 2 && w.last() == 'e') {
                    endsOnVowel = isVowel(w[w.length - 2])
                    // The "e" of "code" is silent.
                    if (w.length > 2 && !endsOnVowel && syllables > 1) syllables--
                }
                return Sound(consonants(all), vowelSound(all.substring(start, end)), endsOnVowel, syllables)
            }
        }
    }

    private companion object {
        /** Most edits between a heard word and the one it sounds like. */
        const val MAX_EDITS = 2

        /** Shortest compound without a capital: "into" and "maybe" are ordinary words. */
        const val LONG_COMPOUND = 6

        /** Most words joined into one compound. */
        const val MAX_SPAN = 3

        fun isLetter(c: Char) = c in 'a'..'z' || c in 'A'..'Z'

        fun isVowel(c: Char) = c in "aeiou"

        fun isApostrophe(c: Char) = c == '\'' || c == '’'

        /**
         * The runs of letters, digits and apostrophes in [text] that start with a letter, without
         * contractions such as "don't".
         */
        fun words(text: String): List<Word> {
            val found = ArrayList<Word>()
            var at = 0
            while (at < text.length) {
                val start = at
                while (at < text.length) {
                    val c = text.codePointAt(at)
                    if (!Character.isLetterOrDigit(c) && !isApostrophe(text[at])) break
                    at += Character.charCount(c)
                }
                if (at == start) {
                    at += Character.charCount(text.codePointAt(at))
                    continue
                }
                val raw = text.substring(start, at).trimEnd(::isApostrophe)
                val stem = if (raw.endsWith("'s") || raw.endsWith("’s")) raw.dropLast(2) else raw
                if (stem.isNotEmpty() && Character.isLetter(stem.codePointAt(0)) && stem.none(::isApostrophe)) {
                    found.add(Word(start, stem, joinedUp(text, start, at)))
                }
            }
            return found
        }

        /**
         * Whether a mark ties the word at [start]..[end] to what is next to it, as in "example.com"
         * or `snake_case`. A full stop before a space ties nothing.
         */
        fun joinedUp(text: String, start: Int, end: Int): Boolean {
            fun ties(at: Int) = text.getOrNull(at)?.let { it in "/\\@_.:#=~*&+<>" } == true
            return ties(start - 1) || (ties(end) && text.getOrNull(end + 1)?.isWhitespace() == false)
        }

        /**
         * Whether nothing but spaces, quotes and brackets is between [at] and the start of the text
         * or the end of a sentence.
         */
        fun opensSentence(at: Int, text: String): Boolean {
            var i = at - 1
            while (i >= 0 && text[i] in " \t\"“”'‘(") i--
            return i < 0 || text[i] in ".!?…:\n"
        }

        /**
         * Evens out what English names spell either way: "ph" and "f", "ck" and "k", a final "ey",
         * "ie" or "ee" and "i", a silent "h", doubled letters.
         */
        fun folded(letters: String): String {
            var even = letters.replace("ph", "f").replace("chr", "kr").replace("ck", "k")
            if (even.startsWith("ai")) even = "a" + even.drop(2)
            even = even.mapIndexed { i, c ->
                val next = even.getOrNull(i + 1)
                when {
                    c != 'c' || next == 'h' -> c
                    next == 'e' || next == 'i' || next == 'y' -> 's'
                    else -> 'k'
                }
            }.joinToString("").replace("ae", "e")
            if (even.length > 3 && listOf("ey", "ie", "ee").any(even::endsWith)) even = even.dropLast(2) + "i"
            even = even.replace('y', 'i')
            val kept = StringBuilder(even.length)
            for ((i, c) in even.withIndex()) {
                if (c == 'h' && i > 0) {
                    val vowelFollows = i + 1 < even.length && isVowel(even[i + 1])
                    val before = even[i - 1]
                    if ((isVowel(before) && !vowelFollows) || before in "gkrdbjw") continue
                }
                if (kept.lastOrNull() != c) kept.append(c)
            }
            return kept.toString()
        }

        /** The sound of a group of vowels, by its first two letters. */
        fun vowelSound(group: String): String {
            val second = group.getOrNull(1)
            return when (group.firstOrNull()) {
                null -> ""
                'a' -> if (second == 'u' || second == 'w') "o" else "a"
                'e' -> "e"
                'o' -> when (second) {
                    'i', 'y' -> "oi"
                    'u', 'w' -> "ou"
                    'o' -> "u"
                    else -> "o"
                }
                'u' -> "u"
                else -> "i"
            }
        }

        fun consonants(letters: String): String {
            var w = letters
            if (listOf("kn", "gn", "pn", "ae", "wr").any(w::startsWith)) {
                w = w.drop(1)
            } else if (w.startsWith("x")) {
                w = "s" + w.drop(1)
            }
            if (w.startsWith("wh")) w = "w" + w.drop(2)
            w = w.filterIndexed { i, c -> i == 0 || c == 'c' || c != w[i - 1] }

            val out = StringBuilder()
            fun add(sound: Char) {
                if (out.lastOrNull() != sound) out.append(sound)
            }
            for ((i, c) in w.withIndex()) {
                val before = w.getOrNull(i - 1)
                val next = w.getOrNull(i + 1)
                val after = w.getOrNull(i + 2)
                fun vowel(c: Char?) = c != null && (isVowel(c) || c == 'y')
                fun soft(c: Char?) = c == 'e' || c == 'i' || c == 'y'
                val hushed = next == 'i' && (after == 'a' || after == 'o')
                when {
                    isVowel(c) || (c == 'y' && i > 0) -> if (i == 0) add(c)
                    c == 'b' -> if (before != 'm' || next != null) add('b')
                    c == 'c' -> when {
                        next == 'h' -> add(if (before == 's' || after == 'r') 'k' else 'x')
                        next == 'i' && after == 'a' -> add('x')
                        soft(next) -> if (before != 's') add('s')
                        else -> add('k')
                    }
                    c == 'q' -> add('k')
                    c == 'd' -> add(if (next == 'g' && soft(after)) 'j' else 'd')
                    c == 'g' -> when {
                        // Silent in "night", "sign" and "edge".
                        next == 'h' && after != null && !vowel(after) -> Unit
                        next == 'n' && after == null -> Unit
                        soft(next) -> if (before != 'd') add('j')
                        else -> add('g')
                    }
                    c == 'h' -> if ((before == null || before !in "cspgt") && (i == 0 || vowel(next))) add('h')
                    c == 'k' -> if (before != 'c') add('k')
                    c == 'p' -> add(if (next == 'h') 'f' else 'p')
                    c == 's' -> add(if (next == 'h' || hushed) 'x' else 's')
                    c == 't' -> when {
                        hushed -> add('x')
                        next == 'h' -> add('0')
                        next == 'c' && after == 'h' -> Unit
                        else -> add('t')
                    }
                    c == 'w' || c == 'y' -> if (vowel(next)) add(c)
                    c == 'x' -> {
                        add('k')
                        add('s')
                    }
                    c == 'z' -> add('s')
                    else -> add(c)
                }
            }
            return out.toString()
        }

        /** Letters to insert, delete, change or swap to get from [a] to [b]; null past [limit]. */
        fun edits(a: String, b: String, limit: Int): Int? {
            if (kotlin.math.abs(a.length - b.length) > limit) return null
            val cols = b.length + 1
            var prev2 = IntArray(cols)
            var prev1 = IntArray(cols) { it }
            var curr = IntArray(cols)
            for (i in 1..a.length) {
                curr[0] = i
                for (j in 1..b.length) {
                    val changed = prev1[j - 1] + if (a[i - 1] == b[j - 1]) 0 else 1
                    var least = minOf(changed, prev1[j] + 1, curr[j - 1] + 1)
                    if (i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1]) {
                        least = minOf(least, prev2[j - 2] + 1)
                    }
                    curr[j] = least
                }
                val tmp = prev2
                prev2 = prev1
                prev1 = curr
                curr = tmp
            }
            return prev1[b.length].takeIf { it <= limit }
        }
    }
}
