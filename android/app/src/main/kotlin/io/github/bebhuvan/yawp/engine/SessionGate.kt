package io.github.bebhuvan.yawp.engine

import io.github.bebhuvan.yawp.data.Keep

/**
 * Lets one dictation at a time have the microphone. The keyboard, the floating mic, the tile and
 * the app share one engine, and a double tap asks twice before the microphone has opened: the
 * second request is refused without disturbing the first, which can then still be stopped.
 */
internal class SessionGate {
    private var last = NONE
    private var live = NONE
    private var closing = NONE

    /** A token for a new dictation, or [NONE] while another is opening, recording or finishing. */
    @Synchronized
    fun begin(): Long {
        if (live != NONE || closing != NONE) return NONE
        last += 1L
        live = last
        return live
    }

    @Synchronized
    fun isLive(token: Long): Boolean = token != NONE && live == token

    /**
     * Stops [token], or whichever dictation is live when it is null. Returns the one stopped, or
     * [NONE] when there was nothing to stop, so nobody can stop a dictation that is not theirs.
     */
    @Synchronized
    fun stop(token: Long?): Long {
        if (live == NONE || (token != null && token != live)) return NONE
        closing = live
        live = NONE
        return closing
    }

    /** [token] is over and the next dictation may begin. */
    @Synchronized
    fun end(token: Long) {
        if (live == token) live = NONE
        if (closing == token) closing = NONE
    }

    companion object {
        const val NONE = 0L
    }
}

/**
 * Whether a dictation goes into the history. One spoken into a password field, or a field whose
 * app asked keyboards not to remember anything, never does.
 */
internal fun goesIntoHistory(text: String, private: Boolean, isNote: Boolean, keep: Keep): Boolean =
    text.isNotEmpty() && !private && (isNote || keep != Keep.NOTHING)
