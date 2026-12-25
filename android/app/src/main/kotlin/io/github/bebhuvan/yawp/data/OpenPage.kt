package io.github.bebhuvan.yawp.data

import java.io.IOException

/**
 * The file behind the page being edited, used only on the page thread, so that saves, renames and
 * late words follow one another. A new page has no file until it has words or a name, so one opened
 * by mistake leaves nothing behind.
 */
class OpenPage(
    private val repo: PagesRepository,
    @Volatile private var file: PageEntry?,
    /** Where a page that has no file yet will be kept. */
    private var folder: String? = null,
    /** The name yawp gave such a page. By itself it is no reason to make a file. */
    private val given: String? = null,
) {
    /** The page as it is kept now; null while it is still only on the screen. */
    val entry: PageEntry? get() = file

    /** The name last asked for. If it was taken the file has a number after it, and keeps that. */
    private var asked: String? = file?.title

    /** The file's words as last read or written here; anything else in it came from elsewhere. */
    private var known = ""

    fun read(): String {
        known = file?.let(repo::read).orEmpty()
        return known
    }

    /**
     * The file's words if another app changed them since, else null. Also null while [onScreen] has
     * typing the file lacks: saving then keeps both. The caller says with [adopt] that it took them.
     */
    fun changedElsewhere(onScreen: String): String? {
        if (onScreen != known) return null
        return file?.let(repo::read)?.takeIf { it != known }
    }

    /** [text], which another app wrote, is now what the screen shows. */
    fun adopt(text: String) {
        known = text
    }

    /**
     * Keeps [text] under the name typed as [title]; an empty name leaves the page the one it has.
     * If another app changed the file meanwhile, that version stays and this one goes on as a copy.
     */
    fun save(title: String, text: String) {
        val name = PageName.fromTyped(title)
        var page = file
        if (page == null) {
            if ((name == null || name == given) && text.isBlank()) return
            page = repo.create(folder, name ?: PageName.UNTITLED)
        } else if (name != null && name != asked && name != page.title) {
            page = repo.rename(page, name)
        }
        file = page
        if (name != null) asked = name
        if (text == known) return

        // A file that cannot be read may be gone; writing it again brings it back or says why not.
        val there = try {
            repo.read(page)
        } catch (_: IOException) {
            known
        }
        if (there != known) {
            page = repo.create(page.folder, "${page.title} (yawp)")
            file = page
            asked = page.title
        }
        repo.write(page, text)
        known = text
    }

    /** Moves the page to [target], or out of any folder. */
    fun move(target: String?) {
        folder = target
        file?.let {
            val moved = repo.move(it, target)
            file = moved
            if (moved.title != it.title) asked = moved.title
        }
    }

    /** Whether [other] is this page opened again. A page yawp named is known by that name until it has a file. */
    fun isSamePageAs(other: OpenPage): Boolean {
        if (this === other) return true
        val mine = file ?: return given != null && (other.given == given || other.file?.let(::hasGivenName) == true)
        return other.file?.id == mine.id
    }

    private fun hasGivenName(page: PageEntry) = page.folder == folder && page.title == given

    /** Adds words that arrived after the page was closed. Fails if it was deleted meanwhile. */
    fun append(words: String): PageEntry {
        // Opened again and written in since, a page yawp named has its file already.
        val page = file
            ?: given?.let { repo.list().firstOrNull(::hasGivenName) }
            ?: repo.create(folder, given ?: PageName.UNTITLED)
        file = page
        val text = appendParagraph(repo.read(page), words)
        repo.write(page, text)
        known = text
        return page
    }
}
