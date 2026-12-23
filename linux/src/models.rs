//! The models yawp offers, and installing them: download over HTTPS with
//! `curl`, refuse anything whose SHA-256 differs from `assets.tsv`, unpack with
//! `tar` beside the destination, and move into place in one step. A model
//! directory holding a `kind` file is therefore complete and verified.
//! `scripts/fetch` follows the same rules for build inputs and datasets.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use crate::paths;

/// A speech model as the app presents it. Figures come from DECISIONS.md D16.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

pub const MODELS: [Model; 3] = [
    Model {
        name: "parakeet-110m",
        title: "Parakeet Fast",
        summary: "English · fastest and smallest",
    },
    Model {
        name: "parakeet-v2",
        title: "Parakeet Accurate",
        summary: "English · most accurate, a little slower",
    },
    Model {
        name: "parakeet-v3",
        title: "Parakeet Multilingual",
        summary: "25 European languages, detected automatically",
    },
];

/// The voice-activity model every speech model needs for live decoding.
pub const DETECTOR: &str = "silero-vad";

pub fn model(name: &str) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.name == name)
}

/// A user-added model placed directly in `~/.local/share/yawp/models/<name>/`
/// with a `kind` file naming its engine family (for example `nemo_ctc`,
/// `canary`, `cohere_transcribe`, `whisper`, `moonshine`, or `sense_voice`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomModel {
    pub name: String,
    pub family: String,
}

/// Lists user-added models found in the models directory, sorted by name.
pub fn custom_models() -> Vec<CustomModel> {
    paths::models().map_or_else(|_| Vec::new(), |dir| custom_models_in(&dir))
}

fn custom_models_in(dir: &Path) -> Vec<CustomModel> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.')
            || name.ends_with(".removing")
            || name == DETECTOR
            || model(name).is_some()
            || !path.is_dir()
        {
            continue;
        }
        let Ok(kind) = fs::read_to_string(path.join("kind")) else {
            continue;
        };
        let family = kind.trim();
        if family.is_empty() || matches!(family, "vad" | "build" | "dataset") {
            continue;
        }
        found.push(CustomModel {
            name: name.to_owned(),
            family: family.to_owned(),
        });
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// One row of `assets.tsv`, compiled into the binary so the app needs no repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub kind: String,
    pub sha256: String,
    pub bytes: u64,
    pub url: String,
}

const MANIFEST: &str = include_str!("../../assets.tsv");

/// # Errors
/// When `name` is not in the manifest, or its row is malformed.
pub fn asset(name: &str) -> io::Result<Asset> {
    MANIFEST
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .find(|fields| fields.first() == Some(&name))
        .map_or_else(
            || Err(io::Error::other(format!("unknown model '{name}'"))),
            |fields| match fields.as_slice() {
                [name, kind, sha256, bytes, url] => Ok(Asset {
                    name: (*name).to_owned(),
                    kind: (*kind).to_owned(),
                    sha256: (*sha256).to_owned(),
                    bytes: bytes
                        .parse()
                        .map_err(|_| io::Error::other(format!("bad size for {name}")))?,
                    url: (*url).to_owned(),
                }),
                _ => Err(io::Error::other(format!(
                    "malformed manifest row for {name}"
                ))),
            },
        )
}

/// # Errors
/// When the models directory cannot be located.
pub fn installed(name: &str) -> io::Result<bool> {
    if !crate::settings::is_valid_model_name(name) {
        return Ok(false);
    }
    Ok(paths::models()?.join(name).join("kind").is_file())
}

/// Bytes the installed model takes on disk.
///
/// # Errors
/// When the models directory cannot be located or read.
pub fn disk_usage(name: &str) -> io::Result<u64> {
    fn walk(dir: &Path) -> io::Result<u64> {
        let mut total = 0;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            total += if meta.is_dir() {
                walk(&entry.path())?
            } else {
                meta.len()
            };
        }
        Ok(total)
    }
    walk(&paths::models()?.join(name))
}

/// Deletes an installed model.
///
/// # Errors
/// When it cannot be removed.
pub fn remove(name: &str) -> io::Result<()> {
    if !crate::settings::is_valid_model_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid model name",
        ));
    }
    let dir = paths::models()?.join(name);
    // Rename first, so a half-deleted model never looks installed.
    let doomed = dir.with_extension("removing");
    fs::rename(&dir, &doomed)?;
    fs::remove_dir_all(doomed)
}

/// Installs `name` (and the voice-activity model, if missing), reporting
/// progress as (bytes so far, bytes in total). Returns early, removing partial
/// files, once `cancel` is set.
///
/// # Errors
/// On a failed download, a checksum mismatch, an unexpected archive, a
/// cancelled install, or another install already running.
pub fn install(
    name: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> io::Result<()> {
    let models = paths::models()?;
    fs::create_dir_all(&models)?;
    // The same lock `scripts/fetch` takes, so two installers never collide.
    let lock = fs::File::create(models.join("../.fetch.lock"))?;
    lock.try_lock()
        .map_err(|_| io::Error::other("another download is already running"))?;
    sweep(&models)?;

    // The detector comes first, so a model that is installed can always be used.
    let mut wanted = Vec::new();
    if name != DETECTOR && !installed(DETECTOR)? {
        wanted.push(asset(DETECTOR)?);
    }
    wanted.push(asset(name)?);
    let total: u64 = wanted.iter().map(|asset| asset.bytes).sum();
    let mut done = 0;
    for asset in &wanted {
        let staging = models.join(format!(".fetch.{}", asset.name));
        // Holding the lock, a staging directory left here is from an interrupted run.
        match fs::remove_dir_all(&staging) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        fs::create_dir(&staging)?;
        let result = install_one(
            asset,
            &models,
            &staging,
            &mut |bytes| {
                progress(done + bytes, total);
            },
            cancel,
        );
        let cleanup = fs::remove_dir_all(&staging);
        result?;
        cleanup?;
        done += asset.bytes;
    }
    progress(total, total);
    Ok(())
}

/// Holding the lock, staging directories and half-removed models are left
/// over from an interrupted run (up to half a gigabyte each): delete them.
fn sweep(models: &Path) -> io::Result<()> {
    for entry in fs::read_dir(models)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if name.is_some_and(|name| name.starts_with(".fetch.") || name.ends_with(".removing")) {
            match fs::remove_dir_all(&path) {
                // A removal finishing on another thread got there first.
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

fn stop_if_cancelled(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
    } else {
        Ok(())
    }
}

fn install_one(
    asset: &Asset,
    models: &Path,
    staging: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> io::Result<()> {
    let file_name = asset
        .url
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && *name != "..")
        .ok_or_else(|| io::Error::other(format!("bad URL for {}", asset.name)))?;
    let download = staging.join(file_name);
    fetch(&asset.url, &download, progress, cancel)?;
    if sha256(&download)? != asset.sha256 {
        return Err(io::Error::other(format!(
            "{}: the download does not match its recorded checksum and was discarded",
            asset.name
        )));
    }
    stop_if_cancelled(cancel)?;

    let unpacked = staging.join("unpacked");
    fs::create_dir(&unpacked)?;
    let ready = if file_name.contains(".tar.") {
        run(Command::new("tar")
            .arg("-xf")
            .arg(&download)
            .arg("-C")
            .arg(&unpacked)
            .args(["--no-same-owner", "--no-same-permissions"]))?;
        fs::remove_file(&download)?;
        refuse_links(&unpacked)?;
        single_directory(&unpacked)?
    } else {
        let dir = unpacked.join(&asset.name);
        fs::create_dir(&dir)?;
        fs::rename(&download, dir.join(file_name))?;
        dir
    };
    fs::write(ready.join("kind"), format!("{}\n", asset.kind))?;
    stop_if_cancelled(cancel)?;
    let dest = models.join(&asset.name);
    let previous = staging.join("previous");
    let replacing = dest.exists();
    if replacing {
        fs::rename(&dest, &previous)?;
    }
    fs::rename(ready, &dest).inspect_err(|_| {
        // Put the old copy back rather than leave the user with neither.
        if replacing && let Err(e) = fs::rename(&previous, &dest) {
            eprintln!("yawp: could not restore the previous {}: {e}", asset.name);
        }
    })
}

/// Downloads with `curl`, HTTPS only even across redirects, giving up on a
/// server that stalls. Progress is the size of the growing file.
fn fetch(
    url: &str,
    to: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut child = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "30",
            "--speed-limit",
            "10240",
            "--speed-time",
            "60",
            "--silent",
            "--show-error",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::other(format!("cannot run curl: {e}")))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            // Killing an exited child only fails harmlessly; waiting reaps it either way.
            drop(child.kill());
            child.wait()?;
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            let mut message = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                stderr.read_to_string(&mut message)?;
            }
            return Err(io::Error::other(format!(
                "download failed: {}",
                message.trim()
            )));
        }
        progress(fs::metadata(to).map_or(0, |meta| meta.len()));
        thread::sleep(Duration::from_millis(100));
    }
}

fn sha256(path: &Path) -> io::Result<String> {
    let output = Command::new("sha256sum")
        .arg(path)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("sha256sum failed"));
    }
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("sha256sum printed nothing"))
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} failed: {}",
            command.get_program().display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// A model is plain files in directories. A link could point anywhere, so an
/// archive containing one is refused even though its checksum matched.
fn refuse_links(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(io::Error::other(format!(
                "the archive contains a link ({}); refused",
                entry.file_name().to_string_lossy()
            )));
        }
        if kind.is_dir() {
            refuse_links(&entry.path())?;
        }
    }
    Ok(())
}

/// A model archive holds exactly one top-level directory.
fn single_directory(dir: &Path) -> io::Result<PathBuf> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    match entries.as_slice() {
        [only] if fs::symlink_metadata(only)?.is_dir() => Ok(only.clone()),
        _ => Err(io::Error::other("unexpected archive layout")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacked_archives_with_links_are_refused() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-links-{}", std::process::id()));
        fs::create_dir_all(dir.join("model/inner"))?;
        fs::write(dir.join("model/inner/weights.onnx"), b"x")?;
        refuse_links(&dir)?;
        assert_eq!(single_directory(&dir)?, dir.join("model"));
        std::os::unix::fs::symlink("/etc", dir.join("model/inner/escape"))?;
        assert!(refuse_links(&dir).is_err());
        fs::remove_dir_all(&dir)?;
        fs::create_dir_all(&dir)?;
        std::os::unix::fs::symlink("/tmp", dir.join("model"))?;
        assert!(single_directory(&dir).is_err());
        fs::remove_dir_all(&dir)
    }

    #[test]
    fn leftovers_from_interrupted_runs_are_swept() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-sweep-{}", std::process::id()));
        for name in [
            ".fetch.parakeet-v2/unpacked",
            "parakeet-v3.removing",
            "parakeet-110m",
        ] {
            fs::create_dir_all(dir.join(name))?;
        }
        sweep(&dir)?;
        let left: Vec<_> = fs::read_dir(&dir)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<_>>()?;
        assert_eq!(left, ["parakeet-110m"]);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn every_offered_model_is_pinned_in_the_manifest() -> io::Result<()> {
        for model in MODELS {
            let asset = asset(model.name)?;
            assert_eq!(asset.kind, "parakeet");
            assert_eq!(asset.sha256.len(), 64);
            assert!(asset.url.starts_with("https://"));
            assert!(asset.bytes > 0);
        }
        assert_eq!(asset(DETECTOR)?.kind, "vad");
        assert!(asset("nonexistent").is_err());
        Ok(())
    }

    #[test]
    fn archives_must_hold_one_directory() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-models-{}", std::process::id()));
        fs::create_dir_all(dir.join("only"))?;
        assert_eq!(single_directory(&dir)?, dir.join("only"));
        fs::write(dir.join("stray"), "")?;
        assert!(single_directory(&dir).is_err());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn custom_models_discover_user_placed_families_only() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-custom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (name, kind) in [
            ("parakeet-110m", "parakeet"),
            ("silero-vad", "vad"),
            (".fetch.tmp", "whisper"),
            ("old.removing", "whisper"),
            ("indic-hi", "nemo_ctc"),
            ("cohere-nano", "cohere_transcribe"),
        ] {
            fs::create_dir_all(dir.join(name))?;
            fs::write(dir.join(name).join("kind"), format!("{kind}\n"))?;
        }
        fs::create_dir_all(dir.join("incomplete"))?;
        assert_eq!(
            custom_models_in(&dir),
            vec![
                CustomModel {
                    name: "cohere-nano".into(),
                    family: "cohere_transcribe".into(),
                },
                CustomModel {
                    name: "indic-hi".into(),
                    family: "nemo_ctc".into(),
                },
            ]
        );
        fs::remove_dir_all(dir)
    }
}
