package io.github.bebhuvan.yawp.engine

import android.app.ActivityManager
import android.content.Context
import java.io.File

sealed interface MemoryCheckResult {
    data object Ok : MemoryCheckResult
    data class Insufficient(
        val availableMb: Long,
        val requiredMb: Long,
    ) : MemoryCheckResult
}

/**
 * Checks device available memory before loading native ONNX Runtime weights so an IME
 * process does not OOM-crash when a user selects a heavy model (DECISIONS.md D17, D37).
 */
object MemoryGuard {
    private const val MIN_HEADROOM_BYTES = 280L * 1024L * 1024L
    private const val WEIGHT_MULTIPLIER = 2.2

    fun checkForModel(context: Context, onnxBytes: Long): MemoryCheckResult {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager
        val memInfo = ActivityManager.MemoryInfo()
        if (am != null) {
            am.getMemoryInfo(memInfo)
            val procMemAvail = readProcMemAvailableBytes()
            val effectiveAvail = maxOf(memInfo.availMem, procMemAvail ?: 0L)
            return evaluate(
                availBytes = effectiveAvail,
                thresholdBytes = memInfo.threshold,
                lowMemory = memInfo.lowMemory,
                onnxBytes = onnxBytes,
            )
        }
        val procAvail = readProcMemAvailableBytes() ?: return MemoryCheckResult.Ok
        return evaluate(
            availBytes = procAvail,
            thresholdBytes = 64L * 1024L * 1024L,
            lowMemory = false,
            onnxBytes = onnxBytes,
        )
    }

    internal fun evaluate(
        availBytes: Long,
        thresholdBytes: Long,
        lowMemory: Boolean,
        onnxBytes: Long,
    ): MemoryCheckResult {
        val requiredBytes = maxOf(
            MIN_HEADROOM_BYTES,
            (onnxBytes.toDouble() * WEIGHT_MULTIPLIER).toLong(),
        )
        val usableBytes = (availBytes - thresholdBytes).coerceAtLeast(0L)
        return if (lowMemory || usableBytes < requiredBytes) {
            MemoryCheckResult.Insufficient(
                availableMb = usableBytes / (1024L * 1024L),
                requiredMb = requiredBytes / (1024L * 1024L),
            )
        } else {
            MemoryCheckResult.Ok
        }
    }

    private fun readProcMemAvailableBytes(): Long? = runCatching {
        File("/proc/meminfo").useLines { lines ->
            for (line in lines) {
                if (line.startsWith("MemAvailable:")) {
                    val kb = line.removePrefix("MemAvailable:")
                        .trim()
                        .substringBefore(' ')
                        .toLongOrNull()
                    if (kb != null) return@runCatching kb * 1024L
                }
            }
            null
        }
    }.getOrNull()
}
