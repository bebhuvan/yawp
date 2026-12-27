use std::{
    collections::HashSet,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use sherpa_onnx::{
    OfflineCanaryModelConfig, OfflineCohereTranscribeModelConfig, OfflineMoonshineModelConfig,
    OfflineNemoEncDecCtcModelConfig, OfflineQwen3ASRModelConfig, OfflineRecognizer,
    OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, OfflineTransducerModelConfig,
    OfflineWhisperModelConfig, OnlineRecognizer, OnlineRecognizerConfig, OnlineStream,
    OnlineTransducerModelConfig,
};

/// The audio rate every supported model expects. Capture asks the sound server
/// for exactly this, so yawp itself never resamples.
pub const SAMPLE_RATE: u32 = 16_000;

/// Trailing silence fed to a streaming recognizer when the user stops speaking,
/// so the last 560 ms chunk flushes completely.
const STREAMING_TAIL_SAMPLES: usize = SAMPLE_RATE as usize * 6 / 10;

enum Recognizer {
    Offline(OfflineRecognizer),
    Online {
        recognizer: OnlineRecognizer,
        language: Option<String>,
    },
}

/// A loaded speech model, kept in memory so each dictation pays only for decoding.
pub struct Engine {
    recognizer: Recognizer,
    /// The personal vocabulary in the engine's `A/B/C` form; `None` when empty
    /// or when the model family cannot be told what to listen for.
    hotwords: Option<String>,
    /// What the model can spell; `None` when it takes no vocabulary.
    tokens: Option<String>,
}

/// How strongly a vocabulary term is favoured. Measured in DECISIONS.md D44.
const HOTWORDS_SCORE: f32 = 1.5;
/// Alternatives kept open while decoding with a vocabulary (the engine's default).
const BEAM: i32 = 4;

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
    /// The word pieces the personal vocabulary needs could not be written.
    Vocabulary {
        path: PathBuf,
        source: io::Error,
    },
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
                "no model installed at {} ({source}); download it in Preferences › Models or with yawp fetch",
                dir.display()
            ),
            Self::UnknownFamily(kind) => write!(f, "not a speech model yawp can load: '{kind}'"),
            Self::MissingFile(path) => write!(f, "model file missing: {}", path.display()),
            Self::Vocabulary { path, source } => write!(
                f,
                "could not prepare your vocabulary at {} ({source})",
                path.display()
            ),
            Self::Rejected(dir) => write!(f, "the engine could not load {}", dir.display()),
            Self::NoResult => f.write_str("the engine returned no result"),
        }
    }
}

impl std::error::Error for EngineError {}

impl Engine {
    /// Loads the model in `dir`, as laid out by `scripts/fetch` or placed by
    /// the user with a `kind` file. `vocabulary` holds names and terms to listen
    /// for; only transducers (the Parakeet models) can use it, others ignore it.
    ///
    /// # Errors
    /// When the model is not fully installed or the engine rejects its files.
    pub fn load(dir: &Path, threads: u16, vocabulary: &[String]) -> Result<Self, EngineError> {
        match build_loaded_config(dir, threads)? {
            LoadedConfig::Offline(mut config) => {
                let tokens = read_tokens(&config, dir)?;
                let hotwords = match &tokens {
                    Some(tokens) => listen_for(&mut config, dir, vocabulary, tokens)?,
                    None => None,
                };
                let recognizer = OfflineRecognizer::create(&config)
                    .ok_or_else(|| EngineError::Rejected(dir.into()))?;
                Ok(Self {
                    recognizer: Recognizer::Offline(recognizer),
                    hotwords,
                    tokens,
                })
            }
            LoadedConfig::Online {
                mut config,
                language,
            } => {
                let tokens = read_online_tokens(dir)?;
                let hotwords = listen_for_online(&mut config, dir, vocabulary, &tokens)?;
                let recognizer = OnlineRecognizer::create(&config)
                    .ok_or_else(|| EngineError::Rejected(dir.into()))?;
                Ok(Self {
                    recognizer: Recognizer::Online {
                        recognizer,
                        language,
                    },
                    hotwords,
                    tokens: Some(tokens),
                })
            }
        }
    }

    /// Whether this model decodes audio continuously as it arrives instead of in
    /// phrase chunks cut by the voice detector.
    #[must_use]
    pub const fn is_streaming(&self) -> bool {
        matches!(self.recognizer, Recognizer::Online { .. })
    }

    /// Updates the personal vocabulary in place when the recognizer's decoding
    /// mode does not need to change (for example, editing an already non-empty
    /// vocabulary on a transducer, or any change on a model family that ignores
    /// hotwords). Returns `false` when the recognizer must be reloaded to switch
    /// between greedy decoding and `modified_beam_search`.
    pub fn update_vocabulary(&mut self, vocabulary: &[String]) -> bool {
        update_hotwords(&mut self.hotwords, vocabulary, self.tokens.as_deref())
    }

    /// Updates the stream language of a streaming recognizer in place so the
    /// next dictation uses it without reloading weights. Ignored for offline
    /// recognizers.
    pub fn set_language(&mut self, language: Option<String>) {
        if language.as_deref().is_some_and(|l| l.contains('\0')) {
            return;
        }
        if let Recognizer::Online {
            language: current, ..
        } = &mut self.recognizer
        {
            *current = language;
        }
    }

    /// Opens a continuous stream for a streaming model, or `None` for an offline one.
    pub(crate) fn start_stream(&self) -> Option<OnlineStream> {
        let Recognizer::Online {
            recognizer,
            language,
        } = &self.recognizer
        else {
            return None;
        };
        let stream = match &self.hotwords {
            Some(hotwords) => recognizer.create_stream_with_hotwords(hotwords),
            None => recognizer.create_stream(),
        };
        if let Some(lang) = language {
            stream.set_option("language", lang);
        }
        Some(stream)
    }

    /// Feeds audio into an open streaming session and returns the updated text
    /// when at least one chunk was decoded (`Ok(None)` when waiting for more audio).
    pub(crate) fn feed_stream(
        &self,
        stream: &OnlineStream,
        samples: &[f32],
    ) -> Result<Option<String>, EngineError> {
        let Recognizer::Online { recognizer, .. } = &self.recognizer else {
            return Err(EngineError::NoResult);
        };
        if samples.is_empty() {
            return Ok(None);
        }
        stream.accept_waveform(SAMPLE_RATE.cast_signed(), samples);
        let mut decoded_any = false;
        while recognizer.is_ready(stream) {
            recognizer.decode(stream);
            decoded_any = true;
        }
        if !decoded_any {
            return Ok(None);
        }
        recognizer
            .get_result(stream)
            .map(|result| Some(result.text))
            .ok_or(EngineError::NoResult)
    }

    /// Flushes a streaming session with trailing silence and returns the final text.
    pub(crate) fn finish_stream(&self, stream: &OnlineStream) -> Result<String, EngineError> {
        let Recognizer::Online { recognizer, .. } = &self.recognizer else {
            return Err(EngineError::NoResult);
        };
        let tail = vec![0.0f32; STREAMING_TAIL_SAMPLES];
        stream.accept_waveform(SAMPLE_RATE.cast_signed(), &tail);
        stream.input_finished();
        while recognizer.is_ready(stream) {
            recognizer.decode(stream);
        }
        recognizer
            .get_result(stream)
            .map(|result| result.text)
            .ok_or(EngineError::NoResult)
    }

    /// Transcribes 16 kHz mono samples in `[-1, 1]`.
    ///
    /// # Errors
    /// When the engine produces no readable result.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, EngineError> {
        match &self.recognizer {
            Recognizer::Offline(recognizer) => {
                let stream = match &self.hotwords {
                    Some(hotwords) => recognizer.create_stream_with_hotwords(hotwords),
                    None => recognizer.create_stream(),
                };
                stream.accept_waveform(SAMPLE_RATE.cast_signed(), samples);
                recognizer.decode(&stream);
                stream
                    .get_result()
                    .map(|result| result.text)
                    .ok_or(EngineError::NoResult)
            }
            Recognizer::Online { .. } => {
                let stream = self.start_stream().ok_or(EngineError::NoResult)?;
                let _ = self.feed_stream(&stream, samples)?;
                self.finish_stream(&stream)
            }
        }
    }
}

/// What a transducer can spell. Other families take no vocabulary: `None`.
fn read_tokens(
    config: &OfflineRecognizerConfig,
    dir: &Path,
) -> Result<Option<String>, EngineError> {
    if config.model_config.transducer.encoder.is_none() {
        return Ok(None);
    }
    let path = dir.join("tokens.txt");
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|_| EngineError::MissingFile(path))
}

fn read_online_tokens(dir: &Path) -> Result<String, EngineError> {
    let path = dir.join("tokens.txt");
    fs::read_to_string(&path).map_err(|_| EngineError::MissingFile(path))
}

fn listen_for_online(
    config: &mut OnlineRecognizerConfig,
    dir: &Path,
    vocabulary: &[String],
    tokens: &str,
) -> Result<Option<String>, EngineError> {
    let Some(hotwords) = hotwords(vocabulary, tokens) else {
        return Ok(None);
    };
    let pieces = dir.join("bpe.vocab");
    write_pieces(&pieces, tokens).map_err(|source| EngineError::Vocabulary {
        path: pieces.clone(),
        source,
    })?;
    config.decoding_method = Some("modified_beam_search".into());
    config.max_active_paths = BEAM;
    config.hotwords_score = HOTWORDS_SCORE;
    config.model_config.modeling_unit = Some("bpe".into());
    config.model_config.bpe_vocab = Some(pieces.to_string_lossy().into_owned());
    Ok(Some(hotwords))
}

/// Sets `config` up to favour `vocabulary` and returns the terms in the engine's
/// form, or `None` (leaving the faster greedy decoding) when there is nothing to do.
fn listen_for(
    config: &mut OfflineRecognizerConfig,
    dir: &Path,
    vocabulary: &[String],
    tokens: &str,
) -> Result<Option<String>, EngineError> {
    let Some(hotwords) = hotwords(vocabulary, tokens) else {
        return Ok(None);
    };
    let pieces = dir.join("bpe.vocab");
    write_pieces(&pieces, tokens).map_err(|source| EngineError::Vocabulary {
        path: pieces.clone(),
        source,
    })?;
    config.decoding_method = Some("modified_beam_search".into());
    config.max_active_paths = BEAM;
    config.hotwords_score = HOTWORDS_SCORE;
    config.model_config.modeling_unit = Some("bpe".into());
    config.model_config.bpe_vocab = Some(pieces.to_string_lossy().into_owned());
    Ok(Some(hotwords))
}

/// Updates `current` in place and returns `true` when both the existing and new
/// vocabularies use the same decoding mode (both `None`, or both `Some`), or
/// leaves `current` unchanged and returns `false` when a recognizer reload is
/// required to toggle `modified_beam_search`.
fn update_hotwords(
    current: &mut Option<String>,
    vocabulary: &[String],
    tokens: Option<&str>,
) -> bool {
    let wanted = tokens.and_then(|t| hotwords(vocabulary, t));
    if current.is_some() == wanted.is_some() {
        *current = wanted;
        true
    } else {
        false
    }
}

/// Joins the terms the model can spell with `/`. A term holding a letter the
/// model has no token for (Devanagari in an English model) is left out, as are
/// words starting with `:`, `#` or `@`, which the engine reads as options.
fn hotwords(vocabulary: &[String], tokens: &str) -> Option<String> {
    let letters: HashSet<char> = tokens
        .lines()
        .filter_map(|line| line.rsplit_once(' '))
        .flat_map(|(piece, _)| piece.chars())
        .collect();
    let mut terms: Vec<String> = Vec::new();
    for term in vocabulary {
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        let spellable = term
            .chars()
            .all(|c| c == ' ' || (c != '/' && letters.contains(&c)));
        let option = term
            .split(' ')
            .any(|word| word.starts_with([':', '#', '@']));
        if !term.is_empty() && spellable && !option && !terms.contains(&term) {
            terms.push(term);
        }
    }
    (!terms.is_empty()).then(|| terms.join("/"))
}

/// Writes the model's word pieces in the form the engine splits hotwords with.
/// `SentencePiece` scores a BPE piece by its rank, and `tokens.txt` lists the
/// pieces in rank order, so the score is the negated index.
fn write_pieces(path: &Path, tokens: &str) -> io::Result<()> {
    let mut pieces = String::with_capacity(tokens.len() + tokens.lines().count());
    for line in tokens.lines() {
        if let Some((piece, index)) = line.rsplit_once(' ') {
            pieces.push_str(piece);
            pieces.push_str("\t-");
            pieces.push_str(index);
            pieces.push('\n');
        }
    }
    if fs::read_to_string(path).is_ok_and(|existing| existing == pieces) {
        return Ok(());
    }
    // In one step, so a second yawp loading the same model never reads half a file.
    let partial = path.with_extension(format!("vocab.{}", std::process::id()));
    fs::write(&partial, pieces)?;
    fs::rename(&partial, path)
}

enum LoadedConfig {
    Offline(Box<OfflineRecognizerConfig>),
    Online {
        config: Box<OnlineRecognizerConfig>,
        language: Option<String>,
    },
}

fn build_loaded_config(dir: &Path, threads: u16) -> Result<LoadedConfig, EngineError> {
    let kind =
        fs::read_to_string(dir.join("kind")).map_err(|source| EngineError::NotInstalled {
            dir: dir.to_owned(),
            source,
        })?;
    let kind = kind.trim();
    if matches!(
        kind,
        "nemotron" | "nemo_streaming" | "online_nemo_transducer"
    ) {
        let mut config = OnlineRecognizerConfig::default();
        config.model_config.num_threads = i32::from(threads);
        config.model_config.provider = Some("cpu".into());
        config.model_config.tokens = Some(first_file(dir, &["tokens.txt"])?);
        config.model_config.transducer = OnlineTransducerModelConfig {
            encoder: Some(first_file(dir, &["encoder.int8.onnx", "encoder.onnx"])?),
            decoder: Some(first_file(dir, &["decoder.int8.onnx", "decoder.onnx"])?),
            joiner: Some(first_file(dir, &["joiner.int8.onnx", "joiner.onnx"])?),
        };
        config.decoding_method = Some("greedy_search".into());
        config.enable_endpoint = false;
        let language = optional_text(dir, "language").or_else(|| Some("auto".into()));
        return Ok(LoadedConfig::Online {
            config: Box::new(config),
            language,
        });
    }
    build_config(dir, threads).map(|config| LoadedConfig::Offline(Box::new(config)))
}

/// Builds a `sherpa-onnx` offline recognizer config from a model directory's `kind`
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
    if !matches!(kind, "qwen3_asr" | "whisper") {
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
            model.cohere_transcribe = cohere_config(dir)?;
        }
        "whisper" => {
            let (tokens, whisper) = whisper_config(dir)?;
            model.tokens = Some(tokens);
            model.whisper = whisper;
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

fn cohere_config(dir: &Path) -> Result<OfflineCohereTranscribeModelConfig, EngineError> {
    let lang = optional_text(dir, "language").unwrap_or_else(|| "en".into());
    Ok(OfflineCohereTranscribeModelConfig {
        encoder: Some(first_file(
            dir,
            &[
                "encoder.int8.onnx",
                "cohere-encoder.int8.onnx",
                "encoder.onnx",
                "cohere-encoder.onnx",
            ],
        )?),
        decoder: Some(first_file(
            dir,
            &[
                "decoder.int8.onnx",
                "cohere-decoder.int8.onnx",
                "decoder.onnx",
                "cohere-decoder.onnx",
            ],
        )?),
        language: Some(lang),
        use_punct: true,
        use_itn: true,
    })
}

fn whisper_config(dir: &Path) -> Result<(String, OfflineWhisperModelConfig), EngineError> {
    let tokens = first_file_or_suffixed(dir, &[("tokens.txt", "-tokens.txt")])?;
    let whisper = OfflineWhisperModelConfig {
        encoder: Some(first_file_or_suffixed(
            dir,
            &[
                ("encoder.int8.onnx", "-encoder.int8.onnx"),
                ("encoder.onnx", "-encoder.onnx"),
            ],
        )?),
        decoder: Some(first_file_or_suffixed(
            dir,
            &[
                ("decoder.int8.onnx", "-decoder.int8.onnx"),
                ("decoder.onnx", "-decoder.onnx"),
            ],
        )?),
        language: optional_text(dir, "language"),
        task: Some("transcribe".into()),
        ..OfflineWhisperModelConfig::default()
    };
    Ok((tokens, whisper))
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

/// Like [`first_file`], where each `(exact, suffix)` pair checks the exact name
/// first and then any regular file in `dir` named `*<suffix>` (sorted by name
/// so directory order never changes which file wins).
fn first_file_or_suffixed(dir: &Path, candidates: &[(&str, &str)]) -> Result<String, EngineError> {
    let mut names: Option<Vec<String>> = None;
    for &(exact, suffix) in candidates {
        let path = dir.join(exact);
        if path.is_file() {
            return Ok(path.to_string_lossy().into_owned());
        }
        let entries = names.get_or_insert_with(|| sorted_file_names(dir));
        if let Some(found) = entries
            .iter()
            .find(|name| name.len() > suffix.len() && name.ends_with(suffix))
        {
            return Ok(dir.join(found).to_string_lossy().into_owned());
        }
    }
    let first = candidates.first().map_or("", |(exact, _)| *exact);
    Err(EngineError::MissingFile(dir.join(first)))
}

fn sorted_file_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn optional_text(dir: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(name)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty() && !trimmed.contains('\0')).then(|| trimmed.to_owned())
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
    fn optional_text_rejects_nul_bytes() -> io::Result<()> {
        let dir = temp_dir("nul-lang")?;
        touch(&dir, "language", "en\0hi\n")?;
        assert_eq!(optional_text(&dir, "language"), None);
        touch(&dir, "language", "hi\n")?;
        assert_eq!(optional_text(&dir, "language").as_deref(), Some("hi"));
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    const TOKENS: &str = "<unk> 0\n▁Bh 1\nuvan 2\nB 3\nh 4\nu 5\nv 6\na 7\nn 8\n: 9\n";

    #[test]
    fn hotwords_keep_only_what_the_model_can_spell() {
        let terms = |list: &[&str]| {
            let list: Vec<String> = list.iter().map(|&t| t.into()).collect();
            hotwords(&list, TOKENS)
        };
        assert_eq!(
            terms(&[" Bhuvan ", "Bhuvan", "भुवन", "a/b", ":a", "Bhuvan  Ban", ""]),
            Some("Bhuvan/Bhuvan Ban".into())
        );
        assert_eq!(terms(&["भुवन"]), None);
        assert_eq!(terms(&[]), None);
    }

    #[test]
    fn vocabulary_turns_on_beam_search_for_transducers_only()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("vocabulary")?;
        touch(&dir, "tokens.txt", TOKENS)?;
        let names = ["Bhuvan".to_owned()];

        let whisper = OfflineRecognizerConfig::default();
        assert_eq!(read_tokens(&whisper, &dir)?, None);

        let mut parakeet = OfflineRecognizerConfig::default();
        parakeet.model_config.transducer.encoder = Some("encoder".into());
        assert_eq!(read_tokens(&parakeet, &dir)?.as_deref(), Some(TOKENS));
        let greedy = parakeet.decoding_method.clone();
        assert_eq!(listen_for(&mut parakeet, &dir, &[], TOKENS)?, None);
        assert_eq!(parakeet.decoding_method, greedy);

        assert_eq!(
            listen_for(&mut parakeet, &dir, &names, TOKENS)?.as_deref(),
            Some("Bhuvan")
        );
        assert_eq!(
            parakeet.decoding_method.as_deref(),
            Some("modified_beam_search")
        );
        let pieces = fs::read_to_string(dir.join("bpe.vocab"))?;
        assert!(pieces.starts_with("<unk>\t-0\n▁Bh\t-1\n"), "{pieces}");
        fs::remove_dir_all(&dir)?;
        Ok(())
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
    fn loads_nemotron_streaming_with_optional_language_and_vocabulary()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("nemotron")?;
        touch(&dir, "kind", "nemotron\n")?;
        touch(&dir, "tokens.txt", TOKENS)?;
        touch(&dir, "encoder.int8.onnx", "")?;
        touch(&dir, "decoder.int8.onnx", "")?;
        touch(&dir, "joiner.int8.onnx", "")?;

        let LoadedConfig::Online {
            mut config,
            language,
        } = build_loaded_config(&dir, 3)?
        else {
            panic!("expected online config");
        };
        assert_eq!(config.model_config.num_threads, 3);
        assert_eq!(config.decoding_method.as_deref(), Some("greedy_search"));
        assert!(!config.enable_endpoint);
        assert_eq!(language.as_deref(), Some("auto"));

        let names = ["Bhuvan".to_owned()];
        assert_eq!(
            listen_for_online(&mut config, &dir, &names, TOKENS)?.as_deref(),
            Some("Bhuvan")
        );
        assert_eq!(
            config.decoding_method.as_deref(),
            Some("modified_beam_search")
        );
        assert_eq!(config.model_config.modeling_unit.as_deref(), Some("bpe"));

        touch(&dir, "language", "hi\n")?;
        let LoadedConfig::Online { language, .. } = build_loaded_config(&dir, 3)? else {
            panic!("expected online config");
        };
        assert_eq!(language.as_deref(), Some("hi"));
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
    fn loads_cohere_and_prefixed_whisper() -> Result<(), Box<dyn std::error::Error>> {
        let cohere = temp_dir("cohere")?;
        touch(&cohere, "kind", "cohere_transcribe\n")?;
        touch(&cohere, "tokens.txt", "a 0\n")?;
        touch(&cohere, "cohere-encoder.int8.onnx", "")?;
        touch(&cohere, "cohere-decoder.int8.onnx", "")?;
        let cfg = build_config(&cohere, 4)?;
        assert!(cfg.model_config.cohere_transcribe.use_punct);
        assert!(cfg.model_config.cohere_transcribe.use_itn);
        assert_eq!(
            cfg.model_config.cohere_transcribe.language.as_deref(),
            Some("en")
        );
        assert!(
            cfg.model_config
                .cohere_transcribe
                .encoder
                .as_deref()
                .is_some_and(|p| p.ends_with("cohere-encoder.int8.onnx"))
        );
        assert!(
            cfg.model_config
                .cohere_transcribe
                .decoder
                .as_deref()
                .is_some_and(|p| p.ends_with("cohere-decoder.int8.onnx"))
        );
        touch(&cohere, "language", "auto\n")?;
        let cfg_auto = build_config(&cohere, 4)?;
        assert_eq!(
            cfg_auto.model_config.cohere_transcribe.language.as_deref(),
            Some("auto")
        );
        fs::remove_dir_all(&cohere)?;

        let whisper = temp_dir("whisper-prefixed")?;
        touch(&whisper, "kind", "whisper\n")?;
        touch(&whisper, "turbo-tokens.txt", "a 0\n")?;
        touch(&whisper, "turbo-encoder.onnx", "")?;
        touch(&whisper, "turbo-encoder.int8.onnx", "")?;
        touch(&whisper, "turbo-decoder.int8.onnx", "")?;
        let cfg = build_config(&whisper, 4)?;
        assert!(
            cfg.model_config
                .tokens
                .as_deref()
                .is_some_and(|p| p.ends_with("turbo-tokens.txt"))
        );
        assert!(
            cfg.model_config
                .whisper
                .encoder
                .as_deref()
                .is_some_and(|p| p.ends_with("turbo-encoder.int8.onnx"))
        );
        assert!(
            cfg.model_config
                .whisper
                .decoder
                .as_deref()
                .is_some_and(|p| p.ends_with("turbo-decoder.int8.onnx"))
        );
        fs::remove_dir_all(&whisper)?;
        Ok(())
    }

    #[test]
    fn loads_moonshine_v2_sense_voice_and_qwen3_asr() -> Result<(), Box<dyn std::error::Error>> {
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
    fn vocabulary_updates_in_place_when_decoding_mode_is_unchanged() {
        let vec_of = |items: &[&str]| -> Vec<String> { items.iter().map(|&s| s.into()).collect() };

        // Non-transducers never use hotwords: any vocabulary change is a no-op without reload.
        let mut non_transducer = None;
        assert!(update_hotwords(
            &mut non_transducer,
            &vec_of(&["Bhuvan"]),
            None
        ));
        assert_eq!(non_transducer, None);

        // Greedy transducer (`None`): stays greedy for empty/unspellable, requires reload to enable beam.
        let mut current = None;
        assert!(update_hotwords(
            &mut current,
            &vec_of(&["भुवन"]),
            Some(TOKENS)
        ));
        assert_eq!(current, None);
        assert!(!update_hotwords(
            &mut current,
            &vec_of(&["Bhuvan"]),
            Some(TOKENS)
        ));
        assert_eq!(current, None);

        // Beam transducer (`Some`): updates hotwords in place for non-empty edits, reloads to return to greedy.
        let mut active = Some("Bhuvan".to_owned());
        assert!(update_hotwords(
            &mut active,
            &vec_of(&["Bhuvan", "Bhuvan Ban"]),
            Some(TOKENS),
        ));
        assert_eq!(active.as_deref(), Some("Bhuvan/Bhuvan Ban"));
        assert!(!update_hotwords(&mut active, &[], Some(TOKENS)));
        assert_eq!(active.as_deref(), Some("Bhuvan/Bhuvan Ban"));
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
