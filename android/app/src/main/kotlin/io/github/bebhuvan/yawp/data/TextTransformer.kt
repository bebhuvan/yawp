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
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import javax.net.ssl.HttpsURLConnection

@Serializable
data class TransformConfig(
    @SerialName("base_url")
    val baseUrl: String = "https://openrouter.ai/api/v1",
    val model: String = "google/gemini-2.5-flash",
    @SerialName("api_key")
    val apiKey: String = "",
)

@Serializable
data class TransformPreset(
    val name: String,
    val instruction: String,
)

/**
 * On-demand BYOK OpenAI-compatible AI Polish client matching `linux/src/transform.rs` (D36).
 * Never runs on the hot path of live voice typing; zero extra HTTP dependencies.
 */
object TextTransformer {
    private const val CONNECT_TIMEOUT_MS = 15_000
    private const val READ_TIMEOUT_MS = 60_000
    private const val MAX_RESPONSE_BYTES = 16 * 1024 * 1024
    private const val MAX_ERROR_BYTES = 256 * 1024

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

    fun run(config: TransformConfig, instruction: String, text: String): String {
        if (text.trim().isEmpty()) {
            throw IOException("There is no text to polish")
        }
        val endpoint = completionsUrl(config.baseUrl)
        val model = config.model.trim()
        if (model.isEmpty()) {
            throw IOException("Set a model name in Preferences › Polish")
        }
        val key = config.apiKey.trim().takeIf { it.isNotEmpty() }
        val payload = buildChatRequest(model, instruction, text)

        val local = isLocalHttp(endpoint)
        val conn = (URL(endpoint).openConnection() as? HttpURLConnection)
            ?: throw IOException("Unsupported URL: $endpoint")
        if (!local && conn !is HttpsURLConnection) {
            conn.disconnect()
            throw IOException("Base URL must use https:// (or http://localhost for local models)")
        }
        conn.requestMethod = "POST"
        conn.instanceFollowRedirects = false
        conn.connectTimeout = CONNECT_TIMEOUT_MS
        conn.readTimeout = READ_TIMEOUT_MS
        conn.doOutput = true
        conn.setRequestProperty("Content-Type", "application/json")
        conn.setRequestProperty("User-Agent", "yawp-android/0.1.0")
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
        } finally {
            conn.disconnect()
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

    internal fun buildChatRequest(model: String, instruction: String, text: String): String {
        val body = JsonObject(
            mapOf(
                "model" to JsonPrimitive(model),
                "messages" to JsonArray(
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
                ),
            ),
        )
        return Json.encodeToString(JsonObject.serializer(), body)
    }

    internal fun parseChatResponse(raw: String): String {
        val root = try {
            Json.parseToJsonElement(raw).jsonObject
        } catch (e: Exception) {
            throw IOException("Bad JSON reply: ${e.message}")
        }
        val choices = root["choices"]?.jsonArray
            ?: throw IOException("Model reply had no choices")
        val content = choices.firstOrNull()
            ?.jsonObject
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
