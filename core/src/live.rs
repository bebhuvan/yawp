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
            min_pause_seconds: 0.8,
            max_phrase_seconds: 25.0,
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

/// Maximum recording length (30 s) eligible for a single whole-utterance final
/// decode when VAD split the recording across pauses. Stays inside Whisper's
/// 30 s encoder window and keeps post-stop latency low.
const WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES: usize = SAMPLE_RATE as usize * 30;

/// Whether finishing a dictation should run one clean whole-utterance decode
/// instead of stitching multiple isolated VAD chunks.
#[must_use]
const fn should_redecode_whole_utterance(
    total_samples: usize,
    already_decoded_phrases: usize,
    pending_segments: usize,
) -> bool {
    total_samples > 0
        && total_samples <= WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES
        && (already_decoded_phrases + pending_segments) >= 2
}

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
    /// Number of VAD chunks decoded so far during this dictation.
    decoded_phrases: usize,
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
        let pending_ends = drain_segment_ends(detector);
        if should_redecode_whole_utterance(
            self.audio.len(),
            self.decoded_phrases,
            pending_ends.len(),
        ) {
            self.decoded_until = self.audio.len();
            match engine.transcribe(&self.audio) {
                Ok(whole) => {
                    if !whole.trim().is_empty() {
                        self.text = whole;
                        self.error = None;
                    }
                }
                Err(error) => self.error = Some(error),
            }
        } else {
            for end in pending_ends {
                self.decode_segment_end(engine, end);
            }
            // Safety net: decode trailing undecoded audio when it is at least 1 s
            // and has audible energy (e.g. quiet speech below the 0.3 VAD threshold,
            // even when earlier phrases were already decoded).
            self.decode_trailing_audible(|chunk| engine.transcribe(chunk));
        }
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
        for end in drain_segment_ends(detector) {
            self.decode_segment_end(engine, end);
        }
    }

    fn decode_segment_end(&mut self, engine: &Engine, end: usize) {
        // The detector has already heard the pause after a phrase, so its
        // margin has arrived; `min` only matters for the final flush.
        let to = (end + MARGIN).min(self.audio.len());
        if self.error.is_some() || to <= self.decoded_until {
            return;
        }
        match engine.transcribe(&self.audio[self.decoded_until..to]) {
            Ok(text) => {
                self.text.push_str(&text);
                self.text.push(' ');
            }
            Err(error) => self.error = Some(error),
        }
        self.decoded_until = to;
        self.decoded_phrases += 1;
    }

    /// Decodes trailing undecoded audio that is at least 1 second long and has
    /// audible energy, so quiet speech after an earlier VAD phrase is not dropped.
    fn decode_trailing_audible<F>(&mut self, mut transcribe: F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        let from = self.decoded_until;
        if self.error.is_some()
            || self.audio.len().saturating_sub(from) < SAMPLE_RATE as usize
            || !has_audible_energy(&self.audio[from..])
        {
            return;
        }
        let max_chunk = SAMPLE_RATE as usize * 20;
        let mut start = from;
        while start < self.audio.len() {
            let end = (start + max_chunk).min(self.audio.len());
            match transcribe(&self.audio[start..end]) {
                Ok(text) => {
                    if !text.trim().is_empty() {
                        self.text.push_str(&text);
                        self.text.push(' ');
                    }
                }
                Err(error) => {
                    self.error = Some(error);
                    break;
                }
            }
            start = end;
        }
        self.decoded_until = self.audio.len();
    }
}

fn drain_segment_ends(detector: &mut PhraseDetector) -> Vec<usize> {
    let mut ends = Vec::new();
    while let Some(phrase) = detector.vad.front() {
        let start = usize::try_from(phrase.start()).unwrap_or(0);
        let end = start + phrase.samples().len();
        drop(phrase);
        detector.vad.pop();
        ends.push(end);
    }
    ends
}

/// Returns `true` when at least one 100 ms window has RMS loudness above a
/// minimal floor (-46 dBFS), distinguishing quiet speech from digital silence.
fn has_audible_energy(samples: &[f32]) -> bool {
    const WINDOW: usize = SAMPLE_RATE as usize / 10;
    const FLOOR: f32 = 0.005;
    samples.chunks(WINDOW).any(|window| {
        if window.is_empty() {
            return false;
        }
        #[expect(clippy::cast_precision_loss, reason = "window is 1600 samples")]
        let mean = window.iter().map(|s| s * s).sum::<f32>() / window.len() as f32;
        mean.sqrt() >= FLOOR
    })
}

#[cfg(test)]
mod tests {
    use super::{
        EngineError, Live, SAMPLE_RATE, WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES, has_audible_energy,
        should_redecode_whole_utterance,
    };

    #[test]
    fn whole_utterance_redecode_runs_only_for_split_utterances_within_thirty_seconds() {
        let thirty_sec = WHOLE_UTTERANCE_REDECODE_MAX_SAMPLES;
        assert!(!should_redecode_whole_utterance(0, 2, 0));
        assert!(!should_redecode_whole_utterance(64_000, 0, 1));
        assert!(!should_redecode_whole_utterance(64_000, 1, 0));
        assert!(should_redecode_whole_utterance(160_000, 1, 1));
        assert!(should_redecode_whole_utterance(thirty_sec, 3, 0));
        assert!(!should_redecode_whole_utterance(thirty_sec + 1, 3, 1));
    }

    #[test]
    fn audible_energy_rejects_silence_and_detects_quiet_speech() {
        assert!(!has_audible_energy(&vec![0.0; 16_000]));
        assert!(!has_audible_energy(&vec![0.001; 16_000]));
        let mut quiet = vec![0.0; 16_000];
        for s in &mut quiet[4_000..6_000] {
            *s = 0.01;
        }
        assert!(has_audible_energy(&quiet));
    }

    #[test]
    fn trailing_quiet_speech_decodes_even_after_earlier_phrase() {
        let sr = SAMPLE_RATE as usize;
        let mut audio = vec![0.0; sr * 3];
        // Earlier phrase already decoded up to 1.0 s; trailing 2.0 s has quiet speech.
        for s in &mut audio[sr + 2_000..sr + 8_000] {
            *s = 0.02;
        }
        let mut live = Live {
            audio,
            decoded_until: sr,
            decoded_phrases: 1,
            text: "First phrase ".into(),
            error: None,
        };
        let mut seen_ranges = Vec::new();
        live.decode_trailing_audible(|chunk| {
            seen_ranges.push(chunk.len());
            Ok("quiet tail".into())
        });
        assert_eq!(seen_ranges, vec![sr * 2]);
        assert_eq!(live.decoded_until, sr * 3);
        assert_eq!(live.text, "First phrase quiet tail ");
        assert!(live.error.is_none());
    }

    #[test]
    fn trailing_silence_after_earlier_phrase_is_skipped() {
        let sr = SAMPLE_RATE as usize;
        let mut audio = vec![0.0; sr * 3];
        // Energy only in the already-decoded prefix, silence in the trailing 2 s.
        for s in &mut audio[..sr] {
            *s = 0.2;
        }
        let mut live = Live {
            audio,
            decoded_until: sr,
            decoded_phrases: 1,
            text: "First phrase ".into(),
            error: None,
        };
        let mut called = false;
        live.decode_trailing_audible(|_| {
            called = true;
            Ok("unexpected".into())
        });
        assert!(!called);
        assert_eq!(live.decoded_until, sr);
        assert_eq!(live.text, "First phrase ");
    }

    #[test]
    fn trailing_fallback_preserves_prior_error() {
        let sr = SAMPLE_RATE as usize;
        let mut live = Live {
            audio: vec![0.05; sr * 2],
            decoded_until: 0,
            decoded_phrases: 0,
            text: String::new(),
            error: Some(EngineError::NoResult),
        };
        let mut called = false;
        live.decode_trailing_audible(|_| {
            called = true;
            Ok("unexpected".into())
        });
        assert!(!called);
        assert!(matches!(live.error, Some(EngineError::NoResult)));
    }

    #[test]
    #[ignore = "needs installed models via YAWP_MODELS"]
    fn real_model_recovers_trailing_quiet_speech_after_loud_phrase() -> Result<(), String> {
        use std::path::PathBuf;

        use crate::{Engine, PhraseDetector, PhraseRules, read_wav};

        let models = PathBuf::from(
            std::env::var("YAWP_MODELS").map_err(|_| "set YAWP_MODELS to models dir")?,
        );
        let engine = Engine::load(&models.join("parakeet-110m"), 4).map_err(|e| e.to_string())?;
        let mut detector = PhraseDetector::load(
            &models.join("silero-vad/silero_vad.onnx"),
            PhraseRules::default(),
        )
        .map_err(|e| e.to_string())?;

        let loud =
            read_wav(&models.join("parakeet-110m/test_wavs/0.wav")).map_err(|e| e.to_string())?;
        let quiet_src = read_wav(&models.join("parakeet-110m/test_wavs/en-english.wav"))
            .map_err(|e| e.to_string())?;

        let mut combined = loud;
        // Pause long enough to trigger VAD on the first phrase.
        combined.extend(std::iter::repeat_n(0.0f32, SAMPLE_RATE as usize));
        // Scale trailing phrase down ~-24 dB (below Silero VAD 0.3 threshold, above RMS 0.005).
        combined.extend(quiet_src.iter().map(|&s| s * 0.06));
        combined.extend(std::iter::repeat_n(0.0f32, SAMPLE_RATE as usize / 2));

        let mut live = Live::begin(&mut detector);
        for piece in combined.chunks(SAMPLE_RATE as usize / 50) {
            live.feed(&engine, &mut detector, piece);
        }
        assert!(
            live.decoded_until > 0,
            "first phrase should have been decoded by VAD"
        );
        let out = live
            .finish(&engine, &mut detector)
            .map_err(|e| e.to_string())?;
        let lower = out.to_lowercase();
        assert!(lower.contains("phoebe"), "missing first phrase: {out}");
        assert!(
            lower.contains("love you"),
            "trailing quiet speech was dropped: {out}"
        );
        Ok(())
    }
}
