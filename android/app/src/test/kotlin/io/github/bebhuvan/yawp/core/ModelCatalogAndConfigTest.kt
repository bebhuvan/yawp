package io.github.bebhuvan.yawp.core

import io.github.bebhuvan.yawp.engine.SherpaConfigBuilder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class ModelCatalogAndConfigTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun makeModelDir(name: String, vararg files: Pair<String, String>): File {
        val dir = temp.newFolder(name)
        for ((rel, content) in files) {
            val target = File(dir, rel)
            target.parentFile?.mkdirs()
            target.writeText(content)
        }
        return dir
    }

    @Test
    fun everyCuratedModelIsPinnedWithSha256AndHttps() {
        for (model in ModelCatalog.MODELS) {
            val asset = ModelCatalog.asset(model.name)
            assertNotNull(asset)
            assertNotNull(ModelFamily.parse(asset!!.kind))
            for (file in asset.files) {
                assertEquals(64, file.sha256.length)
                assertTrue(file.url.startsWith("https://"))
                assertTrue(file.bytes > 0L)
            }
        }
        val vad = ModelCatalog.asset(ModelCatalog.DETECTOR_NAME)
        assertNotNull(vad)
        assertEquals("vad", vad!!.kind)

        assertTrue(ModelCatalog.findCurated("parakeet-110m")!!.summary.contains("2.7 %"))
    }

    /** The phone and the desktop install the same files: `assets.tsv` is the one both follow. */
    @Test
    fun theCatalogMatchesTheDesktopManifest() {
        val manifest = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "assets.tsv") }
            .first { it.isFile }
            .readLines()
            .filterNot { it.startsWith("#") }
            .map { it.split("\t") }
            .groupBy({ it[0] }, { PinnedFile(it[2], it[3].toLong(), it[4]) })
        for (asset in ModelCatalog.ASSETS.values) {
            assertEquals(manifest[asset.name], asset.files)
        }
    }

    /** A model added on one side only, or described differently, is a mistake. */
    @Test
    fun bothAppsOfferTheSameModelsInTheSameWords() {
        val desktop = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "linux/src/models.rs") }
            .first { it.isFile }
            .readText()
            .substringAfter("pub const MODELS")
            .substringBefore("];")
        val quoted = Regex("\"([^\"]*)\"").findAll(desktop).map { it.groupValues[1] }.toList()
        assertEquals(quoted, ModelCatalog.MODELS.flatMap { listOf(it.name, it.title, it.summary) })
    }

    @Test
    fun bothAppsOfferTheSameStreamingLanguages() {
        val desktop = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "linux/src/models.rs") }
            .first { it.isFile }
            .readText()
            .substringAfter("pub const STREAMING_LANGUAGES")
            .substringBefore("];")
        val quoted = Regex("\"([^\"]*)\"").findAll(desktop).map { it.groupValues[1] }.toList()
        assertEquals(quoted, ModelCatalog.STREAMING_LANGUAGES.flatMap { listOf(it.code, it.label) })
    }

    @Test
    fun localeMapsToVerifiedStreamingLanguageCodesAndEnglishRule() {
        val cases = listOf(
            "en-IN" to "en",
            "en-US" to "en",
            "en-GB" to "en",
            "hi-IN" to "hi",
            "ja-JP" to "ja-JP",
            "zh-TW" to "zh-TW",
            "zh-Hant-HK" to "zh-TW",
            "zh-Hant-CN" to "zh-TW",
            "zh-Hans-HK" to "zh-CN",
            "zh-Hans-TW" to "zh-CN",
            "zh-Hans-MO" to "zh-CN",
            "zh-CN" to "zh-CN",
            "pt-BR" to "pt-BR",
            "pt-PT" to "pt",
            "ta-IN" to "ta-IN",
            "iw-IL" to "he-IL",
            "in-ID" to "id-ID",
            "C.UTF-8" to "auto",
            "xx-XX" to "auto",
        )
        val validCodes = ModelCatalog.STREAMING_LANGUAGES.map { it.code }.toSet()
        for ((locale, expected) in cases) {
            val code = ModelCatalog.defaultLanguageForLocale(locale)
            assertEquals("locale=$locale", expected, code)
            assertTrue("code=$code missing", code in validCodes)
        }

        assertTrue(ModelCatalog.writesEnglish("parakeet-110m", null, "hi-IN"))
        assertTrue(ModelCatalog.writesEnglish("nemotron-3.5", "en", "hi-IN"))
        assertTrue(ModelCatalog.writesEnglish("nemotron-3.5", null, "en-IN"))
        assertTrue(!ModelCatalog.writesEnglish("nemotron-3.5", "hi", "en-IN"))
        assertTrue(!ModelCatalog.writesEnglish("nemotron-3.5", "auto", "en-IN"))
    }

    @Test
    fun estimateOnnxBytesIncludesExternalWeightsAndOrtGraphs() {
        val dir = temp.newFolder("weights")
        File(dir, "encoder.onnx").writeBytes(ByteArray(12))
        File(dir, "encoder.onnx.data").writeBytes(ByteArray(100))
        File(dir, "decoder_model_merged.ort").writeBytes(ByteArray(50))
        File(dir, "tokens.txt").writeBytes(ByteArray(30))
        File(dir, "kind").writeText("moonshine\n")
        assertEquals(162L, ModelCatalog.estimateOnnxBytes(dir))
    }

    @Test
    fun resolvesParakeetAndFallsBackToNonInt8Weights() {
        val dir = makeModelDir(
            "parakeet",
            "kind" to "parakeet\n",
            "tokens.txt" to "a 0\n",
            "encoder.onnx" to "",
            "decoder.int8.onnx" to "",
            "joiner.onnx" to "",
        )
        val spec = ModelCatalog.resolveSpec(dir, threads = 4) as ResolvedModelSpec.Transducer
        assertEquals(4, spec.threads)
        assertTrue(spec.encoder.endsWith("encoder.onnx"))
        assertTrue(spec.decoder.endsWith("decoder.int8.onnx"))
        assertTrue(spec.joiner.endsWith("joiner.onnx"))
    }

    @Test
    fun resolvesNemotronStreamingWithLanguageAndHotwordsConfig() {
        val dir = makeModelDir(
            "nemotron",
            "kind" to "nemotron\n",
            "tokens.txt" to "a 0\n",
            "encoder.int8.onnx" to "",
            "decoder.int8.onnx" to "",
            "joiner.int8.onnx" to "",
        )
        val spec = ModelCatalog.resolveSpec(dir, threads = 3) as ResolvedModelSpec.OnlineTransducer
        assertEquals(ModelFamily.NEMOTRON, spec.family)
        assertEquals("auto", spec.language)
        assertEquals(3, spec.threads)

        val greedy = SherpaConfigBuilder.buildOnlineRecognizerConfig(spec)
        assertEquals("greedy_search", greedy.decodingMethod)
        assertEquals(false, greedy.enableEndpoint)
        assertEquals(3, greedy.modelConfig.numThreads)
        assertTrue(greedy.modelConfig.transducer.encoder.endsWith("encoder.int8.onnx"))

        val beam = SherpaConfigBuilder.buildOnlineRecognizerConfig(spec, piecesPath = "/tmp/bpe.vocab")
        assertEquals("modified_beam_search", beam.decodingMethod)
        assertEquals("bpe", beam.modelConfig.modelingUnit)
        assertEquals("/tmp/bpe.vocab", beam.modelConfig.bpeVocab)

        File(dir, "language").writeText("hi\n")
        val hiSpec = ModelCatalog.resolveSpec(dir, threads = 3) as ResolvedModelSpec.OnlineTransducer
        assertEquals("hi", hiSpec.language)
    }

    @Test
    fun resolvesIndicNemoCtcAndCanaryWithLanguage() {
        val ctc = makeModelDir(
            "nemo-ctc",
            "kind" to "nemo_ctc\n",
            "tokens.txt" to "a 0\n",
            "model.int8-matmul.onnx" to "",
        )
        val ctcSpec = ModelCatalog.resolveSpec(ctc, 4) as ResolvedModelSpec.NemoCtc
        assertTrue(ctcSpec.model.endsWith("model.int8-matmul.onnx"))

        val canary = makeModelDir(
            "canary",
            "kind" to "canary\n",
            "tokens.txt" to "a 0\n",
            "encoder.int8.onnx" to "",
            "decoder.int8.onnx" to "",
            "language" to "hi\n",
        )
        val canarySpec = ModelCatalog.resolveSpec(canary, 4) as ResolvedModelSpec.Canary
        assertEquals("hi", canarySpec.lang)
    }

    @Test
    fun resolvesCohereWhisperMoonshineV1V2SenseVoiceAndQwen3Asr() {
        val cohere = makeModelDir(
            "cohere",
            "kind" to "cohere_transcribe\n",
            "tokens.txt" to "a 0\n",
            "cohere-encoder.int8.onnx" to "",
            "cohere-decoder.int8.onnx" to "",
        )
        val cohereSpec = ModelCatalog.resolveSpec(cohere, 4) as ResolvedModelSpec.CohereTranscribe
        assertEquals("en", cohereSpec.language)
        assertTrue(cohereSpec.encoder.endsWith("cohere-encoder.int8.onnx"))
        assertTrue(cohereSpec.decoder.endsWith("cohere-decoder.int8.onnx"))
        assertEquals(
            "en",
            SherpaConfigBuilder.buildRecognizerConfig(cohereSpec).modelConfig.cohereTranscribe.language,
        )
        File(cohere, "language").writeText("auto\n")
        val cohereAuto = ModelCatalog.resolveSpec(cohere, 4) as ResolvedModelSpec.CohereTranscribe
        assertEquals("auto", cohereAuto.language)

        val whisper = makeModelDir(
            "whisper",
            "kind" to "whisper\n",
            "tokens.txt" to "a 0\n",
            "encoder.int8.onnx" to "",
            "decoder.int8.onnx" to "",
            "language" to "en\n",
        )
        val whisperSpec = ModelCatalog.resolveSpec(whisper, 4) as ResolvedModelSpec.Whisper
        assertEquals("en", whisperSpec.language)

        val whisperPrefixed = makeModelDir(
            "whisper-turbo",
            "kind" to "whisper\n",
            "turbo-tokens.txt" to "a 0\n",
            "turbo-encoder.onnx" to "",
            "turbo-encoder.int8.onnx" to "",
            "turbo-decoder.int8.onnx" to "",
        )
        val turboSpec = ModelCatalog.resolveSpec(whisperPrefixed, 4) as ResolvedModelSpec.Whisper
        assertTrue(turboSpec.tokensPath.endsWith("turbo-tokens.txt"))
        assertTrue(turboSpec.encoder.endsWith("turbo-encoder.int8.onnx"))
        assertTrue(turboSpec.decoder.endsWith("turbo-decoder.int8.onnx"))

        val moonV2 = makeModelDir(
            "moon-v2",
            "kind" to "moonshine\n",
            "tokens.txt" to "a 0\n",
            "encoder.int8.onnx" to "",
            "merged_decoder.int8.onnx" to "",
        )
        val v2Spec = ModelCatalog.resolveSpec(moonV2, 4) as ResolvedModelSpec.Moonshine
        assertNotNull(v2Spec.mergedDecoder)
        assertNull(v2Spec.preprocessor)

        val moonOrt = makeModelDir(
            "moon-v2-ort",
            "kind" to "moonshine\n",
            "tokens.txt" to "a 0\n",
            "encoder_model.ort" to "",
            "decoder_model_merged.ort" to "",
        )
        val ortSpec = ModelCatalog.resolveSpec(moonOrt, 4) as ResolvedModelSpec.Moonshine
        assertTrue(ortSpec.encoder.endsWith("encoder_model.ort"))
        assertTrue(ortSpec.mergedDecoder!!.endsWith("decoder_model_merged.ort"))
        assertNull(ortSpec.preprocessor)

        val moonV1 = makeModelDir(
            "moon-v1",
            "kind" to "moonshine\n",
            "tokens.txt" to "a 0\n",
            "preprocess.onnx" to "",
            "encoder.int8.onnx" to "",
            "uncached_decode.int8.onnx" to "",
            "cached_decode.int8.onnx" to "",
        )
        val v1Spec = ModelCatalog.resolveSpec(moonV1, 4) as ResolvedModelSpec.Moonshine
        assertNull(v1Spec.mergedDecoder)
        assertNotNull(v1Spec.preprocessor)

        val sv = makeModelDir(
            "sv",
            "kind" to "sense_voice\n",
            "tokens.txt" to "a 0\n",
            "model.int8.onnx" to "",
        )
        val svSpec = ModelCatalog.resolveSpec(sv, 4) as ResolvedModelSpec.SenseVoice
        assertEquals("auto", svSpec.language)

        val qwen = makeModelDir(
            "qwen3",
            "kind" to "qwen3_asr\n",
            "conv_frontend.onnx" to "",
            "encoder.int8.onnx" to "",
            "decoder.int8.onnx" to "",
        )
        File(qwen, "tokenizer").mkdirs()
        val qwenSpec = ModelCatalog.resolveSpec(qwen, 4) as ResolvedModelSpec.Qwen3Asr
        assertNull(qwenSpec.tokensPath)
    }

    @Test(expected = ModelResolveException.UnknownFamily::class)
    fun rejectsUnknownFamily() {
        val dir = makeModelDir("unknown", "kind" to "mystery\n")
        ModelCatalog.resolveSpec(dir, 4)
    }

    @Test
    fun customModelsDiscoverUserPlacedFamiliesOnly() {
        val root = temp.newFolder("models")
        listOf(
            "parakeet-110m" to "parakeet",
            "silero-vad" to "vad",
            ".fetch.tmp" to "whisper",
            "old.removing" to "whisper",
            "indic-hi" to "nemo_ctc",
            "cohere-nano" to "cohere_transcribe",
        ).forEach { (name, kind) ->
            val d = File(root, name).also { it.mkdirs() }
            File(d, "kind").writeText("$kind\n")
        }
        File(root, "incomplete").mkdirs()

        assertEquals(
            listOf(
                CustomModel("cohere-nano", "cohere_transcribe"),
                CustomModel("indic-hi", "nemo_ctc"),
            ),
            ModelCatalog.customModelsIn(root),
        )
    }

    @Test
    fun modelNameValidationRejectsTraversalAndHiddenNames() {
        assertTrue(ModelCatalog.isValidModelName("parakeet-110m"))
        assertTrue(ModelCatalog.isValidModelName("my_custom.v2"))
        for (bad in listOf("", ".", "..", ".hidden", "../escape", "a/b", "a\\b", "old.removing", "bad\nname")) {
            assertTrue("Expected invalid: $bad", !ModelCatalog.isValidModelName(bad))
        }
        val badSettings = io.github.bebhuvan.yawp.data.Settings(model = "..")
        assertNotNull(badSettings.validate())
    }
}
