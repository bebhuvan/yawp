package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.WordReplacement
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File

@Serializable
enum class Appearance(val label: String) {
    @SerialName("system")
    SYSTEM("Match the system"),

    @SerialName("light")
    LIGHT("Light"),

    @SerialName("dark")
    DARK("Dark"),
}

@Serializable
enum class Keep(val label: String) {
    @SerialName("nothing")
    NOTHING("Don't keep history"),

    @SerialName("day")
    DAY("One day"),

    @SerialName("week")
    WEEK("One week"),

    @SerialName("month")
    MONTH("One month"),

    @SerialName("year")
    YEAR("One year"),

    @SerialName("forever")
    FOREVER("Forever");

    fun maxAgeSeconds(): Long? {
        val day = 24L * 60L * 60L
        return when (this) {
            NOTHING -> 0L
            DAY -> day
            WEEK -> 7L * day
            MONTH -> 30L * day
            YEAR -> 365L * day
            FOREVER -> null
        }
    }
}

@Serializable
data class Settings(
    val model: String = ModelCatalog.DEFAULT_MODEL,
    /** Speech language override for language-selectable models (such as `nemotron-3.5`); null follows device locale. */
    val language: String? = null,
    val keep: Keep = Keep.MONTH,
    @SerialName("pause_seconds")
    val pauseSeconds: Float = 0.8f,
    /** Not `threads`, which 1.0.0 wrote for everyone with its slower default, 4 (DECISIONS.md D78). */
    @SerialName("decoder_threads")
    val threads: Int = 3,
    val appearance: Appearance = Appearance.SYSTEM,
    val replacements: List<WordReplacement> = emptyList(),
    val vocabulary: List<String> = emptyList(),
    @SerialName("auto_clean")
    val autoClean: Boolean = false,
    val sounds: Boolean = true,
    @SerialName("spoken_commands")
    val spokenCommands: Boolean = true,
    @SerialName("drop_fillers")
    val dropFillers: Boolean = false,
    @SerialName("auto_start_listening")
    val autoStartListening: Boolean = true,
    @SerialName("auto_return_keyboard")
    val autoReturnKeyboard: Boolean = true,
    /** On only since its disclosure was agreed to, which `floating_capsule` did not ask for (DECISIONS.md D88). */
    @SerialName("floating_button_agreed")
    val floatingCapsule: Boolean = false,
    /** On in 1.1.1 or before: Home asks about it again, until there is an answer. */
    @SerialName("floating_capsule")
    val floatingBeforeAgreement: Boolean = false,
    @SerialName("pages_tree_uri")
    val pagesTreeUri: String? = null,
    val transform: TransformConfig = TransformConfig(),
    val presets: List<TransformPreset> = TextTransformer.defaultPresets(),
) {
    fun validate(): String? {
        if (!io.github.bebhuvan.yawp.core.ModelCatalog.isValidModelName(model)) {
            return "invalid model name"
        }
        if (language != null && (language.trim().isEmpty() || '\u0000' in language)) {
            return "language must not be blank or contain NUL"
        }
        if (pauseSeconds !in PAUSE_MIN..PAUSE_MAX) {
            return "pause_seconds must be $PAUSE_MIN to $PAUSE_MAX"
        }
        if (threads !in THREADS_MIN..THREADS_MAX) {
            return "threads must be $THREADS_MIN to $THREADS_MAX"
        }
        if (replacements.any { it.from.trim().isEmpty() }) {
            return "a replacement has nothing to replace"
        }
        return null
    }

    /**
     * What is heard when the vocabulary's [word] is said, besides the word itself: the replacements
     * that write exactly it (DECISIONS.md D85).
     */
    fun heardAs(word: String): List<String> = replacements.filter { it.to == word }.map { it.from }

    /** The replacements that belong to no word in the vocabulary. */
    fun looseReplacements(): List<WordReplacement> = replacements.filter { it.to !in vocabulary }

    /** Whether [heard] is already replaced by [word]. */
    fun writes(word: String, heard: String): Boolean = heardAs(word).any { it.equals(heard, ignoreCase = true) }

    /**
     * With [word] in the vocabulary, and written wherever one of [heard] is heard. A word that is
     * there already keeps its spelling.
     */
    fun remember(word: String, heard: List<String> = emptyList()): Settings {
        val known = vocabulary.find { it.equals(word, ignoreCase = true) }
        val spelled = known ?: word
        val added = if (known == null) copy(vocabulary = vocabulary + word) else this
        return heard.filter { it != spelled }.fold(added) { settings, from -> settings.replaceWith(from, spelled) }
    }

    /** With [to] written wherever [from] is heard, instead of what was written before. */
    fun replaceWith(from: String, to: String): Settings = copy(
        replacements = replacements.filterNot { it.from.equals(from, ignoreCase = true) } + WordReplacement(from, to),
    )

    fun withoutReplacement(from: String): Settings =
        copy(replacements = replacements.filterNot { it.from == from })

    /** Without [word] in the vocabulary, and without what it is heard as. */
    fun forget(word: String): Settings =
        copy(vocabulary = vocabulary - word, replacements = replacements.filterNot { it.to == word })

    internal fun withoutRetiredModel(): Settings {
        val retired = transform.baseUrl.contains("openrouter.ai") &&
            transform.model == TextTransformer.RETIRED_MODEL
        return if (retired) copy(transform = transform.copy(model = TextTransformer.DEFAULT_MODEL)) else this
    }

    companion object {
        const val PAUSE_MIN = 0.2f
        const val PAUSE_MAX = 2.0f
        const val THREADS_MIN = 1
        const val THREADS_MAX = 16
    }
}

data class SettingsLoadResult(
    val settings: Settings,
    val warning: String? = null,
)

class SettingsStore(private val file: File) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        prettyPrint = true
    }

    @Synchronized
    fun load(): SettingsLoadResult {
        if (!file.exists()) {
            return SettingsLoadResult(Settings())
        }
        return try {
            val raw = file.readText(Charsets.UTF_8)
            val parsed = json.decodeFromString(Settings.serializer(), raw).withoutRetiredModel()
            val problem = parsed.validate()
            if (problem != null) {
                val backup = AtomicFileOps.setAsideDamaged(file)
                runCatching { save(Settings()) }
                SettingsLoadResult(
                    Settings(),
                    "Settings had invalid values ($problem); backup saved at ${backup.name}",
                )
            } else {
                SettingsLoadResult(parsed)
            }
        } catch (e: Exception) {
            val backup = runCatching { AtomicFileOps.setAsideDamaged(file) }.getOrNull()
            // Only over a file that has been copied aside; otherwise the original stays.
            if (backup != null) runCatching { save(Settings()) }
            val detail = backup?.let { "; backup saved at ${it.name}" }.orEmpty()
            SettingsLoadResult(
                Settings(),
                "Could not read settings (${e.message})$detail",
            )
        }
    }

    @Synchronized
    fun save(settings: Settings) {
        val problem = settings.validate()
        require(problem == null) { problem ?: "invalid settings" }
        val text = json.encodeToString(Settings.serializer(), settings) + "\n"
        AtomicFileOps.replaceAtomically(file, text.toByteArray(Charsets.UTF_8))
    }
}
