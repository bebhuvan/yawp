package io.github.bebhuvan.yawp.core

import kotlin.math.sqrt

/**
 * Contiguous chunk planning and quiet-speech energy fallback matching `core/src/live.rs`
 * (DECISIONS.md D15, D35).
 *
 * Silero VAD decides cut points on pauses, while the recognizer hears every contiguous
 * sample up to `segmentEnd + MARGIN` so quiet words between phrases are never dropped.
 */
object LivePhrasePlanner {
    const val SAMPLE_RATE = 16_000
    const val MARGIN_SAMPLES = SAMPLE_RATE / 4 // 0.25 s
    const val FALLBACK_MAX_CHUNK_SAMPLES = SAMPLE_RATE * 20 // 20 s
    private const val ENERGY_WINDOW_SAMPLES = SAMPLE_RATE / 10 // 100 ms
    private const val AUDIBLE_RMS_FLOOR = 0.005f // ~ -46 dBFS

    data class PhraseRules(
        val minPauseSeconds: Float = 0.8f,
        val maxPhraseSeconds: Float = 25.0f,
        val threshold: Float = 0.3f,
        val minSpeechDuration: Float = 0.1f,
        val windowSize: Int = 512,
    )

    /**
     * Frees the audio of [phrases] that has settled, so an hour of it never sits in memory. Short
     * recordings are kept whole. A long stretch without a phrase first goes to [decodeQuiet].
     */
    fun freeSettledAudio(audio: ChunkedAudioBuffer, phrases: JoinedPhrases, decodeQuiet: (until: Int) -> Unit) {
        if (audio.totalSamples <= JoinedPhrases.MAX_JOINED_SAMPLES) return
        quietAudioToDecode(retained = audio.retainedSamples(), total = audio.totalSamples)?.let(decodeQuiet)
        audio.discardBefore(phrases.neededFrom)
    }

    /**
     * When the detector has reported no phrase for a minute, the point up to which the audio is
     * decoded as quiet speech so that memory can be freed; otherwise null. It leaves the last
     * half minute, longer than any phrase the detector may still be in the middle of.
     */
    fun quietAudioToDecode(retained: Int, total: Int): Int? =
        if (retained > SAMPLE_RATE * 60) total - SAMPLE_RATE * 30 else null

    /** Below this, a result with hardly any letters is believed. */
    private const val MIN_RETRIED_SAMPLES = SAMPLE_RATE * 6

    /**
     * Transcribes [samples], not believing a long audible stretch with hardly a letter in it, like
     * `hear` in `core/src/live.rs`: Parakeet sometimes returns nothing at all, or one word, for many
     * seconds of clear speech, and finds the rest when the same audio comes in two parts (D66).
     */
    fun hear(samples: FloatArray, transcribe: (FloatArray) -> String): String {
        val text = transcribe(samples)
        val letters = letterCount(text)
        // Even slow speech has more than a letter for every second of sound. Words cannot be
        // counted: not every language puts spaces between them.
        if (samples.size < MIN_RETRIED_SAMPLES || letters.toLong() * SAMPLE_RATE >= audibleSamples(samples)) return text
        val cut = quietest(samples)
        val first = hear(samples.copyOfRange(0, cut), transcribe)
        val second = hear(samples.copyOfRange(cut, samples.size), transcribe)
        val parts = "${first.trim()} ${second.trim()}".trim()
        return if (letterCount(parts) > letters) parts else text
    }

    private fun letterCount(text: String): Int = text.count { it.isLetterOrDigit() }

    /** The middle of the quietest 100 ms in the middle half: the place least likely to cut a word in two. */
    private fun quietest(samples: FloatArray): Int {
        val from = samples.size / 4
        val windows = (samples.size - 2 * from) / ENERGY_WINDOW_SAMPLES
        val best = (0 until windows).minBy { loudness(samples, from + it * ENERGY_WINDOW_SAMPLES) }
        return from + best * ENERGY_WINDOW_SAMPLES + ENERGY_WINDOW_SAMPLES / 2
    }

    private const val AUDIBLE_SUB_WINDOW_SAMPLES = SAMPLE_RATE / 100 // 10 ms
    private const val WINDOW_SUB_WINDOWS = ENERGY_WINDOW_SAMPLES / AUDIBLE_SUB_WINDOW_SAMPLES // 10 = 100 ms
    private const val MIN_LOUD_SUB_WINDOWS = 6 // 60 ms; a 32 ms click spans at most 5 sub-windows

    /**
     * Requires a 100 ms sliding window with overall RMS at or above -46 dBFS and
     * at least 6 of its 10 sub-windows (10 ms each) at or above that floor, so a
     * 32 ms click cannot latch speech while brief dips inside quiet speech still do.
     */
    class AudibleWindow {
        private val subMeanSq = DoubleArray(WINDOW_SUB_WINDOWS)
        private var slot = 0
        private var filled = 0
        private var sumSq = 0.0
        private var count = 0
        var heard: Boolean = false
            private set

        fun push(samples: FloatArray) {
            var offset = 0
            while (!heard && offset < samples.size) {
                val take = minOf(AUDIBLE_SUB_WINDOW_SAMPLES - count, samples.size - offset)
                for (i in offset until offset + take) {
                    val s = samples[i].toDouble()
                    sumSq += s * s
                }
                count += take
                offset += take
                if (count == AUDIBLE_SUB_WINDOW_SAMPLES) {
                    subMeanSq[slot] = sumSq / AUDIBLE_SUB_WINDOW_SAMPLES
                    slot = (slot + 1) % WINDOW_SUB_WINDOWS
                    if (filled < WINDOW_SUB_WINDOWS) filled += 1
                    if (filled == WINDOW_SUB_WINDOWS) {
                        var total = 0.0
                        var loudSubs = 0
                        for (m in subMeanSq) {
                            total += m
                            if (sqrt(m).toFloat() >= AUDIBLE_RMS_FLOOR) loudSubs += 1
                        }
                        if (sqrt(total / WINDOW_SUB_WINDOWS).toFloat() >= AUDIBLE_RMS_FLOOR &&
                            loudSubs >= MIN_LOUD_SUB_WINDOWS
                        ) {
                            heard = true
                        }
                    }
                    sumSq = 0.0
                    count = 0
                }
            }
        }
    }

    /**
     * Returns `true` when at least one 100 ms window has RMS loudness >= -46 dBFS,
     * distinguishing quiet speech from digital silence so VAD misses are never dropped.
     */
    fun hasAudibleEnergy(samples: FloatArray): Boolean = audibleSamples(samples) > 0

    /** How much of [samples] lies in 100 ms windows louder than that floor. */
    private fun audibleSamples(samples: FloatArray): Int =
        (samples.indices step ENERGY_WINDOW_SAMPLES).sumOf { from ->
            if (loudness(samples, from) >= AUDIBLE_RMS_FLOOR) minOf(ENERGY_WINDOW_SAMPLES, samples.size - from) else 0
        }

    /** RMS loudness of the 100 ms starting at [from], or what there is of it. */
    private fun loudness(samples: FloatArray, from: Int): Float {
        val end = minOf(from + ENERGY_WINDOW_SAMPLES, samples.size)
        var sumSq = 0.0
        for (i in from until end) {
            val s = samples[i].toDouble()
            sumSq += s * s
        }
        return sqrt(sumSq / (end - from)).toFloat()
    }
}
