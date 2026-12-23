package io.github.bebhuvan.yawp.data

import java.io.IOException
import java.net.SocketTimeoutException
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/** The text to use, and why some of it was left as heard, if it was. */
data class Cleaned(val text: String, val problem: String? = null)

/**
 * Auto-clean without the wait, matching `linux/src/clean.rs` (D45): sentences that can no longer
 * change are cleaned while the user is still speaking, so only the last few are left at the end.
 */
class EarlyClean(
    private val executor: ExecutorService,
    private val clean: (String) -> String,
) {
    private class Part(val sent: String, val reply: Future<String>)

    private val parts = ArrayList<Part>()
    private var taken = 0

    /** Starts cleaning whatever whole sentences [settled] has gained. */
    fun hear(settled: String, tidy: (String) -> String) {
        if (settled.length <= taken) return
        val fresh = settled.substring(taken)
        val sentences = fresh.substring(0, endOfLastSentence(fresh))
        if (sentences.isEmpty()) return
        taken += sentences.length
        val sent = tidy(sentences).trim()
        if (sent.isNotEmpty()) parts.add(Part(sent, executor.submit<String> { clean(sent) }))
    }

    /**
     * Puts the cleaned parts together and cleans the rest of [whole], the finished and tidied
     * dictation. A part that no longer matches (a spoken "scratch that" reached back into it) is
     * cleaned again with the rest. A part that failed is kept as heard.
     */
    fun finish(whole: String): Cleaned {
        var rest = whole.trim()
        if (rest.isEmpty()) return Cleaned(rest)
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs(rest))
        // Each piece: its reply, its words as heard, and the space or paragraph break after it.
        val pieces = ArrayList<Triple<Future<String>, String, String>>()
        for (part in parts) {
            if (!rest.startsWith(part.sent)) break
            val after = rest.substring(part.sent.length)
            rest = after.trimStart()
            pieces.add(Triple(part.reply, part.sent, after.substring(0, after.length - rest.length)))
        }
        // Asked for before waiting on the earlier parts, so the waits overlap.
        if (rest.isNotEmpty()) {
            val last = rest
            pieces.add(Triple(executor.submit<String> { clean(last) }, last, ""))
        }
        val out = StringBuilder()
        var problem: String? = null
        for ((reply, heard, space) in pieces) {
            try {
                out.append(await(reply, deadline))
            } catch (e: IOException) {
                out.append(heard)
                problem = problem ?: e.message ?: "no reply"
            }
            out.append(space)
        }
        return Cleaned(out.toString().trimEnd(), problem)
    }

    private fun await(reply: Future<String>, deadline: Long): String = try {
        reply.get(maxOf(deadline - System.nanoTime(), 0L), TimeUnit.NANOSECONDS)
    } catch (e: TimeoutException) {
        reply.cancel(true)
        throw IOException(TOO_SLOW, e)
    } catch (e: ExecutionException) {
        val why = if (e.cause is SocketTimeoutException) TOO_SLOW else e.cause?.message
        throw IOException(why ?: "the clean-up failed", e)
    }

    companion object {
        private const val TOO_SLOW = "no reply in time"

        /**
         * How long Auto-clean may keep the user waiting before the words are typed as heard.
         * Longer text takes a model longer to write out.
         */
        fun timeoutMs(text: String): Long = minOf(2_500L + 5L * text.length, 6_000L)

        /** Where the last complete sentence ends, including the space after it. */
        internal fun endOfLastSentence(text: String): Int {
            for (i in text.indices.reversed()) {
                if (text[i] == ' ' && i > 0 && text[i - 1] in ".?!") return i + 1
            }
            return 0
        }
    }
}
