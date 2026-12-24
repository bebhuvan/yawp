package io.github.bebhuvan.yawp.engine

import android.content.ComponentCallbacks2
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class EngineGuardsTest {
    @Test
    fun memoryGuardAllowsSufficientRamAndRejectsLowMemory() {
        val mb = 1024L * 1024L
        assertTrue(
            MemoryGuard.evaluate(
                availBytes = 2000 * mb,
                thresholdBytes = 200 * mb,
                lowMemory = false,
                onnxBytes = 100 * mb,
            ) is MemoryCheckResult.Ok,
        )

        assertTrue(
            MemoryGuard.evaluate(
                availBytes = 600 * mb,
                thresholdBytes = 200 * mb,
                lowMemory = false,
                onnxBytes = 480 * mb,
            ) is MemoryCheckResult.Insufficient,
        )

        assertTrue(
            MemoryGuard.evaluate(
                availBytes = 2000 * mb,
                thresholdBytes = 200 * mb,
                lowMemory = true,
                onnxBytes = 50 * mb,
            ) is MemoryCheckResult.Insufficient,
        )
    }

    @Test
    fun cuesAreShortQuietClickFreeAndPitchDirectional() {
        fun zeroCrossings(samples: ShortArray, from: Int, to: Int): Int {
            var count = 0
            for (i in from until to - 1) {
                if ((samples[i] >= 0) != (samples[i + 1] >= 0)) count++
            }
            return count
        }

        for (cue in Cue.entries) {
            val samples = CuePlayer.generateToneSamples(cue, 48_000)
            // Two 70 ms notes = 140 ms = 6720 samples at 48 kHz
            assertTrue(abs(samples.size - 6720) <= 2)
            val half = samples.size / 2
            // Edge samples fade to silence to avoid clicks
            for (edge in listOf(0, half - 1, half, samples.size - 1)) {
                assertTrue(abs(samples[edge].toInt()) < 400)
            }
        }

        val start = CuePlayer.generateToneSamples(Cue.START, 48_000)
        val stop = CuePlayer.generateToneSamples(Cue.STOP, 48_000)
        val half = start.size / 2
        assertTrue(zeroCrossings(start, half, start.size) > zeroCrossings(start, 0, half))
        assertTrue(zeroCrossings(stop, half, stop.size) < zeroCrossings(stop, 0, half))
    }

    @Test
    fun trimMemoryReleasesIdleEngineOnBackgroundLevelWithoutUnloadingOnUiHidden() {
        assertFalse(YawpEngineCoordinator.shouldReleaseIdleEngineOnTrim(ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN))
        assertTrue(YawpEngineCoordinator.shouldReleaseIdleEngineOnTrim(ComponentCallbacks2.TRIM_MEMORY_BACKGROUND))
    }
}
