package io.github.bebhuvan.yawp.core

import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

/**
 * 16 kHz mono 16-bit PCM WAV codec matching `core/src/wav.rs` and `linux/src/unfinished.rs`.
 */
object WavCodec {
    const val SAMPLE_RATE = 16_000
    const val HEADER_BYTES = 44

    fun encodePcm16Mono(samples: FloatArray, sampleRate: Int = SAMPLE_RATE): ByteArray {
        val dataBytes = samples.size * 2
        val out = ByteBuffer.allocate(HEADER_BYTES + dataBytes).order(ByteOrder.LITTLE_ENDIAN)
        out.put("RIFF".toByteArray(Charsets.US_ASCII))
        out.putInt(36 + dataBytes)
        out.put("WAVE".toByteArray(Charsets.US_ASCII))
        out.put("fmt ".toByteArray(Charsets.US_ASCII))
        out.putInt(16) // PCM fmt chunk size
        out.putShort(1) // PCM format
        out.putShort(1) // mono
        out.putInt(sampleRate)
        out.putInt(sampleRate * 2)
        out.putShort(2) // block align
        out.putShort(16) // bits per sample
        out.put("data".toByteArray(Charsets.US_ASCII))
        out.putInt(dataBytes)
        for (sample in samples) {
            val clamped = sample.coerceIn(-1.0f, 1.0f)
            val pcm = (clamped * Short.MAX_VALUE.toFloat()).roundToInt()
                .coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt())
                .toShort()
            out.putShort(pcm)
        }
        return out.array()
    }

    /**
     * Hands the samples of a WAV that yawp wrote to [onBlock], [blockSamples] at a time: an hour
     * of audio is larger than the memory Android gives an app.
     */
    fun readWav16kMono(file: File, blockSamples: Int, onBlock: (FloatArray) -> Unit) {
        DataInputStream(BufferedInputStream(FileInputStream(file))).use { input ->
            try {
                val dataBytes = findData(input, file.path)
                if (dataBytes > file.length()) throw IOException("${file.path} is cut short")
                val bytes = ByteArray(blockSamples * 2)
                var remaining = dataBytes / 2
                while (remaining > 0) {
                    val count = minOf(blockSamples, remaining)
                    input.readFully(bytes, 0, count * 2)
                    val pcm = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
                    onBlock(FloatArray(count) { pcm.getShort().toFloat() / 32768.0f })
                    remaining -= count
                }
            } catch (e: EOFException) {
                throw IOException("${file.path} is cut short", e)
            }
        }
    }

    /** Reads up to the samples, checks they are what yawp records, and returns their byte count. */
    private fun findData(input: DataInputStream, label: String): Int {
        fun tag() = ByteArray(4).also { input.readFully(it) }.toString(Charsets.US_ASCII)
        fun int() = Integer.reverseBytes(input.readInt())
        fun short() = java.lang.Short.reverseBytes(input.readShort()).toInt()

        val riff = tag()
        int() // riff size
        if (riff != "RIFF" || tag() != "WAVE") throw IOException("Cannot read $label as a WAV file")
        var formatSeen = false
        while (true) {
            val chunk = tag()
            val size = int()
            if (size < 0) throw IOException("Corrupt WAV chunk in $label")
            var unread = size + size % 2
            when (chunk) {
                "data" -> {
                    if (!formatSeen) throw IOException("$label does not say what kind of audio it holds")
                    return size
                }

                "fmt " -> {
                    if (size < 16) throw IOException("Invalid fmt chunk in $label")
                    val format = short()
                    val channels = short()
                    val sampleRate = int()
                    int() // byte rate
                    short() // block align
                    val bitsPerSample = short()
                    if (format != 1 || channels != 1 || bitsPerSample != 16) {
                        throw IOException("Unsupported WAV encoding in $label (requires 16-bit mono PCM)")
                    }
                    if (sampleRate != SAMPLE_RATE) {
                        throw IOException("$label is $sampleRate Hz; yawp needs $SAMPLE_RATE Hz")
                    }
                    formatSeen = true
                    unread -= 16
                }
            }
            while (unread > 0) {
                val skipped = input.skipBytes(unread)
                if (skipped == 0) throw EOFException()
                unread -= skipped
            }
        }
    }
}
