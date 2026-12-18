package io.github.bebhuvan.yawp.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HistoryModelsTest {
    private fun item(id: Long, text: String, starred: Boolean): Dictation = Dictation(
        id = id,
        at = 1_765_600_000L + id,
        seconds = 2.5f,
        model = "parakeet-110m",
        text = text,
        starred = starred,
    )

    @Test
    fun everyWordMustMatchInAnyOrderAndCase() {
        val query = HistoryQuery("  Meeting   NOTES ")
        assertTrue(query.matches("notes from the meeting"))
        assertFalse(query.matches("notes from the call"))
        assertTrue(HistoryQuery("").isEmpty)
        assertTrue(HistoryQuery("").matches("anything"))
    }

    @Test
    fun highlightsAreMergedAndCaseInsensitive() {
        val query = HistoryQuery("ca cat")
        assertEquals(
            listOf(TextSpan(0, 3), TextSpan(4, 6)),
            query.highlights("Cat café"),
        )
        val accented = HistoryQuery("CAFÉ")
        val text = "un café"
        val spans = accented.highlights(text)
        assertEquals(listOf(TextSpan(3, 7)), spans)
        assertEquals("café", text.substring(spans[0].start, spans[0].end))
    }

    @Test
    fun exportFormatsRoundTripExtensions() {
        for (format in ExportFormat.entries) {
            assertEquals(format, ExportFormat.fromExtension(format.extension))
        }
        assertEquals(ExportFormat.MARKDOWN, ExportFormat.fromExtension("MD"))
        assertNull(ExportFormat.fromExtension("exe"))
    }

    @Test
    fun exportsCarryTextTimeAndStars() {
        val items = listOf(item(1, "hello world", true), item(2, "second", false))
        val time: (Long) -> String = { at -> "T$at" }

        val md = HistoryExporter.export(items, ExportFormat.MARKDOWN, time)
        assertTrue(md.contains("## T1765600001 ★\n\nhello world\n"))

        val txt = HistoryExporter.export(items, ExportFormat.TEXT, time)
        assertEquals("T1765600001\nhello world\n\nT1765600002\nsecond\n\n", txt)

        val jsonStr = HistoryExporter.export(items, ExportFormat.JSON, time)
        val parsed = Json.parseToJsonElement(jsonStr).jsonArray
        assertEquals("hello world", parsed[0].jsonObject["text"]?.jsonPrimitive?.content)
        assertEquals("false", parsed[1].jsonObject["starred"]?.jsonPrimitive?.content)
    }

    @Test
    fun csvQuotesFieldsAndDefusesFormulas() {
        val items = listOf(item(1, "=HYPERLINK(\"x\")", false))
        val csv = HistoryExporter.export(items, ExportFormat.CSV) { "now" }
        assertEquals(
            "time,seconds,model,starred,text\r\n\"now\",2.5,\"parakeet-110m\",false,\"'=HYPERLINK(\"\"x\"\")\"\r\n",
            csv,
        )
    }
}
