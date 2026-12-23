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

    /** Text that later speech can no longer change. */
    val settled: String get() = settledText.toString()

    /** Everything heard so far, including the passage that may still change. */
    val text: String get() = (settledText.toString() + open).trim()

    /**
     * Brings the text up to date with phrases ending at [ends], calling [transcribe] with
     * sample ranges. Returns whether anything was decoded.
     */
    fun decode(ends: List<Int>, totalSamples: Int, transcribe: (from: Int, to: Int) -> String): Boolean {
        var decoded = false
        ends.forEachIndexed { i, end ->
            val to = minOf(end + LivePhrasePlanner.MARGIN_SAMPLES, totalSamples)
            if (to <= decodedUntil) return@forEachIndexed
            if (to - openFrom > MAX_JOINED_SAMPLES) settle()
            // Several phrases waiting at once need one decode, not one each.
            val next = ends.getOrNull(i + 1)
            if (next != null && next + LivePhrasePlanner.MARGIN_SAMPLES - openFrom <= joinSamples) {
                return@forEachIndexed
            }
            val heard = transcribe(openFrom, to).trim()
            // A joined decode that hears nothing must not erase words already heard.
            if (heard.isNotEmpty()) open = heard
            decodedUntil = to
            decoded = true
            if (to - openFrom >= joinSamples) settle()
        }
        return decoded
    }

    /** Adds text for audio up to [until] that was decoded outside any detected phrase. */
    fun append(heard: String, until: Int) {
        settle()
        open = heard.trim()
        decodedUntil = until
        settle()
    }

    private fun settle() {
        if (open.isNotEmpty()) settledText.append(open).append(' ')
        open = ""
        openFrom = decodedUntil
    }

    companion object {
        const val JOIN_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 12

        /** Stays inside Whisper's 30 s window and bounds the work left at the end. */
        const val MAX_JOINED_SAMPLES = LivePhrasePlanner.SAMPLE_RATE * 30
    }
}
