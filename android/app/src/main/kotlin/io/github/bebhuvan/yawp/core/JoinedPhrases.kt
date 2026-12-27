package io.github.bebhuvan.yawp.core

/**
 * The text of one dictation as it is decoded, matching `Live` in `core/src/live.rs` (D43).
 *
 * Neighbouring phrases are decoded together, so a pause for thought does not end a sentence.
 * Each new phrase re-decodes the open passage; once that spans [joinSamples] its text settles
 * and a new passage starts, so little is left to do when the speaker stops.
 */
class JoinedPhrases(private val joinSamples: Int = JOIN_SAMPLES) {
    private val settledText = StringBuilder()
    private var open = ""

    /** Where the open passage starts. */
    var openFrom = 0
        private set

    /** Where the open passage meets the settled text, until that passage settles too. */
    private class Seam(val from: Int) {
        /** What one decode across the seam gave, once it was needed. */
        var heard: String? = null

        /** The settled text's last word as it was before the seam was mended. */
        var lastWord: String? = null
    }

    private var seam: Seam? = null

    /** Set once the user has stopped speaking and waits for the text. */
    var stopped = false

    /** Audio before this is never needed again. */
    val neededFrom: Int get() = seam?.let { acrossFrom(it, ACROSS_SAMPLES) } ?: openFrom

    /** Everything before this sample has been decoded at least once. */
    var decodedUntil = 0
        private set

    /** Whether anything sounded enough like speech to be decoded, whatever was made of it. */
    var foundSpeech = false
        private set

    /** Text that later speech can no longer change. */
    val settled: String
        get() = settledText.toString().let { if (seam == null) it else Seams.withoutLastWord(it) }

    /** Everything heard so far, including the passage that may still change. */
    val text: String get() = (settledText.toString() + open).trim()

    /**
     * Brings the text up to date with phrases ending at [ends], calling [transcribe] with
     * sample ranges. Returns whether anything was decoded.
     */
    fun decode(
        ends: List<Int>,
        totalSamples: Int,
        audible: (from: Int, to: Int) -> Boolean,
        transcribe: (from: Int, to: Int) -> String,
    ): Boolean {
        var decoded = false
        ends.forEachIndexed { i, end ->
            val to = minOf(end + LivePhrasePlanner.MARGIN_SAMPLES, totalSamples)
            if (to <= decodedUntil) return@forEachIndexed
            // Joined to an already long passage, a long phrase would leave too much to decode
            // at once: the slowest waits came from there (D48).
            if (decodedUntil > openFrom && to - openFrom > joinSamples + joinSamples / 2) settle(transcribe)
            if (to - openFrom > MAX_JOINED_SAMPLES) {
                settle(transcribe)
                // A long silence came first. The phrase itself is shorter than this, so the cut
                // falls before it, and the silence is decoded only if audible.
                val from = to - MAX_JOINED_SAMPLES
                if (from > openFrom) decodeQuiet(from, audible, transcribe)
            }
            // Several phrases waiting at once need one decode, not one each.
            val next = ends.getOrNull(i + 1)
            if (next != null && next + LivePhrasePlanner.MARGIN_SAMPLES - openFrom <= joinSamples) {
                return@forEachIndexed
            }
            foundSpeech = true
            val heard = transcribe(openFrom, to).trim()
            // A joined decode that hears nothing must not erase words already heard.
            if (heard.isNotEmpty()) reopen(heard)
            decodedUntil = to
            decoded = true
            when {
                to - openFrom >= joinSamples -> settle(transcribe)
                // Now, while the user speaks, rather than after they stop.
                !stopped && to - openFrom >= ENOUGH_AFTER_SEAM -> mendSeam(transcribe)
            }
        }
        return decoded
    }

    /**
     * Settles the open passage, then decodes the audible parts of what the detector called
     * silence, up to [until].
     */
    fun decodeQuiet(
        until: Int,
        audible: (from: Int, to: Int) -> Boolean,
        transcribe: (from: Int, to: Int) -> String,
    ) {
        settle(transcribe)
        while (decodedUntil < until) {
            val end = minOf(decodedUntil + LivePhrasePlanner.FALLBACK_MAX_CHUNK_SAMPLES, until)
            if (audible(decodedUntil, end)) {
                foundSpeech = true
                val heard = transcribe(decodedUntil, end).trim()
                if (heard.isNotEmpty()) {
                    settledText.append(heard).append(' ')
                    seam = null
                }
            }
            decodedUntil = end
            openFrom = end
        }
    }

    /**
     * Takes a new decode of the open passage. What an earlier one did to the word before the seam is
     * undone, as the passage may begin differently now.
     */
    private fun reopen(text: String) {
        open = text
        val word = seam?.lastWord ?: return
        seam?.lastWord = null
        settledText.replace(0, settledText.length, Seams.withLastWord(settledText.toString(), word))
    }

    /** Call once after the last decode, before the final [text] is read. */
    fun finish(transcribe: (from: Int, to: Int) -> String) = settle(transcribe)

    private fun settle(transcribe: (from: Int, to: Int) -> String) {
        mendSeam(transcribe)
        seam = if (open.isEmpty()) null else Seam(openFrom)
        if (open.isNotEmpty()) settledText.append(open).append(' ')
        open = ""
        openFrom = decodedUntil
    }

    /**
     * Where the settled text and the open passage have a sentence stop or capital between them
     * that separate decoding may have invented, listens across the seam and follows that (D83).
     */
    private fun mendSeam(transcribe: (from: Int, to: Int) -> String) {
        val seam = seam ?: return
        if (!Seams.looksWrong(settledText, open)) return
        val side = if (stopped) ACROSS_AT_THE_END else ACROSS_SAMPLES
        // Every word is there already. A failure here costs a full stop, not the dictation.
        val heard = seam.heard ?: runCatching {
            transcribe(acrossFrom(seam, side), minOf(decodedUntil, openFrom + side))
        }.getOrDefault("").also { seam.heard = it }
        if (seam.lastWord == null) seam.lastWord = Seams.lastWord(settledText)
        val (before, after) = Seams.mend(settledText.toString(), open, heard)
        settledText.setLength(0)
        settledText.append(before)
        open = after
    }

    private fun acrossFrom(seam: Seam, side: Int) = maxOf(seam.from, openFrom - side)

    companion object {
        const val JOIN_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 8

        /** How much is decoded on each side of a seam to mend it. */
        private const val ACROSS_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 5

        /** The same once the user has stopped speaking, and waits for it. */
        private const val ACROSS_AT_THE_END = LivePhrasePlanner.SAMPLE_RATE * 3

        /** A seam can be mended once this much after it has been decoded. */
        private const val ENOUGH_AFTER_SEAM = LivePhrasePlanner.SAMPLE_RATE * 3

        /** Stays inside Whisper's 30 s window and bounds the work left at the end. */
        const val MAX_JOINED_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 30
    }
}
