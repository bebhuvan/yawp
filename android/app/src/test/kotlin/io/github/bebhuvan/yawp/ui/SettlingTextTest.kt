package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.screens.RECORDING_LIMIT_SECONDS
import io.github.bebhuvan.yawp.ui.screens.listeningCaption
import io.github.bebhuvan.yawp.ui.screens.settlingText
import io.github.bebhuvan.yawp.ui.theme.LightYawpColors
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SettlingTextTest {
    private val colors = LightYawpColors

    private fun colorOf(text: String, word: String) =
        settlingText(text, colors, settled = false).let { annotated ->
            val start = annotated.text.lastIndexOf(word)
            annotated.spanStyles.firstOrNull { it.start == start }?.item?.color
        }

    @Test
    fun newestWordsAreCoralAndOlderOnesCoolToInk() {
        val text = "one two three four five six seven eight nine ten"
        assertEquals(colors.heardVoice, colorOf(text, "ten"))
        assertEquals(colors.heardVoice, colorOf(text, "nine"))
        assertEquals(colors.settledMid, colorOf(text, "eight"))
        assertEquals(colors.settledOld, colorOf(text, "six"))
        assertEquals(null, colorOf(text, "five"))
    }

    @Test
    fun aShortPhraseIsNotAllCoral() {
        // Seen on the phone: "Are understand?" came out entirely coral and read as an error.
        val text = "Are understand?"
        assertEquals(null, colorOf(text, "Are"))
        assertEquals(colors.heardVoice, colorOf(text, "understand?"))
        assertTrue(settlingText("Hello", colors, settled = false).spanStyles.isEmpty())
    }

    @Test
    fun theCaptionSaysWhatATapDoesThenCountsDownTheLastMinute() {
        assertEquals("Tap to finish", listeningCaption(10, writing = false))
        assertEquals("Tap to finish", listeningCaption(RECORDING_LIMIT_SECONDS - 61L, writing = false))
        assertEquals("Stops in 1:00", listeningCaption(RECORDING_LIMIT_SECONDS - 60L, writing = false))
        assertEquals("Stops in 0:05", listeningCaption(RECORDING_LIMIT_SECONDS - 5L, writing = false))
        assertEquals("Writing it down", listeningCaption(30, writing = true))
    }

    @Test
    fun settledTextHasNoColourAndKeepsTheWords() {
        val annotated = settlingText("  said,  then written ", colors, settled = true)
        assertEquals("said, then written", annotated.text)
        assertTrue(annotated.spanStyles.isEmpty())
    }
}
