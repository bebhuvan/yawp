package io.github.bebhuvan.yawp.core

import java.io.File
import java.util.Locale

/**
 * Curated models pinned by SHA-256 from `assets.tsv` plus multi-family custom model
 * resolution matching `core/src/engine.rs` and `linux/src/models.rs` (D16, D23, D34).
 */
data class CuratedModel(
    val name: String,
    val title: String,
    val summary: String,
    val isRecommended: Boolean = false,
    /** It writes nothing but English, so words can be compared by their English sound. */
    val english: Boolean = true,
)

/** One language choice for `nemotron-3.5`. Every [code] is a verified key in `encoder.int8.onnx`'s `prompt_dictionary`. */
data class StreamingLanguage(
    val code: String,
    val label: String,
)

/** One download: an archive holding a whole model, or a single file of one. */
data class PinnedFile(
    val sha256: String,
    val bytes: Long,
    val url: String,
)

/** A model as `assets.tsv` pins it: one archive, or its files one by one. */
data class PinnedAsset(
    val name: String,
    val kind: String,
    val files: List<PinnedFile>,
) {
    val bytes: Long get() = files.sumOf { it.bytes }

    /** The room an install needs: an archive lies beside its unpacked weights for a while (~2.5x). */
    val stagingBytes: Long
        get() = files.sumOf { if (".tar." in it.url) it.bytes * 5 / 2 else it.bytes * 21 / 20 }
}

data class CustomModel(
    val name: String,
    val family: String,
)

enum class ModelFamily {
    NEMO_TRANSDUCER,
    NEMOTRON,
    NEMO_CTC,
    CANARY,
    COHERE_TRANSCRIBE,
    WHISPER,
    MOONSHINE,
    SENSE_VOICE,
    QWEN3_ASR;

    companion object {
        fun parse(kind: String): ModelFamily? = when (kind.trim()) {
            "parakeet", "nemo_transducer" -> NEMO_TRANSDUCER
            "nemotron", "nemo_streaming", "online_nemo_transducer" -> NEMOTRON
            "nemo_ctc" -> NEMO_CTC
            "canary", "nemo_canary" -> CANARY
            "cohere", "cohere_transcribe" -> COHERE_TRANSCRIBE
            "whisper" -> WHISPER
            "moonshine" -> MOONSHINE
            "sense_voice" -> SENSE_VOICE
            "qwen3_asr" -> QWEN3_ASR
            else -> null
        }
    }
}

sealed interface ResolvedModelSpec {
    val family: ModelFamily
    val tokensPath: String?
    val threads: Int

    data class Transducer(
        val encoder: String,
        val decoder: String,
        val joiner: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.NEMO_TRANSDUCER
    }

    data class OnlineTransducer(
        val encoder: String,
        val decoder: String,
        val joiner: String,
        val language: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.NEMOTRON
    }

    data class NemoCtc(
        val model: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.NEMO_CTC
    }

    data class Canary(
        val encoder: String,
        val decoder: String,
        val lang: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.CANARY
    }

    data class CohereTranscribe(
        val encoder: String,
        val decoder: String,
        val language: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.COHERE_TRANSCRIBE
    }

    data class Whisper(
        val encoder: String,
        val decoder: String,
        val language: String?,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.WHISPER
    }

    data class Moonshine(
        val preprocessor: String?,
        val encoder: String,
        val uncachedDecoder: String?,
        val cachedDecoder: String?,
        val mergedDecoder: String?,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.MOONSHINE
    }

    data class SenseVoice(
        val model: String,
        val language: String,
        override val tokensPath: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.SENSE_VOICE
    }

    data class Qwen3Asr(
        val convFrontend: String,
        val encoder: String,
        val decoder: String,
        val tokenizerDir: String,
        override val threads: Int,
    ) : ResolvedModelSpec {
        override val family: ModelFamily = ModelFamily.QWEN3_ASR
        override val tokensPath: String? = null
    }
}

sealed class ModelResolveException(message: String) : Exception(message) {
    class NotInstalled(val dir: File) :
        ModelResolveException("No model installed at ${dir.absolutePath}")

    class UnknownFamily(val kind: String) :
        ModelResolveException("Not a speech model yawp can load: '$kind'")

    class MissingFile(val file: File) :
        ModelResolveException("Model file missing: ${file.name}")
}

object ModelCatalog {
    const val DEFAULT_MODEL = "parakeet-110m"
    const val DETECTOR_NAME = "silero-vad"
    const val DETECTOR_FILENAME = "silero_vad.onnx"

    val MODELS: List<CuratedModel> = listOf(
        CuratedModel(
            name = "parakeet-110m",
            title = "Parakeet Fast",
            summary = "English · quickest and smallest · 2.7 % of words wrong",
            isRecommended = true,
        ),
        CuratedModel(
            name = "parakeet-v2",
            title = "Parakeet Accurate",
            summary = "English · fewest mistakes, a little slower · 2.3 % of words wrong",
        ),
        CuratedModel(
            name = "parakeet-v3",
            title = "Parakeet Multilingual",
            summary = "25 European languages, detected automatically",
            english = false,
        ),
        CuratedModel(
            name = "nemotron-3.5",
            title = "Nemotron Streaming",
            summary = "40 languages including Hindi · live streaming, near-instant stop",
            english = false,
        ),
    )

    val STREAMING_LANGUAGES: List<StreamingLanguage> = listOf(
        StreamingLanguage("auto", "Detect automatically"),
        StreamingLanguage("ar", "Arabic"),
        StreamingLanguage("bn-IN", "Bengali"),
        StreamingLanguage("bg", "Bulgarian"),
        StreamingLanguage("zh-CN", "Chinese (Simplified)"),
        StreamingLanguage("zh-TW", "Chinese (Traditional)"),
        StreamingLanguage("hr", "Croatian"),
        StreamingLanguage("cs", "Czech"),
        StreamingLanguage("da", "Danish"),
        StreamingLanguage("nl", "Dutch"),
        StreamingLanguage("en", "English"),
        StreamingLanguage("et", "Estonian"),
        StreamingLanguage("fi", "Finnish"),
        StreamingLanguage("fr", "French"),
        StreamingLanguage("de", "German"),
        StreamingLanguage("el", "Greek"),
        StreamingLanguage("gu-IN", "Gujarati"),
        StreamingLanguage("he-IL", "Hebrew"),
        StreamingLanguage("hi", "Hindi"),
        StreamingLanguage("hu", "Hungarian"),
        StreamingLanguage("id-ID", "Indonesian"),
        StreamingLanguage("it", "Italian"),
        StreamingLanguage("ja-JP", "Japanese"),
        StreamingLanguage("kn-IN", "Kannada"),
        StreamingLanguage("ko", "Korean"),
        StreamingLanguage("lv", "Latvian"),
        StreamingLanguage("lt", "Lithuanian"),
        StreamingLanguage("ms-MY", "Malay"),
        StreamingLanguage("ml-IN", "Malayalam"),
        StreamingLanguage("mr-IN", "Marathi"),
        StreamingLanguage("ne-NP", "Nepali"),
        StreamingLanguage("no", "Norwegian"),
        StreamingLanguage("fa-IR", "Persian"),
        StreamingLanguage("pl", "Polish"),
        StreamingLanguage("pt", "Portuguese"),
        StreamingLanguage("pt-BR", "Portuguese (Brazil)"),
        StreamingLanguage("ro", "Romanian"),
        StreamingLanguage("ru", "Russian"),
        StreamingLanguage("sk", "Slovak"),
        StreamingLanguage("sl", "Slovenian"),
        StreamingLanguage("es", "Spanish"),
        StreamingLanguage("sv", "Swedish"),
        StreamingLanguage("ta-IN", "Tamil"),
        StreamingLanguage("te-IN", "Telugu"),
        StreamingLanguage("th-TH", "Thai"),
        StreamingLanguage("tr", "Turkish"),
        StreamingLanguage("uk", "Ukrainian"),
        StreamingLanguage("ur-PK", "Urdu"),
        StreamingLanguage("vi-VN", "Vietnamese"),
    )

    fun supportsLanguageChoice(modelName: String): Boolean = modelName == "nemotron-3.5"

    fun languageLabel(code: String): String =
        STREAMING_LANGUAGES.firstOrNull { it.code == code }?.label ?: code

    /**
     * Maps a BCP-47 or POSIX locale tag (such as `en-IN`, `hi-IN`, `zh-Hant-TW`, `pt_BR`)
     * to a code in [STREAMING_LANGUAGES], falling back to `"auto"`.
     */
    fun defaultLanguageForLocale(localeTag: String): String {
        val stripped = localeTag.trim().substringBefore('.').substringBefore('@')
        if (stripped.isEmpty() || stripped.equals("c", ignoreCase = true) || stripped.equals("posix", ignoreCase = true)) {
            return "auto"
        }
        val parts = stripped.split('_', '-').filter { it.isNotEmpty() }
        val primary = parts.firstOrNull()?.lowercase(Locale.ROOT) ?: return "auto"
        val region = parts.drop(1)
            .firstOrNull { it.length == 2 && it.all { ch -> ch in 'a'..'z' || ch in 'A'..'Z' } }
            ?.uppercase(Locale.ROOT)
        val hasHans = parts.drop(1).any { it.equals("hans", ignoreCase = true) }
        val hasHant = parts.drop(1).any { it.equals("hant", ignoreCase = true) }

        return when (primary) {
            "zh" -> when {
                hasHans -> "zh-CN"
                hasHant || region in setOf("TW", "HK", "MO") -> "zh-TW"
                else -> "zh-CN"
            }
            "pt" -> if (region == "BR") "pt-BR" else "pt"
            "en" -> "en"
            "hi" -> "hi"
            "ar" -> "ar"
            "bn" -> "bn-IN"
            "bg" -> "bg"
            "hr" -> "hr"
            "cs" -> "cs"
            "da" -> "da"
            "nl" -> "nl"
            "et" -> "et"
            "fi" -> "fi"
            "fr" -> "fr"
            "de" -> "de"
            "el" -> "el"
            "gu" -> "gu-IN"
            "he", "iw" -> "he-IL"
            "hu" -> "hu"
            "id", "in" -> "id-ID"
            "it" -> "it"
            "ja" -> "ja-JP"
            "kn" -> "kn-IN"
            "ko" -> "ko"
            "lv" -> "lv"
            "lt" -> "lt"
            "ms" -> "ms-MY"
            "ml" -> "ml-IN"
            "mr" -> "mr-IN"
            "ne" -> "ne-NP"
            "no", "nb", "nn" -> "no"
            "fa" -> "fa-IR"
            "pl" -> "pl"
            "ro" -> "ro"
            "ru" -> "ru"
            "sk" -> "sk"
            "sl" -> "sl"
            "es" -> "es"
            "sv" -> "sv"
            "ta" -> "ta-IN"
            "te" -> "te-IN"
            "th" -> "th-TH"
            "tr" -> "tr"
            "uk" -> "uk"
            "ur" -> "ur-PK"
            "vi" -> "vi-VN"
            else -> "auto"
        }
    }

    fun effectiveLanguage(
        configured: String?,
        localeTag: String = Locale.getDefault().toLanguageTag(),
    ): String {
        val chosen = configured?.trim().orEmpty()
        return chosen.ifEmpty { defaultLanguageForLocale(localeTag) }
    }

    /** Whether [modelName] with [configuredLanguage] writes English only, so D86 sound-alike matching is safe. */
    fun writesEnglish(
        modelName: String,
        configuredLanguage: String?,
        localeTag: String = Locale.getDefault().toLanguageTag(),
    ): Boolean {
        if (findCurated(modelName)?.english == true) return true
        if (supportsLanguageChoice(modelName)) {
            val lang = effectiveLanguage(configuredLanguage, localeTag)
            return lang == "en" || lang.startsWith("en-") || lang == "enGB"
        }
        return false
    }

    val ASSETS: Map<String, PinnedAsset> = listOf(
        PinnedAsset(
            name = "parakeet-110m",
            kind = "parakeet",
            files = listOf(
                PinnedFile(
                    sha256 = "f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b",
                    bytes = 108_035_095L,
                    url = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2",
                ),
            ),
        ),
        PinnedAsset(
            name = "parakeet-v2",
            kind = "parakeet",
            files = listOf(
                PinnedFile(
                    sha256 = "92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b",
                    bytes = 652_282_309L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/encoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41",
                    bytes = 7_257_753L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/decoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428",
                    bytes = 1_739_080L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/joiner.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
                    bytes = 9_384L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/tokens.txt",
                ),
                PinnedFile(
                    sha256 = "4843729c2dda1634a44fbca7be2d01dc69c4c1ccc7cbd76d9c72435a236cb513",
                    bytes = 4_736L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/README.md",
                ),
            ),
        ),
        PinnedAsset(
            name = "parakeet-v3",
            kind = "parakeet",
            files = listOf(
                PinnedFile(
                    sha256 = "1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479",
                    bytes = 652_282_294L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/encoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
                    bytes = 11_845_274L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/decoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
                    bytes = 6_355_277L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/joiner.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
                    bytes = 93_939L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/tokens.txt",
                ),
                PinnedFile(
                    sha256 = "701a3375e3fe77308d280c673d34146162d2f1602b44f97d99086e3f537a1119",
                    bytes = 4_905L,
                    url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/README.md",
                ),
            ),
        ),
        PinnedAsset(
            name = "nemotron-3.5",
            kind = "nemotron",
            files = listOf(
                PinnedFile(
                    sha256 = "012e9321373af99021415e0b0eb3ec827b4be3153be6f30d9b448fe65e896e68",
                    bytes = 657_601_403L,
                    url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/encoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "19f9c98fc6d0a2c33a65a43b36fdb2e914c26c0aa9764be3aebc502a1e982fb0",
                    bytes = 14_978_075L,
                    url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/decoder.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "4101c7c679a0bc30483794b27a059e34e79232aa2068d78d51231a22c8b0d7ce",
                    bytes = 9_504_438L,
                    url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/joiner.int8.onnx",
                ),
                PinnedFile(
                    sha256 = "729cc103155bafa785f9cd45746cd41cabe97eab7182fc04d594129587958f8a",
                    bytes = 131_440L,
                    url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/tokens.txt",
                ),
                PinnedFile(
                    sha256 = "4cec75ccd38f289f3bd39055bd7033bfcbaa145d38b85b31e3943b8f03ae86f1",
                    bytes = 214L,
                    url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/README.md",
                ),
            ),
        ),
        PinnedAsset(
            name = DETECTOR_NAME,
            kind = "vad",
            files = listOf(
                PinnedFile(
                    sha256 = "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
                    bytes = 643_854L,
                    url = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
                ),
            ),
        ),
    ).associateBy { it.name }

    fun findCurated(name: String): CuratedModel? = MODELS.firstOrNull { it.name == name }

    /** Whether yawp downloads [name] itself and checks it against a known fingerprint. */
    fun isPinned(name: String): Boolean = name in ASSETS

    fun displayTitle(name: String): String = findCurated(name)?.title ?: name

    fun asset(name: String): PinnedAsset? = ASSETS[name]

    fun isValidModelName(name: String): Boolean {
        if (name.isBlank() || name != name.trim() || name == "." || name == "..") return false
        if (name.startsWith(".") || name.endsWith(".removing")) return false
        return name.none { it == '/' || it == '\\' || it == '\u0000' || it.isISOControl() }
    }

    fun isInstalled(modelsDir: File, name: String): Boolean {
        if (!isValidModelName(name)) return false
        return isComplete(File(modelsDir, name))
    }

    /** Whether [dir] holds a whole model. After a power cut `kind` can be there without its text. */
    fun isComplete(dir: File): Boolean {
        val kind = File(dir, "kind")
        return kind.isFile && runCatching { kind.readText().isNotBlank() }.getOrDefault(false)
    }

    fun customModelsIn(modelsDir: File): List<CustomModel> {
        val entries = modelsDir.listFiles() ?: return emptyList()
        return entries.mapNotNull { path ->
            val name = path.name
            if (name.startsWith(".") ||
                name.endsWith(".removing") ||
                name == DETECTOR_NAME ||
                findCurated(name) != null ||
                !path.isDirectory
            ) {
                return@mapNotNull null
            }
            val kindFile = File(path, "kind")
            if (!kindFile.isFile) return@mapNotNull null
            val family = runCatching { kindFile.readText().trim() }.getOrNull().orEmpty()
            if (family.isEmpty() || family in setOf("vad", "build", "dataset")) {
                return@mapNotNull null
            }
            CustomModel(name = name, family = family)
        }.sortedBy { it.name }
    }

    fun diskUsage(dir: File): Long {
        if (!dir.exists()) return 0L
        if (dir.isFile) return dir.length()
        return dir.walkTopDown().filter { it.isFile }.sumOf { it.length() }
    }

    fun estimateOnnxBytes(dir: File): Long {
        if (!dir.isDirectory) return 0L
        return dir.walkTopDown()
            .filter { it.isFile && isModelWeightFile(it.name) }
            .sumOf { it.length() }
    }

    private fun isModelWeightFile(name: String): Boolean {
        val lower = name.lowercase(Locale.ROOT)
        return lower.endsWith(".onnx") || lower.endsWith(".onnx.data") || lower.endsWith(".ort")
    }

    fun resolveSpec(dir: File, threads: Int): ResolvedModelSpec {
        val kindFile = File(dir, "kind")
        if (!kindFile.isFile) {
            throw ModelResolveException.NotInstalled(dir)
        }
        val rawKind = kindFile.readText().trim()
        val family = ModelFamily.parse(rawKind)
            ?: throw ModelResolveException.UnknownFamily(rawKind)

        return when (family) {
            ModelFamily.NEMO_TRANSDUCER -> {
                val tokens = firstFile(dir, "tokens.txt")
                ResolvedModelSpec.Transducer(
                    encoder = firstFile(dir, "encoder.int8.onnx", "encoder.onnx"),
                    decoder = firstFile(dir, "decoder.int8.onnx", "decoder.onnx"),
                    joiner = firstFile(dir, "joiner.int8.onnx", "joiner.onnx"),
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.NEMOTRON -> {
                val tokens = firstFile(dir, "tokens.txt")
                ResolvedModelSpec.OnlineTransducer(
                    encoder = firstFile(dir, "encoder.int8.onnx", "encoder.onnx"),
                    decoder = firstFile(dir, "decoder.int8.onnx", "decoder.onnx"),
                    joiner = firstFile(dir, "joiner.int8.onnx", "joiner.onnx"),
                    language = optionalText(dir, "language") ?: "auto",
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.NEMO_CTC -> {
                val tokens = firstFile(dir, "tokens.txt")
                ResolvedModelSpec.NemoCtc(
                    model = firstFile(dir, "model.int8.onnx", "model.int8-matmul.onnx", "model.onnx"),
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.CANARY -> {
                val tokens = firstFile(dir, "tokens.txt")
                val lang = optionalText(dir, "language") ?: "en"
                ResolvedModelSpec.Canary(
                    encoder = firstFile(dir, "encoder.int8.onnx", "encoder.onnx"),
                    decoder = firstFile(dir, "decoder.int8.onnx", "decoder.onnx"),
                    lang = lang,
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.COHERE_TRANSCRIBE -> {
                val tokens = firstFile(dir, "tokens.txt")
                val language = optionalText(dir, "language") ?: "en"
                ResolvedModelSpec.CohereTranscribe(
                    encoder = firstFile(
                        dir,
                        "encoder.int8.onnx",
                        "cohere-encoder.int8.onnx",
                        "encoder.onnx",
                        "cohere-encoder.onnx",
                    ),
                    decoder = firstFile(
                        dir,
                        "decoder.int8.onnx",
                        "cohere-decoder.int8.onnx",
                        "decoder.onnx",
                        "cohere-decoder.onnx",
                    ),
                    language = language,
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.WHISPER -> {
                val tokens = firstFileOrSuffixed(dir, "tokens.txt" to "-tokens.txt")
                ResolvedModelSpec.Whisper(
                    encoder = firstFileOrSuffixed(
                        dir,
                        "encoder.int8.onnx" to "-encoder.int8.onnx",
                        "encoder.onnx" to "-encoder.onnx",
                    ),
                    decoder = firstFileOrSuffixed(
                        dir,
                        "decoder.int8.onnx" to "-decoder.int8.onnx",
                        "decoder.onnx" to "-decoder.onnx",
                    ),
                    language = optionalText(dir, "language"),
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.MOONSHINE -> {
                val tokens = firstFile(dir, "tokens.txt")
                val encoder = firstFile(dir, "encoder.int8.onnx", "encoder.onnx", "encoder_model.ort")
                val merged = optionalFile(
                    dir,
                    "merged_decoder.int8.onnx",
                    "merged_decoder.onnx",
                    "decoder_model_merged.ort",
                )
                if (merged != null) {
                    ResolvedModelSpec.Moonshine(
                        preprocessor = null,
                        encoder = encoder,
                        uncachedDecoder = null,
                        cachedDecoder = null,
                        mergedDecoder = merged,
                        tokensPath = tokens,
                        threads = threads,
                    )
                } else {
                    ResolvedModelSpec.Moonshine(
                        preprocessor = firstFile(dir, "preprocess.onnx", "preprocessor.onnx"),
                        encoder = encoder,
                        uncachedDecoder = firstFile(dir, "uncached_decode.int8.onnx", "uncached_decode.onnx"),
                        cachedDecoder = firstFile(dir, "cached_decode.int8.onnx", "cached_decode.onnx"),
                        mergedDecoder = null,
                        tokensPath = tokens,
                        threads = threads,
                    )
                }
            }

            ModelFamily.SENSE_VOICE -> {
                val tokens = firstFile(dir, "tokens.txt")
                ResolvedModelSpec.SenseVoice(
                    model = firstFile(dir, "model.int8.onnx", "model.onnx"),
                    language = optionalText(dir, "language") ?: "auto",
                    tokensPath = tokens,
                    threads = threads,
                )
            }

            ModelFamily.QWEN3_ASR -> {
                val tokenizer = File(dir, "tokenizer")
                if (!tokenizer.isDirectory) {
                    throw ModelResolveException.MissingFile(tokenizer)
                }
                ResolvedModelSpec.Qwen3Asr(
                    convFrontend = firstFile(dir, "conv_frontend.onnx", "conv_frontend.int8.onnx"),
                    encoder = firstFile(dir, "encoder.int8.onnx", "encoder.onnx"),
                    decoder = firstFile(dir, "decoder.int8.onnx", "decoder.onnx"),
                    tokenizerDir = tokenizer.absolutePath,
                    threads = threads,
                )
            }
        }
    }

    private fun firstFile(dir: File, vararg candidates: String): String {
        for (name in candidates) {
            val file = File(dir, name)
            if (file.isFile) return file.absolutePath
        }
        throw ModelResolveException.MissingFile(File(dir, candidates.firstOrNull().orEmpty()))
    }

    private fun firstFileOrSuffixed(dir: File, vararg candidates: Pair<String, String>): String {
        var sortedFiles: List<File>? = null
        for ((exact, suffix) in candidates) {
            val file = File(dir, exact)
            if (file.isFile) return file.absolutePath
            val entries = sortedFiles ?: dir.listFiles()
                ?.filter { it.isFile }
                ?.sortedBy { it.name }
                .orEmpty()
                .also { sortedFiles = it }
            val matched = entries.firstOrNull { it.name.length > suffix.length && it.name.endsWith(suffix) }
            if (matched != null) return matched.absolutePath
        }
        throw ModelResolveException.MissingFile(File(dir, candidates.firstOrNull()?.first.orEmpty()))
    }

    private fun optionalFile(dir: File, vararg candidates: String): String? {
        for (name in candidates) {
            val file = File(dir, name)
            if (file.isFile) return file.absolutePath
        }
        return null
    }

    private fun optionalText(dir: File, name: String): String? {
        val file = File(dir, name)
        if (!file.isFile) return null
        val trimmed = runCatching { file.readText().replace("\u0000", "").trim() }.getOrNull().orEmpty()
        return trimmed.ifEmpty { null }
    }
}
