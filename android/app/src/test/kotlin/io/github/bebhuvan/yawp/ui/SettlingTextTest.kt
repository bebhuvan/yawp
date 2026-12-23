package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.screens.RECORDING_LIMIT_SECONDS
import io.github.bebhuvan.yawp.ui.screens.listeningClock
import io.github.bebhuvan.yawp.ui.screens.settlingText
import io.github.bebhuvan.yawp.ui.theme.LightYawpColors
import org.junit.Assert.assertEquals
import org.junit.Test

class SettlingTextTest {
    private val colors = LightYawpColors

    private fun quietPart(text: String, settled: Boolean = false) =
        settlingText(text, colors, settled).let { annotated ->
            annotated.spanStyles.joinToString("") { annotated.text.substring(it.start, it.end) }
        }

    @Test
    fun theNewestWordsAreQuieterUntilTheySettle() {
        assertEquals("eight nine ten", quietPart("one two three four five six seven eight nine ten"))
    }

    @Test
    fun aShortPhraseIsNotAllQuiet() {
        // Seen on the phone: "Are understand?" came out entirely in the newest-word colour.
        assertEquals("understand?", quietPart("Are understand?"))
        assertEquals("", quietPart("Hello"))
    }

    @Test
    fun theClockCountsUpThenDownTheLastMinute() {
        assertEquals("0:10", listeningClock(10))
        assertEquals("Stops in 1:00", listeningClock(RECORDING_LIMIT_SECONDS - 60L))
        assertEquals("Stops in 0:05", listeningClock(RECORDING_LIMIT_SECONDS - 5L))
    }

    @Test
    fun settledTextIsAllInkAndKeepsTheWords() {
        val text = "  said,  then written "
        assertEquals("said, then written", settlingText(text, colors, settled = true).text)
        assertEquals("said, then written", settlingText(text, colors, settled = false).text)
        assertEquals("", quietPart(text, settled = true))
    }
}
