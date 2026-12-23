package io.github.bebhuvan.yawp.overlay

import io.github.bebhuvan.yawp.engine.EngineStatus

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

/** What the capsule looks like. All but [BUBBLE] are the open pill. */
internal enum class CapsuleFace {
    BUBBLE,
    OPENING,
    LISTENING,
    WRITING,

    /** How the last one ended, or why a press could not start one. */
    NOTICE;

    /** Whether the capsule's own dictation is under way: a tap finishes it instead of starting one. */
    val isOwnDictation: Boolean get() = this == OPENING || this == LISTENING || this == WRITING
}

/**
 * The engine is shared, so its [status] alone may be about a note or the yawp keyboard. Only a
 * dictation the capsule [ownsDictation] is drawn as one, with a × that can discard it.
 */
internal fun capsuleFace(ownsDictation: Boolean, status: EngineStatus, showingNotice: Boolean): CapsuleFace = when {
    ownsDictation && status is EngineStatus.Starting -> CapsuleFace.OPENING
    ownsDictation && status is EngineStatus.Recording -> CapsuleFace.LISTENING
    ownsDictation && status is EngineStatus.Transcribing -> CapsuleFace.WRITING
    showingNotice -> CapsuleFace.NOTICE
    else -> CapsuleFace.BUBBLE
}
