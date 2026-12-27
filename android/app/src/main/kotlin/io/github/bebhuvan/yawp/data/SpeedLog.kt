package io.github.bebhuvan.yawp.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File
import java.util.Locale

/** How long one dictation kept the user waiting after they stopped. Never holds any words. */
@Serializable
data class DictationSpeed(
    val at: Long,
    /** Length of the recording. */
    val seconds: Float,
    val model: String,
    val threads: Int,
    /** Finishing work that was already under way when the user stopped. */
    @SerialName("queued_ms")
    val queuedMs: Long,
    /** Decoding what was left. */
    @SerialName("decode_ms")
    val decodeMs: Long,
    /** Tidying and Auto-clean. */
    @SerialName("clean_ms")
    val cleanMs: Long,
    @SerialName("auto_clean")
    val autoClean: Boolean,
) {
    val waitMs: Long get() = queuedMs + decodeMs + cleanMs
}

/** The last [KEEP] timings, kept on this phone so speed is measured, not guessed (D46). */
class SpeedLog(private val file: File) {
    private val json = Json { ignoreUnknownKeys = true }
    private var cached: List<DictationSpeed>? = null

    @Synchronized
    fun add(speed: DictationSpeed): List<DictationSpeed> {
        val existing = cached ?: read()
        val updated = (existing + speed).takeLast(KEEP)
        val lines = updated.joinToString("") {
            json.encodeToString(DictationSpeed.serializer(), it) + "\n"
        }
        AtomicFileOps.replaceAtomically(file, lines.toByteArray(Charsets.UTF_8))
        cached = updated
        return updated
    }

    @Synchronized
    fun read(): List<DictationSpeed> {
        if (!file.isFile) {
            cached = emptyList()
            return emptyList()
        }
        // Timings are only a measurement: a damaged line is dropped, not repaired.
        val parsed = file.readLines().mapNotNull { line ->
            runCatching { json.decodeFromString(DictationSpeed.serializer(), line) }.getOrNull()
        }
        cached = parsed
        return parsed
    }

    companion object {
        const val KEEP = 200

        fun percentile(sorted: List<Long>, percent: Int): Long {
            val rank = maxOf((sorted.size * percent + 99) / 100, 1)
            return sorted[rank - 1]
        }

        /** One line for Settings, about the model in use; null until it has been used. */
        fun summary(speeds: List<DictationSpeed>, model: String): String? {
            val waits = speeds.filter { it.model == model }.map { it.waitMs }.sorted()
            if (waits.isEmpty()) return null
            val usual = seconds(percentile(waits, 50))
            val slow = seconds(percentile(waits, 90))
            return "Usually $usual after you stop, within $slow nine times in ten. Tap to copy the timings"
        }

        /** A table to paste elsewhere: durations only. */
        fun table(speeds: List<DictationSpeed>): String = buildString {
            append("model\tthreads\taudio s\tqueued ms\tdecode ms\tclean ms\twait ms\tauto-clean\n")
            for (s in speeds) {
                append("${s.model}\t${s.threads}\t${String.format(Locale.ROOT, "%.1f", s.seconds)}\t")
                append("${s.queuedMs}\t${s.decodeMs}\t${s.cleanMs}\t${s.waitMs}\t${s.autoClean}\n")
            }
        }

        private fun seconds(ms: Long): String = String.format(Locale.ROOT, "%.1f s", ms / 1000.0)
    }
}
