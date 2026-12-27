package io.github.bebhuvan.yawp.engine

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import io.github.bebhuvan.yawp.core.WavCodec
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.log10
import kotlin.math.sqrt

/**
 * 16 kHz mono PCM16 capture via Android [AudioRecord] with loudness metering,
 * non-blocking stop signaling, and fault callbacks.
 */
class AudioRecorder {
    private val active = AtomicBoolean(false)

    @Volatile
    private var captureThread: Thread? = null

    @Volatile
    private var activeRecord: AudioRecord? = null

    @SuppressLint("MissingPermission")
    fun start(
        onSamples: (samples: FloatArray, loudness: Float) -> Unit,
        onFault: (String) -> Unit,
    ): Result<Unit> {
        if (!active.compareAndSet(false, true)) {
            return Result.failure(IllegalStateException("microphone is already open"))
        }

        val minBufBytes = AudioRecord.getMinBufferSize(
            WavCodec.SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBufBytes <= 0) {
            active.set(false)
            return Result.failure(IllegalStateException("16 kHz mono audio capture is unavailable"))
        }

        // At least ~200 ms buffer so scheduler jitter never drops frames.
        val bufferBytes = maxOf(minBufBytes * 2, WavCodec.SAMPLE_RATE * 2 / 5)
        val record = createAudioRecord(bufferBytes)
        if (record == null) {
            active.set(false)
            return Result.failure(IllegalStateException("could not open the microphone"))
        }

        try {
            record.startRecording()
            if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                record.release()
                active.set(false)
                return Result.failure(IllegalStateException("microphone refused to start recording"))
            }
        } catch (e: SecurityException) {
            record.release()
            active.set(false)
            return Result.failure(IllegalStateException("microphone permission is required"))
        } catch (e: Exception) {
            record.release()
            active.set(false)
            return Result.failure(e)
        }

        activeRecord = record
        val thread = Thread({
            val pcm = ShortArray(FRAME_SAMPLES)
            try {
                while (true) {
                    // After a stop, what the microphone already heard is still in Android's buffer:
                    // the last word. It is read without waiting until nothing is left.
                    val stopping = !active.get()
                    val mode = if (stopping) AudioRecord.READ_NON_BLOCKING else AudioRecord.READ_BLOCKING
                    val read = record.read(pcm, 0, pcm.size, mode)
                    if (read > 0) {
                        val floats = FloatArray(read)
                        var sumSq = 0.0
                        for (i in 0 until read) {
                            val s = pcm[i].toFloat() / 32768.0f
                            floats[i] = s
                            sumSq += (s * s).toDouble()
                        }
                        val loudness = loudnessFromRms(sqrt(sumSq / read.toDouble()))
                        onSamples(floats, loudness)
                    } else if (stopping) {
                        break
                    } else if (read < 0 && active.get()) {
                        onFault("AudioRecord read error ($read)")
                        break
                    }
                }
            } catch (e: Throwable) {
                if (active.get()) {
                    onFault(e.message ?: "microphone stopped unexpectedly")
                }
            } finally {
                activeRecord = null
                runCatching { record.stop() }
                runCatching { record.release() }
                active.set(false)
            }
        }, "yawp-audio-capture")
        captureThread = thread
        try {
            thread.start()
        } catch (e: Throwable) {
            activeRecord = null
            captureThread = null
            runCatching { record.stop() }
            runCatching { record.release() }
            active.set(false)
            return Result.failure(e)
        }
        return Result.success(Unit)
    }

    /**
     * Non-blocking stop signal safe to call on the UI thread; unblocks `AudioRecord.read()`
     * immediately without waiting for the capture thread to exit.
     */
    fun requestStop() {
        active.set(false)
        runCatching { activeRecord?.stop() }
    }

    /**
     * Signals stop and waits for the capture thread to exit so no further `onSamples`
     * callbacks can fire. Must be called off the UI thread.
     */
    fun stopAndJoin() {
        requestStop()
        val thread = captureThread
        captureThread = null
        if (thread != null && thread != Thread.currentThread()) {
            runCatching { thread.join(1500) }
        }
    }

    @SuppressLint("MissingPermission")
    private fun createAudioRecord(bufferBytes: Int): AudioRecord? {
        val sources = intArrayOf(
            MediaRecorder.AudioSource.VOICE_RECOGNITION,
            MediaRecorder.AudioSource.MIC,
        )
        for (source in sources) {
            val candidate = runCatching {
                AudioRecord(
                    source,
                    WavCodec.SAMPLE_RATE,
                    AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                    bufferBytes,
                )
            }.getOrNull()
            if (candidate != null) {
                if (candidate.state == AudioRecord.STATE_INITIALIZED) {
                    return candidate
                }
                candidate.release()
            }
        }
        return null
    }

    companion object {
        // 512 samples = 32 ms at 16 kHz, matching Silero VAD's native window size.
        private const val FRAME_SAMPLES = 512
    }
}

/**
 * Loudness for the voice line, 0 to 1, on a decibel scale (DECISIONS.md D41). Phone
 * microphones record ordinary speech at an RMS of about 0.005 to 0.05, which a straight scale
 * left in the bottom fifth; decibels follow how loud speech sounds. Room noise near -55 dBFS
 * stays at 0, and -15 dBFS (shouting close to the phone) fills it.
 */
internal fun loudnessFromRms(rms: Double): Float {
    if (rms <= 0.0) return 0f
    val decibels = 20.0 * log10(rms)
    return ((decibels + 55.0) / 40.0).coerceIn(0.0, 1.0).toFloat()
}
