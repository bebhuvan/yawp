//! Live transcription: each phrase is decoded as soon as the speaker pauses,
//! so when they stop, only the last phrase is left to decode. The wait after
//! releasing the key stays short however long the dictation was.

use std::{fmt, path::Path};

use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::{Engine, EngineError, SAMPLE_RATE};

/// How phrases are found. Chosen with `scripts/bench --live`; see DECISIONS.md.
#[derive(Debug, Clone, Copy)]
pub struct PhraseRules {
    /// A pause at least this long ends a phrase.
    pub min_pause_seconds: f32,
    /// A phrase is cut here even without a pause, bounding the work left at the end.
    pub max_phrase_seconds: f32,
    /// Speech probability above which audio counts as speech. Low, because a missed
    /// quiet word is lost text, while a little extra silence only costs a few milliseconds.
    pub threshold: f32,
}

impl Default for PhraseRules {
    fn default() -> Self {
        Self {
            min_pause_seconds: 0.4,
            max_phrase_seconds: 20.0,
            threshold: 0.3,
        }
    }
}

/// The voice activity detector that splits audio into phrases. Load it once;
/// every dictation reuses it.
pub struct PhraseDetector {
    vad: VoiceActivityDetector,
}

impl fmt::Debug for PhraseDetector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PhraseDetector")
    }
}

impl PhraseDetector {
    /// Loads the Silero VAD model at `path`.
    ///
    /// # Errors
    /// When the file is missing or the engine rejects it.
    pub fn load(path: &Path, rules: PhraseRules) -> Result<Self, EngineError> {
        if !path.is_file() {
            return Err(EngineError::MissingFile(path.to_owned()));
        }
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(path.to_string_lossy().into_owned()),
                threshold: rules.threshold,
                min_silence_duration: rules.min_pause_seconds,
                min_speech_duration: 0.1,
                window_size: 512,
                max_speech_duration: rules.max_phrase_seconds,
            },
            sample_rate: SAMPLE_RATE.cast_signed(),
            num_threads: 1,
            ..VadModelConfig::default()
        };
        // The buffer must hold the longest phrase plus the pause that ends it.
        let buffer_seconds = rules.max_phrase_seconds + 10.0;
        let vad = VoiceActivityDetector::create(&config, buffer_seconds)
            .ok_or_else(|| EngineError::Rejected(path.to_owned()))?;
        Ok(Self { vad })
    }
}

/// One dictation in progress. Feed it audio as it arrives, then `finish`.
#[derive(Debug)]
pub struct Live<'a> {
    engine: &'a Engine,
    detector: &'a mut PhraseDetector,
    text: String,
    error: Option<EngineError>,
}

impl<'a> Live<'a> {
    pub fn begin(engine: &'a Engine, detector: &'a mut PhraseDetector) -> Self {
        detector.vad.reset();
        Self {
            engine,
            detector,
            text: String::new(),
            error: None,
        }
    }

    /// Accepts 16 kHz mono samples and decodes every phrase they complete.
    pub fn feed(&mut self, samples: &[f32]) {
        self.detector.vad.accept_waveform(samples);
        self.decode_finished_phrases();
    }

    /// Decodes whatever is still pending and returns the whole dictation's text.
    ///
    /// # Errors
    /// The first decoding error of the dictation, if any; partial text is not returned,
    /// because typing a sentence with a silently missing phrase would be worse than nothing.
    pub fn finish(mut self) -> Result<String, EngineError> {
        self.detector.vad.flush();
        self.decode_finished_phrases();
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.text),
        }
    }

    fn decode_finished_phrases(&mut self) {
        while let Some(phrase) = self.detector.vad.front() {
            if self.error.is_none() {
                match self.engine.transcribe(phrase.samples()) {
                    Ok(text) => {
                        self.text.push_str(&text);
                        self.text.push(' ');
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            drop(phrase);
            self.detector.vad.pop();
        }
    }
}
