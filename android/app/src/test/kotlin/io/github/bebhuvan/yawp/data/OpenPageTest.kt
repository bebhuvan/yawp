package io.github.bebhuvan.yawp.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class OpenPageTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val repo by lazy { FilePagesRepository(temp.root) }

    private fun files() = temp.root.list().orEmpty().sorted()

    private fun open(title: String, text: String): OpenPage {
        val entry = repo.create(null, title)
        repo.write(entry, text)
        return OpenPage(repo, entry).also { it.read() }
    }

    @Test
    fun aNewPageHasNoFileUntilItHasWordsOrAName() {
        val page = OpenPage(repo, null)
        page.save("", " ")
        assertNull(page.entry)
        assertTrue(files().isEmpty())

        page.save("", "First words")
        assertEquals("Untitled", page.entry?.title)
        page.save("My / plan", "First words")
        assertEquals(listOf("My - plan.md"), files())
        page.save("", "First words, and more")
        assertEquals(listOf("My - plan.md"), files())
        assertEquals("First words, and more", repo.read(page.entry!!))
    }

    @Test
    fun namingAPageNeverOpensOrReplacesAnother() {
        open("Plan", "the first")
        val second = OpenPage(repo, null)
        second.save("plan", "the second")
        assertEquals("plan 2", second.entry?.title)
        // The same name again is no new wish.
        second.save("plan", "the second, longer")
        assertEquals(listOf("Plan.md", "plan 2.md"), files())
        assertEquals("the first", File(temp.root, "Plan.md").readText())
    }

    @Test
    fun aPageChangedElsewhereIsKeptApart() {
        val page = open("Plan", "mine")
        File(temp.root, "Plan.md").writeText("theirs")
        page.save("Plan", "mine, longer")
        assertEquals("theirs", File(temp.root, "Plan.md").readText())
        assertEquals("mine, longer", File(temp.root, "Plan (yawp).md").readText())

        val other = open("Other", "old")
        assertNull(other.changedElsewhere())
        File(temp.root, "Other.md").writeText("new")
        assertEquals("new", other.changedElsewhere())
        other.save("Other", "new and mine")
        assertFalse("Other (yawp).md" in files())
    }

    @Test
    fun wordsThatComeLateGoToTheirPageUnlessItIsGone() {
        val page = open("Plan", "One.")
        assertEquals("Plan", page.append("Two.").title)
        assertEquals("One.\n\nTwo.\n", File(temp.root, "Plan.md").readText())
        repo.delete(page.entry!!)
        assertThrows(IOException::class.java) { page.append("Three.") }
        assertTrue(files().isEmpty())
    }

    @Test
    fun anyTitleBecomesAFileName() {
        assertEquals("a-b-c", PageName.fromTyped(" ..a/b\\c\n "))
        assertNull(PageName.fromTyped(" . "))
        val long = PageName.fromTyped("\uD83D\uDE00".repeat(80))!!
        assertEquals("\uD83D\uDE00".repeat(50), long)
        assertTrue(PageName.isUntitled("Untitled 2"))
        assertFalse(PageName.isUntitled("Untitled thoughts"))
    }

    @Test
    fun aPageIsShownByItsFirstWords() {
        assertEquals("Eggs", previewOf("# Shopping\n\n- Eggs\n", "Shopping"))
        assertEquals("Body", previewOf("---\ntags: x\n---\nBody", "T"))
        assertEquals("", previewOf("", "T"))
    }
}
