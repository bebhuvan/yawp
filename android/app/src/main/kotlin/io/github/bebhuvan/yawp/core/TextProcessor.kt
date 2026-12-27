package io.github.bebhuvan.yawp.core

import kotlinx.serialization.Serializable
import java.util.Locale

@Serializable
data class WordReplacement(
    val from: String,
    val to: String,
)

/**
 * Pure text normalization and deterministic spoken commands matching `core/src/text.rs`
 * (DECISIONS.md D11, D31, D34, D36).
 */
object TextProcessor {
    private val FILLERS = setOf("um", "umm", "uh", "uhh", "er", "erm", "hmm")
    private val FILLER_RULES = FILLERS.map { WordReplacement(it, "") }

    /**
     * Collapses whitespace per line (preserving explicit newlines from spoken commands)
     * and appends one trailing space so back-to-back dictations read as separate words.
     * Returns an empty string for silence.
     */
    fun forTyping(raw: String): String {
        val out = StringBuilder(raw.length + 1)
        var hasContent = false
        val lines = raw.split('\n')
        for ((lineIdx, line) in lines.withIndex()) {
            val words = splitWhitespace(line)
            if (lineIdx > 0 && hasContent) {
                out.append('\n')
            }
            if (words.isNotEmpty()) {
                for ((wordIdx, word) in words.withIndex()) {
                    if (wordIdx > 0) out.append(' ')
                    out.append(word)
                }
                hasContent = true
            }
        }
        if (!hasContent) return ""
        if (out.isNotEmpty() && out[out.length - 1] != '\n') {
            out.append(' ')
        }
        return out.toString()
    }

    /**
     * Deterministic, zero-latency spoken formatting and editing commands:
     * - `"new paragraph"` -> blank line (`\n\n`)
     * - `"new line"` -> line break (`\n`)
     * - `"scratch that"` -> drops the preceding clause back to the last sentence boundary or newline
     *
     * Optionally removes common English filler words (`um`, `uh`, `er`, `hmm`).
     */
    fun applySpokenCommands(text: String, dropFillers: Boolean): String {
        val words = splitWhitespace(text)
        val out = ArrayList<String>(words.size)
        var i = 0
        while (i < words.size) {
            if (i + 1 < words.size) {
                val a = fold(words[i])
                val b = fold(words[i + 1])
                if (a == "new" && b == "paragraph") {
                    trimTrailingBreaks(out)
                    if (out.isNotEmpty()) {
                        out.add("\n\n")
                    }
                    i += 2
                    continue
                }
                if (a == "new" && b == "line") {
                    trimTrailingBreaks(out)
                    if (out.isNotEmpty()) {
                        out.add("\n")
                    }
                    i += 2
                    continue
                }
                if (a == "scratch" && b == "that") {
                    scratchPreviousClause(out)
                    i += 2
                    continue
                }
            }
            if (dropFillers && fold(words[i]) in FILLERS) {
                i += 1
                continue
            }
            out.add(words[i])
            i += 1
        }
        trimTrailingBreaks(out)
        return joinTokens(out)
    }

    /**
     * Precompiled word/phrase replacement rules indexed by their first folded token and sorted
     * longest-first per bucket, matching `core/src/text.rs::Replacements`.
     */
    class CompiledReplacements private constructor(
        private val byFirst: Map<String, List<Pair<List<String>, String>>>,
    ) {
        val isEmpty: Boolean get() = byFirst.isEmpty()

        fun apply(text: String): String {
            val words = splitWhitespace(text)
            if (words.isEmpty()) return ""
            if (byFirst.isEmpty()) return words.joinToString(" ")

            val foldedWords = Array(words.size) { fold(words[it]) }
            val out = ArrayList<String>(words.size)
            var i = 0
            while (i < words.size) {
                val bucket = byFirst[foldedWords[i]]
                val match = bucket?.firstOrNull { (fromTokens, _) ->
                    words.size - i >= fromTokens.size &&
                        fromTokens.indices.all { offset -> fromTokens[offset] == foldedWords[i + offset] }
                }
                if (match != null) {
                    val (fromTokens, replacement) = match
                    val first = words[i]
                    val last = words[i + fromTokens.size - 1]
                    val before = leadingEdge(first)
                    val after = trailingEdge(last)
                    if (replacement.isNotEmpty()) {
                        out.add("$before$replacement$after")
                    }
                    i += fromTokens.size
                } else {
                    out.add(words[i])
                    i += 1
                }
            }
            return out.joinToString(" ")
        }

        fun applyMultiline(text: String): String {
            if (byFirst.isEmpty()) return text
            return text.split('\n').joinToString("\n") { line -> apply(line) }
        }

        companion object {
            val EMPTY = CompiledReplacements(emptyMap())

            fun compile(rules: List<WordReplacement>): CompiledReplacements {
                if (rules.isEmpty()) return EMPTY
                val grouped = HashMap<String, ArrayList<Pair<List<String>, String>>>()
                for (rule in rules) {
                    val tokens = splitWhitespace(rule.from).map(::fold)
                    if (tokens.isEmpty() || tokens.any { it.isEmpty() }) continue
                    grouped.getOrPut(tokens[0]) { ArrayList() }.add(tokens to rule.to.trim())
                }
                if (grouped.isEmpty()) return EMPTY
                for (bucket in grouped.values) {
                    bucket.sortByDescending { (tokens, _) -> tokens.size }
                }
                return CompiledReplacements(grouped)
            }
        }
    }

    private val FILLER_COMPILED = CompiledReplacements.compile(FILLER_RULES)

    /**
     * Runs spoken commands, optional filler stripping, line-preserving word replacements and, with
     * [names], the vocabulary by sound, in the same order as `linux/src/service.rs::tidy_text`.
     */
    fun tidyText(
        raw: String,
        rules: List<WordReplacement>,
        spokenCommands: Boolean,
        dropFillers: Boolean,
        names: SoundAlike? = null,
    ): String = tidyText(
        raw = raw,
        compiledRules = CompiledReplacements.compile(rules),
        spokenCommands = spokenCommands,
        dropFillers = dropFillers,
        names = names,
    )

    fun tidyText(
        raw: String,
        compiledRules: CompiledReplacements,
        spokenCommands: Boolean,
        dropFillers: Boolean,
        names: SoundAlike? = null,
    ): String {
        val afterCommands = when {
            spokenCommands -> applySpokenCommands(raw, dropFillers)
            dropFillers -> FILLER_COMPILED.apply(raw)
            else -> raw
        }
        val replaced = compiledRules.applyMultiline(afterCommands)
        return names?.apply(replaced) ?: replaced
    }

    /**
     * Replaces whole words or phrases without regard to case or surrounding
     * punctuation. Longest phrases win; an empty replacement removes the matched
     * words along with their edge punctuation.
     */
    fun replaceWords(text: String, rules: List<WordReplacement>): String =
        CompiledReplacements.compile(rules).apply(text)

    private fun trimTrailingBreaks(tokens: MutableList<String>) {
        while (tokens.isNotEmpty() && (tokens.last() == "\n" || tokens.last() == "\n\n")) {
            tokens.removeAt(tokens.lastIndex)
        }
    }

    private fun scratchPreviousClause(tokens: MutableList<String>) {
        if (tokens.lastOrNull() == "\n" || tokens.lastOrNull() == "\n\n") {
            tokens.removeAt(tokens.lastIndex)
            return
        }
        while (tokens.isNotEmpty()) {
            val last = tokens.removeAt(tokens.lastIndex)
            if (last == "\n" || last == "\n\n") {
                tokens.add(last)
                break
            }
            val prev = tokens.lastOrNull()
            val prevLast = prev?.lastOrNull()
            if (prev != null &&
                (prev == "\n" || prev == "\n\n" || (prevLast != null && prevLast in charArrayOf('.', '?', '!', '।')))
            ) {
                break
            }
        }
    }

    private fun joinTokens(tokens: List<String>): String {
        val out = StringBuilder()
        for (token in tokens) {
            if (token == "\n" || token == "\n\n") {
                out.append(token)
            } else {
                if (out.isNotEmpty() && out[out.length - 1] != '\n') {
                    out.append(' ')
                }
                out.append(token)
            }
        }
        return out.toString()
    }

    internal fun splitWhitespace(text: String): List<String> {
        val result = ArrayList<String>()
        var start = -1
        for (i in text.indices) {
            if (text[i].isWhitespace()) {
                if (start >= 0) {
                    result.add(text.substring(start, i))
                    start = -1
                }
            } else if (start < 0) {
                start = i
            }
        }
        if (start >= 0) {
            result.add(text.substring(start))
        }
        return result
    }

    private fun fold(word: String): String = trimmed(word).lowercase(Locale.ROOT)

    /** [word] without the punctuation around it. */
    internal fun trimmed(word: String): String {
        val start = trimStartIndex(word)
        return word.substring(start, trimEndIndex(word, start))
    }

    private fun leadingEdge(word: String): String = word.substring(0, trimStartIndex(word))

    private fun trailingEdge(word: String): String {
        val start = trimStartIndex(word)
        val end = trimEndIndex(word, start)
        return word.substring(end)
    }

    private fun trimStartIndex(word: String): Int {
        var i = 0
        while (i < word.length) {
            val cp = word.codePointAt(i)
            if (!isEdgeCodePoint(cp)) break
            i += Character.charCount(cp)
        }
        return i
    }

    private fun trimEndIndex(word: String, minIndex: Int): Int {
        var i = word.length
        while (i > minIndex) {
            val cp = word.codePointBefore(i)
            if (!isEdgeCodePoint(cp)) break
            i -= Character.charCount(cp)
        }
        return i
    }

    /**
     * Matches Rust's `char::is_alphanumeric()` plus Indic virama/nukta/ZWJ/ZWNJ:
     * Java's `isAlphabetic` includes Unicode `Other_Alphabetic` combining marks
     * such as Devanagari and Thai vowel signs, anusvara, candrabindu, and visarga,
     * while excluding `U+FE0F`, `U+0301`, danda (`।`, `॥`), and punctuation.
     */
    private fun isEdgeCodePoint(cp: Int): Boolean =
        !Character.isAlphabetic(cp) && !Character.isLetterOrDigit(cp) && !isIndicWordMark(cp)

    /**
     * Keeps Indic virama/halant, nukta, and ZWJ/ZWNJ as word-internal marks
     * while leaving danda (`।`, `॥`) and ordinary punctuation as edges.
     */
    private fun isIndicWordMark(cp: Int): Boolean = when (cp) {
        0x093C, // Devanagari nukta
        0x094D, // Devanagari virama
        0x09BC, // Bengali nukta
        0x09CD, // Bengali virama
        0x0A3C, // Gurmukhi nukta
        0x0A4D, // Gurmukhi virama
        0x0ABC, // Gujarati nukta
        0x0ACD, // Gujarati virama
        0x0B3C, // Oriya nukta
        0x0B4D, // Oriya virama
        0x0BCD, // Tamil virama (pulli)
        0x0C4D, // Telugu virama
        0x0CCD, // Kannada virama
        0x0D4D, // Malayalam virama
        0x200C, // ZWNJ
        0x200D, // ZWJ
        -> true
        else -> false
    }
}
