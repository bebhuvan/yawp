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

/// Audio kept after a detected phrase before cutting. The detector judges speech
/// in 32 ms windows and trims the soft ends of words; cutting right at its
/// boundary measurably raised the word error rate.
const MARGIN: usize = SAMPLE_RATE as usize / 4;

/// One dictation in progress. Feed it audio as it arrives, then `finish`.
///
/// It owns only the audio and text; the engine and detector are lent to each
/// call, so the caller can load a different model between dictations. Pass the
/// same pair to every call of one dictation.
#[derive(Debug, Default)]
pub struct Live {
    /// Everything heard so far. The detector only chooses where to cut; the
    /// model always decodes this audio itself, so nothing between phrases is lost.
    audio: Vec<f32>,
    /// Everything before this sample has been decoded; the next chunk starts here.
    decoded_until: usize,
    text: String,
    error: Option<EngineError>,
}

impl Live {
    pub fn begin(detector: &mut PhraseDetector) -> Self {
        detector.vad.reset();
        Self::default()
    }

    /// Accepts 16 kHz mono samples and decodes every phrase they complete.
    pub fn feed(&mut self, engine: &Engine, detector: &mut PhraseDetector, samples: &[f32]) {
        self.audio.extend_from_slice(samples);
        detector.vad.accept_waveform(samples);
        self.decode_finished_phrases(engine, detector);
    }

    /// How many samples have been fed so far.
    #[must_use]
    pub fn samples(&self) -> usize {
        self.audio.len()
    }

    /// Decodes whatever is still pending and returns the whole dictation's text.
    ///
    /// # Errors
    /// The first decoding error of the dictation, if any; partial text is not returned,
    /// because typing a sentence with a silently missing phrase would be worse than nothing.
    pub fn finish(
        &mut self,
        engine: &Engine,
        detector: &mut PhraseDetector,
    ) -> Result<String, EngineError> {
        detector.vad.flush();
        self.decode_finished_phrases(engine, detector);
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(std::mem::take(&mut self.text)),
        }
    }

    /// The dictation's audio, so a failed one can be kept and tried again.
    #[must_use]
    pub fn into_audio(self) -> Vec<f32> {
        self.audio
    }

    /// Decodes up to the end of each phrase the detector has finished, plus a
    /// margin. Chunks are contiguous: audio the detector judged silent between
    /// phrases is decoded too, so a quiet word it missed is not dropped. Only the
    /// silence after the last phrase is skipped.
    fn decode_finished_phrases(&mut self, engine: &Engine, detector: &mut PhraseDetector) {
        while let Some(phrase) = detector.vad.front() {
            let start = usize::try_from(phrase.start()).unwrap_or(0);
            let end = start + phrase.samples().len();
            drop(phrase);
            detector.vad.pop();
            // The detector has already heard the pause after a phrase, so its
            // margin has arrived; `min` only matters for the final flush.
            let to = (end + MARGIN).min(self.audio.len());
            if self.error.is_some() || to <= self.decoded_until {
                continue;
            }
            match engine.transcribe(&self.audio[self.decoded_until..to]) {
                Ok(text) => {
                    self.text.push_str(&text);
                    self.text.push(' ');
                }
                Err(error) => self.error = Some(error),
            }
            self.decoded_until = to;
        }
    }
}
