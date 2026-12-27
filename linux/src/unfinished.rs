//! Dictations that failed (the microphone dropped out, decoding failed), kept
//! as audio so they can be tried again instead of lost. Only failures are
//! kept; a dictation that worked leaves no audio behind. One 16 kHz mono
//! 16-bit WAV file each, named by when it was recorded, readable only by the
//! user. See DECISIONS.md D31.

use std::{
    fs::{self, File, OpenOptions},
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

/// Flush the live spool every ~2 seconds of audio (64 KiB of 16-bit PCM) so
/// disk I/O stays negligible while capping worst-case crash loss to ~2 seconds.
const SPOOL_FLUSH_BYTES: usize = (SAMPLE_RATE as usize) * 2 * 2;

/// Minimum length worth recovering after a crash (0.5 s of 16-bit mono PCM).
const MIN_RECOVER_BYTES: usize = SAMPLE_RATE as usize;

/// Crash-safe streaming spool for an in-progress recording. Writes 16-bit PCM
/// into `unfinished/.recording-<ts>.pcm` (`0600`) and deletes itself on clean
/// finish or cancel. If the process is killed mid-recording, [`recover_spools`]
/// wraps the leftover `.pcm` into a normal `.wav` on the next startup.
pub struct Spool {
    path: PathBuf,
    at: i64,
    file: File,
    pending: Vec<u8>,
    write_failed: bool,
}

impl Spool {
    /// Starts a new spool file in `dir`.
    ///
    /// # Errors
    /// When `dir` cannot be created or the spool file cannot be opened.
    pub fn start(dir: &Path, at: i64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        for attempt in 1..100 {
            let name = if attempt == 1 {
                format!(".recording-{at}.pcm")
            } else {
                format!(".recording-{at}-{attempt}.pcm")
            };
            let path = dir.join(name);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        at,
                        file,
                        pending: Vec::with_capacity(SPOOL_FLUSH_BYTES),
                        write_failed: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("too many spools with the same time"))
    }

    /// Appends 16 kHz mono samples, flushing to disk every couple of seconds.
    ///
    /// # Errors
    /// When flushing to disk fails.
    pub fn append(&mut self, samples: &[f32]) -> io::Result<()> {
        for &sample in samples {
            self.pending.extend_from_slice(&pcm16(sample).to_le_bytes());
        }
        if self.pending.len() >= SPOOL_FLUSH_BYTES {
            if let Err(e) = self.file.write_all(&self.pending) {
                self.write_failed = true;
                return Err(e);
            }
            self.pending.clear();
        }
        Ok(())
    }

    /// Writes out what is still in memory and leaves the file for
    /// [`recover_spools`] at the next start.
    ///
    /// # Errors
    /// When the last seconds cannot be written; what was written before stays.
    pub fn leave(mut self) -> io::Result<()> {
        if !self.write_failed {
            self.file.write_all(&self.pending)?;
        }
        self.file.sync_all()
    }

    /// Closes the file handle without deleting the `.pcm` file, so a failed
    /// spool can stay on disk until the dictation finishes and discards it.
    pub fn close_without_deleting(self) -> PathBuf {
        self.path
    }

    /// Turns the recording into a WAV file now; `None` when it is too short to
    /// be worth keeping. On failure the spool stays, as with [`Self::leave`].
    ///
    /// # Errors
    /// When the disk cannot be read or written.
    pub fn into_wav(self) -> io::Result<Option<PathBuf>> {
        let path = self.path.clone();
        let at = self.at;
        self.leave()?;
        to_wav(&path, at)
    }

    /// Removes the spool file after a dictation finishes cleanly or is cancelled.
    pub fn discard(self) {
        drop(self.file);
        if let Err(e) = remove(&self.path) {
            eprintln!("yawp: could not remove recording spool: {e}");
        }
    }
}

/// Turns the spool file at `path` into a normal WAV file beside it and returns
/// that, or `None` when it holds too little to be worth keeping.
fn to_wav(path: &Path, at: i64) -> io::Result<Option<PathBuf>> {
    let raw = fs::read(path)?;
    // Trim any stray odd byte if a write was torn mid-sample.
    let whole = &raw[..raw.len() & !1];
    let wav = if whole.len() < MIN_RECOVER_BYTES {
        None
    } else {
        let dir = path.parent().unwrap_or(Path::new("."));
        Some(write_new_wav(dir, at, &wav_header(whole.len())?, whole)?)
    };
    if let Err(e) = remove(path) {
        eprintln!("yawp: could not remove spool {}: {e}", path.display());
    }
    Ok(wav)
}

/// When the spool file called `name` was started; `None` for other files.
fn spool_time(name: &str) -> Option<i64> {
    let rest = name.strip_prefix(".recording-")?.strip_suffix(".pcm")?;
    rest.split('-').next()?.parse().ok()
}

/// Converts any `.recording-<ts>.pcm` files left behind by a crash or a full
/// disk into normal `<ts>.wav` files in `dir`, so they appear in Unfinished
/// recordings.
///
/// # Errors
/// When `dir` exists but cannot be read.
pub fn recover_spools(dir: &Path) -> io::Result<usize> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut recovered = 0;
    for entry in entries {
        let recording = entry.map(|entry| {
            let at = entry.file_name().to_str().and_then(spool_time);
            at.filter(|_| entry.file_type().is_ok_and(|kind| kind.is_file()))
                .map(|at| (entry.path(), at))
        });
        match recording {
            Ok(None) => {}
            Ok(Some((path, at))) => match to_wav(&path, at) {
                Ok(wav) => recovered += usize::from(wav.is_some()),
                Err(e) => eprintln!("yawp: could not recover spool {}: {e}", path.display()),
            },
            Err(e) => eprintln!("yawp: could not read entry in {}: {e}", dir.display()),
        }
    }
    Ok(recovered)
}

/// Saves `samples` in `dir` and returns the new file's path.
///
/// # Errors
/// When the directory cannot be created or the file written.
pub fn keep(dir: &Path, samples: &[f32], at: i64) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let header = wav_header(samples.len() * 2)?;
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        pcm.extend_from_slice(&pcm16(sample).to_le_bytes());
    }
    write_new_wav(dir, at, &header, &pcm)
}

fn write_new_wav(dir: &Path, at: i64, header: &[u8; HEADER], pcm: &[u8]) -> io::Result<PathBuf> {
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
                let write_res = (|| -> io::Result<()> {
                    file.write_all(header)?;
                    file.write_all(pcm)?;
                    file.sync_all()
                })();
                if let Err(e) = write_res {
                    drop(file);
                    let _ = remove(&path);
                    return Err(e);
                }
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

/// Whether a spool file on disk holds enough audio (>= 0.5 s) to recover later.
#[must_use]
pub fn is_recoverable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && (meta.len() & !1) >= MIN_RECOVER_BYTES as u64)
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

/// A 44-byte 16 kHz mono 16-bit PCM WAV header for `data_bytes` of samples.
fn wav_header(data_bytes: usize) -> io::Result<[u8; HEADER]> {
    let data =
        u32::try_from(data_bytes).map_err(|_| io::Error::other("recording too long to keep"))?;
    let mut out = [0u8; HEADER];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    out[8..16].copy_from_slice(b"WAVEfmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    out[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    out[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    out[28..32].copy_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&data.to_le_bytes());
    Ok(out)
}

fn pcm16(sample: f32) -> i16 {
    #[expect(clippy::cast_possible_truncation, reason = "clamped to 16 bits")]
    let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
    value
}

#[cfg(test)]
mod tests {
    use std::{fs, io, os::unix::fs::PermissionsExt};

    use super::{Spool, keep, list, recover_spools, remove};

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

    #[test]
    fn crashed_spool_recovers_into_playable_wav() -> io::Result<()> {
        let dir = dir("spool");
        let _ = fs::remove_dir_all(&dir);
        let mut spool = Spool::start(&dir, 1_800_000_000)?;
        // Write 2.5 seconds so it crosses the 2-second flush boundary.
        let samples = vec![0.25f32; 40_000];
        spool.append(&samples)?;
        // Simulate a crash by dropping the file without calling discard().
        drop(spool);

        assert_eq!(recover_spools(&dir)?, 1);
        let found = list(&dir)?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, 1_800_000_000);
        let back = yawp_core::read_wav(&found[0].path).map_err(io::Error::other)?;
        assert_eq!(back.len(), 40_000);
        assert!((back[0] - 0.25).abs() < 1e-3);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn recover_spools_keeps_pcm_on_wav_failure_and_skips_non_files() -> io::Result<()> {
        let dir = dir("errors");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;

        // 1. A non-file entry (directory) named like a spool must not abort recovery.
        let fake_dir = dir.join(".recording-100.pcm");
        fs::create_dir_all(&fake_dir)?;

        // 2. A spool whose target timestamp already has 99 collisions cannot write a WAV,
        //    so its .pcm must be preserved rather than deleted.
        for attempt in 1..100 {
            let name = if attempt == 1 {
                "200.wav".to_owned()
            } else {
                format!("200-{attempt}.wav")
            };
            fs::write(dir.join(name), b"taken")?;
        }
        let colliding_pcm = dir.join(".recording-200.pcm");
        fs::write(&colliding_pcm, vec![1u8; super::MIN_RECOVER_BYTES])?;

        // 3. A tiny spool (< 0.5 s) is cleaned up without creating a WAV.
        let tiny_pcm = dir.join(".recording-250.pcm");
        fs::write(&tiny_pcm, vec![1u8; 64])?;

        // 4. A valid spool in the same directory still recovers cleanly.
        let mut valid_spool = Spool::start(&dir, 300)?;
        valid_spool.append(&vec![0.1f32; 40_000])?;
        drop(valid_spool);

        assert_eq!(recover_spools(&dir)?, 1);
        assert!(
            fake_dir.is_dir(),
            "directory entry must be skipped untouched"
        );
        assert!(
            colliding_pcm.is_file(),
            "failed WAV write must preserve .pcm spool"
        );
        assert!(!tiny_pcm.exists(), "too-short spool should be discarded");
        assert!(dir.join("300.wav").is_file(), "valid spool recovered");
        fs::remove_dir_all(dir)
    }

    #[test]
    fn closed_spool_keeps_file_until_removed() -> io::Result<()> {
        let dir = dir("closed");
        let _ = fs::remove_dir_all(&dir);
        let mut spool = Spool::start(&dir, 400)?;
        spool.append(&vec![0.1f32; 40_000])?;
        let path = spool.close_without_deleting();
        assert!(path.is_file());
        remove(&path)?;
        assert!(!path.exists());
        assert_eq!(recover_spools(&dir)?, 0);
        fs::remove_dir_all(dir)
    }
}
