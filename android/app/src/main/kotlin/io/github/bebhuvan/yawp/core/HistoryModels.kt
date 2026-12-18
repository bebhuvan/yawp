package io.github.bebhuvan.yawp.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.util.Locale

@Serializable
data class Dictation(
    val id: Long,
    val at: Long,
    val seconds: Float,
    val model: String,
    val text: String,
    val starred: Boolean = false,
)

data class TextSpan(
    val start: Int,
    val end: Int,
)

/**
 * Multi-word case-insensitive query matching `core/src/history.rs`.
 * Every word must appear in any order.
 */
class HistoryQuery(typed: String) {
    val words: List<String> = typed
        .trim()
        .split(Regex("\\s+"))
        .filter { it.isNotEmpty() }
        .map { it.lowercase(Locale.ROOT) }

    val isEmpty: Boolean get() = words.isEmpty()

    fun matches(text: String): Boolean {
        if (words.isEmpty()) return true
        val lower = text.lowercase(Locale.ROOT)
        return words.all { lower.contains(it) }
    }

    /**
     * Sorted, merged UTF-16 character spans in [text] for highlighting search hits.
     */
    fun highlights(text: String): List<TextSpan> {
        if (words.isEmpty() || text.isEmpty()) return emptyList()
        val found = ArrayList<TextSpan>()
        for (word in words) {
            var start = 0
            while (start < text.length) {
                val end = matchAt(text, start, word)
                if (end != null) {
                    found.add(TextSpan(start, end))
                }
                start += Character.charCount(text.codePointAt(start))
            }
        }
        if (found.isEmpty()) return emptyList()
        found.sortBy { it.start }
        val merged = ArrayList<TextSpan>(found.size)
        for (span in found) {
            val last = merged.lastOrNull()
            if (last != null && span.start <= last.end) {
                merged[merged.lastIndex] = TextSpan(last.start, maxOf(last.end, span.end))
            } else {
                merged.add(span)
            }
        }
        return merged
    }

    private fun matchAt(text: String, start: Int, wantedLower: String): Int? {
        var textIdx = start
        var wantedIdx = 0
        while (textIdx < text.length && wantedIdx < wantedLower.length) {
            val ch = text[textIdx]
            val lower = ch.toString().lowercase(Locale.ROOT)
            if (wantedIdx + lower.length > wantedLower.length) return null
            for (k in lower.indices) {
                if (wantedLower[wantedIdx + k] != lower[k]) return null
            }
            wantedIdx += lower.length
            textIdx += 1
        }
        return if (wantedIdx == wantedLower.length) textIdx else null
    }
}

enum class ExportFormat(
    val label: String,
    val extension: String,
    val mimeType: String,
) {
    MARKDOWN("Markdown", "md", "text/markdown"),
    TEXT("Plain text", "txt", "text/plain"),
    JSON("JSON", "json", "application/json"),
    CSV("CSV (spreadsheets)", "csv", "text/csv");

    companion object {
        fun fromExtension(extension: String): ExportFormat? =
            entries.firstOrNull { it.extension.equals(extension, ignoreCase = true) }
    }
}

/**
 * Exports dictations in Markdown, plain text, JSON, or CSV with RFC 4180 formula defusing.
 */
object HistoryExporter {
    private val prettyJson = Json { prettyPrint = true }

    fun export(
        items: List<Dictation>,
        format: ExportFormat,
        formatTime: (Long) -> String,
    ): String = when (format) {
        ExportFormat.TEXT -> buildString {
            for (item in items) {
                append(formatTime(item.at))
                append('\n')
                append(item.text)
                append("\n\n")
            }
        }

        ExportFormat.MARKDOWN -> buildString {
            append("# Dictations\n")
            for (item in items) {
                val star = if (item.starred) " ★" else ""
                append("\n## ")
                append(formatTime(item.at))
                append(star)
                append("\n\n")
                append(item.text)
                append('\n')
            }
        }

        ExportFormat.JSON -> {
            val rows = items.map { item ->
                JsonObject(
                    mapOf(
                        "time" to JsonPrimitive(formatTime(item.at)),
                        "unix_time" to JsonPrimitive(item.at),
                        "seconds" to JsonPrimitive(item.seconds),
                        "model" to JsonPrimitive(item.model),
                        "starred" to JsonPrimitive(item.starred),
                        "text" to JsonPrimitive(item.text),
                    ),
                )
            }
            prettyJson.encodeToString(JsonArray.serializer(), JsonArray(rows)) + "\n"
        }

        ExportFormat.CSV -> buildString {
            append("time,seconds,model,starred,text\r\n")
            for (item in items) {
                append(csvField(formatTime(item.at)))
                append(',')
                append(String.format(Locale.US, "%.1f", item.seconds))
                append(',')
                append(csvField(item.model))
                append(',')
                append(item.starred)
                append(',')
                append(csvField(item.text))
                append("\r\n")
            }
        }
    }

    private fun csvField(value: String): String {
        val first = value.firstOrNull()
        val guard = if (first != null && first in charArrayOf('=', '+', '-', '@', '\t', '\r')) "'" else ""
        val escaped = value.replace("\"", "\"\"")
        return "\"$guard$escaped\""
    }
}
