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
    fun aSeamLooksWrongUnlessBothSidesContinueTheSentence() {
        assertTrue(Seams.looksWrong("The kettle is. ", "very hot"))
        assertTrue(Seams.looksWrong("I wonder ", "How it works"))
        assertTrue(Seams.looksWrong("The kettle is hot. ", "Pour it"))
        assertTrue(Seams.looksWrong("We can do it, but. ", "I need help"))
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
        assertEquals(
            "accessible to |researchers and",
            mended("accessible to. ", "Researchers and", "accessible to researchers and"),
        )
        assertEquals(
            "for such projects, |I think",
            mended("for such projects. ", "I think", "such projects, I think"),
        )
        assertEquals("It is hot. |Pour it", mended("It is hot. ", "Pour it", "is hot. Pour it"))
        assertEquals("It is late. |We go", mended("It is late ", "We go", "is late. We go"))
        assertEquals("met Asha |and left", mended("met Asha. ", "and left", "met asha and"))
        assertEquals("we met |Asha there", mended("we met ", "Asha there", "met Asha there"))
        assertEquals("un |été chaud", mended("un ", "Été chaud", "un été"))
        assertEquals("I asked |NASA about it", mended("I asked ", "NASA about it", "asked nasa about"))
        assertEquals("please tell |us that", mended("please tell. ", "us that", "tell US that"))
        assertEquals(
            "wait no. No, |no it was fine",
            mended("wait no. No. ", "No it was fine", "wait no. No, no it was fine"),
        )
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
