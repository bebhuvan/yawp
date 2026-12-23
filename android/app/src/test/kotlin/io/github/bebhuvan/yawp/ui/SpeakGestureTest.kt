package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.ui.components.HOLD_TO_TALK_MS
import io.github.bebhuvan.yawp.ui.components.SpeakAction
import io.github.bebhuvan.yawp.ui.components.speakActionOnPress
import io.github.bebhuvan.yawp.ui.components.speakActionOnRelease
import org.junit.Assert.assertEquals
import org.junit.Test

class SpeakGestureTest {
    private val ready = EngineStatus.Ready("parakeet-110m")

    @Test
    fun pressStartsOnlyWhenReady() {
        assertEquals(SpeakAction.START, speakActionOnPress(ready))
        assertEquals(SpeakAction.NONE, speakActionOnPress(EngineStatus.Recording))
        assertEquals(SpeakAction.NONE, speakActionOnPress(EngineStatus.Loading("parakeet-110m")))
        assertEquals(SpeakAction.NONE, speakActionOnPress(EngineStatus.Unavailable("no model")))
    }

    @Test
    fun releasingALongHoldStopsTheRecordingThePressStarted() {
        // The press itself moved the engine to Recording; the release must still stop it.
        assertEquals(SpeakAction.STOP, speakActionOnRelease(EngineStatus.Recording, HOLD_TO_TALK_MS))
        assertEquals(SpeakAction.STOP, speakActionOnRelease(EngineStatus.Recording, 3_500))
    }

    @Test
    fun aHoldReleasedBeforeTheMicrophoneOpenedStillStops() {
        assertEquals(SpeakAction.STOP, speakActionOnRelease(EngineStatus.Starting, HOLD_TO_TALK_MS))
        assertEquals(SpeakAction.NONE, speakActionOnPress(EngineStatus.Starting))
    }

    @Test
    fun releasingATapKeepsListeningHandsFree() {
        assertEquals(SpeakAction.NONE, speakActionOnRelease(EngineStatus.Recording, HOLD_TO_TALK_MS - 1))
        assertEquals(SpeakAction.NONE, speakActionOnRelease(EngineStatus.Transcribing, 3_500))
    }
}
