package io.github.bebhuvan.yawp.overlay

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
    fun aNoteRecordedInYawpDoesNotOpenThePill() {
        assertFalse(capsuleExpandedFor(capsuleStarted = false, engineBusy = true, showingResult = false))
    }

    @Test
    fun theCapsulesOwnDictationAndItsResultOpenThePill() {
        assertTrue(capsuleExpandedFor(capsuleStarted = true, engineBusy = true, showingResult = false))
        assertTrue(capsuleExpandedFor(capsuleStarted = false, engineBusy = false, showingResult = true))
        assertFalse(capsuleExpandedFor(capsuleStarted = true, engineBusy = false, showingResult = false))
    }
}
