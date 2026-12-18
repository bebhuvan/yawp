package io.github.bebhuvan.yawp.engine

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import kotlin.math.PI
import kotlin.math.roundToInt
import kotlin.math.sin

enum class Cue {
    START,
    STOP,
}

/**
 * Soft synthesized start/stop chimes matching `linux/src/sounds.rs` (DECISIONS.md D31):
 * two 70 ms sine notes (E5/A5), faded 12 ms on each edge so they never click.
 */
object CuePlayer {
    private const val GAIN = 0.12f
    private const val NOTE_MS = 70
    private const val FADE_MS = 12
    private const val LOW_HZ = 659.25f
    private const val HIGH_HZ = 880.0f
    private const val PLAYBACK_RATE = 48_000

    fun play(cue: Cue) {
        Thread({
            runCatching {
                val samples = generateToneSamples(cue, PLAYBACK_RATE)
                val byteCount = samples.size * 2
                val track = AudioTrack.Builder()
                    .setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                            .build(),
                    )
                    .setAudioFormat(
                        AudioFormat.Builder()
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setSampleRate(PLAYBACK_RATE)
                            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                            .build(),
                    )
                    .setBufferSizeInBytes(byteCount)
                    .setTransferMode(AudioTrack.MODE_STATIC)
                    .build()
                try {
                    track.write(samples, 0, samples.size)
                    track.play()
                    Thread.sleep((NOTE_MS * 2 + 80).toLong())
                } finally {
                    runCatching { track.stop() }
                    track.release()
                }
            }
        }, "yawp-cue").start()
    }

    internal fun generateToneSamples(cue: Cue, sampleRate: Int): ShortArray {
        val notes = when (cue) {
            Cue.START -> floatArrayOf(LOW_HZ, HIGH_HZ)
            Cue.STOP -> floatArrayOf(HIGH_HZ, LOW_HZ)
        }
        val noteLen = (NOTE_MS * sampleRate) / 1000
        val fadeLen = ((FADE_MS * sampleRate) / 1000).coerceAtLeast(1)
        val out = ShortArray(noteLen * notes.size)
        val twoPi = (2.0 * PI).toFloat()

        var outIdx = 0
        for (freq in notes) {
            for (i in 0 until noteLen) {
                val edge = minOf(i, noteLen - 1 - i)
                val envelope = if (edge < fadeLen) edge.toFloat() / fadeLen.toFloat() else 1.0f
                val phase = twoPi * freq * i.toFloat() / sampleRate.toFloat()
                val value = GAIN * envelope * sin(phase)
                out[outIdx++] = (value.coerceIn(-1.0f, 1.0f) * Short.MAX_VALUE.toFloat())
                    .roundToInt()
                    .toShort()
            }
        }
        return out
    }
}
