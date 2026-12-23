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
        audio.discardBefore(phrases.openFrom)
    }

    /**
     * When the detector has reported no phrase for a minute, the point up to which the audio is
     * decoded as quiet speech so that memory can be freed; otherwise null. It leaves the last
     * half minute, longer than any phrase the detector may still be in the middle of.
     */
    fun quietAudioToDecode(retained: Int, total: Int): Int? =
        if (retained > SAMPLE_RATE * 60) total - SAMPLE_RATE * 30 else null

    /**
     * Returns `true` when at least one 100 ms window has RMS loudness >= -46 dBFS,
     * distinguishing quiet speech from digital silence so VAD misses are never dropped.
     */
    fun hasAudibleEnergy(samples: FloatArray): Boolean {
        var offset = 0
        while (offset < samples.size) {
            val end = minOf(offset + ENERGY_WINDOW_SAMPLES, samples.size)
            val count = end - offset
            if (count > 0) {
                var sumSq = 0.0
                for (i in offset until end) {
                    val s = samples[i].toDouble()
                    sumSq += s * s
                }
                val rms = sqrt(sumSq / count.toDouble()).toFloat()
                if (rms >= AUDIBLE_RMS_FLOOR) return true
            }
            offset = end
        }
        return false
    }
}
