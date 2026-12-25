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
    @SerialName("floating_capsule")
    val floatingCapsule: Boolean = false,
    @SerialName("pages_tree_uri")
    val pagesTreeUri: String? = null,
    val transform: TransformConfig = TransformConfig(),
    val presets: List<TransformPreset> = TextTransformer.defaultPresets(),
) {
    fun validate(): String? {
        if (!io.github.bebhuvan.yawp.core.ModelCatalog.isValidModelName(model)) {
            return "invalid model name"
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
