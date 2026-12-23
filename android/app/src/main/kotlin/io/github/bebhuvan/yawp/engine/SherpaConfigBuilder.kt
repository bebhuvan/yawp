package io.github.bebhuvan.yawp.engine

import com.k2fsa.sherpa.onnx.OfflineCanaryModelConfig
import com.k2fsa.sherpa.onnx.OfflineCohereTranscribeModelConfig
import com.k2fsa.sherpa.onnx.OfflineModelConfig
import com.k2fsa.sherpa.onnx.OfflineMoonshineModelConfig
import com.k2fsa.sherpa.onnx.OfflineNemoEncDecCtcModelConfig
import com.k2fsa.sherpa.onnx.OfflineQwen3AsrModelConfig
import com.k2fsa.sherpa.onnx.OfflineRecognizerConfig
import com.k2fsa.sherpa.onnx.OfflineSenseVoiceModelConfig
import com.k2fsa.sherpa.onnx.OfflineTransducerModelConfig
import com.k2fsa.sherpa.onnx.OfflineWhisperModelConfig
import com.k2fsa.sherpa.onnx.SileroVadModelConfig
import com.k2fsa.sherpa.onnx.VadModelConfig
import io.github.bebhuvan.yawp.core.Hotwords
import io.github.bebhuvan.yawp.core.LivePhrasePlanner
import io.github.bebhuvan.yawp.core.ResolvedModelSpec
import io.github.bebhuvan.yawp.core.WavCodec

/**
 * Maps pure [ResolvedModelSpec] and [LivePhrasePlanner.PhraseRules] into `sherpa-onnx` configs.
 */
object SherpaConfigBuilder {
    const val PIECES_FILENAME = "bpe.vocab"

    /** [piecesPath] is set when there is a vocabulary to listen for (see [Hotwords]). */
    fun buildRecognizerConfig(spec: ResolvedModelSpec, piecesPath: String? = null): OfflineRecognizerConfig {
        val modelConfig = OfflineModelConfig(
            numThreads = spec.threads,
            provider = "cpu",
            tokens = spec.tokensPath.orEmpty(),
        )
        when (spec) {
            is ResolvedModelSpec.Transducer -> {
                modelConfig.modelType = "nemo_transducer"
                modelConfig.transducer = OfflineTransducerModelConfig(
                    encoder = spec.encoder,
                    decoder = spec.decoder,
                    joiner = spec.joiner,
                )
            }

            is ResolvedModelSpec.NemoCtc -> {
                modelConfig.nemo = OfflineNemoEncDecCtcModelConfig(
                    model = spec.model,
                )
            }

            is ResolvedModelSpec.Canary -> {
                modelConfig.canary = OfflineCanaryModelConfig(
                    encoder = spec.encoder,
                    decoder = spec.decoder,
                    srcLang = spec.lang,
                    tgtLang = spec.lang,
                    usePnc = true,
                )
            }

            is ResolvedModelSpec.CohereTranscribe -> {
                modelConfig.cohereTranscribe = OfflineCohereTranscribeModelConfig(
                    encoder = spec.encoder,
                    decoder = spec.decoder,
                    language = spec.language.orEmpty(),
                    usePunct = true,
                    useItn = true,
                )
            }

            is ResolvedModelSpec.Whisper -> {
                modelConfig.whisper = OfflineWhisperModelConfig(
                    encoder = spec.encoder,
                    decoder = spec.decoder,
                    language = spec.language.orEmpty(),
                    task = "transcribe",
                )
            }

            is ResolvedModelSpec.Moonshine -> {
                modelConfig.moonshine = OfflineMoonshineModelConfig(
                    preprocessor = spec.preprocessor.orEmpty(),
                    encoder = spec.encoder,
                    uncachedDecoder = spec.uncachedDecoder.orEmpty(),
                    cachedDecoder = spec.cachedDecoder.orEmpty(),
                    mergedDecoder = spec.mergedDecoder.orEmpty(),
                )
            }

            is ResolvedModelSpec.SenseVoice -> {
                modelConfig.senseVoice = OfflineSenseVoiceModelConfig(
                    model = spec.model,
                    language = spec.language,
                    useInverseTextNormalization = true,
                )
            }

            is ResolvedModelSpec.Qwen3Asr -> {
                modelConfig.qwen3Asr = OfflineQwen3AsrModelConfig(
                    convFrontend = spec.convFrontend,
                    encoder = spec.encoder,
                    decoder = spec.decoder,
                    tokenizer = spec.tokenizerDir,
                )
            }
        }
        if (piecesPath == null) return OfflineRecognizerConfig(modelConfig = modelConfig)
        modelConfig.modelingUnit = "bpe"
        modelConfig.bpeVocab = piecesPath
        return OfflineRecognizerConfig(
            modelConfig = modelConfig,
            decodingMethod = "modified_beam_search",
            maxActivePaths = Hotwords.BEAM,
            hotwordsScore = Hotwords.SCORE,
        )
    }

    fun buildVadConfig(
        sileroModelPath: String,
        rules: LivePhrasePlanner.PhraseRules,
    ): VadModelConfig = VadModelConfig(
        sileroVadModelConfig = SileroVadModelConfig(
            model = sileroModelPath,
            threshold = rules.threshold,
            minSilenceDuration = rules.minPauseSeconds,
            minSpeechDuration = rules.minSpeechDuration,
            windowSize = rules.windowSize,
            maxSpeechDuration = rules.maxPhraseSeconds,
        ),
        sampleRate = WavCodec.SAMPLE_RATE,
        numThreads = 1,
        provider = "cpu",
    )
}
