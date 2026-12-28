package io.github.bebhuvan.yawp.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import io.github.bebhuvan.yawp.BuildConfig
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import javax.net.ssl.HttpsURLConnection

@Serializable
data class TransformConfig(
    @SerialName("base_url")
    val baseUrl: String = "https://openrouter.ai/api/v1",
    val model: String = TextTransformer.DEFAULT_MODEL,
    @SerialName("api_key")
    val apiKey: String = "",
) {
    /** Points at another address. A key belongs to one provider, so a new host never gets it. */
    fun withBaseUrl(newUrl: String): TransformConfig =
        copy(baseUrl = newUrl, apiKey = if (host(newUrl) == host(baseUrl)) apiKey else "")

    private fun host(url: String): String =
        url.trim().substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').lowercase()
}

@Serializable
data class TransformPreset(
    val name: String,
    val instruction: String,
)

/**
 * On-demand BYOK OpenAI-compatible AI Polish client matching `linux/src/transform.rs` (D36).
 * Polish runs on tap; Auto-clean, when switched on, after each dictation. No HTTP dependencies.
 */
object TextTransformer {
    private const val CONNECT_TIMEOUT_MS = 15_000
    private const val READ_TIMEOUT_MS = 60_000
    private const val AUTO_CLEAN_CONNECT_TIMEOUT_MS = 2_500

    /** The model a fresh install asks for; also what a retired default becomes. */
    const val DEFAULT_MODEL = "deepseek/deepseek-v4.1-flash"

    /** The first default, withdrawn by its provider in 2026: every request to it now fails. */
    const val RETIRED_MODEL = "google/gemini-2.5-flash"
    private const val MAX_RESPONSE_BYTES = 16 * 1024 * 1024
    private const val MAX_ERROR_BYTES = 256 * 1024

    private const val AUTO_CLEAN_BASE_INSTRUCTION =
        "You clean up raw speech-to-text transcripts for a voice keyboard. " +
            "The speaker may use non-US or Indian English accents, proper names, or technical terms " +
            "that the speech recognizer phonetically mangled into unrelated words. " +
            "Fix phonetic mishearings using sentence context, restore proper names and technical terms, " +
            "fix punctuation (including question marks) and capitalization, and remove verbal fillers " +
            "and mid-sentence false starts. " +
            "Keep the speaker's exact wording, tone, and meaning. " +
            "Do not add new ideas, explanations, markdown, or surrounding quotes. " +
            "Return only the cleaned text."

    fun buildAutoCleanInstruction(vocabulary: List<String>): String {
        val terms = vocabulary
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .distinct()
        if (terms.isEmpty()) return AUTO_CLEAN_BASE_INSTRUCTION
        return buildString {
            append(AUTO_CLEAN_BASE_INSTRUCTION)
            append("\n\nPersonal vocabulary (prefer these spellings when phonetically close in context):\n")
            append(terms.joinToString(", "))
        }
    }

    fun canAutoClean(config: TransformConfig): Boolean {
        val base = config.baseUrl.trim()
        val model = config.model.trim()
        if (base.isEmpty() || model.isEmpty()) return false
        return isLocalHttp(base) || config.apiKey.trim().isNotEmpty()
    }

    fun autoClean(
        config: TransformConfig,
        text: String,
        vocabulary: List<String>,
    ): String {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return trimmed
        val instruction = buildAutoCleanInstruction(vocabulary)
        val cleaned = run(
            config = config,
            instruction = instruction,
            text = trimmed,
            connectTimeoutMs = AUTO_CLEAN_CONNECT_TIMEOUT_MS,
            readTimeoutMs = EarlyClean.timeoutMs(trimmed).toInt(),
            temperature = 0.0,
            disableReasoning = true,
        ).trim()
        return acceptAutoCleanOutput(raw = trimmed, cleaned = cleaned)
    }

    /**
     * Opens the secure connection Auto-clean is about to use; Android keeps it for the real
     * request. Sends no key and no text. Failing here is harmless: the real request reports it.
     */
    fun connectAhead(config: TransformConfig) {
        runCatching {
            val endpoint = completionsUrl(config.baseUrl)
            val conn = URL(endpoint).openConnection() as HttpURLConnection
            conn.requestMethod = "HEAD"
            conn.instanceFollowRedirects = false
            conn.connectTimeout = AUTO_CLEAN_CONNECT_TIMEOUT_MS
            conn.readTimeout = AUTO_CLEAN_CONNECT_TIMEOUT_MS
            conn.responseCode
            // Closing the reply, not the connection, is what lets it be used again.
            (conn.errorStream ?: conn.inputStream)?.close()
        }
    }

    /**
     * Guardrail against replies that are blank, runaway (answering a dictated question, say) or
     * a summary: the words stay as heard. Matches `linux/src/transform.rs`.
     */
    internal fun acceptAutoCleanOutput(raw: String, cleaned: String): String {
        // It is typed into whatever has focus, where an escape code or a line break nobody
        // spoke could run something in a terminal.
        val spokenLines = '\n' in raw
        val safe = cleaned
            .map { if (it == '\n' && !spokenLines) ' ' else it }
            .filter { it == '\n' || !it.isISOControl() }
            .joinToString("")
        val longest = raw.length * 3 + 80
        // Fillers and false starts go, but most of a longer text must remain.
        val shortest = if (raw.length > 80) raw.length * 2 / 5 else 1
        return if (safe.trim().length in shortest..longest) safe else raw
    }

    fun defaultPresets(): List<TransformPreset> = listOf(
        TransformPreset(
            name = "Clean transcript",
            instruction = "Clean up this spoken transcript: resolve self-corrections, remove " +
                "verbal fillers, and fix punctuation. Preserve the author's exact voice, " +
                "wording, and ideas. Return only the cleaned text.",
        ),
        TransformPreset(
            name = "Structure into paragraphs",
            instruction = "Organize this spoken draft into clear paragraphs with concise Markdown " +
                "headings where natural. Keep the author's voice and do not add new " +
                "ideas. Return only the edited Markdown.",
        ),
        TransformPreset(
            name = "Line edit (cut 20%)",
            instruction = "Tighten this spoken prose by roughly 20%, cutting repetition and filler " +
                "while keeping every argument, example, and the author's voice. Return " +
                "only the edited text.",
        ),
        TransformPreset(
            name = "Extract notes & TODOs",
            instruction = "Extract the concrete ideas, reminders, and action items from this voice " +
                "note as concise Markdown bullet points. Return only the bullets.",
        ),
    )

    fun run(
        config: TransformConfig,
        instruction: String,
        text: String,
        connectTimeoutMs: Int = CONNECT_TIMEOUT_MS,
        readTimeoutMs: Int = READ_TIMEOUT_MS,
        temperature: Double? = null,
        disableReasoning: Boolean = false,
    ): String {
        if (text.trim().isEmpty()) {
            throw IOException("There is no text to polish")
        }
        val endpoint = completionsUrl(config.baseUrl)
        val model = config.model.trim()
        if (model.isEmpty()) {
            throw IOException("Set a model name in Settings › Pages and Polish")
        }
        val key = config.apiKey.trim().takeIf { it.isNotEmpty() }
        if (key != null && key.any { it.isISOControl() }) {
            throw IOException("API key contains invalid control characters")
        }
        val payload = buildChatRequest(
            model = model,
            instruction = instruction,
            text = text,
            endpoint = endpoint,
            temperature = temperature,
            disableReasoning = disableReasoning,
        )

        val local = isLocalHttp(endpoint)
        val conn = (URL(endpoint).openConnection() as? HttpURLConnection)
            ?: throw IOException("Unsupported URL: $endpoint")
        if (!local && conn !is HttpsURLConnection) {
            conn.disconnect()
            throw IOException("Base URL must use https:// (or http://localhost for local models)")
        }
        conn.requestMethod = "POST"
        conn.instanceFollowRedirects = false
        conn.connectTimeout = connectTimeoutMs
        conn.readTimeout = readTimeoutMs
        conn.doOutput = true
        conn.setRequestProperty("Content-Type", "application/json")
        conn.setRequestProperty("User-Agent", "yawp-android/${BuildConfig.VERSION_NAME}")
        if (key != null) {
            conn.setRequestProperty("Authorization", "Bearer $key")
        }

        try {
            conn.outputStream.use { out ->
                out.write(payload.toByteArray(Charsets.UTF_8))
                out.flush()
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val maxBytes = if (code in 200..299) MAX_RESPONSE_BYTES else MAX_ERROR_BYTES
            val body = stream?.use { readBoundedUtf8(it, maxBytes) }.orEmpty()
            if (code !in 200..299) {
                val detail = body.trim().take(240).ifEmpty { "HTTP $code" }
                throw IOException("Polish failed ($code): $detail")
            }
            return parseChatResponse(body)
        } catch (e: IOException) {
            // Only a failed connection is closed; a good one is reused by the next request.
            conn.disconnect()
            throw e
        }
    }

    internal fun completionsUrl(base: String): String {
        val trimmed = base.trim().trimEnd('/')
        val url = if (trimmed.endsWith("/chat/completions")) {
            trimmed
        } else {
            "$trimmed/chat/completions"
        }
        if (url.any { it.isISOControl() || it.isWhitespace() }) {
            throw IOException("Base URL must not contain whitespace or control characters")
        }
        if (url.startsWith("https://")) {
            val rest = url.removePrefix("https://")
            val authority = rest.substringBefore('/').substringBefore('?').substringBefore('#')
            if (authority.isEmpty()) {
                throw IOException("Base URL must include a host")
            }
            return url
        }
        if (isLocalHttp(url)) {
            return url
        }
        throw IOException("Base URL must use https:// (or http://localhost for local models)")
    }

    internal fun isLocalHttp(url: String): Boolean {
        if (!url.startsWith("http://")) return false
        val rest = url.removePrefix("http://")
        val authority = rest.substringBefore('/').substringBefore('?').substringBefore('#')
        if (authority.isEmpty() || authority.contains('@')) return false
        if (authority.startsWith("[::1]")) {
            val after = authority.removePrefix("[::1]")
            return after.isEmpty() || (after.startsWith(':') && isValidPort(after.removePrefix(":")))
        }
        val colonIdx = authority.indexOf(':')
        val host = if (colonIdx >= 0) authority.substring(0, colonIdx) else authority
        val port = if (colonIdx >= 0) authority.substring(colonIdx + 1) else null
        if (host != "localhost" && host != "127.0.0.1") return false
        return port == null || isValidPort(port)
    }

    private fun isValidPort(port: String): Boolean {
        val num = port.toIntOrNull() ?: return false
        return num in 1..65535 && port.all { it.isDigit() }
    }

    private fun readBoundedUtf8(stream: java.io.InputStream, maxBytes: Int): String {
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(8192)
        var total = 0
        while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            total += n
            if (total > maxBytes) {
                throw IOException("Polish response exceeded size limit")
            }
            out.write(buf, 0, n)
        }
        return out.toString(Charsets.UTF_8.name())
    }

    internal fun buildChatRequest(
        model: String,
        instruction: String,
        text: String,
        endpoint: String = "",
        temperature: Double? = null,
        disableReasoning: Boolean = false,
    ): String {
        val fields = LinkedHashMap<String, kotlinx.serialization.json.JsonElement>()
        fields["model"] = JsonPrimitive(model)
        if (temperature != null) {
            fields["temperature"] = JsonPrimitive(temperature)
        }
        if (disableReasoning) {
            val lowerEndpoint = endpoint.lowercase()
            when {
                lowerEndpoint.contains("generativelanguage.googleapis.com") -> {
                    fields["reasoning_effort"] = JsonPrimitive("none")
                }
                lowerEndpoint.contains("openrouter.ai") -> {
                    fields["reasoning"] = JsonObject(mapOf("effort" to JsonPrimitive("none")))
                }
            }
        }
        fields["messages"] = JsonArray(
            listOf(
                JsonObject(
                    mapOf(
                        "role" to JsonPrimitive("system"),
                        "content" to JsonPrimitive(instruction),
                    ),
                ),
                JsonObject(
                    mapOf(
                        "role" to JsonPrimitive("user"),
                        "content" to JsonPrimitive(text),
                    ),
                ),
            ),
        )
        return Json.encodeToString(JsonObject.serializer(), JsonObject(fields))
    }

    internal fun parseChatResponse(raw: String): String {
        val root = try {
            Json.parseToJsonElement(raw).jsonObject
        } catch (e: Exception) {
            throw IOException("Bad JSON reply: ${e.message}")
        }
        val choices = root["choices"]?.jsonArray
            ?: throw IOException("Model reply had no choices")
        val choice = choices.firstOrNull()?.jsonObject
        if ((choice?.get("finish_reason") as? JsonPrimitive)?.content == "length") {
            throw IOException("The model's reply was cut off")
        }
        val content = choice
            ?.get("message")
            ?.jsonObject
            ?.get("content")
            ?.jsonPrimitive
            ?.content
            ?.trim()
            ?.takeIf { it.isNotEmpty() }
            ?: throw IOException("Model reply had no text content")
        return content
    }
}
