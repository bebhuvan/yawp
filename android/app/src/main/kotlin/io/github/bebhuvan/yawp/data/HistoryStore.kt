package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.Dictation
import kotlinx.serialization.json.Json
import java.io.File

data class HistoryOpenResult(
    val itemsNewestFirst: List<Dictation>,
    val warning: String? = null,
)

/**
 * Private JSONL history store matching `linux/src/history.rs` (DECISIONS.md D22, D26).
 */
class HistoryStore(private val file: File) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    private val items = ArrayList<Dictation>()
    private var nextId = 1L

    @Synchronized
    fun open(): HistoryOpenResult {
        items.clear()
        nextId = 1L
        if (!file.exists()) {
            return HistoryOpenResult(emptyList(), null)
        }
        var damaged = 0
        val missingNewline = file.length() > 0L && runCatching {
            java.io.RandomAccessFile(file, "r").use { raf ->
                raf.seek(raf.length() - 1L)
                raf.read() != '\n'.code
            }
        }.getOrDefault(false)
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

        val warning = if (damaged > 0) {
            val backup = AtomicFileOps.setAsideDamaged(file)
            rewrite()
            "$damaged damaged entries in history were skipped; original kept at ${backup.name}"
        } else {
            if (missingNewline) {
                rewrite()
            }
            null
        }
        return HistoryOpenResult(items.asReversed().toList(), warning)
    }

    @Synchronized
    fun itemsNewestFirst(): List<Dictation> = items.asReversed().toList()

    @Synchronized
    fun itemsOldestFirst(): List<Dictation> = items.toList()

    @Synchronized
    fun add(
        at: Long,
        seconds: Float,
        model: String,
        text: String,
        starred: Boolean = false,
    ): Dictation {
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
    }

    @Synchronized
    fun clear() {
        val snapshot = items.toList()
        items.clear()
        try {
            rewrite()
        } catch (e: Exception) {
            items.addAll(snapshot)
            throw e
        }
    }

    @Synchronized
    fun prune(keep: Keep, nowEpochSeconds: Long): Int {
        val maxAge = keep.maxAgeSeconds() ?: return 0
        val before = items.size
        val kept = items.filter { item ->
            item.starred || (nowEpochSeconds - item.at < maxAge)
        }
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
        }
        return removed
    }

    private fun rewrite() {
        val body = buildString {
            for (item in items) {
                append(json.encodeToString(Dictation.serializer(), item))
                append('\n')
            }
        }
        AtomicFileOps.replaceAtomically(file, body.toByteArray(Charsets.UTF_8))
    }
}
