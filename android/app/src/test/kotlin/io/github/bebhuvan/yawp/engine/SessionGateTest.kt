package io.github.bebhuvan.yawp.engine

import io.github.bebhuvan.yawp.data.Keep
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionGateTest {
    @Test
    fun aDoubleTapStartsOneDictationThatCanStillBeStopped() {
        val gate = SessionGate()
        val first = gate.begin()
        assertEquals(SessionGate.NONE, gate.begin())
        assertTrue(gate.isLive(first))
        assertEquals(first, gate.stop(first))
        assertFalse(gate.isLive(first))
    }

    @Test
    fun nothingStartsUntilTheLastOneIsWrittenDown() {
        val gate = SessionGate()
        val first = gate.begin()
        gate.stop(null)
        assertEquals(SessionGate.NONE, gate.begin())
        gate.end(first)
        val second = gate.begin()
        assertNotEquals(SessionGate.NONE, second)
        assertNotEquals(first, second)
    }

    @Test
    fun oneSurfaceCannotStopAnothersDictation() {
        val gate = SessionGate()
        val old = gate.begin()
        gate.stop(old)
        gate.end(old)
        val current = gate.begin()
        assertEquals(SessionGate.NONE, gate.stop(old))
        assertTrue(gate.isLive(current))
        assertEquals(current, gate.stop(null))
        assertEquals(SessionGate.NONE, gate.stop(null))
    }

    @Test
    fun aMicrophoneThatNeverOpenedLetsTheNextOneTry() {
        val gate = SessionGate()
        gate.end(gate.begin())
        assertNotEquals(SessionGate.NONE, gate.begin())
    }

    @Test
    fun passwordsNeverReachTheHistory() {
        assertFalse(goesIntoHistory("hunter two", private = true, isNote = false, keep = Keep.FOREVER))
        assertFalse(goesIntoHistory("hunter two", private = true, isNote = true, keep = Keep.FOREVER))
        assertTrue(goesIntoHistory("hello", private = false, isNote = false, keep = Keep.WEEK))
        assertFalse(goesIntoHistory("hello", private = false, isNote = false, keep = Keep.NOTHING))
        assertTrue(goesIntoHistory("hello", private = false, isNote = true, keep = Keep.NOTHING))
        assertFalse(goesIntoHistory("", private = false, isNote = true, keep = Keep.FOREVER))
    }
}
