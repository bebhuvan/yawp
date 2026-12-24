package io.github.bebhuvan.yawp.core

/**
 * Turns the personal vocabulary into what the speech engine listens for, matching
 * `hotwords` and `write_pieces` in `core/src/engine.rs` (D44).
 */
object Hotwords {
    /** How strongly a vocabulary term is favoured. */
    const val SCORE = 1.5f

    /** Alternatives kept open while decoding with a vocabulary (the engine's default). */
    const val BEAM = 4

    /**
     * The terms the model can spell, joined with `/`, or empty. A term holding a letter the
     * model has no token for is left out, as are words starting with `:`, `#` or `@`, which
     * the engine reads as options.
     */
    fun from(vocabulary: List<String>, tokens: String): String {
        val letters = tokens.lineSequence()
            .filter { ' ' in it }
            .flatMap { line -> line.substringBeforeLast(' ').codePoints().toArray().asSequence() }
            .toSet()
        return vocabulary
            .map { term -> term.trim().split(Regex("\\s+")).joinToString(" ") }
            .filter { term ->
                term.isNotEmpty() &&
                    term.codePoints().allMatch { it == ' '.code || (it != '/'.code && it in letters) } &&
                    term.split(' ').none { it.first() in ":#@" }
            }
            .distinct()
            .joinToString("/")
    }

    /**
     * Returns the updated hotwords string when [vocabulary] can be applied in place without
     * changing the recognizer's decoding mode (both empty, or both non-empty), or `null` when
     * the recognizer must be reloaded to switch between greedy decoding and beam search.
     */
    fun updateInPlace(currentHotwords: String, vocabulary: List<String>, loadedTokens: String): String? {
        val wanted = if (loadedTokens.isEmpty()) "" else from(vocabulary, loadedTokens)
        return if (currentHotwords.isEmpty() == wanted.isEmpty()) wanted else null
    }

    /**
     * The model's word pieces in the form the engine splits hotwords with. SentencePiece scores
     * a BPE piece by its rank, and `tokens.txt` lists pieces in rank order.
     */
    fun pieces(tokens: String): String = buildString {
        for (line in tokens.lineSequence()) {
            if (' ' !in line) continue
            append(line.substringBeforeLast(' ')).append("\t-").append(line.substringAfterLast(' ')).append('\n')
        }
    }
}
