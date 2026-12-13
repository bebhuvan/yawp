use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use sherpa_onnx::{
    OfflineCohereTranscribeModelConfig, OfflineMoonshineModelConfig, OfflineRecognizer,
    OfflineRecognizerConfig, OfflineTransducerModelConfig,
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
            Self::UnknownFamily(family) => write!(f, "unknown model family '{family}'"),
            Self::MissingFile(path) => write!(f, "model file missing: {}", path.display()),
            Self::Rejected(dir) => write!(f, "the engine could not load {}", dir.display()),
            Self::NoResult => f.write_str("the engine returned no result"),
        }
    }
}

impl std::error::Error for EngineError {}

impl Engine {
    /// Loads the model in `dir`, as laid out by `scripts/fetch`.
    ///
    /// # Errors
    /// When the model is not fully installed or the engine rejects its files.
    pub fn load(dir: &Path, threads: u16) -> Result<Self, EngineError> {
        let family =
            fs::read_to_string(dir.join("kind")).map_err(|source| EngineError::NotInstalled {
                dir: dir.to_owned(),
                source,
            })?;
        let file = |name: &str| -> Result<Option<String>, EngineError> {
            let path = dir.join(name);
            if path.is_file() {
                Ok(Some(path.to_string_lossy().into_owned()))
            } else {
                Err(EngineError::MissingFile(path))
            }
        };

        let mut config = OfflineRecognizerConfig::default();
        let model = &mut config.model_config;
        model.num_threads = i32::from(threads);
        model.tokens = file("tokens.txt")?;
        match family.trim() {
            "parakeet" => {
                model.model_type = Some("nemo_transducer".into());
                model.transducer = OfflineTransducerModelConfig {
                    encoder: file("encoder.int8.onnx")?,
                    decoder: file("decoder.int8.onnx")?,
                    joiner: file("joiner.int8.onnx")?,
                };
            }
            "moonshine" => {
                model.moonshine = OfflineMoonshineModelConfig {
                    encoder: file("encoder_model.ort")?,
                    merged_decoder: file("decoder_model_merged.ort")?,
                    ..OfflineMoonshineModelConfig::default()
                };
            }
            "cohere" => {
                model.cohere_transcribe = OfflineCohereTranscribeModelConfig {
                    encoder: file("cohere-encoder.int8.onnx")?,
                    decoder: file("cohere-decoder.int8.onnx")?,
                    // Cohere's model card: detection is unreliable on short clips, so name it.
                    language: Some("en".into()),
                    use_punct: true,
                    use_itn: true,
                };
            }
            other => return Err(EngineError::UnknownFamily(other.to_owned())),
        }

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
