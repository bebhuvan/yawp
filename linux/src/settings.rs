//! The user's choices, kept in `$XDG_CONFIG_HOME/yawp/settings.json`.
//! A missing file or field means the default. A file that cannot be understood
//! is reported and copied aside before the defaults take its place.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    save,
    transform::{self, TransformBackend, TransformPreset},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent user preferences serialized to settings.json"
)]
pub struct Settings {
    /// Name of the installed model to transcribe with.
    pub model: String,
    /// Speech language override for language-selectable models (such as `nemotron-3.5`).
    /// `None` follows the system locale (falling back to `"auto"`).
    pub language: Option<String>,
    /// How long dictations stay in history.
    pub keep: Keep,
    /// Show the small recording pill at the top of the screen.
    pub indicator: bool,
    /// Silence, in seconds, that ends a phrase and starts its decoding.
    pub pause_seconds: f32,
    /// Decoder threads (DECISIONS.md D16).
    pub threads: u16,
    /// Light, dark, or whatever the desktop uses.
    pub appearance: Appearance,
    /// Words the model gets wrong, and what to write instead.
    pub replacements: Vec<Replacement>,
    /// Personal vocabulary (names, places, terms) the speech model listens for
    /// and Auto-clean spells right.
    pub vocabulary: Vec<String>,
    /// Automatically clean finished dictations with the configured AI backend.
    pub auto_clean: bool,
    /// The microphone's name; `None` follows the system default.
    pub microphone: Option<String>,
    /// A soft sound when recording starts and stops.
    pub sounds: bool,
    /// Interpret spoken commands (`new paragraph`, `new line`, `scratch that`).
    pub spoken_commands: bool,
    /// Drop common English filler words (`um`, `uh`, `er`, `hmm`).
    pub drop_fillers: bool,
    /// Folder for plain-Markdown long-form Pages (`None` = `~/Documents/yawp`).
    /// Point directly at an Obsidian vault subfolder for instant integration.
    pub pages_dir: Option<String>,
    /// On-demand AI Polish backend (BYOK HTTP or local CLI pipe).
    pub transform: TransformBackend,
    /// Reusable plain-text Polish presets.
    pub presets: Vec<TransformPreset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Match the desktop",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// Whole words or phrases matching `from`, in any case, become `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: "parakeet-110m".into(),
            language: None,
            keep: Keep::Month,
            indicator: true,
            pause_seconds: 0.8,
            threads: 4,
            appearance: Appearance::System,
            replacements: Vec::new(),
            vocabulary: Vec::new(),
            auto_clean: false,
            microphone: None,
            sounds: true,
            spoken_commands: true,
            drop_fillers: false,
            pages_dir: None,
            transform: TransformBackend::default(),
            presets: transform::default_presets(),
        }
    }
}

pub const PAUSE_RANGE: (f32, f32) = (0.2, 2.0);
pub const THREAD_RANGE: (u16, u16) = (1, 16);

/// How long history keeps a dictation. Starred ones are always kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    Nothing,
    Day,
    Week,
    Month,
    Year,
    Forever,
}

impl Keep {
    pub const ALL: [Self; 6] = [
        Self::Nothing,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Year,
        Self::Forever,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Nothing => "Don't keep history",
            Self::Day => "One day",
            Self::Week => "One week",
            Self::Month => "One month",
            Self::Year => "One year",
            Self::Forever => "Forever",
        }
    }

    /// Oldest a dictation may be, in seconds; `None` keeps everything.
    pub fn max_age(self) -> Option<i64> {
        const DAY: i64 = 24 * 60 * 60;
        match self {
            Self::Nothing => Some(0),
            Self::Day => Some(DAY),
            Self::Week => Some(7 * DAY),
            Self::Month => Some(30 * DAY),
            Self::Year => Some(365 * DAY),
            Self::Forever => None,
        }
    }
}

impl Settings {
    /// # Errors
    /// When the file exists but cannot be read, parsed, or holds out-of-range values.
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut settings: Self = serde_json::from_str(&text).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", path.display()),
            )
        })?;
        settings.replace_retired_model();
        settings.check().map_err(|problem| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {problem}", path.display()),
            )
        })?;
        Ok(settings)
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        json.push('\n');
        save::replace(path, json.as_bytes())
    }

    /// What is heard when the vocabulary's `word` is said, besides the word itself: the
    /// replacements that write exactly it (DECISIONS.md D85).
    pub fn heard_as<'a>(&'a self, word: &'a str) -> impl Iterator<Item = &'a str> {
        self.replacements
            .iter()
            .filter(move |r| r.to == word)
            .map(|r| r.from.as_str())
    }

    /// The replacements that belong to no word in the vocabulary.
    pub fn loose_replacements(&self) -> impl Iterator<Item = &Replacement> {
        self.replacements
            .iter()
            .filter(|r| !self.vocabulary.contains(&r.to))
    }

    /// Whether `heard` is already replaced by `word`.
    pub fn writes(&self, word: &str, heard: &str) -> bool {
        self.heard_as(word)
            .any(|from| from.to_lowercase() == heard.to_lowercase())
    }

    /// Puts `word` in the vocabulary, and has it written wherever one of `heard` is heard.
    /// A word that is there already keeps its spelling.
    pub fn remember(&mut self, word: &str, heard: &[String]) {
        let known = self
            .vocabulary
            .iter()
            .find(|known| known.to_lowercase() == word.to_lowercase());
        let word = if let Some(known) = known {
            known.clone()
        } else {
            self.vocabulary.push(word.to_owned());
            word.to_owned()
        };
        for from in heard.iter().filter(|from| **from != word) {
            self.replace_with(from, &word);
        }
    }

    /// Has `to` written wherever `from` is heard, instead of what was written before.
    pub fn replace_with(&mut self, from: &str, to: &str) {
        self.replacements
            .retain(|r| r.from.to_lowercase() != from.to_lowercase());
        self.replacements.push(Replacement {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }

    /// Takes `word` out of the vocabulary, with what it is heard as.
    pub fn forget(&mut self, word: &str) {
        self.vocabulary.retain(|known| known != word);
        self.replacements.retain(|r| r.to != word);
    }

    /// The first default clean-up model was withdrawn by its provider in 2026 and
    /// now answers every request with an error.
    fn replace_retired_model(&mut self) {
        if let TransformBackend::OpenAiCompatible {
            base_url, model, ..
        } = &mut self.transform
            && base_url.contains("openrouter.ai")
            && model == "google/gemini-2.5-flash"
        {
            transform::DEFAULT_MODEL.clone_into(model);
        }
    }

    fn check(&self) -> Result<(), String> {
        if !is_valid_model_name(&self.model) {
            return Err("model name must be a single folder name without '/' or '..'".into());
        }
        if let Some(lang) = &self.language
            && (lang.trim().is_empty() || lang.contains('\0'))
        {
            return Err("language must not be blank or contain NUL".into());
        }
        let (low, high) = PAUSE_RANGE;
        if !(low..=high).contains(&self.pause_seconds) {
            return Err(format!("pause_seconds must be {low} to {high}"));
        }
        let (low, high) = THREAD_RANGE;
        if !(low..=high).contains(&self.threads) {
            return Err(format!("threads must be {low} to {high}"));
        }
        if self.replacements.iter().any(|r| r.from.trim().is_empty()) {
            return Err("a replacement has nothing to replace".into());
        }
        Ok(())
    }
}

/// Whether `model` is a safe single-segment directory name under `models/`.
#[must_use]
pub fn is_valid_model_name(model: &str) -> bool {
    !model.is_empty()
        && model == model.trim()
        && !model.starts_with('.')
        && !model.contains("..")
        && !model.contains('/')
        && !model.contains('\\')
        && !model.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("yawp-settings-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_retired_clean_up_model_is_replaced_on_loading() -> io::Result<()> {
        let path = temp("retired.json");
        let mut old = Settings::default();
        if let TransformBackend::OpenAiCompatible { model, .. } = &mut old.transform {
            *model = "google/gemini-2.5-flash".into();
        }
        old.save(&path)?;
        assert_eq!(Settings::load(&path)?, Settings::default());
        fs::remove_file(path)
    }

    #[test]
    fn missing_file_and_fields_mean_defaults() -> io::Result<()> {
        assert_eq!(Settings::load(&temp("absent.json"))?, Settings::default());
        let path = temp("partial.json");
        fs::write(&path, r#"{"keep": "week", "someday": 1}"#)?;
        let settings = Settings::load(&path)?;
        assert_eq!(settings.keep, Keep::Week);
        assert_eq!(settings.model, Settings::default().model);
        fs::remove_file(path)
    }

    #[test]
    fn broken_or_out_of_range_files_are_reported() -> io::Result<()> {
        let path = temp("broken.json");
        fs::write(&path, "{not json")?;
        assert!(Settings::load(&path).is_err());
        fs::write(&path, r#"{"threads": 0}"#)?;
        assert!(Settings::load(&path).is_err());
        for bad in ["../../etc", "../foo", "a/b", "a\\b", ".hidden", "", "  "] {
            let json = serde_json::json!({ "model": bad }).to_string();
            fs::write(&path, json)?;
            assert!(
                Settings::load(&path).is_err(),
                "model '{bad}' must be rejected"
            );
        }
        for bad in ["", "  ", "\0", "en\0hi"] {
            let json = serde_json::json!({ "language": bad }).to_string();
            fs::write(&path, json)?;
            assert!(
                Settings::load(&path).is_err(),
                "language '{bad:?}' must be rejected"
            );
        }
        fs::remove_file(path)
    }

    /// A settings file from before a word held its mishearings, in the format still used.
    fn taught() -> serde_json::Result<Settings> {
        serde_json::from_str(
            r#"{"vocabulary": ["Bhuvan", "Yawp"], "replacements": [
                {"from": "EAP", "to": "Yawp"}, {"from": "my address", "to": "12 Main Street"},
                {"from": "yap", "to": "Yawp"}, {"from": "basically", "to": ""}]}"#,
        )
    }

    #[test]
    fn older_words_and_replacements_are_joined_when_they_belong_together() -> io::Result<()> {
        let settings = taught()?;
        assert_eq!(
            settings.heard_as("Yawp").collect::<Vec<_>>(),
            ["EAP", "yap"]
        );
        assert_eq!(settings.heard_as("Bhuvan").count(), 0);
        let loose: Vec<_> = settings.loose_replacements().map(|r| &r.from).collect();
        assert_eq!(loose, ["my address", "basically"]);
        Ok(())
    }

    #[test]
    fn remembering_a_word_adds_it_once_with_what_is_heard() -> io::Result<()> {
        let mut settings = taught()?;
        settings.remember("Karthik", &["car thick".into(), "Karthik".into()]);
        assert_eq!(settings.vocabulary, ["Bhuvan", "Yawp", "Karthik"]);
        assert_eq!(
            settings.heard_as("Karthik").collect::<Vec<_>>(),
            ["car thick"]
        );
        // Known in another case: it keeps its spelling, and gains the mishearing.
        settings.remember("yawp", &["yop".into(), "eap".into()]);
        assert_eq!(settings.vocabulary, ["Bhuvan", "Yawp", "Karthik"]);
        assert_eq!(
            settings.heard_as("Yawp").collect::<Vec<_>>(),
            ["yap", "yop", "eap"]
        );
        // What is heard belongs to one word only.
        settings.remember("Bhuvan", &["yop".into()]);
        assert_eq!(
            settings.heard_as("Yawp").collect::<Vec<_>>(),
            ["yap", "eap"]
        );
        assert_eq!(settings.check(), Ok(()));
        Ok(())
    }

    #[test]
    fn forgetting_a_word_forgets_what_it_is_heard_as() -> io::Result<()> {
        let mut settings = taught()?;
        settings.forget("Yawp");
        assert_eq!(settings.vocabulary, ["Bhuvan"]);
        let left: Vec<_> = settings.replacements.iter().map(|r| &r.from).collect();
        assert_eq!(left, ["my address", "basically"]);
        Ok(())
    }

    #[test]
    fn saved_settings_load_back_unchanged() -> io::Result<()> {
        let path = temp("round.json");
        let settings = Settings {
            model: "parakeet-v2".into(),
            language: Some("en".into()),
            keep: Keep::Forever,
            indicator: false,
            pause_seconds: 0.8,
            threads: 6,
            appearance: Appearance::Dark,
            replacements: vec![Replacement {
                from: "handy hex".into(),
                to: "Handy, Hex".into(),
            }],
            vocabulary: vec!["Bhuvan".into(), "Bengaluru".into()],
            auto_clean: true,
            microphone: Some("USB Microphone".into()),
            sounds: false,
            spoken_commands: false,
            drop_fillers: true,
            pages_dir: Some("/tmp/obsidian-vault/Voice".into()),
            transform: TransformBackend::Cli {
                command: "gemini -p \"$YAWP_INSTRUCTION\"".into(),
            },
            presets: transform::default_presets(),
        };
        settings.save(&path)?;
        assert_eq!(Settings::load(&path)?, settings);
        fs::remove_file(path)
    }
}
