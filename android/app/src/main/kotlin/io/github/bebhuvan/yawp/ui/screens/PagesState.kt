package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.lifecycle.ViewModel
import io.github.bebhuvan.yawp.core.Correction
import io.github.bebhuvan.yawp.core.Corrections
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.Passage
import io.github.bebhuvan.yawp.data.JOURNAL
import io.github.bebhuvan.yawp.data.OpenPage
import io.github.bebhuvan.yawp.data.PageChange
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.data.PageName
import io.github.bebhuvan.yawp.data.PagesRepository
import io.github.bebhuvan.yawp.data.SpokenTarget
import io.github.bebhuvan.yawp.data.TransformPreset
import io.github.bebhuvan.yawp.data.appendParagraph
import io.github.bebhuvan.yawp.data.previewOf
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import java.io.IOException
import java.time.LocalDate

enum class PageField { TITLE, TEXT }

/**
 * The pages and the one being edited. It outlives the Pages screen, so a page stays open while its
 * settings are looked at, and the activity, so words being spoken still find it. Used on the main
 * thread; files are touched only on the page thread.
 */
@Stable
class PagesState(private val coordinator: YawpEngineCoordinator) : ViewModel() {
    var pages by mutableStateOf<List<PageEntry>>(emptyList())
        private set

    var folders by mutableStateOf<List<String>>(emptyList())
        private set

    /** The folder the list of pages is showing; all of them when null. */
    var shownFolder by mutableStateOf<String?>(null)

    /** The words of each page as last read, by [wordsKey]. */
    private val words = mutableStateMapOf<String, String>()

    var open by mutableStateOf<OpenPage?>(null)
        private set

    /** Whether the open page was reached from Home, which is then where Back leads. */
    var fromHome = false
        private set
    /** Where the cursor goes when the open page is shown; nowhere when it was opened to be read. */
    private var startsIn: PageField? = null
    var title by mutableStateOf("")

    /** The open page's folder. */
    var folder by mutableStateOf<String?>(null)
        private set
    var text by mutableStateOf(TextFieldValue(""))
        private set
    var lastChange by mutableStateOf<PageChange?>(null)
        private set
    var polishing by mutableStateOf(false)
        private set
    private var spokenTarget: SpokenTarget? = null

    /**
     * The page as it was when words were last spoken into it, to see what is corrected. Kept until
     * something other than typing changes the page.
     */
    private var spoken: Passage? = null

    /** Corrections offered since yawp started. Each is offered once. */
    private val offered = HashSet<Pair<String, String>>()

    /** A corrected name to ask about: whether it should be right from now on. */
    var offer by mutableStateOf<Correction?>(null)
        private set
    private var revision = 0L
    private var listProblem: String? = null

    fun refresh() {
        coordinator.pageIo({ coordinator.pagesRepository().run { list() to folders() } }) { result ->
            result.onSuccess { (found, dirs) ->
                pages = found
                folders = dirs
                // It may have been renamed or deleted in another app.
                if (shownFolder != JOURNAL && shownFolder !in dirs) shownFolder = null
                listProblem = null
                val current = found.mapTo(HashSet(), ::wordsKey)
                words.keys.retainAll(current)
            }.onFailure {
                // The list is read often; the same trouble is told once.
                if (listProblem != it.message) coordinator.emitToast("Couldn't read your pages: ${it.message}")
                listProblem = it.message
            }
        }
    }

    /** Reads [page] for the lists, unless it has been read since it last changed. */
    fun readWords(page: PageEntry) {
        val key = wordsKey(page)
        if (key in words) return
        coordinator.pageIo({ coordinator.pagesRepository().read(page) }) { result ->
            // One that cannot be read is listed by its name alone; opening it says why.
            words[key] = result.getOrDefault("")
        }
    }

    fun wordsOf(page: PageEntry): String = words[wordsKey(page)].orEmpty()

    fun previewOf(page: PageEntry): String = previewOf(wordsOf(page), page.title)

    private fun wordsKey(page: PageEntry) = "${page.modifiedEpochSeconds} ${page.id}"

    /** A page nobody has named yet, in the folder being looked at. */
    fun startNew() {
        present(OpenPage(coordinator.pagesRepository(), null, shownFolder), "", home = false)
        folder = shownFolder
    }

    /** Where to put the cursor, told once: turning the phone must not move it back there. */
    fun takeStart(): PageField? = startsIn.also { startsIn = null }

    fun openToday() {
        val today = LocalDate.now()
        val repo = coordinator.pagesRepository()
        // Going back then shows the other days.
        shownFolder = JOURNAL
        coordinator.pageIo({ repo.journalEntry(today) }) { result ->
            result.onSuccess { begun ->
                if (begun != null) return@onSuccess openPage(begun) { startsIn = PageField.TEXT }
                val name = today.toString()
                present(OpenPage(repo, null, JOURNAL, given = name), "", home = false)
                folder = JOURNAL
                title = name
                // It has its name already.
                startsIn = PageField.TEXT
            }.onFailure { coordinator.emitToast("Couldn't open the journal: ${it.message}") }
        }
    }

    fun openPage(entry: PageEntry, fromHome: Boolean = false, onOpened: () -> Unit = {}) {
        val page = OpenPage(coordinator.pagesRepository(), entry)
        coordinator.pageIo({ page.read() }) { result ->
            result.onSuccess {
                present(page, it, fromHome)
                onOpened()
            }.onFailure { coordinator.emitToast("Couldn't open the page: ${it.message}") }
        }
    }

    private fun present(page: OpenPage, content: String, home: Boolean) {
        open = page
        fromHome = home
        startsIn = if (page.entry == null) PageField.TITLE else null
        folder = page.entry?.folder
        title = page.entry?.title?.takeUnless(PageName::isUntitled).orEmpty()
        text = TextFieldValue(content, TextRange(content.length))
        lastChange = null
        spokenTarget = null
        spoken = null
        polishing = false
    }

    /** What the user types, or where they put the cursor. */
    fun type(next: TextFieldValue) = edit(next, typed = true)

    /** Every change to the open page's text comes through here; [change] is what can be taken back after it. */
    private fun edit(next: TextFieldValue, change: PageChange? = null, typed: Boolean = false) {
        if (next.text != text.text) {
            revision += 1L
            spokenTarget = spokenTarget?.after(text.text, next.text)
            // Taking an older change back now would also throw away what was typed since.
            lastChange = change
            if (!typed) spoken = null
        }
        text = next
    }

    /**
     * Offers to remember a name that was corrected in the words last spoken, if there is one that is
     * neither known nor offered before. The next is offered after the next edit.
     */
    fun offerCorrection() {
        val passage = spoken ?: return
        val settings = coordinator.state.value.settings
        offer = Corrections.find(passage, text.text).firstOrNull { (heard, word) ->
            !settings.writes(word, heard) && offered.add(heard.lowercase() to word)
        } ?: return
    }

    /** Answers [offer], once it is on the screen. */
    fun takeOffer(): Correction? = offer.also { offer = null }

    /** Keeps the open page as it is on the screen. [onLost] is called if that could not be done. */
    fun save(onLost: () -> Unit = {}) {
        val page = open ?: return
        val typed = title
        val content = text.text
        coordinator.pageIo({ page.save(typed, content) }) { result ->
            result.onSuccess {
                val named = page.entry?.title
                // The name it really got: tidied, or with a number when another page had it.
                if (open === page && title == typed && named != null) {
                    title = if (typed.isBlank() && PageName.isUntitled(named)) "" else named
                }
            }.onFailure {
                coordinator.emitToast("Couldn't save page: ${it.message}")
                onLost()
            }
        }
    }

    fun close() {
        save()
        // Going back right after correcting a name counts too.
        offerCorrection()
        spoken = null
        open = null
        refresh()
    }

    /** Runs a change to the folders, tells what went wrong, and shows them as they now are. */
    private fun <T> change(problem: String, action: PagesRepository.() -> T, onDone: (T) -> Unit) {
        coordinator.pageIo({ coordinator.pagesRepository().action() }) { result ->
            result.onSuccess(onDone).onFailure { coordinator.emitToast("$problem: ${it.message}") }
            refresh()
        }
    }

    fun createFolder(name: String, onDone: (String) -> Unit) =
        change("Couldn't make the folder", { createFolder(name) }) { made ->
            folders = (folders + made).sortedBy { it.lowercase() }
            onDone(made)
        }

    fun renameFolder(from: String, name: String) =
        change("Couldn't rename the folder", { renameFolder(from, name) }) { now ->
            folders = folders.map { if (it == from) now else it }
            if (shownFolder == from) shownFolder = now
        }

    fun deleteFolder(name: String) = change("Couldn't delete the folder", { deleteFolder(name) }) {}

    fun move(page: PageEntry, target: String?) =
        change("Couldn't move the page", { move(page, target) }) {}

    /** Moves the open page, with what is on the screen kept first. */
    fun moveOpen(target: String?) {
        val page = open ?: return
        save()
        coordinator.pageIo({ page.move(target) }) { result ->
            result.onSuccess {
                if (open !== page) return@onSuccess
                folder = target
                page.entry?.title?.takeUnless(PageName::isUntitled)?.let { title = it }
            }.onFailure { coordinator.emitToast("Couldn't move the page: ${it.message}") }
        }
    }

    /**
     * Makes a dictation a page in [target], and no longer history. [onDone] gets what undoes it,
     * unless the page is written in meanwhile.
     */
    fun fileAway(item: Dictation, target: String, onDone: (undo: () -> Unit) -> Unit) {
        val repo = coordinator.pagesRepository()
        change("Couldn't move it to “$target”", { fromDictation(target, item.text, item.at) }) { page ->
            coordinator.removeHistory(item.id)
            onDone {
                if (open?.entry?.id == page.id) {
                    coordinator.emitToast("Couldn't undo: the page is open")
                    return@onDone
                }
                coordinator.pageIo({
                    if (repo.read(page) != appendParagraph("", item.text)) {
                        throw IOException("the page has changed since")
                    }
                }) { result ->
                    // Back in history first, so the words are never in neither place.
                    result.onSuccess { coordinator.restoreHistory(item) { deleteQuietly(repo, page) } }
                        .onFailure { coordinator.emitToast("Couldn't undo: ${it.message}") }
                }
            }
        }
    }

    private fun deleteQuietly(repo: PagesRepository, page: PageEntry) {
        coordinator.pageIo({ repo.delete(page) }) { result ->
            result.onFailure { coordinator.emitToast("It is on Home again, but the page is still there: ${it.message}") }
            refresh()
        }
    }

    fun delete(page: PageEntry) {
        coordinator.pageIo({ coordinator.pagesRepository().delete(page) }) { result ->
            result.onSuccess {
                refresh()
                coordinator.emitToast("Page deleted")
            }.onFailure { coordinator.emitToast("Couldn't delete page: ${it.message}") }
        }
    }

    /** Takes in what another app, or a sync, wrote into the open page while yawp was away. */
    fun catchUp() {
        val page = open ?: return
        if (page.entry == null) return
        val seen = revision
        val onScreen = text.text
        coordinator.pageIo({ page.changedElsewhere(onScreen) }) { result ->
            val changed = result.getOrNull()
            if (changed != null && open === page && revision == seen) {
                coordinator.pageIo({ page.adopt(changed) }) {}
                edit(TextFieldValue(changed, TextRange(text.selection.end.coerceAtMost(changed.length))))
            }
        }
    }

    /** Marks where the words about to be spoken go, and returns what puts them there. */
    fun listen(): (DictationOutcome) -> Unit {
        val page = open ?: return {}
        val from = text.selection.min
        val to = text.selection.max
        spokenTarget = SpokenTarget(from, to, text.text.substring(from, to))
        return { outcome ->
            // Left and opened again meanwhile, it is the same page; the words then go to its end.
            if (open?.let(page::isSamePageAs) == true) speak(outcome) else speakLate(page, outcome)
        }
    }

    private fun speak(outcome: DictationOutcome) {
        // Corrections to what was said before are looked for now, or never.
        offerCorrection()
        // Into the text on the screen, so no typed edits are lost.
        val current = text.text
        val target = spokenTarget ?: SpokenTarget(current.length, current.length, "")
        spokenTarget = null
        val placed = target.place(current, outcome.text)
        edit(
            TextFieldValue(placed.applyTo(current), TextRange(placed.caret)),
            PageChange.Spoken(placed, current.substring(placed.start, placed.end)),
        )
        spoken = Passage(current.substring(0, placed.start), placed.insert, current.substring(placed.end))
        save(onLost = { coordinator.keepInHistory(outcome) })
    }

    private fun speakLate(page: OpenPage, outcome: DictationOutcome) {
        coordinator.pageIo({ page.append(outcome.text) }) { result ->
            result.onSuccess {
                coordinator.emitToast("Added to “${it.title}”")
                refresh()
            }.onFailure {
                coordinator.keepInHistory(outcome)
                coordinator.emitToast("Couldn't add to the page, so it is on Home: ${it.message}")
            }
        }
    }

    fun polish(preset: TransformPreset) {
        val page = open ?: return
        val whole = text.text
        val range = text.selection
        val chosen = if (range.collapsed) whole else whole.substring(range.min, range.max)
        if (chosen.isBlank()) {
            coordinator.emitToast("Nothing to polish yet")
            return
        }
        val asked = revision
        polishing = true
        coordinator.polishText(preset.instruction, chosen) { result ->
            if (open !== page) return@polishText
            polishing = false
            result.onSuccess { polished ->
                if (revision != asked) {
                    coordinator.emitToast("The page changed while polishing, so it was left as it is")
                    return@polishText
                }
                val next = if (range.collapsed) polished else whole.replaceRange(range.min, range.max, polished)
                val cursor = if (range.collapsed) next.length else range.min + polished.length
                edit(TextFieldValue(next, TextRange(cursor)), PageChange.Polished(whole))
                save()
            }.onFailure { coordinator.emitToast(it.message ?: "Polish failed") }
        }
    }

    fun takeBack() {
        if (polishing) return
        when (val change = lastChange) {
            null -> return
            is PageChange.Polished -> edit(TextFieldValue(change.previous, TextRange(change.previous.length)))
            is PageChange.Spoken -> {
                // Selected again, so it can be spoken over again at once.
                val start = change.edit.start
                edit(TextFieldValue(change.takenBack(text.text), TextRange(start, start + change.replaced.length)))
            }
        }
        save()
    }
}
