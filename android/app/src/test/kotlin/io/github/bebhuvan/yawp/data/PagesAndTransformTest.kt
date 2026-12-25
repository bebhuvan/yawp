package io.github.bebhuvan.yawp.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class PagesAndTransformTest {
    @get:Rule
    val temp = TemporaryFolder()

    @Test
    fun pagesAppendsParagraphsListsFoldersAndIgnoresHiddenDirs() {
        val root = temp.newFolder("pages")
        val repo = FilePagesRepository(root)

        val journal = repo.createOrOpen(JOURNAL, "2026-12-13")
        repo.write(journal, appendParagraph(repo.read(journal), "First thought."))
        assertEquals("First thought.\n", repo.read(journal))
        assertEquals("First thought.\n\nSecond thought.\n", appendParagraph(repo.read(journal), " Second thought. "))

        val chapter = repo.createOrOpen("Book", "Chapter 1")
        repo.write(chapter, "# Chapter 1\n")
        assertEquals("# Chapter 1\n", repo.read(chapter))

        // Hidden Obsidian metadata directory must be ignored.
        val obsidian = File(root, ".obsidian").also { it.mkdirs() }
        File(obsidian, "config.md").writeText("ignore")

        val found = repo.list()
        assertEquals(2, found.size)
        assertTrue(found.any { it.folder == "Journal" && it.title == "2026-12-13" })
        assertTrue(found.any { it.folder == "Book" && it.title == "Chapter 1" })

        repo.delete(chapter)
        assertEquals(1, repo.list().size)
        // An unreadable page is an error, never an empty page that could be saved over it.
        assertThrows(IOException::class.java) { repo.read(chapter) }
    }

    @Test
    fun aPagesFolderThatCannotBeReadIsAnErrorNotAnEmptyLibrary() {
        val notAFolder = temp.newFile("pages-file")
        assertThrows(IOException::class.java) { FilePagesRepository(notAFolder).list() }
        assertTrue(FilePagesRepository(File(temp.root, "not-made-yet")).list().isEmpty())
    }

    @Test
    fun theApiKeyNeverFollowsToAnotherProvider() {
        val config = TransformConfig(baseUrl = "https://openrouter.ai/api/v1", model = "m", apiKey = "sk-test")
        assertEquals("", config.withBaseUrl("https://api.openai.com/v1").apiKey)
        assertEquals("", config.withBaseUrl("https://openrouter.ai.evil.com/api/v1").apiKey)
        assertEquals("", config.withBaseUrl("http://127.0.0.1:11434/v1").apiKey)
        assertEquals("sk-test", config.withBaseUrl("https://OpenRouter.ai/api/v2/").apiKey)
        assertEquals("https://api.openai.com/v1", config.withBaseUrl("https://api.openai.com/v1").baseUrl)
    }

    @Test
    fun autoCleanRefusesSummariesAndStripsWhatNobodySpoke() {
        val raw = "so I went to the market and bought tomatoes and onions and then I came back home and cooked"
        assertEquals(raw, TextTransformer.acceptAutoCleanOutput(raw, "Went shopping, cooked."))
        assertEquals("ls rm x", TextTransformer.acceptAutoCleanOutput("ls r m x", "ls\nrm x\u0007"))
        assertEquals("[31mhi", TextTransformer.acceptAutoCleanOutput("hi there", "\u001B[31mhi"))
        assertEquals("One.\n\nTwo.", TextTransformer.acceptAutoCleanOutput("one\n\ntwo", "One.\n\nTwo."))
        assertEquals("raw", TextTransformer.acceptAutoCleanOutput("raw", " \n "))
    }

    @Test
    fun aReplyCutOffByTheProviderIsAnError() {
        val error = assertThrows(IOException::class.java) {
            TextTransformer.parseChatResponse(
                """{"choices":[{"finish_reason":"length","message":{"content":"Hel"}}]}""",
            )
        }
        assertTrue(error.message!!.contains("cut off"))
        assertEquals(
            "Hello.",
            TextTransformer.parseChatResponse(
                """{"choices":[{"finish_reason":"stop","message":{"content":"Hello."}}]}""",
            ),
        )
    }

    @Test
    fun pagesRefusesPathTraversalAndHiddenNames() {
        val repo = FilePagesRepository(temp.newFolder("pages-safe"))
        for ((folder, title) in listOf(
            null to "../etc/passwd",
            ".." to "note",
            ".obsidian" to "note",
            null to "   ",
            "sub/dir" to "note",
        )) {
            var threw = false
            try {
                repo.createOrOpen(folder, title)
            } catch (_: IOException) {
                threw = true
            }
            assertTrue("Expected rejection for $folder/$title", threw)
        }
    }

    @Test
    fun transformerEnforcesHttpsExceptLocalhost() {
        assertEquals(
            "https://openrouter.ai/api/v1/chat/completions",
            TextTransformer.completionsUrl("https://openrouter.ai/api/v1"),
        )
        assertEquals(
            "http://localhost:11434/v1/chat/completions",
            TextTransformer.completionsUrl("http://localhost:11434/v1"),
        )
        var rejected = false
        try {
            TextTransformer.completionsUrl("http://example.com/v1")
        } catch (_: IOException) {
            rejected = true
        }
        assertTrue(rejected)
    }

    @Test
    fun transformerBuildsAndParsesOpenAiPayloads() {
        val req = TextTransformer.buildChatRequest("gemini-2.5-flash", "Clean up", "um hello")
        val parsed = Json.parseToJsonElement(req).jsonObject
        assertEquals("gemini-2.5-flash", parsed["model"]?.jsonPrimitive?.content)
        val messages = parsed["messages"]!!.jsonArray
        assertEquals("system", messages[0].jsonObject["role"]?.jsonPrimitive?.content)
        assertEquals("um hello", messages[1].jsonObject["content"]?.jsonPrimitive?.content)

        assertEquals(
            "Hello.",
            TextTransformer.parseChatResponse("""{"choices":[{"message":{"content":"  Hello.  "}}]}"""),
        )

        var emptyFailed = false
        try {
            TextTransformer.parseChatResponse("""{"choices":[]}""")
        } catch (_: IOException) {
            emptyFailed = true
        }
        assertTrue(emptyFailed)
        assertEquals(4, TextTransformer.defaultPresets().size)
    }

    @Test
    fun localHttpRejectsSubdomainAndUserinfoBypass() {
        assertTrue(TextTransformer.isLocalHttp("http://127.0.0.1:11434/v1/chat/completions"))
        assertTrue(TextTransformer.isLocalHttp("http://localhost:11434/v1"))
        assertTrue(TextTransformer.isLocalHttp("http://[::1]:11434/v1"))
        assertTrue(TextTransformer.isLocalHttp("http://localhost/v1"))

        for (bad in listOf(
            "http://localhost.evil.com/v1",
            "http://127.0.0.1.nip.io/v1",
            "http://localhost@evil.com/v1",
            "http://127.0.0.1:pass@evil.com/v1",
            "http://[::1]@evil.com/v1",
            "http://localhost:99999/v1",
            "http://localhost:0/v1",
            "http://evil.com/v1",
        )) {
            assertTrue("Expected rejection for $bad", !TextTransformer.isLocalHttp(bad))
            var failed = false
            try {
                TextTransformer.completionsUrl(bad)
            } catch (_: IOException) {
                failed = true
            }
            assertTrue("completionsUrl must reject $bad", failed)
        }
    }

    @Test
    fun autoCleanBuildsVocabularyPromptDisablesReasoningPerProviderAndGuardsOutput() {
        val noVocab = TextTransformer.buildAutoCleanInstruction(emptyList())
        assertTrue(!noVocab.contains("Personal vocabulary"))

        val withVocab = TextTransformer.buildAutoCleanInstruction(
            listOf(" Bhuvan ", "Bengaluru", "Bhuvan", "", "Karthik"),
        )
        assertTrue(withVocab.contains("Bhuvan, Bengaluru, Karthik"))

        assertTrue(!TextTransformer.canAutoClean(TransformConfig(baseUrl = "https://api.deepseek.com/v1", model = "deepseek-chat", apiKey = "")))
        assertTrue(TextTransformer.canAutoClean(TransformConfig(baseUrl = "https://api.deepseek.com/v1", model = "deepseek-chat", apiKey = "sk-test")))
        assertTrue(TextTransformer.canAutoClean(TransformConfig(baseUrl = "http://127.0.0.1:11434/v1", model = "llama3.2", apiKey = "")))

        val gemReq = Json.parseToJsonElement(
            TextTransformer.buildChatRequest(
                model = "gemini-flash-lite-latest",
                instruction = "clean",
                text = "hi",
                endpoint = "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
                temperature = 0.0,
                disableReasoning = true,
            ),
        ).jsonObject
        assertEquals("none", gemReq["reasoning_effort"]?.jsonPrimitive?.content)

        val orReq = Json.parseToJsonElement(
            TextTransformer.buildChatRequest(
                model = "deepseek/deepseek-v4.1-flash",
                instruction = "clean",
                text = "hi",
                endpoint = "https://openrouter.ai/api/v1/chat/completions",
                temperature = 0.0,
                disableReasoning = true,
            ),
        ).jsonObject
        assertEquals("none", orReq["reasoning"]?.jsonObject?.get("effort")?.jsonPrimitive?.content)

        val dsReq = Json.parseToJsonElement(
            TextTransformer.buildChatRequest(
                model = "deepseek-chat",
                instruction = "clean",
                text = "hi",
                endpoint = "https://api.deepseek.com/v1/chat/completions",
                temperature = 0.0,
                disableReasoning = true,
            ),
        ).jsonObject
        assertTrue("reasoning_effort" !in dsReq && "reasoning" !in dsReq)

        assertEquals("raw text", TextTransformer.acceptAutoCleanOutput("raw text", ""))
        assertEquals("hi", TextTransformer.acceptAutoCleanOutput("hi", "a".repeat(200)))
        assertEquals("Hi Gemini.", TextTransformer.acceptAutoCleanOutput("hi jaminin", "Hi Gemini."))
    }
}
