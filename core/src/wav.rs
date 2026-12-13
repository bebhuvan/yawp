use std::{fmt, path::Path};

use crate::SAMPLE_RATE;

#[derive(Debug)]
pub enum WavError {
    Unreadable(String),
    WrongRate { path: String, rate: i32 },
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(path) => write!(f, "cannot read {path} as a WAV file"),
            Self::WrongRate { path, rate } => write!(
                f,
                "{path} is {rate} Hz; yawp needs {SAMPLE_RATE} Hz \
                 (ffmpeg -i in -ar {SAMPLE_RATE} -ac 1 out.wav)"
            ),
        }
    }
}

impl std::error::Error for WavError {}

/// Reads a 16 kHz WAV file (of several channels, the engine uses the first).
/// Other rates are refused rather than resampled, so a benchmark never measures
/// a conversion yawp would not do live.
///
/// # Errors
/// When the file is unreadable or not 16 kHz.
pub fn read_wav(path: &Path) -> Result<Vec<f32>, WavError> {
    let name = path.to_string_lossy().into_owned();
    let wave = sherpa_onnx::Wave::read(&name).ok_or_else(|| WavError::Unreadable(name.clone()))?;
    if wave.sample_rate() != SAMPLE_RATE.cast_signed() {
        return Err(WavError::WrongRate {
            path: name,
            rate: wave.sample_rate(),
        });
    }
    Ok(wave.samples().to_vec())
}
