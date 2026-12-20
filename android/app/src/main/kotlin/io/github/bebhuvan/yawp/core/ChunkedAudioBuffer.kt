package io.github.bebhuvan.yawp.core

/**
 * Keeps captured 16 kHz mono samples in fixed-size chunks instead of one continuously
 * reallocated array (DECISIONS.md D17).
 */
class ChunkedAudioBuffer(
    private val chunkSize: Int = SAMPLE_RATE,
) {
    private val chunks = ArrayDeque<FloatArray>()
    private var tailOffset = 0
    var baseSample: Int = 0
        private set
    var totalSamples: Int = 0
        private set

    fun retainedSamples(): Int = totalSamples - baseSample

    fun append(samples: FloatArray, count: Int = samples.size) {
        var srcOffset = 0
        val limit = count.coerceIn(0, samples.size)
        while (srcOffset < limit) {
            if (chunks.isEmpty() || tailOffset == chunkSize) {
                chunks.addLast(FloatArray(chunkSize))
                tailOffset = 0
            }
            val current = chunks.last()
            val toCopy = minOf(chunkSize - tailOffset, limit - srcOffset)
            System.arraycopy(samples, srcOffset, current, tailOffset, toCopy)
            tailOffset += toCopy
            srcOffset += toCopy
            totalSamples += toCopy
        }
    }

    /**
     * Releases complete leading chunks strictly before [sampleIndex] so long recordings keep
     * bounded RAM while preserving global sample offsets for [slice].
     */
    fun discardBefore(sampleIndex: Int) {
        val target = sampleIndex.coerceIn(baseSample, totalSamples)
        val fullChunksToDrop = (target - baseSample) / chunkSize
        if (fullChunksToDrop <= 0) return
        val dropCount = minOf(fullChunksToDrop, chunks.size)
        repeat(dropCount) { chunks.removeFirst() }
        baseSample += dropCount * chunkSize
        if (chunks.isEmpty()) {
            tailOffset = 0
        }
    }

    fun slice(fromSample: Int, toSample: Int): FloatArray {
        val from = fromSample.coerceIn(baseSample, totalSamples)
        val to = toSample.coerceIn(from, totalSamples)
        val length = to - from
        if (length == 0) return FloatArray(0)

        val out = FloatArray(length)
        var dst = 0
        var remaining = length
        var pos = from
        while (remaining > 0) {
            val relative = pos - baseSample
            val chunkIdx = relative / chunkSize
            val inChunk = relative % chunkSize
            val copyLen = minOf(chunkSize - inChunk, remaining)
            System.arraycopy(chunks[chunkIdx], inChunk, out, dst, copyLen)
            dst += copyLen
            pos += copyLen
            remaining -= copyLen
        }
        return out
    }

    fun toFloatArray(): FloatArray = slice(baseSample, totalSamples)

    fun clear() {
        chunks.clear()
        baseSample = 0
        tailOffset = 0
        totalSamples = 0
    }

    companion object {
        const val SAMPLE_RATE = 16_000
    }
}
