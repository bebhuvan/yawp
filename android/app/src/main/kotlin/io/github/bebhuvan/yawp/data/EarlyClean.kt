package io.github.bebhuvan.yawp.data

import java.io.IOException
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/** The text to use, and why some of it was left as heard, if it was. */
data class Cleaned(val text: String, val problem: String? = null)

/**
 * Auto-clean without the wait, matching `linux/src/clean.rs` (D43): sentences that can no longer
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
     * cleaned again with the rest. A failure keeps the words as heard rather than asking again.
     */
    fun finish(whole: String): Cleaned {
        var rest = whole.trim()
        val out = StringBuilder()
        try {
            for (part in parts) {
                if (!rest.startsWith(part.sent)) break
                out.append(await(part.reply, part.sent))
                val after = rest.substring(part.sent.length)
                rest = after.trimStart()
                // Keep the space or paragraph break between the parts.
                out.append(after, 0, after.length - rest.length)
            }
            if (rest.isNotEmpty()) {
                val last = rest
                out.append(await(executor.submit<String> { clean(last) }, last))
            }
        } catch (e: IOException) {
            return Cleaned(out.toString() + rest, e.message ?: "no reply")
        }
        return Cleaned(out.toString().trimEnd())
    }

    private fun await(reply: Future<String>, text: String): String = try {
        reply.get(timeoutMs(text), TimeUnit.MILLISECONDS)
    } catch (e: TimeoutException) {
        reply.cancel(true)
        throw IOException("no reply in time", e)
    } catch (e: ExecutionException) {
        throw IOException(e.cause?.message ?: "the clean-up failed", e)
    }

    companion object {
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
