package io.github.bebhuvan.yawp.overlay

/**
 * Pure cursor-splicing logic for inserting transcribed text into an AccessibilityNodeInfo
 * via ACTION_SET_TEXT without clobbering surrounding text or gluing words together.
 */
object TextInjectionHelper {
    data class SpliceResult(
        val text: String,
        val cursor: Int,
    )

    fun splice(
        existing: String,
        isHintText: Boolean,
        selectionStart: Int,
        selectionEnd: Int,
        insert: String,
    ): SpliceResult {
        val base = if (isHintText) "" else existing
        if (base.isEmpty()) {
            return SpliceResult(text = insert, cursor = insert.length)
        }
        if (insert.isEmpty()) {
            val cursor = if (selectionEnd in 0..base.length) selectionEnd else base.length
            return SpliceResult(text = base, cursor = cursor)
        }

        if (selectionStart >= 0 && selectionEnd >= 0) {
            val start = minOf(selectionStart, selectionEnd).coerceIn(0, base.length)
            val end = maxOf(selectionStart, selectionEnd).coerceIn(start, base.length)
            val before = base.substring(0, start)
            val after = base.substring(end)
            val needsLeadingSpace = before.isNotEmpty() &&
                !before.last().isWhitespace() &&
                !insert.first().isWhitespace()
            val middle = if (needsLeadingSpace) " $insert" else insert
            val combined = buildString(before.length + middle.length + after.length) {
                append(before)
                append(middle)
                append(after)
            }
            return SpliceResult(text = combined, cursor = before.length + middle.length)
        }

        val needsSpace = !base.last().isWhitespace() && !insert.first().isWhitespace()
        val combined = if (needsSpace) "$base $insert" else "$base$insert"
        return SpliceResult(text = combined, cursor = combined.length)
    }
}

/** What a field says about the text it reports. */
internal data class ReportedText(
    val text: String,
    val showingHint: Boolean,
    val selectionStart: Int,
    val selectionEnd: Int,
    val movementGranularities: Int,
    val canSetSelection: Boolean,
)

/**
 * Whether the text is only the grey hint of an empty field. WhatsApp reports its "Message" as text and does not mark
 * it as a hint. But no cursor can be in it or move through it, as it can in text somebody wrote. A longer text is
 * never taken for a hint, because taking it for one replaces it.
 */
internal fun isHint(field: ReportedText): Boolean = field.showingHint ||
    (
        field.text.length <= LONGEST_HINT &&
            '\n' !in field.text &&
            field.selectionStart < 0 &&
            field.selectionEnd < 0 &&
            field.movementGranularities == 0 &&
            !field.canSetSelection
        )

private const val LONGEST_HINT = 40

/**
 * The first of [root] and everything inside it that is [wanted], nearest to the root first. Gives up after [limit], so
 * that an app with an endless page cannot hold up the phone.
 */
internal fun <T : Any> firstInside(root: T, limit: Int, children: (T) -> List<T>, wanted: (T) -> Boolean): T? {
    val waiting = ArrayDeque(listOf(root))
    repeat(limit) {
        val next = waiting.removeFirstOrNull() ?: return null
        if (wanted(next)) return next
        waiting += children(next)
    }
    return null
}

/** Which text field has the cursor, as far as Android lets another app tell. */
internal data class FieldIdentity(val packageName: String?, val windowId: Int, val viewId: Int)

/** Text goes only into the field it was dictated for; an unknown one is treated as another. */
internal fun sameField(started: FieldIdentity?, now: FieldIdentity): Boolean = started == now

/**
 * Only try ACTION_SET_TEXT when the node explicitly advertises it (or reports no action list at
 * all). Once ACTION_SET_TEXT returns true we must trust it instead of falling through to
 * ACTION_PASTE, because async editors (WebViews, Compose, chat apps) update their accessibility
 * text a frame later and a synchronous read-back check causes every dictation to be inserted twice.
 */
internal fun shouldTrySetText(supportedActionIds: Collection<Int>, setTextActionId: Int): Boolean =
    supportedActionIds.isEmpty() || setTextActionId in supportedActionIds
