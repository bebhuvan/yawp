package io.github.bebhuvan.yawp.engine

import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.data.Keep
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executors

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
    fun cancellingWhileTheWordsAreWrittenDownStopsThemBeingTyped() {
        val gate = SessionGate()
        val token = gate.begin()
        gate.stop(token)
        assertTrue(gate.isWanted(token))
        // The microphone is closed already, so there is nothing for the caller to close.
        assertEquals(SessionGate.NONE, gate.cancel(token))
        assertFalse(gate.isWanted(token))
        assertFalse(gate.deliver(token))
        gate.end(token)
        assertTrue(gate.isWanted(gate.begin()))
    }

    @Test
    fun cancellingWhileListeningClosesTheMicrophoneAndDeliversNothing() {
        val gate = SessionGate()
        val token = gate.begin()
        assertEquals(token, gate.cancel(token))
        assertFalse(gate.isWanted(token))
        assertFalse(gate.deliver(token))
    }

    @Test
    fun aCancelThatComesAfterTheWordsWereGivenOutChangesNothing() {
        val gate = SessionGate()
        val token = gate.begin()
        assertFalse(gate.deliver(token))
        gate.stop(token)
        assertTrue(gate.deliver(token))
        assertEquals(SessionGate.NONE, gate.cancel(token))
        assertTrue(gate.isWanted(token))
        gate.end(token)
        assertFalse(gate.isWanted(token))
    }

    @Test
    fun anOldCancelButtonCannotCancelTheNextDictation() {
        val gate = SessionGate()
        val old = gate.begin()
        gate.stop(old)
        gate.end(old)
        val current = gate.begin()
        gate.cancel(old)
        assertTrue(gate.isLive(current))
        gate.stop(current)
        gate.cancel(old)
        assertTrue(gate.deliver(current))
    }

    @Test
    fun cancelAndDeliveryNeverBothWin() {
        val pool = Executors.newFixedThreadPool(2)
        try {
            repeat(2_000) {
                val gate = SessionGate()
                val token = gate.begin()
                gate.stop(token)
                val start = CyclicBarrier(2)
                val delivered = pool.submit<Boolean> { start.await(); gate.deliver(token) }
                val cancelled = pool.submit { start.await(); gate.cancel(token) }
                cancelled.get()
                assertEquals(delivered.get(), gate.isWanted(token))
            }
        } finally {
            pool.shutdownNow()
        }
    }

    @Test
    fun lateNewsOfOneDictationLeavesTheNextOneAlone() {
        assertTrue(concernsSurface(own = 4L, token = 4L))
        assertTrue(concernsSurface(own = null, token = 4L))
        assertFalse(concernsSurface(own = 5L, token = 4L))
    }

    @Test
    fun secondsOfSpeechWithoutWordsCountAsFailed() {
        val threeSeconds = 3 * WavCodec.SAMPLE_RATE
        assertTrue(isUnheardSpeech(" ", foundSpeech = true, samples = threeSeconds, private = false))
        assertFalse(isUnheardSpeech("hello", foundSpeech = true, samples = threeSeconds, private = false))
        assertFalse(isUnheardSpeech("", foundSpeech = false, samples = threeSeconds, private = false))
        assertFalse(isUnheardSpeech("", foundSpeech = true, samples = threeSeconds - 1, private = false))
        assertFalse(isUnheardSpeech("", foundSpeech = true, samples = threeSeconds, private = true))
    }

    @Test
    fun passwordsNeverReachTheHistory() {
        assertFalse(goesIntoHistory("hunter two", private = true, isNote = false, keep = Keep.FOREVER))
        assertFalse(goesIntoHistory("hunter two", private = true, isNote = true, keep = Keep.FOREVER))
        assertTrue(goesIntoHistory("hello", private = false, isNote = false, keep = Keep.WEEK))
        assertFalse(goesIntoHistory("hello", private = false, isNote = false, keep = Keep.NOTHING))
        assertTrue(goesIntoHistory("hello", private = false, isNote = true, keep = Keep.NOTHING))
        assertFalse(goesIntoHistory("", private = false, isNote = true, keep = Keep.FOREVER))
        // A page keeps its own words, so they are not on Home a second time.
        assertFalse(goesIntoHistory("hello", private = false, isNote = true, keep = Keep.FOREVER, forPage = true))
    }
}
