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
    val packageName: String?,
    val text: String,
    val showingHint: Boolean,
    val selectionStart: Int,
    val selectionEnd: Int,
    val movementGranularities: Int,
    val canSetSelection: Boolean,
)

/**
 * Whether the text is only the grey hint of an empty field. WhatsApp reports its "Message" as text and does not mark
 * it as a hint. But no cursor can be in it or move through it, as it can in text somebody wrote. This is trusted only
 * in WhatsApp, and never for a longer text: another app's field might hold real words and say the same, and taking
 * them for a hint would replace them.
 */
internal fun isHint(field: ReportedText): Boolean = field.showingHint ||
    (
        field.packageName in UNMARKED_HINTS &&
            field.text.length <= LONGEST_HINT &&
            '\n' !in field.text &&
            field.selectionStart < 0 &&
            field.selectionEnd < 0 &&
            field.movementGranularities == 0 &&
            !field.canSetSelection
        )

private const val LONGEST_HINT = 40

/** WhatsApp and WhatsApp Business. */
private val UNMARKED_HINTS = setOf("com.whatsapp", "com.whatsapp.w4b")

/**
 * The first thing inside [root] that is [wanted], nearest to the root first. [children] are fetched one at a time, as
 * each may be a call into another app, and [mayGoOn] is asked before each: a huge page or a slow app must not hold up
 * the phone.
 */
internal fun <T : Any> firstInside(
    root: T,
    children: (T) -> Sequence<T>,
    mayGoOn: () -> Boolean,
    wanted: (T) -> Boolean,
): T? {
    val waiting = ArrayDeque(listOf(root))
    while (true) {
        val inside = children(waiting.removeFirstOrNull() ?: return null).iterator()
        while (mayGoOn() && inside.hasNext()) {
            val next = inside.next()
            if (wanted(next)) return next
            waiting += next
        }
        if (!mayGoOn()) return null
    }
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
