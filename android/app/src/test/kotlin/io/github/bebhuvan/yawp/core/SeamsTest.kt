package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same cases as the tests in `core/src/seam.rs`. */
class SeamsTest {
    private fun mended(before: String, after: String, heard: String) =
        Seams.mend(before, after, heard).let { (a, b) -> "$a|$b" }

    @Test
    fun aSeamLooksWrongWhenItsSidesDisagree() {
        assertTrue(Seams.looksWrong("The kettle is. ", "very hot"))
        assertTrue(Seams.looksWrong("I wonder ", "How it works"))
        assertFalse(Seams.looksWrong("The kettle is hot. ", "Pour it"))
        assertFalse(Seams.looksWrong("The kettle ", "is hot"))
        assertFalse(Seams.looksWrong("Then ", "I left"))
        assertFalse(Seams.looksWrong("Then ", "I'll go"))
        assertTrue(Seams.looksWrong("He said \"stop.\" ", "and left"))
        assertFalse(Seams.looksWrong("", "Hello"))
        assertFalse(Seams.looksWrong("Hello ", " "))
        assertFalse(Seams.looksWrong("名前。", "猫である"))
    }

    @Test
    fun aSeamIsMendedFromWhatIsHeardAcrossIt() {
        assertEquals("The kettle is |very hot", mended("The kettle is. ", "very hot", "kettle is very"))
        assertEquals("I wonder |how it works", mended("I wonder ", "How it works", "wonder how it"))
        assertEquals("It is late. |We go", mended("It is late ", "We go", "is late. We go"))
        assertEquals("met Asha |and left", mended("met Asha. ", "and left", "met asha and"))
        assertEquals("we met |Asha there", mended("we met ", "Asha there", "met Asha there"))
        assertEquals("un |été chaud", mended("un ", "Été chaud", "un été"))
        assertEquals("I asked |NASA about it", mended("I asked ", "NASA about it", "asked nasa about"))
        assertEquals("please tell |us that", mended("please tell. ", "us that", "tell US that"))
    }

    @Test
    fun aSeamHeardDifferentlyIsLeftAlone() {
        for (heard in listOf("", "kettle", "a kettle was very hot", "is quite very")) {
            assertEquals("The kettle is. |very hot", mended("The kettle is. ", "very hot", heard))
        }
        assertEquals("so - |Then", mended("so - ", "Then", "so - then"))
    }

    @Test
    fun theWordThatMayChangeIsHeldBack() {
        assertEquals("One. Two ", Seams.withoutLastWord("One. Two three. "))
        assertEquals("", Seams.withoutLastWord("One "))
        assertEquals("", Seams.withoutLastWord(""))
    }
}
