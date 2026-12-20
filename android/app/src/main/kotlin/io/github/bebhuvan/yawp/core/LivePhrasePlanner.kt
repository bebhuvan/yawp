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
    const val WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES = SAMPLE_RATE * 30 // 30 s (~1.9 MB float32)
    private const val ENERGY_WINDOW_SAMPLES = SAMPLE_RATE / 10 // 100 ms
    private const val AUDIBLE_RMS_FLOOR = 0.005f // ~ -46 dBFS

    enum class FinalDecodeAction {
        /** Re-decode the retained recording in one pass so VAD pauses don't split sentences. */
        DECODE_WHOLE_UTTERANCE,

        /** Decode only the remaining VAD segments (single phrase or long >30 s recording). */
        DECODE_REMAINING_SEGMENTS,
    }

    data class PhraseRules(
        val minPauseSeconds: Float = 0.8f,
        val maxPhraseSeconds: Float = 25.0f,
        val threshold: Float = 0.3f,
        val minSpeechDuration: Float = 0.1f,
        val windowSize: Int = 512,
    ) {
        val bufferSeconds: Float get() = maxPhraseSeconds + 10.0f
    }

    fun shouldDiscardDecodedAudio(totalSamples: Int): Boolean =
        totalSamples > WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES

    fun planFinalDecode(
        baseSample: Int,
        totalSamples: Int,
        alreadyDecodedPhrases: Int,
        pendingSegments: Int,
    ): FinalDecodeAction {
        val totalPhrases = alreadyDecodedPhrases + pendingSegments
        return if (baseSample == 0 &&
            totalSamples in 1..WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES &&
            totalPhrases >= 2
        ) {
            FinalDecodeAction.DECODE_WHOLE_UTTERANCE
        } else {
            FinalDecodeAction.DECODE_REMAINING_SEGMENTS
        }
    }

    fun nextContiguousRange(
        segmentEndSample: Int,
        totalSamples: Int,
        decodedUntil: Int,
    ): IntRange? {
        val to = minOf(segmentEndSample + MARGIN_SAMPLES, totalSamples)
        if (to <= decodedUntil) return null
        return decodedUntil until to
    }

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
