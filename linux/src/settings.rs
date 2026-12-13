//! The user's choices, kept in `$XDG_CONFIG_HOME/yawp/settings.json`.
//! A missing file or field means the default. A file that cannot be understood
//! is reported and left untouched, never silently replaced.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::save;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Name of the installed model to transcribe with.
    pub model: String,
    /// How long dictations stay in history.
    pub keep: Keep,
    /// Show the small recording pill at the top of the screen.
    pub indicator: bool,
    /// Silence, in seconds, that ends a phrase and starts its decoding.
    pub pause_seconds: f32,
    /// Decoder threads (DECISIONS.md D16).
    pub threads: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: "parakeet-110m".into(),
            keep: Keep::Month,
            indicator: true,
            pause_seconds: 0.4,
            threads: 4,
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
        let settings: Self = serde_json::from_str(&text).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", path.display()),
            )
        })?;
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

    fn check(&self) -> Result<(), String> {
        let (low, high) = PAUSE_RANGE;
        if !(low..=high).contains(&self.pause_seconds) {
            return Err(format!("pause_seconds must be {low} to {high}"));
        }
        let (low, high) = THREAD_RANGE;
        if !(low..=high).contains(&self.threads) {
            return Err(format!("threads must be {low} to {high}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("yawp-settings-{}-{name}", std::process::id()))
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
        fs::remove_file(path)
    }

    #[test]
    fn saved_settings_load_back_unchanged() -> io::Result<()> {
        let path = temp("round.json");
        let settings = Settings {
            model: "parakeet-v2".into(),
            keep: Keep::Forever,
            indicator: false,
            pause_seconds: 0.8,
            threads: 6,
        };
        settings.save(&path)?;
        assert_eq!(Settings::load(&path)?, settings);
        fs::remove_file(path)
    }
}
