package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.components.ends
import io.github.bebhuvan.yawp.ui.components.memory
import io.github.bebhuvan.yawp.ui.components.settle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceShapeTest {
    @Test
    fun endsNarrowToRoundCapsButNeverToAPoint() {
        assertTrue(ends(0.0) > 0.3)
        assertTrue(ends(1.0) > 0.5)
        assertEquals(1.0, ends(0.5), 1e-9)
        assertTrue(ends(0.0) < ends(1.0))
    }

    @Test
    fun olderSpeechIsQuieterSoTheSwellNeverPilesUpAtTheEdge() {
        assertTrue(memory(0.0) < memory(0.5))
        assertTrue(memory(0.5) < memory(0.8))
        assertEquals(0.0, settle(1.0), 1e-9)
        assertEquals(1.0, settle(0.5), 1e-9)
    }
}
