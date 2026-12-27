//! Live transcription: each phrase is decoded as soon as the speaker pauses,
//! so when they stop, only the last phrase is left to decode. The wait after
//! releasing the key stays short however long the dictation was.

use std::{fmt, path::Path};

use sherpa_onnx::{OnlineStream, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::{Engine, EngineError, SAMPLE_RATE, seam};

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
    /// Neighbouring phrases are decoded together until they span this long, so a
    /// pause for thought does not end a sentence. 0 decodes every phrase alone.
    pub join_seconds: f32,
}

impl Default for PhraseRules {
    fn default() -> Self {
        Self {
            min_pause_seconds: 0.8,
            max_phrase_seconds: 25.0,
            threshold: 0.3,
            join_seconds: 8.0,
        }
    }
}

/// The voice activity detector that splits audio into phrases. Load it once;
/// every dictation reuses it.
pub struct PhraseDetector {
    vad: VoiceActivityDetector,
    /// `PhraseRules::join_seconds`, in samples.
    join: usize,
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
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a few seconds of samples, never negative"
        )]
        let join = (rules.join_seconds.max(0.0) * SAMPLE_RATE as f32) as usize;
        Ok(Self { vad, join })
    }
}

/// Audio kept after a detected phrase before cutting. The detector judges speech
/// in 32 ms windows and trims the soft ends of words; cutting right at its
/// boundary measurably raised the word error rate.
const MARGIN: usize = SAMPLE_RATE as usize / 4;

/// Longest audio decoded in one go when joining phrases. Stays inside Whisper's
/// 30 s window and bounds the work left when the speaker stops.
const MAX_JOINED: usize = SAMPLE_RATE as usize * 30;

/// How much is decoded on each side of a seam to mend it. 3 s mended fewer, 7 s no more.
const ACROSS: usize = SAMPLE_RATE as usize * 5;
/// The same once the user has stopped speaking, and waits for it.
const ACROSS_AT_THE_END: usize = SAMPLE_RATE as usize * 3;
/// A seam can be mended once this much after it has been decoded, so the model hears
/// a real clause after the cut before caching the across-seam decode.
const ENOUGH_AFTER_SEAM: usize = SAMPLE_RATE as usize * 3;

/// Where the open passage meets the settled text, until that passage settles too.
#[derive(Debug)]
struct Seam {
    /// Where the last settled passage starts.
    from: usize,
    /// What one decode across the seam gave, once it was needed.
    heard: Option<String>,
    /// The settled text's last word as it was before the seam was mended.
    last_word: Option<String>,
}

/// One dictation in progress. Feed it audio as it arrives, then `finish`.
///
/// It owns only the audio and text; the engine and detector are lent to each
/// call, so the caller can load a different model between dictations. Pass the
/// same pair to every call of one dictation.
#[derive(Default)]
pub struct Live {
    /// Everything heard so far. The detector only chooses where to cut; the
    /// model always decodes this audio itself, so nothing between phrases is lost.
    audio: Vec<f32>,
    /// Everything before this sample has been decoded at least once.
    decoded_until: usize,
    /// Text that will not change any more, except for its last word while there is a `seam`.
    settled: String,
    seam: Option<Seam>,
    /// Where the open passage starts. Its phrases are decoded again, together,
    /// each time another one joins them.
    open_from: usize,
    /// The open passage's text so far.
    open: String,
    /// Open stream when the loaded model is a true streaming model (DECISIONS.md D90).
    stream: Option<OnlineStream>,
    /// Tracks 100 ms energy windows during a streaming dictation (6 of 10 sub-windows).
    streaming_energy: AudibleWindow,
    /// The user has stopped speaking and waits for the text.
    stopped: bool,
    error: Option<EngineError>,
}

impl fmt::Debug for Live {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Live")
            .field("samples", &self.audio.len())
            .field("decoded_until", &self.decoded_until)
            .field("streaming", &self.stream.is_some())
            .finish_non_exhaustive()
    }
}

impl Live {
    pub fn begin(detector: &mut PhraseDetector) -> Self {
        detector.vad.reset();
        Self::default()
    }

    /// Accepts 16 kHz mono samples and decodes every phrase they complete.
    pub fn feed(&mut self, engine: &Engine, detector: &mut PhraseDetector, samples: &[f32]) {
        self.audio.extend_from_slice(samples);
        if engine.is_streaming() {
            self.streaming_energy.push(samples);
            if self.error.is_none() {
                if self.stream.is_none() {
                    self.stream = engine.start_stream();
                }
                if let Some(stream) = &self.stream {
                    match engine.feed_stream(stream, samples) {
                        Ok(Some(text)) => self.open = text,
                        Ok(None) => {}
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            return;
        }
        detector.vad.accept_waveform(samples);
        self.decode_finished_phrases(engine, detector);
    }

    /// How many samples have been fed so far.
    #[must_use]
    pub fn samples(&self) -> usize {
        self.audio.len()
    }

    /// The text so far that later speech can no longer change.
    #[must_use]
    pub fn settled(&self) -> &str {
        if self.stream.is_some() {
            return seam::without_last_word(&self.open);
        }
        match self.seam {
            Some(_) => seam::without_last_word(&self.settled),
            None => &self.settled,
        }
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
        self.stopped = true;
        if engine.is_streaming() {
            let stream = self.stream.take();
            if let Some(error) = self.error.take() {
                return Err(error);
            }
            return match stream {
                Some(stream) => engine
                    .finish_stream(&stream)
                    .map(|text| text.trim().to_owned()),
                None => Ok(String::new()),
            };
        }
        detector.vad.flush();
        let ends = drain_segment_ends(detector);
        self.decode_phrases(&ends, detector.join, |audio| engine.transcribe(audio));
        // Safety net: decode trailing undecoded audio when it is at least 1 s
        // and has audible energy (e.g. quiet speech below the 0.3 VAD threshold,
        // even when earlier phrases were already decoded).
        self.decode_trailing_audible(|audio| engine.transcribe(audio));
        self.settle(&mut |audio| engine.transcribe(audio));
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(std::mem::take(&mut self.settled)),
        }
    }

    /// Whether the detector heard any speech, whatever was made of it.
    #[must_use]
    pub fn found_speech(&self) -> bool {
        self.decoded_until > 0 || self.streaming_energy.heard()
    }

    /// The dictation's audio, so a failed one can be kept and tried again.
    #[must_use]
    pub fn into_audio(self) -> Vec<f32> {
        self.audio
    }

    /// Decodes up to the end of each phrase the detector has finished, plus a
    /// margin. Audio the detector judged silent between phrases is decoded too, so
    /// a quiet word it missed is not dropped. Only the silence after the last
    /// phrase is skipped.
    fn decode_finished_phrases(&mut self, engine: &Engine, detector: &mut PhraseDetector) {
        let ends = drain_segment_ends(detector);
        self.decode_phrases(&ends, detector.join, |audio| engine.transcribe(audio));
    }

    /// Brings the text up to date with phrases ending at `ends`. Each decode
    /// covers the whole open passage, so the model hears across the pauses in it;
    /// once the passage spans `join` samples it settles and a new one starts.
    fn decode_phrases<F>(&mut self, ends: &[usize], join: usize, mut transcribe: F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        for (i, end) in ends.iter().enumerate() {
            // The detector has already heard the pause after a phrase, so its
            // margin has arrived; `min` only matters for the final flush.
            let to = (end + MARGIN).min(self.audio.len());
            if self.error.is_some() || to <= self.decoded_until {
                continue;
            }
            // Joined to an already long passage, a long phrase would leave too much to
            // decode at once: the slowest waits came from there (DECISIONS.md D48).
            if self.decoded_until > self.open_from && to - self.open_from > join + join / 2 {
                self.settle(&mut transcribe);
            }
            if to - self.open_from > MAX_JOINED {
                self.settle(&mut transcribe);
                // A long silence came first. The phrase itself is shorter than this, so
                // the cut falls before it, and the silence is decoded only if audible.
                let from = to.saturating_sub(MAX_JOINED);
                if from > self.open_from {
                    self.decode_quiet(from, &mut transcribe);
                }
            }
            // Several phrases waiting at once need one decode, not one each.
            if ends
                .get(i + 1)
                .is_some_and(|next| next + MARGIN - self.open_from <= join)
            {
                continue;
            }
            match hear(&self.audio[self.open_from..to], &mut transcribe) {
                // A joined decode that hears nothing must not erase words already heard.
                Ok(text) if text.trim().is_empty() => {}
                Ok(text) => self.reopen(text),
                Err(error) => self.error = Some(error),
            }
            self.decoded_until = to;
            if to - self.open_from >= join {
                self.settle(&mut transcribe);
            } else if !self.stopped && to - self.open_from >= ENOUGH_AFTER_SEAM {
                // Now, while the user speaks, rather than after they stop.
                self.mend_seam(&mut transcribe);
            }
        }
    }

    /// Takes a new decode of the open passage. What an earlier one did to the word before the
    /// seam is undone, as the passage may begin differently now.
    fn reopen(&mut self, text: String) {
        self.open = text;
        if let Some(word) = self.seam.as_mut().and_then(|seam| seam.last_word.take()) {
            self.settled = seam::with_last_word(&self.settled, &word);
        }
    }

    /// Closes the open passage: its text is final and the next one starts after it.
    fn settle<F>(&mut self, transcribe: &mut F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        self.mend_seam(transcribe);
        let text = std::mem::take(&mut self.open);
        self.push_settled(&text);
        self.seam = (!text.trim().is_empty()).then_some(Seam {
            from: self.open_from,
            heard: None,
            last_word: None,
        });
        self.open_from = self.decoded_until;
    }

    /// Where the settled text and the open passage have a sentence stop or capital between
    /// them that separate decoding may have invented, listens across the seam and follows that.
    fn mend_seam<F>(&mut self, transcribe: &mut F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        let Some(seam) = self.seam.as_mut() else {
            return;
        };
        if self.error.is_some() || !seam::looks_wrong(&self.settled, &self.open) {
            return;
        }
        if seam.heard.is_none() {
            let side = if self.stopped {
                ACROSS_AT_THE_END
            } else {
                ACROSS
            };
            let from = seam.from.max(self.open_from.saturating_sub(side));
            let to = self.decoded_until.min(self.open_from + side);
            // Every word is there already. A failure here costs a full stop, not the dictation.
            let heard = transcribe(&self.audio[from..to]).unwrap_or_else(|error| {
                eprintln!("yawp: could not listen across a join: {error}");
                String::new()
            });
            seam.heard = Some(heard);
        }
        if let Some(heard) = &seam.heard {
            if seam.last_word.is_none() {
                seam.last_word = seam::last_word(&self.settled).map(str::to_owned);
            }
            seam::mend(&mut self.settled, &mut self.open, heard);
        }
    }

    fn push_settled(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.settled.push_str(text.trim());
            self.settled.push(' ');
        }
    }

    /// Decodes trailing undecoded audio that is at least 1 second long and has
    /// audible energy, so quiet speech after an earlier VAD phrase is not dropped.
    fn decode_trailing_audible<F>(&mut self, mut transcribe: F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        let to = self.audio.len();
        if self.error.is_some()
            || to.saturating_sub(self.decoded_until) < SAMPLE_RATE as usize
            || !has_audible_energy(&self.audio[self.decoded_until..])
        {
            return;
        }
        self.decode_quiet(to, &mut transcribe);
    }

    /// Settles the open passage, then decodes the audible parts of what the
    /// detector called silence, up to `to`.
    fn decode_quiet<F>(&mut self, to: usize, transcribe: &mut F)
    where
        F: FnMut(&[f32]) -> Result<String, EngineError>,
    {
        const CHUNK: usize = SAMPLE_RATE as usize * 20;
        self.settle(transcribe);
        while self.error.is_none() && self.decoded_until < to {
            let end = (self.decoded_until + CHUNK).min(to);
            let audio = &self.audio[self.decoded_until..end];
            if has_audible_energy(audio) {
                match hear(audio, transcribe) {
                    Ok(text) => {
                        self.push_settled(&text);
                        self.seam = None;
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            self.decoded_until = end;
        }
        self.open_from = self.decoded_until;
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

/// Below this, a result with hardly any letters is believed.
const MIN_RETRIED: usize = SAMPLE_RATE as usize * 6;

/// Transcribes `audio`, not believing a long audible stretch with hardly a letter in it:
/// Parakeet sometimes returns nothing at all, or one word, for many seconds of clear
/// speech, and finds the rest when the same audio comes in two parts (DECISIONS.md D66).
fn hear<F>(audio: &[f32], transcribe: &mut F) -> Result<String, EngineError>
where
    F: FnMut(&[f32]) -> Result<String, EngineError>,
{
    let text = transcribe(audio)?;
    let letters = letters(&text);
    // Even slow speech has more than a letter for every second of sound. Words cannot be
    // counted: not every language puts spaces between them.
    if audio.len() < MIN_RETRIED || letters * SAMPLE_RATE as usize >= audible_samples(audio) {
        return Ok(text);
    }
    let (first, second) = audio.split_at(quietest(audio));
    let first = hear(first, transcribe)?;
    let second = hear(second, transcribe)?;
    let parts = format!("{} {}", first.trim(), second.trim());
    if self::letters(&parts) > letters {
        Ok(parts.trim().to_owned())
    } else {
        Ok(text)
    }
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// The middle of the quietest 100 ms in the middle half of `audio`: the place least
/// likely to cut a word in two.
fn quietest(audio: &[f32]) -> usize {
    let from = audio.len() / 4;
    audio[from..audio.len() - from]
        .as_chunks::<ENERGY_WINDOW>()
        .0
        .iter()
        .map(|window| loudness(window))
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(audio.len() / 2, |(i, _)| {
            from + i * ENERGY_WINDOW + ENERGY_WINDOW / 2
        })
}

const ENERGY_WINDOW: usize = SAMPLE_RATE as usize / 10;
const AUDIBLE_SUB_WINDOW: usize = SAMPLE_RATE as usize / 100; // 10 ms
const WINDOW_SUB_WINDOWS: usize = ENERGY_WINDOW / AUDIBLE_SUB_WINDOW; // 10 = 100 ms
const MIN_LOUD_SUB_WINDOWS: usize = 6; // 60 ms; a 32 ms click spans at most 5 sub-windows
const AUDIBLE_FLOOR: f32 = 0.005;

/// Requires a 100 ms sliding window with overall RMS at or above -46 dBFS and
/// at least 6 of its 10 sub-windows (10 ms each) at or above that floor, so a
/// 32 ms click cannot latch speech while brief dips inside quiet speech still do.
#[derive(Debug, Default)]
struct AudibleWindow {
    sub_mean_sq: [f64; WINDOW_SUB_WINDOWS],
    slot: usize,
    filled: usize,
    sum_sq: f64,
    count: usize,
    heard: bool,
}

impl AudibleWindow {
    fn heard(&self) -> bool {
        self.heard
    }

    fn push(&mut self, mut samples: &[f32]) {
        while !self.heard && !samples.is_empty() {
            let take = (AUDIBLE_SUB_WINDOW - self.count).min(samples.len());
            let (part, rest) = samples.split_at(take);
            for &s in part {
                let s = f64::from(s);
                self.sum_sq += s * s;
            }
            self.count += take;
            if self.count == AUDIBLE_SUB_WINDOW {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "sub-window is 160 samples, exact in f64"
                )]
                let mean_sq = self.sum_sq / AUDIBLE_SUB_WINDOW as f64;
                self.sub_mean_sq[self.slot] = mean_sq;
                self.slot = (self.slot + 1) % WINDOW_SUB_WINDOWS;
                if self.filled < WINDOW_SUB_WINDOWS {
                    self.filled += 1;
                }
                if self.filled == WINDOW_SUB_WINDOWS {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "WINDOW_SUB_WINDOWS is 10, exact in f64"
                    )]
                    let window_mean_sq =
                        self.sub_mean_sq.iter().sum::<f64>() / WINDOW_SUB_WINDOWS as f64;
                    let loud_subs = self
                        .sub_mean_sq
                        .iter()
                        .filter(|&&m| {
                            #[expect(
                                clippy::cast_possible_truncation,
                                reason = "RMS of audio samples fits in f32"
                            )]
                            let rms = m.sqrt() as f32;
                            rms >= AUDIBLE_FLOOR
                        })
                        .count();
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "RMS of audio samples fits in f32"
                    )]
                    if window_mean_sq.sqrt() as f32 >= AUDIBLE_FLOOR
                        && loud_subs >= MIN_LOUD_SUB_WINDOWS
                    {
                        self.heard = true;
                    }
                }
                self.sum_sq = 0.0;
                self.count = 0;
            }
            samples = rest;
        }
    }
}

/// Returns `true` when at least one 100 ms window has RMS loudness above a
/// minimal floor (-46 dBFS), distinguishing quiet speech from digital silence.
fn has_audible_energy(samples: &[f32]) -> bool {
    audible_samples(samples) > 0
}

/// How much of `samples` lies in 100 ms windows louder than that floor.
fn audible_samples(samples: &[f32]) -> usize {
    samples
        .chunks(ENERGY_WINDOW)
        .filter(|window| loudness(window) >= AUDIBLE_FLOOR)
        .map(<[f32]>::len)
        .sum()
}

/// RMS loudness; `window` is never empty.
fn loudness(window: &[f32]) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "window is 1600 samples")]
    let mean = window.iter().map(|s| s * s).sum::<f32>() / window.len() as f32;
    mean.sqrt()
}

#[cfg(test)]
mod tests {
    use super::{AudibleWindow, EngineError, Live, MARGIN, SAMPLE_RATE, has_audible_energy, hear};

    const SECOND: usize = SAMPLE_RATE as usize;

    /// Feeds phrase ends one call at a time, as pauses arrive, and returns the
    /// audio lengths decoded, in seconds. Each decode's text is its length.
    fn decode_each(live: &mut Live, ends: &[usize], join: usize) -> Vec<usize> {
        let mut decoded = Vec::new();
        for end in ends {
            live.decode_phrases(&[end * SECOND - MARGIN], join * SECOND, |audio| {
                decoded.push(audio.len() / SECOND);
                Ok(format!("{}s", audio.len() / SECOND))
            });
        }
        decoded
    }

    fn seconds_of_audio(seconds: usize) -> Live {
        Live {
            audio: vec![0.0; seconds * SECOND],
            ..Live::default()
        }
    }

    #[test]
    fn phrases_join_until_the_passage_is_long_enough_then_settle() {
        let mut live = seconds_of_audio(40);
        assert_eq!(decode_each(&mut live, &[4, 9, 13, 18], 12), [4, 9, 13, 5]);
        assert_eq!(live.settled, "13s ");
        assert_eq!(live.open, "5s");
    }

    #[test]
    fn a_long_phrase_is_not_joined_to_an_already_long_passage() {
        let mut live = seconds_of_audio(40);
        // 7 s, then a phrase ending at 16 s: 9 s are decoded, not 16.
        assert_eq!(decode_each(&mut live, &[7, 16], 8), [7, 9]);
        assert_eq!(live.settled, "7s 9s ");
    }

    /// Feeds passages ending at the given seconds, `heard` being what a decode across
    /// a seam gives. Returns the live text and how many such decodes there were.
    fn with_seams(passages: &[(usize, &str)], heard: &str) -> (Live, usize) {
        let mut live = seconds_of_audio(60);
        let mut across = 0;
        for (end, text) in passages {
            let from = live.open_from;
            let whole = end * SECOND - from;
            live.decode_phrases(&[end * SECOND - MARGIN], 8 * SECOND, |audio| {
                if audio.len() == whole {
                    return Ok((*text).to_owned());
                }
                across += 1;
                Ok(heard.to_owned())
            });
        }
        (live, across)
    }

    #[test]
    fn a_stop_in_the_middle_of_a_sentence_goes_once_both_sides_are_heard() {
        let passages = [(9, "The kettle is."), (16, "very hot today")];
        let (live, across) = with_seams(&passages, "kettle is very hot");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "The kettle is ");
        assert_eq!(live.open, "very hot today");
        // The next decode of the passage does not listen across the seam again.
        let more = [passages[0], passages[1], (20, "very hot today. Mind it.")];
        let (live, across) = with_seams(&more, "kettle is very hot");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "The kettle is very hot today. Mind it. ");
    }

    #[test]
    fn a_stop_taken_away_comes_back_when_the_next_word_turns_out_different() {
        let passages = [(9, "It is late."), (12, "we"), (16, "When we go home")];
        let (live, across) = with_seams(&passages, "is late we");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "It is late. ");
        assert_eq!(live.open, "When we go home");
    }

    #[test]
    fn a_seam_waits_for_enough_context_after_it_before_listening_across() {
        // 1 s after the seam is too short to cache an across-seam decode; once 3 s arrive, it runs.
        let passages = [
            (9, "Accessible to."),
            (10, "Researchers"),
            (13, "Researchers and scholars"),
        ];
        let (live, across) = with_seams(&passages, "accessible to researchers and scholars");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "Accessible to ");
        assert_eq!(live.open, "researchers and scholars");
    }

    #[test]
    fn an_abrupt_stop_and_capital_across_a_seam_are_mended() {
        let passages = [(9, "Accessible to."), (14, "Researchers and scholars")];
        let (live, across) = with_seams(&passages, "accessible to researchers and");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "Accessible to ");
        assert_eq!(live.open, "researchers and scholars");

        // A genuine sentence break stays intact when confirmed across the seam.
        let genuine = [(9, "It is hot."), (14, "Pour it.")];
        let (live, across) = with_seams(&genuine, "is hot. Pour it.");
        assert_eq!(across, 1);
        assert_eq!(live.settled, "It is hot. ");
        assert_eq!(live.open, "Pour it.");
    }

    #[test]
    fn a_seam_that_cannot_be_heard_costs_no_words() {
        let mut live = seconds_of_audio(60);
        for (end, text) in [(9, "The kettle is."), (18, "very hot")] {
            let whole = end * SECOND - live.open_from;
            live.decode_phrases(&[end * SECOND - MARGIN], 8 * SECOND, |audio| {
                if audio.len() == whole {
                    Ok(text.to_owned())
                } else {
                    Err(EngineError::Rejected("across".into()))
                }
            });
        }
        assert!(live.error.is_none());
        assert_eq!(live.settled, "The kettle is. very hot ");
    }

    #[test]
    fn a_continuing_seam_costs_nothing() {
        let (live, across) = with_seams(&[(9, "The kettle"), (18, "is hot.")], "wrong");
        assert_eq!(across, 0);
        assert_eq!(live.settled, "The kettle is hot. ");
    }

    #[test]
    fn what_may_still_change_is_not_called_settled() {
        let (mut live, _) = with_seams(&[(9, "It is hot. Mind the.")], "");
        assert_eq!(live.settled(), "It is hot. Mind ");
        // The user has stopped: the seam is heard once, at the end, and on less audio.
        live.stopped = true;
        live.decode_phrases(&[12 * SECOND - MARGIN], 8 * SECOND, |_| Ok("kettle".into()));
        let mut heard = Vec::new();
        live.settle(&mut |audio| {
            heard.push(audio.len() / SECOND);
            Ok("mind the kettle".into())
        });
        assert_eq!(heard, [6]);
        assert_eq!(live.settled(), "It is hot. Mind the ");
        assert_eq!(live.settled, "It is hot. Mind the kettle ");
    }

    #[test]
    fn joining_nothing_decodes_each_phrase_once() {
        let mut live = seconds_of_audio(40);
        assert_eq!(decode_each(&mut live, &[4, 9, 13], 0), [4, 5, 4]);
        assert_eq!(live.settled, "4s 5s 4s ");
    }

    #[test]
    fn a_long_silence_is_not_decoded_with_the_phrase_after_it() {
        let mut live = seconds_of_audio(100);
        assert_eq!(decode_each(&mut live, &[13, 58], 12), [13, 30]);
        // Something audible in the silence is still decoded, on its own.
        live.audio[60 * SECOND..61 * SECOND].fill(0.1);
        assert_eq!(decode_each(&mut live, &[98], 12), [10, 30]);
        assert_eq!(live.settled, "13s 30s 10s 30s ");
    }

    #[test]
    fn a_passage_never_grows_past_the_longest_decode() {
        let mut live = seconds_of_audio(60);
        assert_eq!(decode_each(&mut live, &[10, 35], 12), [10, 25]);
        assert_eq!(live.settled, "10s 25s ");
    }

    #[test]
    fn phrases_waiting_together_are_decoded_once() {
        let mut live = seconds_of_audio(10);
        let mut decodes = 0;
        let ends = [2 * SECOND, 5 * SECOND, 8 * SECOND];
        live.decode_phrases(&ends, 12 * SECOND, |_| {
            decodes += 1;
            Ok("all".into())
        });
        assert_eq!(decodes, 1);
        assert_eq!(live.open, "all");
    }

    #[test]
    fn a_joined_decode_that_hears_nothing_keeps_the_earlier_words() {
        let mut live = seconds_of_audio(10);
        decode_each(&mut live, &[4], 12);
        live.decode_phrases(&[8 * SECOND], 12 * SECOND, |_| Ok(" ".into()));
        live.settle(&mut |_| Ok(String::new()));
        assert_eq!(live.settled, "4s ");
    }

    #[test]
    fn speech_the_model_returned_nothing_for_is_heard_in_parts() {
        // 20 s of sound with a quiet moment at 8 s, which the model only hears in parts.
        let mut audio = vec![0.1; 20 * SECOND];
        audio[8 * SECOND..8 * SECOND + SECOND / 2].fill(0.0);
        let mut live = Live {
            audio,
            ..Live::default()
        };
        let mut lengths = Vec::new();
        live.decode_phrases(&[20 * SECOND], 30 * SECOND, |audio| {
            lengths.push(audio.len());
            Ok(if audio.len() > 15 * SECOND {
                String::new()
            } else {
                format!("all the words of part {}", lengths.len())
            })
        });
        assert_eq!(live.open, "all the words of part 2 all the words of part 3");
        assert_eq!(lengths.len(), 3);
        assert_eq!(lengths[1] + lengths[2], 20 * SECOND);
        assert!((8 * SECOND..=8 * SECOND + SECOND / 2).contains(&lengths[1]));
    }

    #[test]
    fn one_word_for_many_seconds_of_speech_is_not_believed() {
        let audio = vec![0.1; 20 * SECOND];
        let mut heard = [
            "Creep.",
            "Creep in twixt vows",
            "and change decrees of kings",
        ]
        .into_iter();
        let text = hear(&audio, &mut |_: &[f32]| {
            Ok(heard.next().unwrap_or_default().into())
        });
        assert_eq!(
            text.ok().as_deref(),
            Some("Creep in twixt vows and change decrees of kings")
        );
    }

    #[test]
    fn languages_without_spaces_are_believed() {
        let said = "吾輩は猫である名前はまだ無いどこで生れたかとんと見当がつかぬ";
        let mut decodes = 0;
        let text = hear(&vec![0.1; 12 * SECOND], &mut |_: &[f32]| {
            decodes += 1;
            Ok(said.into())
        });
        assert_eq!((text.ok().as_deref(), decodes), (Some(said), 1));
    }

    #[test]
    fn a_word_is_kept_when_its_parts_hold_no_more() {
        let audio = vec![0.1; 20 * SECOND];
        let text = hear(&audio, &mut |audio: &[f32]| {
            Ok(if audio.len() == 20 * SECOND {
                "Hm."
            } else {
                ""
            }
            .into())
        });
        assert_eq!(text.ok().as_deref(), Some("Hm."));
    }

    #[test]
    fn a_few_words_among_long_pauses_are_believed() {
        let mut audio = vec![0.0; 20 * SECOND];
        audio[..5 * SECOND].fill(0.1);
        let mut decodes = 0;
        let text = hear(&audio, &mut |_: &[f32]| {
            decodes += 1;
            Ok("Well, yes".into())
        });
        assert_eq!((text.ok().as_deref(), decodes), (Some("Well, yes"), 1));
    }

    #[test]
    fn silence_and_short_sounds_without_words_are_believed_at_once() {
        for audio in [vec![0.0; 20 * SECOND], vec![0.1; 5 * SECOND]] {
            let mut decodes = 0;
            let text = hear(&audio, &mut |_: &[f32]| {
                decodes += 1;
                Ok(String::new())
            });
            assert_eq!(text.ok().as_deref(), Some(""));
            assert_eq!(decodes, 1);
        }
    }

    #[test]
    fn long_noise_without_words_costs_a_bounded_number_of_decodes() {
        let mut decoded = 0;
        let text = hear(&vec![0.1; 30 * SECOND], &mut |audio: &[f32]| {
            decoded += audio.len();
            Ok(String::new())
        });
        assert_eq!(text.ok().as_deref(), Some(""));
        assert!(decoded <= 5 * 30 * SECOND, "{} s", decoded / SECOND);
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
    fn streaming_energy_requires_100ms_of_sustained_audible_sound() {
        let mut short = AudibleWindow::default();
        // A single 32 ms loud click (512 samples) must not latch on its own.
        short.push(&[0.5; 512]);
        assert!(!short.heard());

        // Even a full-scale 32 ms click followed by silence must not latch.
        let mut loud_click = AudibleWindow::default();
        loud_click.push(&[1.0; 512]);
        loud_click.push(&[0.0; 3200]);
        assert!(!loud_click.heard());

        // 100 ms of sustained audio at the floor split across 32 ms frames latches once complete.
        let mut speech = AudibleWindow::default();
        for _ in 0..3 {
            speech.push(&[0.005; 512]);
            assert!(!speech.heard());
        }
        speech.push(&[0.005; 64]);
        assert!(speech.heard());

        // Quiet speech with brief dips below the floor still latches (8 of 10 sub-windows loud).
        let mut dipping = AudibleWindow::default();
        for i in 0..10 {
            let amp = if i == 3 || i == 7 { 0.001 } else { 0.01 };
            dipping.push(&[amp; 160]);
        }
        assert!(dipping.heard());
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
            open_from: 0,
            settled: String::new(),
            seam: None,
            open: "First phrase".into(),
            stream: None,
            streaming_energy: AudibleWindow::default(),
            stopped: false,
            error: None,
        };
        let mut seen_ranges = Vec::new();
        live.decode_trailing_audible(|chunk| {
            seen_ranges.push(chunk.len());
            Ok("quiet tail".into())
        });
        assert_eq!(seen_ranges, vec![sr * 2]);
        assert_eq!(live.decoded_until, sr * 3);
        assert_eq!(live.settled, "First phrase quiet tail ");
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
            open_from: 0,
            settled: String::new(),
            seam: None,
            open: "First phrase".into(),
            stream: None,
            streaming_energy: AudibleWindow::default(),
            stopped: false,
            error: None,
        };
        let mut called = false;
        live.decode_trailing_audible(|_| {
            called = true;
            Ok("unexpected".into())
        });
        assert!(!called);
        assert_eq!(live.decoded_until, sr);
        assert_eq!(live.open, "First phrase");
    }

    #[test]
    fn trailing_fallback_preserves_prior_error() {
        let sr = SAMPLE_RATE as usize;
        let mut live = Live {
            audio: vec![0.05; sr * 2],
            decoded_until: 0,
            error: Some(EngineError::NoResult),
            ..Live::default()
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
        let engine =
            Engine::load(&models.join("parakeet-110m"), 4, &[]).map_err(|e| e.to_string())?;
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
