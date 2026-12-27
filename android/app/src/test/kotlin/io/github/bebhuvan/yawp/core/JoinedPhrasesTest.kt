package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

/** The same cases as the tests in `core/src/live.rs`. */
class JoinedPhrasesTest {
    private val second = LivePhrasePlanner.SAMPLE_RATE
    private val silent = { _: Int, _: Int -> false }

    /** Feeds phrase ends one at a time, as pauses arrive; each decode's text is its length. */
    private fun JoinedPhrases.decodeEach(vararg ends: Int): List<Int> {
        val decoded = ArrayList<Int>()
        for (end in ends) {
            decode(listOf(end * second - LivePhrasePlanner.MARGIN_SAMPLES), 100 * second, silent) { from, to ->
                decoded.add((to - from) / second)
                "${(to - from) / second}s"
            }
        }
        return decoded
    }

    @Test
    fun phrasesJoinUntilThePassageIsLongEnoughThenSettle() {
        val phrases = JoinedPhrases(12 * second)
        assertEquals(listOf(4, 9, 13, 5), phrases.decodeEach(4, 9, 13, 18))
        assertEquals("13s 5s", phrases.text)
        assertEquals(13 * second, phrases.openFrom)
    }

    /** Feeds passages ending at the given seconds; [heard] is what a decode across a seam gives. */
    private fun JoinedPhrases.withSeams(heard: String, vararg passages: Pair<Int, String>): Int {
        var across = 0
        for ((end, words) in passages) {
            val passage = openFrom to end * second
            decode(listOf(end * second - LivePhrasePlanner.MARGIN_SAMPLES), 100 * second, silent) { from, to ->
                if (from to to == passage) words else heard.also { across++ }
            }
        }
        return across
    }

    @Test
    fun aStopInTheMiddleOfASentenceGoesOnceBothSidesAreHeard() {
        val phrases = JoinedPhrases()
        val first = 9 to "The kettle is."
        assertEquals(1, phrases.withSeams("kettle is very hot", first, 16 to "very hot today"))
        assertEquals("The kettle is very hot today", phrases.text)
        // The next decode of the passage does not listen across the seam again.
        assertEquals(0, phrases.withSeams("", 20 to "very hot today. Mind it."))
        assertEquals("The kettle is very hot today. Mind it.", phrases.text)
    }

    @Test
    fun aStopTakenAwayComesBackWhenTheNextWordTurnsOutDifferent() {
        val phrases = JoinedPhrases()
        val passages = arrayOf(9 to "It is late.", 12 to "we", 16 to "When we go home")
        assertEquals(1, phrases.withSeams("is late we", *passages))
        assertEquals("It is late. When we go home", phrases.text)
    }

    @Test
    fun aSeamWaitsForEnoughContextAfterItBeforeListeningAcross() {
        val phrases = JoinedPhrases()
        val passages = arrayOf(
            9 to "Accessible to.",
            10 to "Researchers",
            13 to "Researchers and scholars",
        )
        assertEquals(1, phrases.withSeams("accessible to researchers and scholars", *passages))
        assertEquals("Accessible to researchers and scholars", phrases.text)
    }

    @Test
    fun anAbruptStopAndCapitalAcrossASeamAreMended() {
        val phrases = JoinedPhrases()
        assertEquals(
            1,
            phrases.withSeams("accessible to researchers and", 9 to "Accessible to.", 14 to "Researchers and scholars"),
        )
        assertEquals("Accessible to researchers and scholars", phrases.text)

        val genuine = JoinedPhrases()
        assertEquals(1, genuine.withSeams("is hot. Pour it.", 9 to "It is hot.", 14 to "Pour it."))
        assertEquals("It is hot. Pour it.", genuine.text)
    }

    @Test
    fun aSeamThatCannotBeHeardCostsNoWords() {
        val phrases = JoinedPhrases()
        for ((end, words) in listOf(9 to "The kettle is.", 18 to "very hot")) {
            val passage = phrases.openFrom to end * second
            phrases.decode(listOf(end * second - LivePhrasePlanner.MARGIN_SAMPLES), 100 * second, silent) { from, to ->
                if (from to to == passage) words else throw IOException("across")
            }
        }
        assertEquals("The kettle is. very hot", phrases.text)
    }

    @Test
    fun aContinuingSeamCostsNothing() {
        val phrases = JoinedPhrases()
        assertEquals(0, phrases.withSeams("wrong", 9 to "The kettle", 18 to "is hot."))
        assertEquals("The kettle is hot.", phrases.text)
    }

    @Test
    fun aSeamNearTheEndIsMendedWhenTheDictationIsFinished() {
        val phrases = JoinedPhrases()
        assertEquals(0, phrases.withSeams("", 9 to "It is hot. Mind the."))
        phrases.stopped = true
        assertEquals(0, phrases.withSeams("", 12 to "kettle"))
        assertEquals("It is hot. Mind ", phrases.settled)
        // The audio before the seam is still needed.
        assertEquals(4 * second, phrases.neededFrom)
        phrases.finish { from, to ->
            assertEquals(6 * second to 12 * second, from to to)
            "mind the kettle"
        }
        assertEquals("It is hot. Mind the kettle", phrases.text)
    }

    @Test
    fun aPassageNeverGrowsPastTheLongestDecode() {
        val phrases = JoinedPhrases(12 * second)
        assertEquals(listOf(10, 25), phrases.decodeEach(10, 35))
        assertEquals("10s 25s", phrases.text)
    }

    @Test
    fun aLongSilenceIsNotDecodedWithThePhraseAfterIt() {
        val phrases = JoinedPhrases(12 * second)
        assertEquals(listOf(13, 30), phrases.decodeEach(13, 58))
        assertEquals("13s 30s", phrases.text)
    }

    @Test
    fun aLongPhraseIsNotJoinedToAnAlreadyLongPassage() {
        val phrases = JoinedPhrases(8 * second)
        // 7 s, then a phrase ending at 16 s: 9 s are decoded, not 16.
        assertEquals(listOf(7, 9), phrases.decodeEach(7, 16))
        assertEquals("7s 9s", phrases.text)
    }

    @Test
    fun phrasesWaitingTogetherAreDecodedOnce() {
        val phrases = JoinedPhrases(12 * second)
        var decodes = 0
        phrases.decode(listOf(2 * second, 5 * second, 8 * second), 10 * second, silent) { _, _ ->
            decodes++
            "all"
        }
        assertEquals(1, decodes)
        assertEquals("all", phrases.text)
    }

    @Test
    fun aJoinedDecodeThatHearsNothingKeepsTheEarlierWords() {
        val phrases = JoinedPhrases(12 * second)
        phrases.decodeEach(4)
        phrases.decode(listOf(8 * second), 10 * second, silent) { _, _ -> " " }
        assertEquals("4s", phrases.text)
    }

    @Test
    fun quietSpeechAfterLouderPhrasesIsAddedAtTheEnd() {
        val phrases = JoinedPhrases(12 * second)
        phrases.decodeEach(4)
        phrases.decodeQuiet(7 * second, audible = { _, _ -> true }) { _, _ -> "quiet tail" }
        assertEquals("4s quiet tail", phrases.text)
        assertEquals(7 * second, phrases.decodedUntil)
    }

    @Test
    fun speechThatBecomesNoWordsIsStillKnownToBeSpeech() {
        val silence = JoinedPhrases()
        silence.decodeQuiet(5 * second, audible = { _, _ -> false }) { _, _ -> "" }
        assertFalse(silence.foundSpeech)

        val phrase = JoinedPhrases()
        phrase.decode(listOf(4 * second), 5 * second, silent) { _, _ -> "" }
        assertTrue(phrase.foundSpeech)

        val quiet = JoinedPhrases()
        quiet.decodeQuiet(5 * second, audible = { _, _ -> true }) { _, _ -> "" }
        assertTrue(quiet.foundSpeech)
    }

    @Test
    fun aFailedDecodeReachesTheCaller() {
        assertThrows(IOException::class.java) {
            JoinedPhrases().decode(listOf(second), 2 * second, silent) { _, _ -> throw IOException("engine") }
        }
    }
}
