package io.github.bebhuvan.yawp.core

import java.io.File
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

    fun readWav16kMono(file: File): FloatArray {
        val bytes = file.readBytes()
        return decodeWav16k(bytes, file.path)
    }

    fun decodeWav16k(bytes: ByteArray, label: String = "audio.wav"): FloatArray {
        if (bytes.size < HEADER_BYTES) {
            throw IOException("Cannot read $label as a WAV file")
        }
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val riff = ByteArray(4).also { buf.get(it) }.toString(Charsets.US_ASCII)
        buf.getInt() // riff size
        val wave = ByteArray(4).also { buf.get(it) }.toString(Charsets.US_ASCII)
        if (riff != "RIFF" || wave != "WAVE") {
            throw IOException("Cannot read $label as a WAV file")
        }

        var audioFormat = -1
        var channels = -1
        var sampleRate = -1
        var bitsPerSample = -1
        var dataOffset = -1
        var dataLength = 0

        while (buf.remaining() >= 8) {
            val chunkId = ByteArray(4).also { buf.get(it) }.toString(Charsets.US_ASCII)
            val chunkSize = buf.getInt()
            if (chunkSize < 0 || chunkSize > buf.remaining()) {
                throw IOException("Corrupt WAV chunk in $label")
            }
            when (chunkId) {
                "fmt " -> {
                    if (chunkSize < 16) throw IOException("Invalid fmt chunk in $label")
                    val start = buf.position()
                    audioFormat = buf.getShort().toInt() and 0xFFFF
                    channels = buf.getShort().toInt() and 0xFFFF
                    sampleRate = buf.getInt()
                    buf.getInt() // byteRate
                    buf.getShort() // blockAlign
                    bitsPerSample = buf.getShort().toInt() and 0xFFFF
                    buf.position(start + chunkSize)
                }

                "data" -> {
                    dataOffset = buf.position()
                    dataLength = chunkSize
                    buf.position(dataOffset + chunkSize)
                }

                else -> buf.position(buf.position() + chunkSize)
            }
            if (chunkSize % 2 != 0 && buf.hasRemaining()) {
                buf.get()
            }
        }

        if (audioFormat != 1 || channels < 1 || bitsPerSample != 16 || dataOffset < 0) {
            throw IOException("Unsupported WAV encoding in $label (requires 16-bit PCM)")
        }
        if (sampleRate != SAMPLE_RATE) {
            throw IOException("$label is $sampleRate Hz; yawp needs $SAMPLE_RATE Hz")
        }

        val frameBytes = channels * 2
        val sampleCount = dataLength / frameBytes
        val result = FloatArray(sampleCount)
        val dataBuf = ByteBuffer.wrap(bytes, dataOffset, dataLength).order(ByteOrder.LITTLE_ENDIAN)
        for (i in 0 until sampleCount) {
            val ch0 = dataBuf.getShort()
            result[i] = ch0.toFloat() / 32768.0f
            for (c in 1 until channels) {
                dataBuf.getShort()
            }
        }
        return result
    }
}
