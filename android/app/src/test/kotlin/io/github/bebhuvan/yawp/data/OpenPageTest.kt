package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.ui.theme.Formatters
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
import java.time.LocalDate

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
        assertNull(other.changedElsewhere("old"))
        File(temp.root, "Other.md").writeText("new")
        assertEquals("new", other.changedElsewhere("old"))
        other.adopt("new")
        other.save("Other", "new and mine")
        assertFalse("Other (yawp).md" in files())
    }

    @Test
    fun typingWhileAnotherAppsChangeIsReadLosesNeither() {
        val page = open("Plan", "mine")
        File(temp.root, "Plan.md").writeText("theirs")
        // Read, but not taken: something was typed before it came.
        assertEquals("theirs", page.changedElsewhere("mine"))
        page.save("Plan", "mine!")
        assertEquals("theirs", File(temp.root, "Plan.md").readText())
        assertEquals("mine!", File(temp.root, "Plan (yawp).md").readText())

        val unsaved = open("Other", "old")
        File(temp.root, "Other.md").writeText("new")
        assertNull(unsaved.changedElsewhere("old, with typing not saved yet"))
    }

    @Test
    fun aPageLeavesUnderANameFreeInBothFolders() {
        val here = listOf("Plan.md", "Plan 2.md")
        assertEquals("Plan", nameToMoveUnder("Plan", here, listOf("Other.md")))
        assertEquals("Plan 3", nameToMoveUnder("Plan", here, listOf("Plan.md", "Plan 2 2.md")))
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

    @Test
    fun aPageKeepsItsWordsWhenItMoves() {
        val page = OpenPage(repo, null, "Book")
        page.save("Plan", "One")
        assertEquals("One", File(temp.root, "Book/Plan.md").readText())
        repo.create(null, "Plan")
        page.move(null)
        assertEquals("Plan 2", page.entry?.title)
        // The name it was given on the way is no wish to be asked for again.
        page.save("Plan", "One, two")
        page.move("Trip")
        assertEquals("One, two", File(temp.root, "Trip/${page.entry?.title}.md").readText())

        val draft = OpenPage(repo, null)
        draft.move("Trip")
        draft.save("", "Later")
        assertEquals("Later", File(temp.root, "Trip/Untitled.md").readText())
    }

    @Test
    fun foldersAreMadeRenamedAndDeletedWithoutLosingAPage() {
        assertEquals("Trip-2026", repo.createFolder(" Trip/2026 "))
        assertThrows(IOException::class.java) { repo.createFolder("trip-2026") }
        assertThrows(IOException::class.java) { repo.createFolder(" .. ") }
        assertThrows(IOException::class.java) { repo.createFolder("journal") }
        File(temp.root, ".obsidian").mkdir()
        repo.createFolder("book")
        assertEquals(listOf("book", "Trip-2026"), repo.folders())
        assertThrows(IOException::class.java) { repo.renameFolder("book", "Trip-2026") }
        assertEquals("Novel", repo.renameFolder("book", "Novel"))

        repo.write(repo.create(null, "Plan"), "outside")
        repo.write(repo.create("Novel", "Plan"), "inside")
        val cover = File(temp.root, "Novel/cover.png").also { it.createNewFile() }
        assertThrows(IOException::class.java) { repo.deleteFolder("Novel") }
        assertEquals("inside", File(temp.root, "Novel/Plan.md").readText())
        cover.delete()
        repo.deleteFolder("Novel")
        assertEquals(listOf("Trip-2026"), repo.folders())
        assertEquals("outside", File(temp.root, "Plan.md").readText())
        assertEquals("inside", File(temp.root, "Plan 2.md").readText())
    }

    @Test
    fun somethingSaidBecomesAPageOfTheSameTime() {
        assertEquals("Buy eggs, milk and-or bread today", PageName.fromWords("\nBuy eggs, milk and/or bread today, please."))
        assertEquals("Untitled", PageName.fromWords("..."))
        repo.fromDictation("Shopping", "Buy eggs.", 1_700_000_000)
        val page = repo.list().single()
        assertEquals("Shopping", page.folder)
        assertEquals(1_700_000_000, page.modifiedEpochSeconds)
        assertEquals("Buy eggs.\n", repo.read(page))
    }

    @Test
    fun lookingAtTodaysJournalLeavesNothingBehind() {
        val day = LocalDate.of(2026, 12, 25)
        val looked = OpenPage(repo, null, JOURNAL, given = "$day")
        looked.save("$day", "")
        assertEquals(emptyList<String>(), repo.folders())
        looked.save("$day", "Woke early.")
        assertEquals("Woke early.", repo.read(repo.journalEntry(day)!!))

        val late = OpenPage(repo, null, JOURNAL, given = "2026-12-26")
        late.append("Said while leaving.")
        assertEquals("Said while leaving.\n", repo.read(repo.journalEntry(day.plusDays(1))!!))
    }

    @Test
    fun aDayOpenedAgainBeforeItsWordsArriveStaysOnePage() {
        fun today() = OpenPage(repo, null, JOURNAL, given = "2026-12-25")
        val left = today()
        val again = today()
        assertTrue(left.isSamePageAs(again))
        again.save("2026-12-25", "Typed.")
        assertTrue(left.isSamePageAs(again))
        assertTrue(left.isSamePageAs(OpenPage(repo, again.entry)))
        assertFalse(left.isSamePageAs(open("2026-12-25", "a page outside the journal")))
        assertFalse(OpenPage(repo, null).isSamePageAs(OpenPage(repo, null)))

        left.append("Said.")
        assertEquals("Typed.\n\nSaid.\n", repo.read(again.entry!!))
        assertEquals(1, repo.list().count { it.folder == JOURNAL })
    }

    @Test
    fun theJournalGoesByDayNotByLastChange() {
        for (title in listOf("Loose idea", "2025-12-31", "2026-12-24", "2026-01-02")) repo.create(JOURNAL, title)
        val inOrder = journalOrder(repo.list())
        assertEquals(listOf("2026-12-24", "2026-01-02", "2025-12-31", "Loose idea"), inOrder.map { it.title })
        val today = LocalDate.of(2026, 12, 25)
        assertEquals(LocalDate.of(2026, 1, 2), inOrder[1].journalDay)
        assertEquals("Loose idea", Formatters.pageName(inOrder[3], today))
        assertTrue(Formatters.pageName(inOrder[2], today).endsWith("2025"))
        assertEquals("2026-12-24", Formatters.pageName(inOrder[0].copy(folder = "Book"), today))
    }
}
