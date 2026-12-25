package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same cases as the tests of `hear` in `core/src/live.rs`. */
class LostSpeechTest {
    private val second = LivePhrasePlanner.SAMPLE_RATE

    private fun sound(seconds: Int) = FloatArray(seconds * second) { 0.1f }

    @Test
    fun speechTheModelReturnedNothingForIsHeardInParts() {
        // 20 s of sound with a quiet moment at 8 s, which the model only hears in parts.
        val audio = sound(20).also { it.fill(0f, 8 * second, 8 * second + second / 2) }
        val lengths = ArrayList<Int>()
        val text = LivePhrasePlanner.hear(audio) { part ->
            lengths.add(part.size)
            if (part.size > 15 * second) "" else "all the words of part ${lengths.size}"
        }
        assertEquals("all the words of part 2 all the words of part 3", text)
        assertEquals(20 * second, lengths[1] + lengths[2])
        assertTrue(lengths[1] in 8 * second..8 * second + second / 2)
    }

    @Test
    fun oneWordForManySecondsOfSpeechIsNotBelieved() {
        val heard = listOf("Creep.", "Creep in twixt vows", "and change decrees of kings").iterator()
        assertEquals(
            "Creep in twixt vows and change decrees of kings",
            LivePhrasePlanner.hear(sound(20)) { heard.next() },
        )
    }

    @Test
    fun languagesWithoutSpacesAreBelieved() {
        val said = "吾輩は猫である名前はまだ無いどこで生れたかとんと見当がつかぬ"
        var decodes = 0
        assertEquals(said, LivePhrasePlanner.hear(sound(12)) { decodes++; said })
        assertEquals(1, decodes)
    }

    @Test
    fun aWordIsKeptWhenItsPartsHoldNoMore() {
        assertEquals("Hm.", LivePhrasePlanner.hear(sound(20)) { if (it.size == 20 * second) "Hm." else "" })
    }

    @Test
    fun silenceShortSoundsAndWordsAmongPausesAreBelievedAtOnce() {
        val mostlyPauses = FloatArray(20 * second).also { it.fill(0.1f, 0, 5 * second) }
        val cases = listOf(FloatArray(20 * second) to "", sound(5) to "", mostlyPauses to "Well, yes")
        for ((audio, said) in cases) {
            var decodes = 0
            assertEquals(said, LivePhrasePlanner.hear(audio) { decodes++; said })
            assertEquals(1, decodes)
        }
    }

    @Test
    fun longNoiseWithoutWordsCostsABoundedNumberOfDecodes() {
        var decoded = 0
        assertEquals("", LivePhrasePlanner.hear(sound(30)) { decoded += it.size; "" })
        assertTrue(decoded <= 5 * 30 * second)
    }
}
