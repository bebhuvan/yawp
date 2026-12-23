package io.github.bebhuvan.yawp.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class SpeedLogTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun speed(decodeMs: Long, model: String = "parakeet-v2") = DictationSpeed(
        at = 1, seconds = 9f, model = model, threads = 4,
        queuedMs = 100, decodeMs = decodeMs, cleanMs = 0, autoClean = false,
    )

    @Test
    fun keepsTheNewestTimingsAndSkipsADamagedLine() {
        val file = File(temp.root, "speed.jsonl")
        val log = SpeedLog(file)
        repeat(SpeedLog.KEEP + 1) { log.add(speed(it.toLong())) }
        assertEquals(SpeedLog.KEEP, log.read().size)
        assertEquals(1L, log.read().first().decodeMs)
        file.appendText("{half a li")
        assertEquals(SpeedLog.KEEP, log.read().size)
    }

    @Test
    fun summaryIsAboutTheModelInUse() {
        val speeds = (1L..10L).map { speed(it * 100) } + speed(9_000, model = "parakeet-110m")
        assertEquals(
            "Usually 0.6 s after you stop, within 1.0 s nine times in ten. Tap to copy the timings",
            SpeedLog.summary(speeds, "parakeet-v2"),
        )
        assertNull(SpeedLog.summary(speeds, "parakeet-v3"))
    }

    @Test
    fun aRetiredCleanUpModelIsReplacedOnLoading() {
        val store = SettingsStore(File(temp.root, "settings.json"))
        store.save(Settings(transform = TransformConfig(model = TextTransformer.RETIRED_MODEL)))
        assertEquals(Settings(), store.load().settings)
    }
}
