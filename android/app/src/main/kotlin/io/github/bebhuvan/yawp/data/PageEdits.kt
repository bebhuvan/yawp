package io.github.bebhuvan.yawp.data

/** Where spoken words go in a page: [insert] takes the place of [start]..[end], cursor at [caret]. */
data class PageEdit(val start: Int, val end: Int, val insert: String, val caret: Int) {
    fun applyTo(text: String): String = text.replaceRange(start, end, insert)
}

/**
 * Fits [note] into [text] over the selection [from]..[to], or at the cursor when both are the same.
 * At the end of the page, or on an empty line, it is a paragraph of its own; elsewhere it joins the
 * sentence around it. The same rules as `place` in `linux/src/pages.rs`.
 */
fun placeSpoken(text: String, from: Int, to: Int, note: String): PageEdit {
    var end = to.coerceIn(0, text.length)
    var start = from.coerceIn(0, end)
    // Space around a selection belongs to the text around it: a selected line often includes its
    // line break, and losing that would join two paragraphs.
    while (end > start && text[end - 1].isWhitespace()) end--
    while (start < end && text[start].isWhitespace()) start++
    val before = text.substring(0, start)
    val after = text.substring(end)
    val replacing = start < end
    var words = note.trim()

    if (!replacing && after.isBlank()) {
        val kept = text.trimEnd().length
        val updated = appendParagraph(text, words)
        return PageEdit(kept, text.length, updated.substring(kept), updated.length)
    }

    val restOfLine = after.substringBefore('\n')
    val lead: String
    val trail: String
    if (replacing) {
        lead = ""
        trail = ""
    } else if (before.substringAfterLast('\n').isBlank() && restOfLine.isBlank()) {
        lead = if (before.isBlank() || before.endsWith("\n\n")) "" else "\n"
        trail = when {
            after.startsWith("\n\n") -> ""
            after.startsWith("\n") -> "\n"
            else -> "\n\n"
        }
    } else {
        val last = before.lastOrNull()
        val next = after.first()
        lead = if (last != null && !last.isWhitespace() && last !in OPENERS) " " else ""
        trail = if (next.isLetterOrDigit() || next in OPENERS) " " else ""
    }
    // The model ends every phrase with a full stop, even one in mid-sentence.
    val sentenceGoesOn = restOfLine.trimStart().firstOrNull()?.let { it.isLowerCase() || it in ",;:.!?" } == true
    if (sentenceGoesOn && words.endsWith('.') && !words.endsWith("..")) words = words.dropLast(1)
    return PageEdit(start, end, "$lead$words$trail", start + lead.length + words.length)
}

private const val OPENERS = "([{“‘«"

/**
 * The cursor or selection when recording began. It moves with the text ([after]), so typing
 * meanwhile does not misplace the words being spoken.
 */
data class SpokenTarget(val start: Int, val end: Int, val selected: String) {
    /** This place in [new], which was [old] until one edit. */
    fun after(old: String, new: String): SpokenTarget {
        if (old == new) return this
        val shorter = minOf(old.length, new.length)
        val same = old.commonPrefixWith(new).length
        val tail = old.commonSuffixWith(new).length.coerceAtMost(shorter - same)
        fun moved(position: Int) = when {
            position >= old.length - tail -> position + new.length - old.length
            position <= same -> position
            else -> new.length - tail
        }
        return copy(start = moved(start), end = moved(end))
    }

    /** Where [note] goes in [text]. Only the very words that were selected are replaced. */
    fun place(text: String, note: String): PageEdit {
        val last = end.coerceIn(0, text.length)
        val first = start.coerceIn(0, last)
        val from = if (text.substring(first, last) == selected) first else last
        return placeSpoken(text, from, last, note)
    }
}

/** What the button beside Polish takes back, until the page is edited again. */
sealed interface PageChange {
    /** The whole page before it was polished. */
    data class Polished(val previous: String) : PageChange

    /** Spoken words, and the text they replaced. */
    data class Spoken(val edit: PageEdit, val replaced: String) : PageChange {
        fun takenBack(text: String): String =
            text.replaceRange(edit.start, edit.start + edit.insert.length, replaced)
    }
}
