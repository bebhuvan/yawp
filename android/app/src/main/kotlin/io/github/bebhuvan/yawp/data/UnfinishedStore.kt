package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.WavCodec
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

data class UnfinishedRecording(
    val file: File,
    val at: Long,
    val seconds: Float,
)

/**
 * Crash-safe streaming spool for an in-progress recording matching `linux/src/unfinished.rs`
 * (DECISIONS.md D35). Flushes 16-bit LE PCM to `unfinished/.recording-<ts>.pcm` every ~2 s
 * (64 KiB) and deletes itself on clean finish or cancel.
 */
class RecordingSpool internal constructor(
    private val file: File,
    private val out: OutputStream,
) {
    private val pending = ByteArrayOutputStream(FLUSH_BYTES)
    private var scratch = ByteArray(1024)
    private var pendingSamples = 0
    var flushedSamples: Int = 0
        private set
    var writeFailed: Boolean = false
        private set

    fun append(samples: FloatArray) {
        val needed = samples.size * 2
        if (scratch.size < needed) {
            scratch = ByteArray(needed)
        }
        val bytes = scratch
        var idx = 0
        for (sample in samples) {
            val pcm = (sample.coerceIn(-1.0f, 1.0f) * Short.MAX_VALUE.toFloat())
                .roundToInt()
                .coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt())
                .toShort()
            bytes[idx++] = (pcm.toInt() and 0xFF).toByte()
            bytes[idx++] = ((pcm.toInt() ushr 8) and 0xFF).toByte()
        }
        pending.write(bytes, 0, needed)
        pendingSamples += samples.size
        if (pending.size() >= FLUSH_BYTES) {
            try {
                pending.writeTo(out)
                out.flush()
                flushedSamples += pendingSamples
                pendingSamples = 0
                pending.reset()
            } catch (e: IOException) {
                writeFailed = true
                throw e
            }
        }
    }

    val pcmFile: File
        get() = file

    fun closeWithoutDeleting() {
        if (!writeFailed) {
            try {
                if (pending.size() > 0) {
                    pending.writeTo(out)
                    out.flush()
                    flushedSamples += pendingSamples
                    pendingSamples = 0
                    pending.reset()
                } else {
                    out.flush()
                }
            } catch (_: IOException) {
                writeFailed = true
            }
        }
        runCatching { out.close() }
    }

    fun discard() {
        runCatching { out.close() }
        runCatching { if (file.exists()) file.delete() }
    }

    companion object {
        // ~2 seconds of 16 kHz mono 16-bit PCM.
        const val FLUSH_BYTES = WavCodec.SAMPLE_RATE * 2 * 2

        fun start(dir: File, atEpochSeconds: Long): RecordingSpool {
            if (!dir.exists() && !dir.mkdirs()) {
                throw IOException("Cannot create unfinished directory")
            }
            for (attempt in 1 until 100) {
                val name = if (attempt == 1) {
                    ".recording-$atEpochSeconds.pcm"
                } else {
                    ".recording-$atEpochSeconds-$attempt.pcm"
                }
                val candidate = File(dir, name)
                if (candidate.createNewFile()) {
                    return RecordingSpool(candidate, FileOutputStream(candidate))
                }
            }
            throw IOException("Too many spools with the same timestamp")
        }
    }
}

sealed interface FailedAudioOutcome {
    data class Kept(val file: File, val incomplete: Boolean = false) : FailedAudioOutcome
    data class DeferredToRestart(val incomplete: Boolean = false) : FailedAudioOutcome
    data object None : FailedAudioOutcome
}

/**
 * Keeps audio (> 0.5 s) of failed dictations as 16 kHz mono WAVs and recovers crash-leftover
 * `.recording-<ts>.pcm` spools on startup (DECISIONS.md D31, D35).
 */
class UnfinishedStore(private val dir: File) {
    fun startSpool(atEpochSeconds: Long): RecordingSpool =
        RecordingSpool.start(dir, atEpochSeconds)

    /**
     * Wraps any `.recording-<ts>.pcm` files left behind by a crash into normal `<ts>.wav`
     * files so they appear in Unfinished recordings.
     */
    fun recoverSpools(): Int {
        if (!dir.isDirectory) return 0
        val files = dir.listFiles() ?: return 0
        var recovered = 0
        for (file in files) {
            val name = file.name
            if (!file.isFile || !name.startsWith(".recording-") || !name.endsWith(".pcm")) {
                continue
            }
            val rest = name.removePrefix(".recording-").removeSuffix(".pcm")
            val at = rest.substringBefore('-').toLongOrNull() ?: continue
            val rawLen = file.length()
            if (rawLen > Int.MAX_VALUE.toLong()) {
                continue
            }
            val evenLen = rawLen.toInt() and 1.inv()
            var deleteSpool = true
            if (evenLen >= MIN_RECOVER_BYTES) {
                val header = wavHeader(evenLen)
                if (runCatching { writeNewWavFromPcmFile(at, header, file, evenLen) }.isSuccess) {
                    recovered += 1
                } else {
                    deleteSpool = false
                }
            }
            if (deleteSpool) {
                runCatching { file.delete() }
            }
        }
        return recovered
    }

    /**
     * Finalizes an active [RecordingSpool] into a playable `<ts>.wav` by streaming directly from
     * disk so recovering a long recording never allocates the whole audio buffer in RAM.
     */
    fun keepFromSpool(spool: RecordingSpool, atEpochSeconds: Long): File? {
        spool.closeWithoutDeleting()
        val file = spool.pcmFile
        if (!file.isFile) return null
        val rawLen = if (spool.writeFailed) {
            minOf(file.length(), spool.flushedSamples.toLong() * 2L)
        } else {
            file.length()
        }
        if (rawLen > Int.MAX_VALUE.toLong()) {
            return null
        }
        val evenLen = rawLen.toInt() and 1.inv()
        if (evenLen < MIN_RECOVER_BYTES) {
            runCatching { file.delete() }
            return null
        }
        val header = wavHeader(evenLen)
        val saved = writeNewWavFromPcmFile(atEpochSeconds, header, file, evenLen)
        runCatching { file.delete() }
        return saved
    }

    /**
     * Preserves audio when a recording fails. When [spool] failed mid-recording but RAM still
     * holds from sample 0, saves the complete RAM buffer and discards the truncated spool.
     * Otherwise finalizes [spool], leaving a recoverable `.pcm` for [recoverSpools] on next
     * startup if finalizing throws, and saves any unflushed RAM tail starting at
     * `spool.flushedSamples` so no gap is dropped.
     */
    fun keepFailedAudio(
        spool: RecordingSpool?,
        ramBaseSample: Int,
        ramTotalSamples: Int,
        ramSlice: (from: Int, to: Int) -> FloatArray,
        atEpochSeconds: Long,
        onError: (Throwable) -> Unit = {},
    ): FailedAudioOutcome {
        if (spool == null) {
            return try {
                val saved = keep(ramSlice(ramBaseSample, ramTotalSamples), atEpochSeconds)
                if (saved != null) FailedAudioOutcome.Kept(saved, incomplete = ramBaseSample > 0) else FailedAudioOutcome.None
            } catch (e: Throwable) {
                onError(e)
                FailedAudioOutcome.None
            }
        }
        if (spool.writeFailed && ramBaseSample == 0) {
            try {
                val saved = keep(ramSlice(0, ramTotalSamples), atEpochSeconds)
                spool.discard()
                return if (saved != null) FailedAudioOutcome.Kept(saved) else FailedAudioOutcome.None
            } catch (e: Throwable) {
                onError(e)
            }
        }
        val savedSpool = try {
            keepFromSpool(spool, atEpochSeconds)
        } catch (_: IOException) {
            if (isRecoverableSpool(spool.pcmFile)) {
                val incomplete = if (spool.writeFailed) {
                    saveTail(ramBaseSample, ramTotalSamples, spool.flushedSamples, ramSlice, atEpochSeconds, onError)
                } else {
                    false
                }
                return FailedAudioOutcome.DeferredToRestart(incomplete = incomplete)
            }
            null
        }
        if (savedSpool != null) {
            val incomplete = if (spool.writeFailed) {
                saveTail(ramBaseSample, ramTotalSamples, spool.flushedSamples, ramSlice, atEpochSeconds, onError)
            } else {
                false
            }
            return FailedAudioOutcome.Kept(savedSpool, incomplete = incomplete)
        }
        return try {
            val saved = keep(ramSlice(ramBaseSample, ramTotalSamples), atEpochSeconds)
            if (saved != null) FailedAudioOutcome.Kept(saved, incomplete = ramBaseSample > 0) else FailedAudioOutcome.None
        } catch (e: Throwable) {
            onError(e)
            FailedAudioOutcome.None
        }
    }

    /** Saves samples after [flushedSamples] when present; returns whether audio is missing or failed to save. */
    private fun saveTail(
        ramBaseSample: Int,
        ramTotalSamples: Int,
        flushedSamples: Int,
        ramSlice: (from: Int, to: Int) -> FloatArray,
        atEpochSeconds: Long,
        onError: (Throwable) -> Unit,
    ): Boolean {
        val hasGap = ramBaseSample > flushedSamples
        val tailStart = maxOf(flushedSamples, ramBaseSample)
        if (ramTotalSamples - tailStart < MIN_SAMPLES) return hasGap || ramTotalSamples > tailStart
        return try {
            keep(ramSlice(tailStart, ramTotalSamples), atEpochSeconds)
            hasGap
        } catch (e: Throwable) {
            onError(e)
            true
        }
    }

    private fun isRecoverableSpool(file: File): Boolean {
        if (!file.isFile) return false
        val rawLen = file.length()
        return rawLen <= Int.MAX_VALUE.toLong() && (rawLen and 1L.inv()) >= MIN_RECOVER_BYTES.toLong()
    }

    /**
     * Deletes the recording in [spool] only once [save] has stored its words. If that fails the
     * audio is kept as an unfinished recording; returns what to tell the user, or null.
     */
    fun discardOnceSaved(
        spool: RecordingSpool?,
        atEpochSeconds: Long,
        incomplete: Boolean = false,
        save: () -> Unit,
    ): String? {
        try {
            save()
        } catch (e: IOException) {
            val kept = try {
                spool != null && keepFromSpool(spool, atEpochSeconds) != null
            } catch (_: IOException) {
                if (spool != null && isRecoverableSpool(spool.pcmFile)) {
                    val restartPrefix = if (incomplete || spool.writeFailed) "Part of the audio" else "The audio"
                    // The spool file itself is still there and is recovered when yawp next starts.
                    return "${e.message}. $restartPrefix comes back under Unfinished recordings when yawp restarts"
                }
                return "${e.message}"
            }
            val partial = incomplete || (spool?.writeFailed == true)
            val prefix = if (partial) "Earlier audio" else "Audio"
            return if (kept) "${e.message}. $prefix kept under Unfinished recordings" else "${e.message}"
        }
        spool?.discard()
        return null
    }

    fun keep(samples: FloatArray, atEpochSeconds: Long): File? {
        if (samples.size < MIN_SAMPLES) return null
        if (!dir.exists() && !dir.mkdirs()) {
            throw IOException("Cannot create unfinished directory")
        }
        val wavBytes = WavCodec.encodePcm16Mono(samples)
        for (attempt in 1 until 100) {
            val name = if (attempt == 1) "$atEpochSeconds.wav" else "$atEpochSeconds-$attempt.wav"
            val target = File(dir, name)
            if (target.createNewFile()) {
                try {
                    FileOutputStream(target).use { out ->
                        out.write(wavBytes)
                        out.fd.sync()
                    }
                } catch (e: Throwable) {
                    runCatching { target.delete() }
                    throw e
                }
                return target
            }
        }
        throw IOException("Too many recordings with the same timestamp")
    }

    fun list(): List<UnfinishedRecording> {
        if (!dir.isDirectory) return emptyList()
        val files = dir.listFiles() ?: return emptyList()
        return files.mapNotNull { file ->
            if (!file.isFile || !file.extension.equals("wav", ignoreCase = true)) {
                return@mapNotNull null
            }
            val at = file.nameWithoutExtension
                .substringBefore('-')
                .toLongOrNull()
                ?: return@mapNotNull null
            val pcmBytes = (file.length() - WavCodec.HEADER_BYTES).coerceAtLeast(0L)
            val seconds = pcmBytes.toFloat() / 2.0f / WavCodec.SAMPLE_RATE.toFloat()
            UnfinishedRecording(file = file, at = at, seconds = seconds)
        }.sortedWith(
            compareByDescending<UnfinishedRecording> { it.at }
                .thenByDescending { it.file.name },
        )
    }

    fun remove(file: File) {
        if (file.exists() && !file.delete()) {
            throw IOException("Cannot delete ${file.name}")
        }
    }

    private fun writeNewWavFromPcmFile(at: Long, header: ByteArray, pcmFile: File, length: Int): File {
        val copyBuf = ByteArray(65_536)
        for (attempt in 1 until 100) {
            val name = if (attempt == 1) "$at.wav" else "$at-$attempt.wav"
            val target = File(dir, name)
            if (target.exists()) continue
            val tmp = File(dir, ".$name.tmp.${System.nanoTime()}")
            try {
                FileOutputStream(tmp).use { out ->
                    out.write(header)
                    FileInputStream(pcmFile).use { input ->
                        var remaining = length
                        while (remaining > 0) {
                            val toRead = minOf(copyBuf.size, remaining)
                            val read = input.read(copyBuf, 0, toRead)
                            if (read <= 0) break
                            out.write(copyBuf, 0, read)
                            remaining -= read
                        }
                    }
                    out.fd.sync()
                }
                try {
                    java.nio.file.Files.move(
                        tmp.toPath(),
                        target.toPath(),
                        java.nio.file.StandardCopyOption.ATOMIC_MOVE,
                    )
                    return target
                } catch (_: java.nio.file.FileAlreadyExistsException) {
                    continue
                } catch (_: IOException) {
                    if (!target.exists() && tmp.renameTo(target)) {
                        return target
                    }
                    if (target.exists()) continue
                    throw IOException("Cannot finalize ${target.name}")
                }
            } finally {
                if (tmp.exists()) {
                    tmp.delete()
                }
            }
        }
        throw IOException("Too many recordings with the same timestamp")
    }

    private fun wavHeader(dataBytes: Int): ByteArray {
        val out = ByteBuffer.allocate(WavCodec.HEADER_BYTES).order(ByteOrder.LITTLE_ENDIAN)
        out.put("RIFF".toByteArray(Charsets.US_ASCII))
        out.putInt(36 + dataBytes)
        out.put("WAVE".toByteArray(Charsets.US_ASCII))
        out.put("fmt ".toByteArray(Charsets.US_ASCII))
        out.putInt(16)
        out.putShort(1)
        out.putShort(1)
        out.putInt(WavCodec.SAMPLE_RATE)
        out.putInt(WavCodec.SAMPLE_RATE * 2)
        out.putShort(2)
        out.putShort(16)
        out.put("data".toByteArray(Charsets.US_ASCII))
        out.putInt(dataBytes)
        return out.array()
    }

    companion object {
        const val MIN_SAMPLES = WavCodec.SAMPLE_RATE / 2 // 0.5 s
        const val MIN_RECOVER_BYTES = MIN_SAMPLES * 2
    }
}
