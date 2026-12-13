//! Soft cues when recording starts and stops, so it can be used without
//! looking (walking about with earbuds, say). They are made here, not loaded
//! from files: two short sine notes each, faded in and out so nothing clicks.

use std::{f32::consts::TAU, thread, time::Duration};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// Rising: recording has begun.
    Start,
    /// Falling: recording has ended.
    Stop,
}

/// Loud enough to hear over a fan, well below anything startling.
const GAIN: f32 = 0.12;
const NOTE: Duration = Duration::from_millis(70);
/// Fades at each end of a note, so it starts and stops without a click.
const FADE: Duration = Duration::from_millis(12);
/// E5 and A5: a fourth, bright without being shrill.
const LOW: f32 = 659.25;
const HIGH: f32 = 880.0;

/// Plays a cue on the default output without waiting for it. A failure only
/// costs the sound, so it is logged and dictation carries on.
pub fn play(cue: Cue) {
    let spawned = thread::Builder::new().name("cue".into()).spawn(move || {
        if let Err(e) = play_now(cue) {
            eprintln!("yawp: cue not played: {e}");
        }
    });
    if let Err(e) = spawned {
        eprintln!("yawp: cue not played: {e}");
    }
}

fn play_now(cue: Cue) -> Result<(), Box<dyn std::error::Error>> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no sound output")?;
    let config = device.default_output_config()?.config();
    let channels = usize::from(config.channels);
    let samples = tone(cue, config.sample_rate);
    // Two notes.
    let length = NOTE * 2;
    let mut next = samples.into_iter();
    let stream = device.build_output_stream::<f32, _, _>(
        config,
        move |out, _| {
            for frame in out.chunks_mut(channels) {
                frame.fill(next.next().unwrap_or(0.0));
            }
        },
        |e| eprintln!("yawp: cue: {e}"),
        None,
    )?;
    stream.play()?;
    // Room for the sound server's buffer to drain before the stream closes.
    thread::sleep(length + Duration::from_millis(120));
    Ok(())
}

/// The cue's samples, one channel, at `rate` per second.
fn tone(cue: Cue, rate: u32) -> Vec<f32> {
    let notes = match cue {
        Cue::Start => [LOW, HIGH],
        Cue::Stop => [HIGH, LOW],
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "tens of milliseconds at audio rates"
    )]
    let (length, fade) = (
        (NOTE.as_secs_f32() * rate as f32) as usize,
        (FADE.as_secs_f32() * rate as f32) as usize,
    );
    let mut out = Vec::with_capacity(length * notes.len());
    for frequency in notes {
        for i in 0..length {
            let edge = i.min(length - 1 - i);
            #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
            let envelope = if edge < fade {
                edge as f32 / fade as f32
            } else {
                1.0
            };
            #[expect(clippy::cast_precision_loss, reason = "small sample counts")]
            let phase = TAU * frequency * i as f32 / rate as f32;
            out.push(GAIN * envelope * phase.sin());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Cue, GAIN, tone};

    #[test]
    fn cues_are_short_quiet_and_never_click() {
        for cue in [Cue::Start, Cue::Stop] {
            for rate in [16_000, 44_100, 48_000] {
                let samples = tone(cue, rate);
                // Two 70 ms notes.
                let expected = rate as usize * 140 / 1000;
                assert!(samples.len().abs_diff(expected) <= 2, "{cue:?} at {rate}");
                assert!(samples.iter().all(|s| s.abs() <= GAIN));
                // Every note starts and ends at silence.
                let note = samples.len() / 2;
                for edge in [0, note - 1, note, samples.len() - 1] {
                    assert!(
                        samples[edge].abs() < 0.01,
                        "{cue:?} at {rate}, sample {edge}"
                    );
                }
            }
        }
    }

    #[test]
    fn start_rises_and_stop_falls() {
        // The second note of a rising cue crosses zero more often.
        let crossings = |samples: &[f32]| {
            samples
                .windows(2)
                .filter(|pair| pair[0].signum() != pair[1].signum())
                .count()
        };
        let start = tone(Cue::Start, 48_000);
        let (first, second) = start.split_at(start.len() / 2);
        assert!(crossings(second) > crossings(first));
        let stop = tone(Cue::Stop, 48_000);
        let (first, second) = stop.split_at(stop.len() / 2);
        assert!(crossings(second) < crossings(first));
    }
}
