package io.github.bebhuvan.yawp.ui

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
        val text = "one two three four five six seven"
        assertEquals(colors.heardVoice, colorOf(text, "seven"))
        assertEquals(colors.heardVoice, colorOf(text, "six"))
        assertEquals(colors.settledMid, colorOf(text, "five"))
        assertEquals(colors.settledOld, colorOf(text, "three"))
        assertEquals(null, colorOf(text, "two"))
    }

    @Test
    fun settledTextHasNoColourAndKeepsTheWords() {
        val annotated = settlingText("  said,  then written ", colors, settled = true)
        assertEquals("said, then written", annotated.text)
        assertTrue(annotated.spanStyles.isEmpty())
    }
}
