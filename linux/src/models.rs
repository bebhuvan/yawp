//! The models yawp offers, and installing them: download over HTTPS with
//! `curl`, refuse anything whose SHA-256 differs from `assets.tsv`, unpack with
//! `tar` beside the destination, and move into place in one step. A model
//! directory holding a `kind` file is therefore complete and verified. What has
//! arrived of an unfinished download is kept for the next try (DECISIONS.md D87).
//! `scripts/fetch` follows the same rules for build inputs and datasets.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::paths;

/// A speech model as the app presents it. Figures come from DECISIONS.md D16.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    /// It writes nothing but English, so words can be compared by their English sound.
    pub english: bool,
}

pub const MODELS: [Model; 4] = [
    Model {
        name: "parakeet-110m",
        title: "Parakeet Fast",
        summary: "English · quickest and smallest · 2.7 % of words wrong",
        english: true,
    },
    Model {
        name: "parakeet-v2",
        title: "Parakeet Accurate",
        summary: "English · fewest mistakes, a little slower · 2.3 % of words wrong",
        english: true,
    },
    Model {
        name: "parakeet-v3",
        title: "Parakeet Multilingual",
        summary: "25 European languages, detected automatically",
        english: false,
    },
    Model {
        name: "nemotron-3.5",
        title: "Nemotron Streaming",
        summary: "40 languages including Hindi · live streaming, near-instant stop",
        english: false,
    },
];

/// The voice-activity model every speech model needs for live decoding.
pub const DETECTOR: &str = "silero-vad";

/// One language choice for `nemotron-3.5`. Every `code` is a verified key in
/// `encoder.int8.onnx`'s `prompt_dictionary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub label: &'static str,
}

pub const STREAMING_LANGUAGES: [Language; 49] = [
    Language {
        code: "auto",
        label: "Detect automatically",
    },
    Language {
        code: "ar",
        label: "Arabic",
    },
    Language {
        code: "bn-IN",
        label: "Bengali",
    },
    Language {
        code: "bg",
        label: "Bulgarian",
    },
    Language {
        code: "zh-CN",
        label: "Chinese (Simplified)",
    },
    Language {
        code: "zh-TW",
        label: "Chinese (Traditional)",
    },
    Language {
        code: "hr",
        label: "Croatian",
    },
    Language {
        code: "cs",
        label: "Czech",
    },
    Language {
        code: "da",
        label: "Danish",
    },
    Language {
        code: "nl",
        label: "Dutch",
    },
    Language {
        code: "en",
        label: "English",
    },
    Language {
        code: "et",
        label: "Estonian",
    },
    Language {
        code: "fi",
        label: "Finnish",
    },
    Language {
        code: "fr",
        label: "French",
    },
    Language {
        code: "de",
        label: "German",
    },
    Language {
        code: "el",
        label: "Greek",
    },
    Language {
        code: "gu-IN",
        label: "Gujarati",
    },
    Language {
        code: "he-IL",
        label: "Hebrew",
    },
    Language {
        code: "hi",
        label: "Hindi",
    },
    Language {
        code: "hu",
        label: "Hungarian",
    },
    Language {
        code: "id-ID",
        label: "Indonesian",
    },
    Language {
        code: "it",
        label: "Italian",
    },
    Language {
        code: "ja-JP",
        label: "Japanese",
    },
    Language {
        code: "kn-IN",
        label: "Kannada",
    },
    Language {
        code: "ko",
        label: "Korean",
    },
    Language {
        code: "lv",
        label: "Latvian",
    },
    Language {
        code: "lt",
        label: "Lithuanian",
    },
    Language {
        code: "ms-MY",
        label: "Malay",
    },
    Language {
        code: "ml-IN",
        label: "Malayalam",
    },
    Language {
        code: "mr-IN",
        label: "Marathi",
    },
    Language {
        code: "ne-NP",
        label: "Nepali",
    },
    Language {
        code: "no",
        label: "Norwegian",
    },
    Language {
        code: "fa-IR",
        label: "Persian",
    },
    Language {
        code: "pl",
        label: "Polish",
    },
    Language {
        code: "pt",
        label: "Portuguese",
    },
    Language {
        code: "pt-BR",
        label: "Portuguese (Brazil)",
    },
    Language {
        code: "ro",
        label: "Romanian",
    },
    Language {
        code: "ru",
        label: "Russian",
    },
    Language {
        code: "sk",
        label: "Slovak",
    },
    Language {
        code: "sl",
        label: "Slovenian",
    },
    Language {
        code: "es",
        label: "Spanish",
    },
    Language {
        code: "sv",
        label: "Swedish",
    },
    Language {
        code: "ta-IN",
        label: "Tamil",
    },
    Language {
        code: "te-IN",
        label: "Telugu",
    },
    Language {
        code: "th-TH",
        label: "Thai",
    },
    Language {
        code: "tr",
        label: "Turkish",
    },
    Language {
        code: "uk",
        label: "Ukrainian",
    },
    Language {
        code: "ur-PK",
        label: "Urdu",
    },
    Language {
        code: "vi-VN",
        label: "Vietnamese",
    },
];

pub fn model(name: &str) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.name == name)
}

/// Whether the user can pick a speech language for `model_name` in the UI.
#[must_use]
pub fn supports_language_choice(model_name: &str) -> bool {
    model_name == "nemotron-3.5"
}

/// Maps a POSIX or BCP-47 locale (such as `en_IN.UTF-8`, `hi-IN`, `zh-Hant-TW`,
/// `pt_BR`) to a code in [`STREAMING_LANGUAGES`], falling back to `"auto"`.
#[must_use]
pub fn default_language_for_locale(locale: &str) -> &'static str {
    let stripped = locale.trim().split(['.', '@']).next().unwrap_or_default();
    if stripped.is_empty()
        || stripped.eq_ignore_ascii_case("c")
        || stripped.eq_ignore_ascii_case("posix")
    {
        return "auto";
    }
    let parts: Vec<&str> = stripped
        .split(['_', '-'])
        .filter(|p| !p.is_empty())
        .collect();
    let Some(primary) = parts.first() else {
        return "auto";
    };
    let primary = primary.to_ascii_lowercase();
    let region = parts
        .iter()
        .skip(1)
        .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|p| p.to_ascii_uppercase());
    let simplified = parts.iter().skip(1).any(|p| p.eq_ignore_ascii_case("hans"));
    let traditional = parts.iter().skip(1).any(|p| p.eq_ignore_ascii_case("hant"));

    match primary.as_str() {
        "zh" => {
            if simplified {
                "zh-CN"
            } else if traditional || matches!(region.as_deref(), Some("TW" | "HK" | "MO")) {
                "zh-TW"
            } else {
                "zh-CN"
            }
        }
        "pt" => {
            if region.as_deref() == Some("BR") {
                "pt-BR"
            } else {
                "pt"
            }
        }
        "en" => "en",
        "hi" => "hi",
        "ar" => "ar",
        "bn" => "bn-IN",
        "bg" => "bg",
        "hr" => "hr",
        "cs" => "cs",
        "da" => "da",
        "nl" => "nl",
        "et" => "et",
        "fi" => "fi",
        "fr" => "fr",
        "de" => "de",
        "el" => "el",
        "gu" => "gu-IN",
        "he" | "iw" => "he-IL",
        "hu" => "hu",
        "id" | "in" => "id-ID",
        "it" => "it",
        "ja" => "ja-JP",
        "kn" => "kn-IN",
        "ko" => "ko",
        "lv" => "lv",
        "lt" => "lt",
        "ms" => "ms-MY",
        "ml" => "ml-IN",
        "mr" => "mr-IN",
        "ne" => "ne-NP",
        "no" | "nb" | "nn" => "no",
        "fa" => "fa-IR",
        "pl" => "pl",
        "ro" => "ro",
        "ru" => "ru",
        "sk" => "sk",
        "sl" => "sl",
        "es" => "es",
        "sv" => "sv",
        "ta" => "ta-IN",
        "te" => "te-IN",
        "th" => "th-TH",
        "tr" => "tr",
        "uk" => "uk",
        "ur" => "ur-PK",
        "vi" => "vi-VN",
        _ => "auto",
    }
}

/// Default streaming language from the desktop environment (`LC_ALL`, `LC_MESSAGES`, `LANG`).
#[must_use]
pub fn system_default_language() -> &'static str {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var)
            && !value.trim().is_empty()
        {
            return default_language_for_locale(&value);
        }
    }
    "auto"
}

/// Active language code for a language-selectable model: the user's choice,
/// or the system locale's default when unset.
#[must_use]
pub fn effective_language(configured: Option<&str>) -> String {
    configured
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| system_default_language().to_owned(), str::to_owned)
}

/// Whether `model_name` with `configured_language` writes English only, so
/// English sound-alike name matching (D86) is safe to apply.
#[must_use]
pub fn writes_english(model_name: &str, configured_language: Option<&str>) -> bool {
    if model(model_name).is_some_and(|m| m.english) {
        return true;
    }
    if supports_language_choice(model_name) {
        let lang = effective_language(configured_language);
        return lang == "en" || lang.starts_with("en-") || lang == "enGB";
    }
    false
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

/// One row of `assets.tsv`: an archive holding a whole model, or a single file of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetFile {
    pub sha256: String,
    pub bytes: u64,
    pub url: String,
}

/// The rows of `assets.tsv` that share a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub kind: String,
    pub files: Vec<AssetFile>,
}

impl Asset {
    /// How much there is to download.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }
}

/// Compiled into the binary, so the app needs no repository.
const MANIFEST: &str = include_str!("../../assets.tsv");

/// # Errors
/// When `name` is not in the manifest, or one of its rows is malformed.
pub fn asset(name: &str) -> io::Result<Asset> {
    let mut found: Option<Asset> = None;
    for line in MANIFEST.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.first() != Some(&name) {
            continue;
        }
        let [_, kind, sha256, bytes, url] = fields.as_slice() else {
            return Err(io::Error::other(format!(
                "malformed manifest row for {name}"
            )));
        };
        let file = AssetFile {
            sha256: (*sha256).to_owned(),
            bytes: bytes
                .parse()
                .map_err(|_| io::Error::other(format!("bad size for {name}")))?,
            url: (*url).to_owned(),
        };
        found
            .get_or_insert_with(|| Asset {
                name: name.to_owned(),
                kind: (*kind).to_owned(),
                files: Vec::new(),
            })
            .files
            .push(file);
    }
    found.ok_or_else(|| io::Error::other(format!("unknown model '{name}'")))
}

/// # Errors
/// When the models directory cannot be located.
pub fn installed(name: &str) -> io::Result<bool> {
    if !crate::settings::is_valid_model_name(name) {
        return Ok(false);
    }
    Ok(is_complete(&paths::models()?.join(name)))
}

/// Whether `dir` holds a whole model. After a power cut `kind` can be there without its text.
fn is_complete(dir: &Path) -> bool {
    fs::read_to_string(dir.join("kind")).is_ok_and(|kind| !kind.trim().is_empty())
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

/// Begins the name of a directory with what has arrived of a model. Not `.fetch.`,
/// which `scripts/fetch` and earlier versions of yawp clear away.
const PARTIAL: &str = ".partial.";

/// How much of `name` an unfinished download left here, for the next one to go on from.
pub fn arrived(name: &str) -> u64 {
    match (paths::models(), asset(name)) {
        (Ok(models), Ok(asset)) => arrived_in(&models, &asset),
        _ => 0,
    }
}

/// Only files the manifest still names count: each is stored under its checksum.
fn arrived_in(models: &Path, asset: &Asset) -> u64 {
    let dir = models.join(format!("{PARTIAL}{}", asset.name));
    asset
        .files
        .iter()
        .map(|file| fs::metadata(dir.join(&file.sha256)).map_or(0, |meta| meta.len()))
        .sum()
}

/// Deletes what an unfinished download of `name` left here.
///
/// # Errors
/// When it cannot be removed.
pub fn discard(name: &str) -> io::Result<()> {
    let models = paths::models()?;
    let doomed = models.join(format!("{name}.removing"));
    // Renamed first, so a download that begins meanwhile starts afresh.
    fs::rename(models.join(format!("{PARTIAL}{name}")), &doomed)?;
    fs::remove_dir_all(doomed)
}

/// Installs `name` (and the voice-activity model, if missing), reporting
/// progress as (bytes so far, bytes in total). Returns early once `cancel` is
/// set. After that or a failed download, the next install goes on from there.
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
    let total: u64 = wanted.iter().map(Asset::bytes).sum();
    let mut done = 0;
    for (i, asset) in wanted.iter().enumerate() {
        // Already here, so it counts from the start, though its turn comes later.
        let later: u64 = wanted[i + 1..]
            .iter()
            .map(|asset| arrived_in(&models, asset))
            .sum();
        let arrived = models.join(format!("{PARTIAL}{}", asset.name));
        fs::create_dir_all(&arrived)?;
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
            &arrived,
            &mut |bytes| {
                progress(done + bytes + later, total);
            },
            cancel,
        );
        let cleanup = fs::remove_dir_all(&staging);
        result?;
        cleanup?;
        fs::remove_dir_all(&arrived)?;
        done += asset.bytes();
    }
    progress(total, total);
    Ok(())
}

/// Holding the lock, staging directories and half-removed models are left
/// over from an interrupted run (up to half a gigabyte each): delete them. So is
/// what arrived of a file the manifest no longer names.
fn sweep(models: &Path) -> io::Result<()> {
    for entry in fs::read_dir(models)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if name
            .as_ref()
            .is_some_and(|name| name.starts_with(".fetch.") || name.ends_with(".removing"))
        {
            match fs::remove_dir_all(&path) {
                // A removal finishing on another thread got there first.
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else if let Some(name) = name.as_deref().and_then(|name| name.strip_prefix(PARTIAL)) {
            let pinned = asset(name).map_or_else(|_| Vec::new(), |asset| asset.files);
            for file in fs::read_dir(&path)? {
                let file = file?;
                if !pinned.iter().any(|pin| file.file_name() == *pin.sha256) {
                    fs::remove_file(file.path())?;
                }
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
    arrived: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut done = 0;
    for file in &asset.files {
        let download = arrived.join(&file.sha256);
        let held = fs::metadata(&download).map_or(0, |meta| meta.len());
        if held != file.bytes {
            fetch(
                &file.url,
                &download,
                &mut |bytes| progress(done + bytes),
                cancel,
            )?;
        }
        done += file.bytes;
        progress(done);
        if sha256(&download)? != file.sha256 {
            fs::remove_file(&download)?;
            return Err(io::Error::other(format!(
                "{}: the download does not match its recorded checksum and was discarded",
                asset.name
            )));
        }
        stop_if_cancelled(cancel)?;
    }
    let unpacked = staging.join("unpacked");
    let loose = unpacked.join(&asset.name);
    fs::create_dir(&unpacked)?;
    for file in &asset.files {
        let download = arrived.join(&file.sha256);
        let file_name = file_name(&file.url)
            .ok_or_else(|| io::Error::other(format!("bad URL for {}", asset.name)))?;
        if file_name.contains(".tar.") {
            run(Command::new("tar")
                .arg("-xf")
                .arg(&download)
                .arg("-C")
                .arg(&unpacked)
                .args(["--no-same-owner", "--no-same-permissions"]))?;
            fs::remove_file(&download)?;
            refuse_links(&unpacked)?;
        } else {
            fs::create_dir_all(&loose)?;
            fs::rename(&download, loose.join(file_name))?;
        }
    }
    let ready = single_directory(&unpacked)?;
    fs::write(ready.join("kind"), format!("{}\n", asset.kind))?;
    sync_all(&ready)?;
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

/// Forces every file in `dir` to the disk, so that a power cut after it is moved into
/// place cannot leave them empty.
fn sync_all(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            sync_all(&path)?;
        } else {
            fs::File::open(&path)?.sync_all()?;
        }
    }
    fs::File::open(dir)?.sync_all()
}

/// The last part of `url`, if it can be a file's name.
fn file_name(url: &str) -> Option<&str> {
    url.rsplit('/')
        .next()
        .filter(|name| !matches!(*name, "" | "." | "..") && !name.contains(['?', '#']))
}

/// Tells how long a download still takes from how fast it went lately: over the last
/// half to whole minute, as a connection's speed changes. The same as `Pace` on Android.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Seconds and bytes at two moments in the past, the older first.
    marks: [(f64, u64); 2],
}

impl Pace {
    const WINDOW: f64 = 30.0;
    /// Before this the speed is a guess.
    const SOONEST: f64 = 3.0;

    pub fn begin(now: f64, done: u64) -> Self {
        Self {
            marks: [(now, done); 2],
        }
    }

    /// Seconds left at time `now` with `done` of `total` bytes here, once that can be told.
    pub fn left(&mut self, now: f64, done: u64, total: u64) -> Option<f64> {
        if now - self.marks[1].0 >= Self::WINDOW {
            self.marks = [self.marks[1], (now, done)];
        }
        let (then, had) = self.marks[0];
        let (passed, came) = (now - then, done.saturating_sub(had));
        if passed < Self::SOONEST || came == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "an estimate")]
        let left = total.saturating_sub(done) as f64 * passed / came as f64;
        Some(left)
    }
}

/// How many tries in a row may bring nothing new: about four minutes with the rests in
/// between, or half a minute if the file never began to arrive.
const TRIES: u32 = 9;
const FIRST_TRIES: u32 = 5;
const LONGEST_REST: Duration = Duration::from_secs(60);

/// Downloads `url`, going on where it stopped when the connection drops. The
/// checksum still decides whether the file is right. curl's own `--retry` is no
/// use for this: it begins again at the first byte each time.
fn fetch(
    url: &str,
    to: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> io::Result<()> {
    let held = || fs::metadata(to).map_or(0, |meta| meta.len());
    let rest = |time: Duration| {
        let until = Instant::now() + time;
        while Instant::now() < until {
            stop_if_cancelled(cancel)?;
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    };
    persist(held, rest, || fetch_once(url, to, progress, cancel))
}

/// Repeats `attempt` until it succeeds, fails for good, or keeps failing without
/// anything new in what is `held`. Each such failure doubles the rest.
fn persist(
    held: impl Fn() -> u64,
    mut rest: impl FnMut(Duration) -> io::Result<()>,
    mut attempt: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let before = held();
    let mut most = before;
    let mut failures = 0;
    loop {
        let Err(error) = attempt() else { return Ok(()) };
        if matches!(
            error.kind(),
            io::ErrorKind::Interrupted
                | io::ErrorKind::PermissionDenied
                | io::ErrorKind::StorageFull
        ) {
            return Err(error);
        }
        if held() > most {
            most = held();
            failures = 0;
        }
        failures += 1;
        if failures >= if most == before { FIRST_TRIES } else { TRIES } {
            return Err(error);
        }
        rest(Duration::from_secs(1 << failures).min(LONGEST_REST))?;
    }
}

/// Downloads the rest of `to` with `curl`, HTTPS only even across redirects, giving up on
/// a server that stalls. Progress is the size of the growing file.
fn fetch_once(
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
            "--continue-at",
            "-",
            "--silent",
            "--show-error",
            "--write-out",
            "%{http_code}",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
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
            let mut answer = String::new();
            if let Some(mut stdout) = child.stdout.take() {
                stdout.read_to_string(&mut answer)?;
            }
            // Cut off after its last byte, so there is no rest to ask for. The checksum
            // tells whether it is the right file.
            if has_it_all(&answer) {
                return Ok(());
            }
            let kind = match status.code() {
                Some(22) if !passes(&answer) => io::ErrorKind::PermissionDenied,
                Some(23) => io::ErrorKind::StorageFull,
                // This server only sends whole files, so the next try begins again.
                Some(33) => {
                    fs::remove_file(to)?;
                    io::ErrorKind::Other
                }
                _ => io::ErrorKind::Other,
            };
            return Err(io::Error::new(kind, reason(&message)));
        }
        progress(fs::metadata(to).map_or(0, |meta| meta.len()));
        thread::sleep(Duration::from_millis(100));
    }
}

/// What went wrong in curl's own words, without its name and error number.
fn reason(message: &str) -> &str {
    let message = message.trim();
    message
        .strip_prefix("curl: (")
        .and_then(|rest| rest.split_once(") "))
        .map_or(message, |(_, reason)| reason)
}

/// Whether an HTTP answer to asking for the rest of a file means that there is none.
fn has_it_all(status: &str) -> bool {
    status == "416"
}

/// Whether an HTTP answer means "not now" and not "no".
fn passes(status: &str) -> bool {
    matches!(status, "408" | "429") || status.starts_with('5')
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
    use std::cell::Cell;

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
            ".partial.parakeet-v2",
        ] {
            fs::create_dir_all(dir.join(name))?;
        }
        // Half a download stays, unless the file it belongs to is no longer the pinned one.
        let accurate = asset("parakeet-v2")?;
        let partial = dir.join(".partial.parakeet-v2");
        fs::write(partial.join(&accurate.files[0].sha256), "half")?;
        fs::write(partial.join("f".repeat(64)), "replaced at its source")?;
        sweep(&dir)?;
        let mut left: Vec<_> = fs::read_dir(&dir)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<_>>()?;
        left.sort();
        assert_eq!(left, [".partial.parakeet-v2", "parakeet-110m"]);
        assert_eq!(fs::read_dir(&partial)?.count(), 1);
        assert_eq!(arrived_in(&dir, &accurate), 4);
        fs::remove_dir_all(dir)
    }

    /// What arrived before yawp was closed is used, and still has to match its checksum.
    #[test]
    fn an_install_goes_on_from_what_has_arrived() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-arrived-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (staging, arrived) = (dir.join(".fetch.m"), dir.join(".partial.m"));
        fs::create_dir_all(&arrived)?;
        let text = dir.join("text");
        fs::write(&text, "a 0\n")?;
        // Nothing listens there, so a file that is not used from disk fails.
        let asset = Asset {
            name: "m".into(),
            kind: "parakeet".into(),
            files: vec![AssetFile {
                sha256: sha256(&text)?,
                bytes: 4,
                url: "https://127.0.0.1:1/tokens.txt".into(),
            }],
        };
        let held = arrived.join(&asset.files[0].sha256);
        let run = || {
            let _ = fs::remove_dir_all(&staging);
            fs::create_dir_all(&staging)?;
            let mut seen = 0;
            let cancel = AtomicBool::new(false);
            let install = install_one(
                &asset,
                &dir,
                &staging,
                &arrived,
                &mut |bytes| seen = bytes,
                &cancel,
            );
            install.map(|()| seen)
        };
        fs::write(&held, "bad!")?;
        assert!(run().is_err());
        assert!(!held.exists(), "a wrong file must not be tried again");
        assert!(!dir.join("m").exists());

        // What a power cut right after an install left: `kind` was there, but empty.
        fs::create_dir_all(dir.join("m"))?;
        fs::write(dir.join("m/kind"), "")?;
        assert!(!is_complete(&dir.join("m")));

        fs::write(&held, "a 0\n")?;
        assert_eq!(run()?, 4);
        assert!(is_complete(&dir.join("m")));
        assert_eq!(fs::read_to_string(dir.join("m/tokens.txt"))?, "a 0\n");
        assert_eq!(fs::read_to_string(dir.join("m/kind"))?, "parakeet\n");
        fs::remove_dir_all(dir)
    }

    #[test]
    fn every_offered_model_is_pinned_in_the_manifest() -> io::Result<()> {
        for model in MODELS {
            let asset = asset(model.name)?;
            assert!(!matches!(asset.kind.as_str(), "vad" | "build" | "dataset"));
            for file in &asset.files {
                assert_eq!(file.sha256.len(), 64);
                assert!(file.url.starts_with("https://"));
                assert!(file.bytes > 0);
            }
        }
        assert_eq!(asset(DETECTOR)?.kind, "vad");
        assert!(asset("nonexistent").is_err());
        Ok(())
    }

    /// The engine's project replaces its release archives in place, which made every new
    /// install of these two fail its checksum. A commit's files cannot change.
    #[test]
    fn models_pinned_file_by_file_name_a_commit_and_hold_all_the_engine_needs() -> io::Result<()> {
        for name in ["parakeet-v2", "parakeet-v3", "nemotron-3.5"] {
            let asset = asset(name)?;
            let names: Vec<_> = asset
                .files
                .iter()
                .filter_map(|file| file_name(&file.url))
                .collect();
            for needed in [
                "encoder.int8.onnx",
                "decoder.int8.onnx",
                "joiner.int8.onnx",
                "tokens.txt",
            ] {
                assert!(names.contains(&needed), "{name} lacks {needed}");
            }
            for file in &asset.files {
                let commit = file
                    .url
                    .split_once("/resolve/")
                    .and_then(|(_, rest)| rest.split_once('/'))
                    .map(|(commit, _)| commit);
                assert!(
                    commit
                        .is_some_and(|c| c.len() == 40 && c.chars().all(|c| c.is_ascii_hexdigit())),
                    "{}",
                    file.url
                );
            }
        }
        Ok(())
    }

    #[test]
    fn a_download_cut_off_after_its_last_byte_is_whole() {
        assert!(has_it_all("416"));
        assert!(!has_it_all("404") && !has_it_all("503") && !has_it_all(""));
    }

    #[test]
    fn a_dropped_download_is_tried_again_but_not_forever_or_after_a_refusal() {
        // `arrives`: how many of the tries bring something new.
        let tries = |fails: u32, arrives: u32, kind: io::ErrorKind| {
            let tries = Cell::new(0);
            let mut rests = Duration::ZERO;
            let result = persist(
                || u64::from(tries.get().min(arrives)),
                |rest| {
                    rests += rest;
                    Ok(())
                },
                || {
                    tries.set(tries.get() + 1);
                    if tries.get() > fails {
                        Ok(())
                    } else {
                        Err(kind.into())
                    }
                },
            );
            (tries.get(), rests.as_secs(), result.is_ok())
        };
        assert_eq!(tries(3, 0, io::ErrorKind::Other), (4, 14, true));
        // Never began: soon over. Began and broke off: about four minutes of patience.
        assert_eq!(tries(99, 0, io::ErrorKind::Other), (5, 30, false));
        assert_eq!(tries(99, 1, io::ErrorKind::Other), (9, 242, false));
        // Many drops do not add up while every try brings more.
        assert_eq!(tries(50, 50, io::ErrorKind::Other), (51, 100, true));
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::StorageFull,
            io::ErrorKind::Interrupted,
        ] {
            assert_eq!(tries(99, 0, kind), (1, 0, false));
        }
        assert!(passes("503") && passes("429") && !passes("404") && !passes("403"));
    }

    #[test]
    fn the_time_left_follows_the_speed_of_the_last_minute() {
        // Half was here already: only what arrives now counts.
        let mut pace = Pace::begin(0.0, 500);
        assert_eq!(pace.left(1.0, 510, 1000), None);
        assert_eq!(pace.left(10.0, 600, 1000), Some(40.0));
        // It slows down to a tenth, and after a minute the early speed is forgotten.
        assert_eq!(pace.left(30.0, 800, 1000), Some(20.0));
        assert_eq!(pace.left(60.0, 830, 1000), Some(170.0));
        // Nothing arrives at all: no promise.
        let mut stalled = Pace::begin(0.0, 0);
        assert_eq!(stalled.left(20.0, 0, 1000), None);
    }

    #[test]
    fn a_failure_is_told_in_words() {
        let offline = "curl: (6) Could not resolve host: github.com\n";
        assert_eq!(reason(offline), "Could not resolve host: github.com");
        assert_eq!(reason("anything else"), "anything else");
    }

    #[test]
    fn a_url_gives_a_plain_file_name_or_nothing() {
        assert_eq!(file_name("https://a.b/c/tokens.txt"), Some("tokens.txt"));
        for bad in ["https://a.b/c/", "https://a.b/..", "https://a.b/x?y=/z?"] {
            assert_eq!(file_name(bad), None, "{bad}");
        }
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

    #[test]
    fn locale_maps_to_verified_streaming_language_codes() {
        for (locale, expected) in [
            ("en_IN.UTF-8", "en"),
            ("en_US.UTF-8", "en"),
            ("en-GB", "en"),
            ("hi_IN.UTF-8", "hi"),
            ("ja_JP.UTF-8", "ja-JP"),
            ("zh_TW.UTF-8", "zh-TW"),
            ("zh-Hant-HK", "zh-TW"),
            ("zh-Hant-CN", "zh-TW"),
            ("zh-Hans-HK", "zh-CN"),
            ("zh-Hans-TW", "zh-CN"),
            ("zh-Hans-MO", "zh-CN"),
            ("zh_CN.UTF-8", "zh-CN"),
            ("pt_BR.UTF-8", "pt-BR"),
            ("pt_PT.UTF-8", "pt"),
            ("ta_IN", "ta-IN"),
            ("iw_IL", "he-IL"),
            ("in_ID", "id-ID"),
            ("C.UTF-8", "auto"),
            ("POSIX", "auto"),
            ("", "auto"),
            ("xx_XX", "auto"),
        ] {
            let code = default_language_for_locale(locale);
            assert_eq!(code, expected, "locale={locale}");
            assert!(
                STREAMING_LANGUAGES.iter().any(|l| l.code == code),
                "resolved code {code} missing from STREAMING_LANGUAGES"
            );
        }
    }

    #[test]
    fn writes_english_tracks_model_and_streaming_language() {
        assert!(writes_english("parakeet-110m", None));
        assert!(writes_english("parakeet-v2", None));
        assert!(!writes_english("parakeet-v3", None));
        assert!(writes_english("nemotron-3.5", Some("en")));
        assert!(writes_english("nemotron-3.5", Some("en-GB")));
        assert!(!writes_english("nemotron-3.5", Some("hi")));
        assert!(!writes_english("nemotron-3.5", Some("auto")));
    }
}
