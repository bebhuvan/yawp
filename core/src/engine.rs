use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use sherpa_onnx::{
    OfflineCanaryModelConfig, OfflineCohereTranscribeModelConfig, OfflineMoonshineModelConfig,
    OfflineNemoEncDecCtcModelConfig, OfflineQwen3ASRModelConfig, OfflineRecognizer,
    OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, OfflineTransducerModelConfig,
    OfflineWhisperModelConfig,
};

/// The audio rate every supported model expects. Capture asks the sound server
/// for exactly this, so yawp itself never resamples.
pub const SAMPLE_RATE: u32 = 16_000;

/// A loaded speech model, kept in memory so each dictation pays only for decoding.
pub struct Engine {
    recognizer: OfflineRecognizer,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Engine")
    }
}

#[derive(Debug)]
pub enum EngineError {
    /// The model directory has no readable `kind` file: it was never fetched, or not fully.
    NotInstalled {
        dir: PathBuf,
        source: io::Error,
    },
    /// The model is of a family yawp does not load.
    UnknownFamily(String),
    MissingFile(PathBuf),
    /// The engine refused the model files; its own reason went to stderr.
    Rejected(PathBuf),
    /// The engine produced no readable result for an utterance.
    NoResult,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled { dir, source } => write!(
                f,
                "no model installed at {} ({source}); run scripts/fetch",
                dir.display()
            ),
            Self::UnknownFamily(kind) => write!(f, "not a speech model yawp can load: '{kind}'"),
            Self::MissingFile(path) => write!(f, "model file missing: {}", path.display()),
            Self::Rejected(dir) => write!(f, "the engine could not load {}", dir.display()),
            Self::NoResult => f.write_str("the engine returned no result"),
        }
    }
}

impl std::error::Error for EngineError {}

impl Engine {
    /// Loads the model in `dir`, as laid out by `scripts/fetch` or placed by
    /// the user with a `kind` file.
    ///
    /// # Errors
    /// When the model is not fully installed or the engine rejects its files.
    pub fn load(dir: &Path, threads: u16) -> Result<Self, EngineError> {
        let config = build_config(dir, threads)?;
        let recognizer =
            OfflineRecognizer::create(&config).ok_or_else(|| EngineError::Rejected(dir.into()))?;
        Ok(Self { recognizer })
    }

    /// Transcribes 16 kHz mono samples in `[-1, 1]`.
    ///
    /// # Errors
    /// When the engine produces no readable result.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, EngineError> {
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE.cast_signed(), samples);
        self.recognizer.decode(&stream);
        stream
            .get_result()
            .map(|result| result.text)
            .ok_or(EngineError::NoResult)
    }
}

/// Builds a `sherpa-onnx` recognizer config from a model directory's `kind`
/// file and weights. Accepts both quantized (`*.int8.onnx`) and full-precision
/// (`*.onnx`) weights so users can bring their own models without recompiling.
fn build_config(dir: &Path, threads: u16) -> Result<OfflineRecognizerConfig, EngineError> {
    let kind =
        fs::read_to_string(dir.join("kind")).map_err(|source| EngineError::NotInstalled {
            dir: dir.to_owned(),
            source,
        })?;
    let kind = kind.trim();

    let mut config = OfflineRecognizerConfig::default();
    let model = &mut config.model_config;
    model.num_threads = i32::from(threads);
    if kind != "qwen3_asr" {
        model.tokens = Some(first_file(dir, &["tokens.txt"])?);
    }

    match kind {
        "parakeet" | "nemo_transducer" => {
            model.model_type = Some("nemo_transducer".into());
            model.transducer = OfflineTransducerModelConfig {
                encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
                decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
                joiner: Some(first_file(dir, &["joiner.int8.onnx", "joiner.onnx"])?),
            };
        }
        "nemo_ctc" => {
            model.nemo_ctc = OfflineNemoEncDecCtcModelConfig {
                model: Some(first_file(
                    dir,
                    &["model.int8.onnx", "model.int8-matmul.onnx", "model.onnx"],
                )?),
            };
        }
        "canary" | "nemo_canary" => {
            let lang = optional_text(dir, "language").unwrap_or_else(|| "en".into());
            model.canary = OfflineCanaryModelConfig {
                encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
                decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
                src_lang: Some(lang.clone()),
                tgt_lang: Some(lang),
                use_pnc: true,
            };
        }
        "cohere" | "cohere_transcribe" => {
            model.cohere_transcribe = OfflineCohereTranscribeModelConfig {
                encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
                decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
                language: optional_text(dir, "language"),
                use_punct: true,
                use_itn: true,
            };
        }
        "whisper" => {
            model.whisper = OfflineWhisperModelConfig {
                encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
                decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
                language: optional_text(dir, "language"),
                task: Some("transcribe".into()),
                ..OfflineWhisperModelConfig::default()
            };
        }
        "moonshine" => {
            model.moonshine = moonshine_config(dir)?;
        }
        "sense_voice" => {
            model.sense_voice = OfflineSenseVoiceModelConfig {
                model: Some(first_file(dir, &["model.int8.onnx", "model.onnx"])?),
                language: Some(optional_text(dir, "language").unwrap_or_else(|| "auto".into())),
                use_itn: true,
            };
        }
        "qwen3_asr" => {
            let tokenizer = dir.join("tokenizer");
            if !tokenizer.is_dir() {
                return Err(EngineError::MissingFile(tokenizer));
            }
            model.qwen3_asr = OfflineQwen3ASRModelConfig {
                conv_frontend: Some(first_file(
                    dir,
                    &["conv_frontend.onnx", "conv_frontend.int8.onnx"],
                )?),
                encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
                decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
                tokenizer: Some(tokenizer.to_string_lossy().into_owned()),
                ..OfflineQwen3ASRModelConfig::default()
            };
        }
        other => return Err(EngineError::UnknownFamily(other.to_owned())),
    }

    Ok(config)
}

fn moonshine_config(dir: &Path) -> Result<OfflineMoonshineModelConfig, EngineError> {
    let encoder = Some(first_file(
        dir,
        &["encoder.int8.onnx", "encoder.onnx", "encoder_model.ort"],
    )?);
    if let Ok(merged) = first_file(
        dir,
        &[
            "merged_decoder.int8.onnx",
            "merged_decoder.onnx",
            "decoder_model_merged.ort",
        ],
    ) {
        Ok(OfflineMoonshineModelConfig {
            encoder,
            merged_decoder: Some(merged),
            ..OfflineMoonshineModelConfig::default()
        })
    } else {
        Ok(OfflineMoonshineModelConfig {
            preprocessor: Some(first_file(dir, &["preprocess.onnx", "preprocessor.onnx"])?),
            encoder,
            uncached_decoder: Some(first_file(
                dir,
                &["uncached_decode.int8.onnx", "uncached_decode.onnx"],
            )?),
            cached_decoder: Some(first_file(
                dir,
                &["cached_decode.int8.onnx", "cached_decode.onnx"],
            )?),
            merged_decoder: None,
        })
    }
}

/// Returns the first existing file in `dir` from `candidates`, or reports the
/// first candidate as missing.
fn first_file(dir: &Path, candidates: &[&str]) -> Result<String, EngineError> {
    for name in candidates {
        let path = dir.join(name);
        if path.is_file() {
            return Ok(path.to_string_lossy().into_owned());
        }
    }
    let first = candidates.first().copied().unwrap_or("");
    Err(EngineError::MissingFile(dir.join(first)))
}

fn optional_text(dir: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(name)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> io::Result<PathBuf> {
        let dir = std::env::temp_dir().join(format!("yawp-engine-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn touch(dir: &Path, name: &str, content: &str) -> io::Result<()> {
        fs::write(dir.join(name), content)
    }

    #[test]
    fn loads_parakeet_and_falls_back_to_non_int8_weights() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = temp_dir("parakeet")?;
        touch(&dir, "kind", "parakeet\n")?;
        touch(&dir, "tokens.txt", "a 0\n")?;
        touch(&dir, "encoder.onnx", "")?;
        touch(&dir, "decoder.int8.onnx", "")?;
        touch(&dir, "joiner.onnx", "")?;

        let cfg = build_config(&dir, 4)?;
        assert_eq!(cfg.model_config.num_threads, 4);
        assert_eq!(
            cfg.model_config.model_type.as_deref(),
            Some("nemo_transducer")
        );
        assert!(
            cfg.model_config
                .transducer
                .encoder
                .as_deref()
                .is_some_and(|p| p.ends_with("encoder.onnx"))
        );
        assert!(
            cfg.model_config
                .transducer
                .decoder
                .as_deref()
                .is_some_and(|p| p.ends_with("decoder.int8.onnx"))
        );
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn loads_nemo_ctc_and_canary_with_optional_language() -> Result<(), Box<dyn std::error::Error>>
    {
        let ctc = temp_dir("nemo-ctc")?;
        touch(&ctc, "kind", "nemo_ctc\n")?;
        touch(&ctc, "tokens.txt", "a 0\n")?;
        touch(&ctc, "model.int8-matmul.onnx", "")?;
        let cfg = build_config(&ctc, 4)?;
        assert!(
            cfg.model_config
                .nemo_ctc
                .model
                .as_deref()
                .is_some_and(|p| p.ends_with("model.int8-matmul.onnx"))
        );
        fs::remove_dir_all(&ctc)?;

        let canary = temp_dir("canary")?;
        touch(&canary, "kind", "canary\n")?;
        touch(&canary, "tokens.txt", "a 0\n")?;
        touch(&canary, "encoder.int8.onnx", "")?;
        touch(&canary, "decoder.int8.onnx", "")?;
        touch(&canary, "language", "hi\n")?;
        let cfg = build_config(&canary, 4)?;
        assert_eq!(cfg.model_config.canary.src_lang.as_deref(), Some("hi"));
        assert_eq!(cfg.model_config.canary.tgt_lang.as_deref(), Some("hi"));
        assert!(cfg.model_config.canary.use_pnc);
        fs::remove_dir_all(&canary)?;
        Ok(())
    }

    #[test]
    fn loads_cohere_whisper_moonshine_v2_and_sense_voice() -> Result<(), Box<dyn std::error::Error>>
    {
        let cohere = temp_dir("cohere")?;
        touch(&cohere, "kind", "cohere_transcribe\n")?;
        touch(&cohere, "tokens.txt", "a 0\n")?;
        touch(&cohere, "encoder.int8.onnx", "")?;
        touch(&cohere, "decoder.int8.onnx", "")?;
        let cfg = build_config(&cohere, 4)?;
        assert!(cfg.model_config.cohere_transcribe.use_punct);
        assert!(cfg.model_config.cohere_transcribe.use_itn);
        fs::remove_dir_all(&cohere)?;

        let moon = temp_dir("moonshine-v2")?;
        touch(&moon, "kind", "moonshine\n")?;
        touch(&moon, "tokens.txt", "a 0\n")?;
        touch(&moon, "encoder.int8.onnx", "")?;
        touch(&moon, "merged_decoder.int8.onnx", "")?;
        let cfg = build_config(&moon, 4)?;
        assert!(cfg.model_config.moonshine.merged_decoder.is_some());
        assert!(cfg.model_config.moonshine.preprocessor.is_none());
        fs::remove_dir_all(&moon)?;

        let moon_ort = temp_dir("moonshine-v2-ort")?;
        touch(&moon_ort, "kind", "moonshine\n")?;
        touch(&moon_ort, "tokens.txt", "a 0\n")?;
        touch(&moon_ort, "encoder_model.ort", "")?;
        touch(&moon_ort, "decoder_model_merged.ort", "")?;
        let cfg = build_config(&moon_ort, 4)?;
        assert!(
            cfg.model_config
                .moonshine
                .encoder
                .as_deref()
                .is_some_and(|p| p.ends_with("encoder_model.ort"))
        );
        assert!(
            cfg.model_config
                .moonshine
                .merged_decoder
                .as_deref()
                .is_some_and(|p| p.ends_with("decoder_model_merged.ort"))
        );
        fs::remove_dir_all(&moon_ort)?;

        let sv = temp_dir("sense-voice")?;
        touch(&sv, "kind", "sense_voice\n")?;
        touch(&sv, "tokens.txt", "a 0\n")?;
        touch(&sv, "model.int8.onnx", "")?;
        let cfg = build_config(&sv, 4)?;
        assert_eq!(
            cfg.model_config.sense_voice.language.as_deref(),
            Some("auto")
        );
        fs::remove_dir_all(&sv)?;

        let qwen = temp_dir("qwen3-asr")?;
        touch(&qwen, "kind", "qwen3_asr\n")?;
        fs::create_dir_all(qwen.join("tokenizer"))?;
        touch(&qwen, "conv_frontend.onnx", "")?;
        touch(&qwen, "encoder.int8.onnx", "")?;
        touch(&qwen, "decoder.int8.onnx", "")?;
        let cfg = build_config(&qwen, 4)?;
        assert!(cfg.model_config.tokens.is_none());
        assert!(cfg.model_config.qwen3_asr.tokenizer.is_some());
        fs::remove_dir_all(&qwen)?;
        Ok(())
    }

    #[test]
    fn rejects_unknown_family() -> io::Result<()> {
        let dir = temp_dir("unknown")?;
        touch(&dir, "kind", "mystery\n")?;
        touch(&dir, "tokens.txt", "a 0\n")?;
        assert!(matches!(
            build_config(&dir, 4),
            Err(EngineError::UnknownFamily(ref f)) if f == "mystery"
        ));
        fs::remove_dir_all(&dir)
    }
}
