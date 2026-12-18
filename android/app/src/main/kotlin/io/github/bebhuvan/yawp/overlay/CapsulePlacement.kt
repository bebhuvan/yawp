package io.github.bebhuvan.yawp.overlay

/**
 * Where the floating pill sits when the bubble expands (DECISIONS.md D40). It grows from the
 * bubble toward the middle of the screen, so it never jumps and never runs off an edge: a bubble
 * on the right half keeps its right edge (anchored to the screen's end), one on the left keeps
 * its left edge.
 */
internal data class CapsulePlacement(val anchorEnd: Boolean, val x: Int)

internal fun capsulePlacement(bubbleX: Int, bubbleWidth: Int, screenWidth: Int, expanded: Boolean): CapsulePlacement {
    if (!expanded) return CapsulePlacement(anchorEnd = false, x = bubbleX)
    val onRight = bubbleX + bubbleWidth / 2 > screenWidth / 2
    return if (onRight) {
        CapsulePlacement(anchorEnd = true, x = (screenWidth - bubbleX - bubbleWidth).coerceAtLeast(0))
    } else {
        CapsulePlacement(anchorEnd = false, x = bubbleX.coerceAtLeast(0))
    }
}

/** Whether the pill is open: for the capsule's own dictation, or to show how one ended. */
internal fun capsuleExpandedFor(capsuleStarted: Boolean, engineBusy: Boolean, showingResult: Boolean): Boolean =
    (capsuleStarted && engineBusy) || showingResult
