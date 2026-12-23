package io.github.bebhuvan.yawp.overlay

import io.github.bebhuvan.yawp.engine.EngineStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CapsulePlacementTest {
    private val screen = 1080
    private val bubble = 132

    @Test
    fun collapsedBubbleStaysWhereItIs() {
        assertEquals(CapsulePlacement(anchorEnd = false, x = 906), capsulePlacement(906, bubble, screen, expanded = false))
    }

    @Test
    fun bubbleOnTheRightGrowsLeftwardKeepingItsRightEdge() {
        // Right edge of the bubble is 1080 - 906 - 132 = 42 px from the screen's end.
        assertEquals(CapsulePlacement(anchorEnd = true, x = 42), capsulePlacement(906, bubble, screen, expanded = true))
    }

    @Test
    fun bubbleOnTheLeftGrowsRightwardKeepingItsLeftEdge() {
        assertEquals(CapsulePlacement(anchorEnd = false, x = 30), capsulePlacement(30, bubble, screen, expanded = true))
    }

    @Test
    fun bubbleDraggedPastTheEdgeNeverPlacesThePillOffScreen() {
        assertEquals(CapsulePlacement(anchorEnd = true, x = 0), capsulePlacement(1000, bubble, screen, expanded = true))
    }

    @Test
    fun aDictationFromElsewhereIsNeverDrawnAsTheCapsules() {
        for (busy in listOf(EngineStatus.Starting, EngineStatus.Recording, EngineStatus.Transcribing)) {
            assertEquals(CapsuleFace.BUBBLE, capsuleFace(ownsDictation = false, busy, showingNotice = false))
            // "Already listening in yawp" has to be readable, not hidden behind a ribbon.
            assertEquals(CapsuleFace.NOTICE, capsuleFace(ownsDictation = false, busy, showingNotice = true))
        }
    }

    @Test
    fun theCapsulesOwnDictationIsDrawnAndATapFinishesIt() {
        val faces = listOf(EngineStatus.Starting, EngineStatus.Recording, EngineStatus.Transcribing)
            .map { capsuleFace(ownsDictation = true, it, showingNotice = false) }
        assertEquals(listOf(CapsuleFace.OPENING, CapsuleFace.LISTENING, CapsuleFace.WRITING), faces)
        assertTrue(faces.all { it.isOwnDictation })
    }

    @Test
    fun aPressWhileANoticeShowsStartsANewDictation() {
        val face = capsuleFace(ownsDictation = false, EngineStatus.Ready("m"), showingNotice = true)
        assertEquals(CapsuleFace.NOTICE, face)
        assertFalse(face.isOwnDictation)
    }
}
