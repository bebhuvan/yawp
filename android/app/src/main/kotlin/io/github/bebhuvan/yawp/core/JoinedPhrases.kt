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

    /** Where the open passage starts; audio before this is never needed again. */
    var openFrom = 0
        private set

    /** Everything before this sample has been decoded at least once. */
    var decodedUntil = 0
        private set

    /** Whether anything sounded enough like speech to be decoded, whatever was made of it. */
    var foundSpeech = false
        private set

    /** Text that later speech can no longer change. */
    val settled: String get() = settledText.toString()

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
            if (decodedUntil > openFrom && to - openFrom > joinSamples + joinSamples / 2) settle()
            if (to - openFrom > MAX_JOINED_SAMPLES) {
                settle()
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
            if (heard.isNotEmpty()) open = heard
            decodedUntil = to
            decoded = true
            if (to - openFrom >= joinSamples) settle()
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
        settle()
        while (decodedUntil < until) {
            val end = minOf(decodedUntil + LivePhrasePlanner.FALLBACK_MAX_CHUNK_SAMPLES, until)
            if (audible(decodedUntil, end)) {
                foundSpeech = true
                open = transcribe(decodedUntil, end).trim()
            }
            decodedUntil = end
            settle()
        }
    }

    private fun settle() {
        if (open.isNotEmpty()) settledText.append(open).append(' ')
        open = ""
        openFrom = decodedUntil
    }

    companion object {
        const val JOIN_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 8

        /** Stays inside Whisper's 30 s window and bounds the work left at the end. */
        const val MAX_JOINED_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 30
    }
}
