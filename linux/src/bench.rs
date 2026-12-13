//! Accuracy and speed over a folder of 16 kHz WAV files, each with a `.txt`
//! reference transcript beside it. Every number is measured, none estimated.
//!
//! "Wait after speech" is what a user feels: the time from the end of the audio
//! to the finished text. Without `--live` that is the whole decode; with it,
//! audio is fed in 20 ms pieces as a microphone delivers it, so phrases are
//! decoded while "speaking" and only the last one is left at the end.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use yawp_core::{Engine, Live, PhraseDetector, SAMPLE_RATE, WordErrors, read_wav, word_errors};

/// 20 ms of audio, the granularity at which a sound server delivers samples.
const PIECE: usize = SAMPLE_RATE as usize / 50;

pub fn run(
    engine: &Engine,
    mut detector: Option<PhraseDetector>,
    load_time: Duration,
    dir: &Path,
) -> io::Result<()> {
    let cases = cases(dir)?;
    let Some((first, _)) = cases.first() else {
        return Err(io::Error::other(format!(
            "no .wav files in {}",
            dir.display()
        )));
    };

    // Warm up as the daemon does, so the first case is not charged for setup.
    engine
        .transcribe(&read_wav(first).map_err(io::Error::other)?)
        .map_err(io::Error::other)?;

    let mut errors = WordErrors::default();
    let mut waits = Vec::with_capacity(cases.len());
    let mut busy = Duration::ZERO;
    let mut audio_samples = 0usize;
    for (wav, txt) in &cases {
        let samples = read_wav(wav).map_err(io::Error::other)?;
        let reference = fs::read_to_string(txt)?;
        if reference.trim().is_empty() {
            return Err(io::Error::other(format!("{} is empty", txt.display())));
        }
        let started = Instant::now();
        let (hypothesis, wait) = match detector.as_mut() {
            None => {
                let text = engine.transcribe(&samples).map_err(io::Error::other)?;
                (text, started.elapsed())
            }
            Some(detector) => {
                let mut live = Live::begin(detector);
                for piece in samples.chunks(PIECE) {
                    live.feed(engine, detector, piece);
                }
                let speech_ended = Instant::now();
                let text = live.finish(engine, detector).map_err(io::Error::other)?;
                (text, speech_ended.elapsed())
            }
        };
        busy += started.elapsed();
        waits.push(wait);
        errors = errors + word_errors(&reference, &hypothesis);
        audio_samples += samples.len();
    }

    waits.sort_unstable();
    #[expect(
        clippy::cast_precision_loss,
        reason = "sample counts are far below 2^52"
    )]
    let audio_seconds = audio_samples as f64 / f64::from(SAMPLE_RATE);

    let mut out = io::stdout().lock();
    writeln!(
        out,
        "mode              {}",
        if detector.is_some() { "live" } else { "whole" }
    )?;
    writeln!(out, "utterances        {}", cases.len())?;
    writeln!(out, "audio             {audio_seconds:.1} s")?;
    writeln!(
        out,
        "word error rate   {:.2} % ({} errors / {} words)",
        errors.rate() * 100.0,
        errors.errors,
        errors.reference_words
    )?;
    writeln!(out, "model load        {} ms", load_time.as_millis())?;
    writeln!(
        out,
        "wait after speech p50 {} ms, p95 {} ms, max {} ms",
        percentile(&waits, 50).as_millis(),
        percentile(&waits, 95).as_millis(),
        waits.last().copied().unwrap_or_default().as_millis()
    )?;
    writeln!(
        out,
        "speed             {:.0}x real time",
        audio_seconds / busy.as_secs_f64()
    )?;
    writeln!(out, "peak memory       {}", peak_memory()?)?;
    Ok(())
}

/// Every `.wav` in `dir`, sorted, paired with its required `.txt` reference.
fn cases(dir: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let mut cases = Vec::new();
    for entry in fs::read_dir(dir)? {
        let wav = entry?.path();
        if wav.extension().is_some_and(|e| e == "wav") {
            let txt = wav.with_extension("txt");
            if !txt.is_file() {
                return Err(io::Error::other(format!(
                    "{} has no reference transcript {}",
                    wav.display(),
                    txt.display()
                )));
            }
            cases.push((wav, txt));
        }
    }
    cases.sort();
    Ok(cases)
}

/// Nearest-rank percentile of an ascending, non-empty list.
fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    sorted[rank - 1]
}

/// The kernel's record of this process's peak resident memory.
fn peak_memory() -> io::Result<String> {
    let status = fs::read_to_string("/proc/self/status")?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .map(|value| value.trim().to_owned())
        .ok_or_else(|| io::Error::other("VmHWM missing from /proc/self/status"))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::percentile;

    #[test]
    fn nearest_rank_percentiles() {
        let ms: Vec<Duration> = (1..=20).map(Duration::from_millis).collect();
        assert_eq!(percentile(&ms, 50), Duration::from_millis(10));
        assert_eq!(percentile(&ms, 95), Duration::from_millis(19));
        assert_eq!(percentile(&ms[..1], 95), Duration::from_millis(1));
    }
}
