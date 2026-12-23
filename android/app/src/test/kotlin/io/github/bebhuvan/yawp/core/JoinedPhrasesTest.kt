package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.IOException

/** The same cases as the tests in `core/src/live.rs`. */
class JoinedPhrasesTest {
    private val second = LivePhrasePlanner.SAMPLE_RATE

    /** Feeds phrase ends one at a time, as pauses arrive; each decode's text is its length. */
    private fun JoinedPhrases.decodeEach(vararg ends: Int): List<Int> {
        val decoded = ArrayList<Int>()
        for (end in ends) {
            decode(listOf(end * second - LivePhrasePlanner.MARGIN_SAMPLES), 100 * second) { from, to ->
                decoded.add((to - from) / second)
                "${(to - from) / second}s"
            }
        }
        return decoded
    }

    @Test
    fun phrasesJoinUntilThePassageIsLongEnoughThenSettle() {
        val phrases = JoinedPhrases()
        assertEquals(listOf(4, 9, 13, 5), phrases.decodeEach(4, 9, 13, 18))
        assertEquals("13s ", phrases.settled)
        assertEquals("13s 5s", phrases.text)
        assertEquals(13 * second, phrases.openFrom)
    }

    @Test
    fun aPassageNeverGrowsPastTheLongestDecode() {
        val phrases = JoinedPhrases()
        assertEquals(listOf(10, 25), phrases.decodeEach(10, 35))
        assertEquals("10s 25s ", phrases.settled)
    }

    @Test
    fun phrasesWaitingTogetherAreDecodedOnce() {
        val phrases = JoinedPhrases()
        var decodes = 0
        phrases.decode(listOf(2 * second, 5 * second, 8 * second), 10 * second) { _, _ ->
            decodes++
            "all"
        }
        assertEquals(1, decodes)
        assertEquals("all", phrases.text)
    }

    @Test
    fun aJoinedDecodeThatHearsNothingKeepsTheEarlierWords() {
        val phrases = JoinedPhrases()
        phrases.decodeEach(4)
        phrases.decode(listOf(8 * second), 10 * second) { _, _ -> " " }
        assertEquals("4s", phrases.text)
    }

    @Test
    fun quietSpeechAfterLouderPhrasesIsAddedAtTheEnd() {
        val phrases = JoinedPhrases()
        phrases.decodeEach(4)
        phrases.append("quiet tail", until = 7 * second)
        assertEquals("4s quiet tail", phrases.text)
        assertEquals(7 * second, phrases.decodedUntil)
    }

    @Test
    fun aFailedDecodeReachesTheCaller() {
        assertThrows(IOException::class.java) {
            JoinedPhrases().decode(listOf(second), 2 * second) { _, _ -> throw IOException("engine") }
        }
    }
}
