package io.github.bebhuvan.yawp.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LoudnessTest {
    @Test
    fun silenceAndRoomNoiseStayAtZero() {
        assertEquals(0f, loudnessFromRms(0.0), 0f)
        assertEquals(0f, loudnessFromRms(0.001), 0f)
    }

    @Test
    fun ordinaryPhoneSpeechFillsTheMiddleOfTheScale() {
        // The bug: at RMS 0.02 the old straight scale gave 0.16, a nearly flat ribbon.
        val talking = loudnessFromRms(0.02)
        assertTrue("was $talking", talking > 0.4f && talking < 0.7f)
        assertTrue(loudnessFromRms(0.005) > 0.15f)
    }

    @Test
    fun loudSpeechIsCappedAtOne() {
        assertEquals(1f, loudnessFromRms(0.5), 0f)
    }
}
