package io.github.bebhuvan.yawp.engine

import io.github.bebhuvan.yawp.core.WavCodec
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
    private var cancelled = NONE
    private var delivered = NONE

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

    /**
     * Cancels [token], or whichever dictation is under way when it is null. One already being
     * written down is cancelled too, up to the moment [deliver] gives its words out. Returns the
     * one whose microphone the caller now has to close, or [NONE] when that is already done.
     */
    @Synchronized
    fun cancel(token: Long?): Long {
        val stopped = stop(token)
        if (stopped != NONE) {
            cancelled = stopped
        } else if (closing != NONE && closing != delivered && (token == null || token == closing)) {
            cancelled = closing
        }
        return stopped
    }

    /** Whether the words of [token] are still to be used: it is neither cancelled nor over. */
    @Synchronized
    fun isWanted(token: Long): Boolean =
        token != NONE && (live == token || closing == token) && cancelled != token

    /**
     * Claims the words of [token] for its caller to give out, or refuses because the user
     * cancelled first. One lock decides, so a dictation is never both cancelled and typed.
     */
    @Synchronized
    fun deliver(token: Long): Boolean {
        if (closing != token || !isWanted(token)) return false
        delivered = token
        return true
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
internal fun goesIntoHistory(
    text: String,
    private: Boolean,
    isNote: Boolean,
    keep: Keep,
    forPage: Boolean = false,
): Boolean =
    // A page keeps its own words (DECISIONS.md D62).
    text.isNotEmpty() && !private && !forPage && (isNote || keep != Keep.NOTHING)

/** Speech at least this long that decodes to nothing counts as failed. */
private const val MIN_UNHEARD_SAMPLES = WavCodec.SAMPLE_RATE * 3

/**
 * Whether seconds of speech became no words at all, so the audio is worth keeping to try again.
 * [text] is what was decoded, before a spoken "scratch that" may have emptied it on purpose.
 */
internal fun isUnheardSpeech(text: String, foundSpeech: Boolean, samples: Int, private: Boolean): Boolean =
    text.isBlank() && foundSpeech && samples >= MIN_UNHEARD_SAMPLES && !private

/**
 * Whether news of dictation [token] may change what a surface shows and does. [own] is the
 * dictation the surface has now: once that is a newer one, letting the old one's news clear it
 * would leave a microphone on that nothing can stop.
 */
internal fun concernsSurface(own: Long?, token: Long): Boolean = own == null || own == token
