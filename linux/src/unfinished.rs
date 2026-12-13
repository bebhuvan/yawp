//! Dictations that failed (the microphone dropped out, decoding failed), kept
//! as audio so they can be tried again instead of lost. Only failures are
//! kept; a dictation that worked leaves no audio behind. One 16 kHz mono
//! 16-bit WAV file each, named by when it was recorded, readable only by the
//! user. See DECISIONS.md D31.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use yawp_core::SAMPLE_RATE;

/// A kept recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Unfinished {
    pub path: PathBuf,
    /// When it was recorded, in seconds since 1970.
    pub at: i64,
    pub seconds: f32,
}

const HEADER: usize = 44;

/// Saves `samples` in `dir` and returns the new file's path.
///
/// # Errors
/// When the directory cannot be created or the file written.
pub fn keep(dir: &Path, samples: &[f32], at: i64) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let bytes = wav(samples)?;
    for attempt in 1..100 {
        let name = if attempt == 1 {
            format!("{at}.wav")
        } else {
            format!("{at}-{attempt}.wav")
        };
        let path = dir.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many recordings with the same time"))
}

/// The kept recordings in `dir`, newest first. A missing directory is none.
///
/// # Errors
/// When the directory exists but cannot be read.
pub fn list(dir: &Path) -> io::Result<Vec<Unfinished>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let Some(at) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.split('-').next())
            .and_then(|at| at.parse().ok())
        else {
            continue;
        };
        if path.extension().is_none_or(|ext| ext != "wav") {
            continue;
        }
        let bytes = entry.metadata()?.len().saturating_sub(HEADER as u64);
        #[expect(clippy::cast_precision_loss, reason = "minutes of audio")]
        let seconds = bytes as f32 / 2.0 / SAMPLE_RATE as f32;
        found.push(Unfinished { path, at, seconds });
    }
    found.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.path.cmp(&a.path)));
    Ok(found)
}

/// Deletes a kept recording; one already gone is fine.
///
/// # Errors
/// When the file exists but cannot be deleted.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A 16 kHz mono 16-bit PCM WAV file holding `samples`.
fn wav(samples: &[f32]) -> io::Result<Vec<u8>> {
    let data = u32::try_from(samples.len() * 2)
        .map_err(|_| io::Error::other("recording too long to keep"))?;
    let mut out = Vec::with_capacity(HEADER + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        #[expect(clippy::cast_possible_truncation, reason = "clamped to 16 bits")]
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::{fs, io, os::unix::fs::PermissionsExt};

    use super::{keep, list, remove};

    fn dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("yawp-unfinished-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_kept_recording_reads_back_as_the_same_audio() -> io::Result<()> {
        let dir = dir("round");
        let samples: Vec<f32> = (0..16_000)
            .map(|i| f32::from(u8::try_from(i % 100).unwrap_or(0)) / 100.0 - 0.5)
            .collect();
        let path = keep(&dir, &samples, 1_797_000_000)?;
        let back = yawp_core::read_wav(&path).map_err(io::Error::other)?;
        assert_eq!(back.len(), samples.len());
        assert!(back.iter().zip(&samples).all(|(a, b)| (a - b).abs() < 1e-3));
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn recordings_are_listed_newest_first_and_removed() -> io::Result<()> {
        let dir = dir("list");
        assert_eq!(list(&dir)?, Vec::new());
        let older = keep(&dir, &vec![0.0; 8_000], 100)?;
        let newer = keep(&dir, &vec![0.0; 16_000], 200)?;
        let same_second = keep(&dir, &vec![0.0; 16_000], 200)?;
        assert_ne!(newer, same_second);
        fs::write(dir.join("notes.txt"), "not a recording")?;
        let found = list(&dir)?;
        assert_eq!(found.len(), 3);
        assert_eq!(found[2].path, older);
        assert!((found[2].seconds - 0.5).abs() < 1e-3);
        assert_eq!(found[0].at, 200);
        remove(&older)?;
        remove(&older)?;
        assert_eq!(list(&dir)?.len(), 2);
        fs::remove_dir_all(dir)
    }
}
