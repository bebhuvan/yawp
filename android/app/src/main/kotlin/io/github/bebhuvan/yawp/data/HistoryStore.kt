package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.Dictation
import kotlinx.serialization.json.Json
import java.io.File
import java.io.IOException

data class HistoryOpenResult(
    val itemsNewestFirst: List<Dictation>,
    val warning: String? = null,
)

/** How many of [items] a shorter [keep] deletes: starred ones stay, whatever their age. */
fun expiring(items: List<Dictation>, keep: Keep, nowEpochSeconds: Long): Int =
    items.count { expired(it, keep, nowEpochSeconds) }

private fun expired(item: Dictation, keep: Keep, nowEpochSeconds: Long): Boolean {
    val maxAge = keep.maxAgeSeconds() ?: return false
    return !item.starred && nowEpochSeconds - item.at >= maxAge
}

/**
 * Private JSONL history store matching `linux/src/history.rs` (DECISIONS.md D22, D26).
 */
class HistoryStore(private val file: File) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    private val items = ArrayList<Dictation>()
    private var newestFirstCache: List<Dictation>? = null
    private var nextId = 1L

    /** False until the whole file has been read; writing before that would lose what is in it. */
    private var opened = false

    @Synchronized
    fun open(): HistoryOpenResult {
        items.clear()
        newestFirstCache = null
        nextId = 1L
        opened = false
        if (!file.exists()) {
            opened = true
            return HistoryOpenResult(emptyList(), null)
        }
        var damaged = 0
        file.forEachLine(Charsets.UTF_8) { rawLine ->
            val trimmed = rawLine.trim()
            if (trimmed.isEmpty()) return@forEachLine
            val parsed = runCatching { json.decodeFromString(Dictation.serializer(), trimmed) }.getOrNull()
            if (parsed != null) {
                items.add(parsed)
            } else {
                damaged += 1
            }
        }
        items.sortBy { it.id }
        nextId = (items.lastOrNull()?.id ?: 0L) + 1L
        opened = true

        val warning = if (damaged > 0) {
            try {
                val backup = AtomicFileOps.setAsideDamaged(file)
                rewrite()
                "$damaged damaged entries in history were skipped; original kept at ${backup.name}"
            } catch (e: IOException) {
                // A full disk must not cost the entries that were read; the file is left alone.
                "$damaged damaged entries in history were skipped, and the file couldn't be repaired: ${e.message}"
            }
        } else {
            null
        }
        return HistoryOpenResult(itemsNewestFirst(), warning)
    }

    /** By when the words were said: a recording recovered later belongs with its own day. */
    @Synchronized
    fun itemsNewestFirst(): List<Dictation> = newestFirstCache
        ?: items.sortedWith(compareByDescending<Dictation> { it.at }.thenByDescending { it.id })
            .also { newestFirstCache = it }

    @Synchronized
    fun add(
        at: Long,
        seconds: Float,
        model: String,
        text: String,
        starred: Boolean = false,
    ): Dictation {
        checkOpened()
        val item = Dictation(
            id = nextId,
            at = at,
            seconds = seconds,
            model = model,
            text = text,
            starred = starred,
        )
        val line = json.encodeToString(Dictation.serializer(), item) + "\n"
        AtomicFileOps.appendLine(file, line)
        items.add(item)
        nextId += 1L
        val cached = newestFirstCache
        if (cached != null) {
            val head = cached.firstOrNull()
            newestFirstCache = if (head == null || item.at > head.at || (item.at == head.at && item.id > head.id)) {
                ArrayList<Dictation>(cached.size + 1).apply {
                    add(item)
                    addAll(cached)
                }
            } else {
                null
            }
        }
        return item
    }

    @Synchronized
    fun setStarred(id: Long, starred: Boolean): Boolean {
        val idx = items.indexOfFirst { it.id == id }
        if (idx < 0) return false
        val previous = items[idx]
        if (previous.starred == starred) return false
        items[idx] = previous.copy(starred = starred)
        try {
            rewrite()
        } catch (e: Exception) {
            items[idx] = previous
            throw e
        }
        newestFirstCache = null
        return true
    }

    @Synchronized
    fun remove(id: Long): Dictation? {
        val idx = items.indexOfFirst { it.id == id }
        if (idx < 0) return null
        val removed = items.removeAt(idx)
        try {
            rewrite()
        } catch (e: Exception) {
            items.add(idx, removed)
            throw e
        }
        newestFirstCache = null
        return removed
    }

    @Synchronized
    fun restore(item: Dictation) {
        if (items.any { it.id == item.id }) return
        val prevNextId = nextId
        val insertIdx = items.indexOfFirst { it.id > item.id }.let { if (it < 0) items.size else it }
        items.add(insertIdx, item)
        nextId = maxOf(nextId, item.id + 1L)
        try {
            rewrite()
        } catch (e: Exception) {
            items.removeAt(insertIdx)
            nextId = prevNextId
            throw e
        }
        newestFirstCache = null
    }

    /** Deletes every dictation, and the copies set aside when a damaged file was repaired. */
    @Synchronized
    fun clear() {
        checkOpened()
        // First, so that a copy that will not go is reported before anything says "deleted".
        AtomicFileOps.deleteDamagedCopies(file)
        val snapshot = items.toList()
        items.clear()
        try {
            rewrite()
        } catch (e: Exception) {
            items.addAll(snapshot)
            throw e
        }
        newestFirstCache = emptyList()
    }

    @Synchronized
    fun prune(keep: Keep, nowEpochSeconds: Long): Int {
        val before = items.size
        val kept = items.filterNot { expired(it, keep, nowEpochSeconds) }
        val removed = before - kept.size
        if (removed > 0) {
            val snapshot = items.toList()
            items.clear()
            items.addAll(kept)
            try {
                rewrite()
            } catch (e: Exception) {
                items.clear()
                items.addAll(snapshot)
                throw e
            }
            newestFirstCache = null
        }
        return removed
    }

    private fun checkOpened() {
        if (!opened) throw IOException("the history file could not be read, so it is left alone")
    }

    private fun rewrite() {
        checkOpened()
        val body = buildString {
            for (item in items) {
                append(json.encodeToString(Dictation.serializer(), item))
                append('\n')
            }
        }
        AtomicFileOps.replaceAtomically(file, body.toByteArray(Charsets.UTF_8))
    }
}
