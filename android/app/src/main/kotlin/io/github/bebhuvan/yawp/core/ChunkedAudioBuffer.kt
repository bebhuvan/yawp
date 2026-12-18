package io.github.bebhuvan.yawp.core

/**
 * Keeps captured 16 kHz mono samples in fixed-size chunks instead of one continuously
 * reallocated array (DECISIONS.md D17).
 */
class ChunkedAudioBuffer(
    private val chunkSize: Int = SAMPLE_RATE,
) {
    private val chunks = ArrayList<FloatArray>()
    private var tailOffset = 0
    var totalSamples: Int = 0
        private set

    fun append(samples: FloatArray, count: Int = samples.size) {
        var srcOffset = 0
        val limit = count.coerceIn(0, samples.size)
        while (srcOffset < limit) {
            if (chunks.isEmpty() || tailOffset == chunkSize) {
                chunks.add(FloatArray(chunkSize))
                tailOffset = 0
            }
            val current = chunks[chunks.lastIndex]
            val toCopy = minOf(chunkSize - tailOffset, limit - srcOffset)
            System.arraycopy(samples, srcOffset, current, tailOffset, toCopy)
            tailOffset += toCopy
            srcOffset += toCopy
            totalSamples += toCopy
        }
    }

    fun slice(fromSample: Int, toSample: Int): FloatArray {
        val from = fromSample.coerceIn(0, totalSamples)
        val to = toSample.coerceIn(from, totalSamples)
        val length = to - from
        if (length == 0) return FloatArray(0)

        val out = FloatArray(length)
        var dst = 0
        var remaining = length
        var pos = from
        while (remaining > 0) {
            val chunkIdx = pos / chunkSize
            val inChunk = pos % chunkSize
            val copyLen = minOf(chunkSize - inChunk, remaining)
            System.arraycopy(chunks[chunkIdx], inChunk, out, dst, copyLen)
            dst += copyLen
            pos += copyLen
            remaining -= copyLen
        }
        return out
    }

    fun toFloatArray(): FloatArray = slice(0, totalSamples)

    fun clear() {
        chunks.clear()
        tailOffset = 0
        totalSamples = 0
    }

    companion object {
        const val SAMPLE_RATE = 16_000
    }
}
