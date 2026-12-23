package io.github.bebhuvan.yawp.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class ImportCheckTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val whisper = listOf("kind", "tokens.txt", "encoder.int8.onnx", "decoder.int8.onnx")
        .map { ListedFile(it, 100L) }

    private fun problem(kind: String?, files: List<ListedFile>, free: Long = 1_000_000L): String? =
        assertThrows(IOException::class.java) {
            ImportCheck.layOut(temp.newFolder(), kind, files, free, threads = 2)
        }.message

    @Test
    fun aCompleteModelIsLaidOutReadyToFill() {
        val staging = temp.newFolder()
        ImportCheck.layOut(staging, "whisper\n", whisper + ListedFile("extra/notes.txt", 5L), 1_000L, threads = 2)
        assertTrue(File(staging, "extra/notes.txt").isFile)
        assertEquals("whisper\n", File(staging, "kind").readText())
    }

    @Test
    fun aWrongFolderIsRefusedWithTheReasonBeforeAnythingIsCopied() {
        assertTrue(problem(null, whisper)!!.contains("\"kind\""))
        assertTrue(problem("holiday photos", whisper)!!.contains("holiday photos"))
        assertTrue(problem("whisper", whisper.dropLast(1))!!.contains("decoder.int8.onnx"))
        assertTrue(problem("whisper", whisper, free = 10L)!!.contains("is free"))
        assertTrue(problem("whisper", whisper + ListedFile("big", ImportCheck.MAX_BYTES))!!.contains("4 GB"))
    }
}
