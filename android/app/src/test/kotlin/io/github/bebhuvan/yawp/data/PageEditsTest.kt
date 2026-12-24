package io.github.bebhuvan.yawp.data

import org.junit.Assert.assertEquals
import org.junit.Test

class PageEditsTest {
    /** The page after speaking [note] where `[` and `]` (or one `|`) stand, `|` where the cursor is left. */
    private fun spoken(page: String, note: String): String {
        val start = page.indexOfFirst { it in "[|" }
        val end = if (']' in page) page.indexOf(']') - 1 else start
        val text = page.filterNot { it in "[]|" }
        val edit = placeSpoken(text, start, end, note)
        return StringBuilder(edit.applyTo(text)).insert(edit.caret, '|').toString()
    }

    @Test
    fun wordsGoWhereTheCursorIs() {
        assertEquals("Note.\n|", spoken("|", "Note."))
        assertEquals("One.\n\nNote.\n|", spoken("One.|", "Note."))
        assertEquals("One.\n\nNote.\n|", spoken("One.|\n", "Note."))
        assertEquals("One. Note.|\n\nTwo.", spoken("One.|\n\nTwo.", "Note."))
        assertEquals("One.\n\nNote.| Two.", spoken("One.\n\n|Two.", "Note."))
        assertEquals("One. Note.| Two.", spoken("One. | Two.", "Note."))
        assertEquals("a (Note|) b", spoken("a (|) b", "Note"))
        assertEquals("नमस्ते दुनिया|\nx", spoken("नमस्ते|\nx", "दुनिया"))
        assertEquals("One.\n\nNote.|\n\nTwo.", spoken("One.\n|\nTwo.", "Note."))
        assertEquals("One.\n\nNote.|\n\nTwo.", spoken("One.\n\n|\n\nTwo.", "Note."))
    }

    @Test
    fun wordsSpokenOverASelectionReplaceIt() {
        assertEquals("One. New.| Three.", spoken("One. [Two.] Three.", "New."))
        assertEquals("One. New.|", spoken("One. [Two.]", "New."))
        assertEquals("a **New|** c", spoken("a **[b]** c", "New"))
        assertEquals("One.\n\nNew.|\n\nThree.", spoken("One.\n\n[Two.\n]\nThree.", "New."))
        assertEquals("One new| two", spoken("One[ ]two", "new"))
    }

    @Test
    fun aFullStopIsDroppedWhereTheSentenceGoesOn() {
        assertEquals("the slow red| fox", spoken("the [quick] fox", "slow red."))
        assertEquals("the wolf|.", spoken("the [fox].", "wolf."))
        assertEquals("the wolf...| ran", spoken("the [fox] ran", "wolf..."))
        assertEquals("the wolf.| Ran", spoken("the [fox] Ran", "wolf."))
    }

    /** [target] followed through [versions] of the page, then spoken into. */
    private fun landed(target: SpokenTarget, vararg versions: String): String {
        val now = versions.toList().zipWithNext().fold(target) { t, (old, new) -> t.after(old, new) }
        return now.place(versions.last(), "New.").applyTo(versions.last())
    }

    @Test
    fun typingWhileSpeakingDoesNotMisplaceTheWords() {
        val two = SpokenTarget(5, 9, "Two.")
        assertEquals("Zero. One. New. Three.", landed(two, "One. Two. Three.", "Zero. One. Two. Three."))
        assertEquals("One. New. Three. Four.", landed(two, "One. Two. Three.", "One. Two. Three. Four."))
        // Words typed over the selection are nobody's to replace.
        assertEquals("One. Typed New. Three.", landed(two, "One. Two. Three.", "One. Typed Three."))
        // Typing at the cursor goes before the words; the end of the page stays the end.
        assertEquals("One.!\n\nNew.\n", landed(SpokenTarget(4, 4, ""), "One.", "One.!"))
        // A page cut short leaves nowhere but its end.
        assertEquals("New.\n", landed(two, "One. Two. Three.", ""))
    }

    @Test
    fun spokenWordsAreTakenBackWhole() {
        for (page in listOf("One. Two. Three.", "One. Two.\n", "")) {
            for (selection in listOf(0 to 0, 5 to 9, page.length to page.length)) {
                val edit = placeSpoken(page, selection.first, selection.second, "New.")
                val change = PageChange.Spoken(edit, page.substring(edit.start, edit.end))
                assertEquals(page, change.takenBack(edit.applyTo(page)))
            }
        }
    }
}
