//! What yawp remembers of a dictation, how history is searched, and the formats
//! it exports to. Pure functions only: storing history is the platform's job.

use std::{fmt::Write as _, ops::Range};

use serde::{Deserialize, Serialize};

/// One finished dictation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dictation {
    /// Unique within one history and never reused.
    pub id: u64,
    /// When it finished, in seconds since 1970-01-01 UTC.
    pub at: i64,
    /// Length of the recording.
    pub seconds: f32,
    /// The model that transcribed it.
    pub model: String,
    pub text: String,
    /// Starred dictations are kept however old they are.
    #[serde(default)]
    pub starred: bool,
}

/// A search typed by the user: every word must appear, in any order and case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        Self {
            words: typed.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    #[must_use]
    pub fn matches(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.words.iter().all(|word| text.contains(word.as_str()))
    }

    /// Byte ranges of `text` to highlight, sorted and never overlapping.
    #[must_use]
    pub fn highlights(&self, text: &str) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = Vec::new();
        for word in &self.words {
            let word: Vec<char> = word.chars().collect();
            for (start, _) in text.char_indices() {
                if let Some(end) = match_at(text, start, &word) {
                    found.push(start..end);
                }
            }
        }
        found.sort_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(found.len());
        for range in found {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        merged
    }
}

/// Where a case-insensitive match of `word` (already lowercase) starting at
/// `start` ends, if there is one.
fn match_at(text: &str, start: usize, word: &[char]) -> Option<usize> {
    let mut wanted = word.iter().peekable();
    for (offset, c) in text[start..].char_indices() {
        for lower in c.to_lowercase() {
            if wanted.next() != Some(&lower) {
                return None;
            }
        }
        if wanted.peek().is_none() {
            return Some(start + offset + c.len_utf8());
        }
    }
    None
}

/// File formats history can be exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
    Json,
    Csv,
}

impl Format {
    pub const ALL: [Self; 4] = [Self::Markdown, Self::Text, Self::Json, Self::Csv];

    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Json => "json",
            Self::Csv => "csv",
        }
    }

    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.extension().eq_ignore_ascii_case(extension))
    }
}

/// Renders `items` in `format`. `time` formats a timestamp for people; the
/// platform supplies it so exports use the user's own time zone.
///
/// # Errors
/// Only if JSON serialisation fails, which plain strings and numbers cannot cause.
pub fn export(
    items: &[Dictation],
    format: Format,
    time: &dyn Fn(i64) -> String,
) -> Result<String, serde_json::Error> {
    let mut out = String::new();
    // Writing to a String cannot fail; the results are discarded knowingly.
    match format {
        Format::Text => {
            for item in items {
                let _ = write!(out, "{}\n{}\n\n", time(item.at), item.text);
            }
        }
        Format::Markdown => {
            out.push_str("# Dictations\n");
            for item in items {
                let star = if item.starred { " ★" } else { "" };
                let _ = write!(out, "\n## {}{star}\n\n{}\n", time(item.at), item.text);
            }
        }
        Format::Json => {
            let rows: Vec<_> = items
                .iter()
                .map(|item| {
                    serde_json::json!({
                        "time": time(item.at),
                        "unix_time": item.at,
                        "seconds": item.seconds,
                        "model": item.model,
                        "starred": item.starred,
                        "text": item.text,
                    })
                })
                .collect();
            out = serde_json::to_string_pretty(&rows)?;
            out.push('\n');
        }
        Format::Csv => {
            out.push_str("time,seconds,model,starred,text\r\n");
            for item in items {
                let _ = write!(
                    out,
                    "{},{:.1},{},{},{}\r\n",
                    csv_field(&time(item.at)),
                    item.seconds,
                    csv_field(&item.model),
                    item.starred,
                    csv_field(&item.text)
                );
            }
        }
    }
    Ok(out)
}

/// Quotes a CSV field (RFC 4180). A field a spreadsheet would run as a formula
/// gets a leading apostrophe, so opening an export can never execute anything.
fn csv_field(value: &str) -> String {
    let guard = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", value.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, text: &str, starred: bool) -> Dictation {
        Dictation {
            id,
            at: 1_765_600_000 + i64::try_from(id).unwrap_or(0),
            seconds: 2.5,
            model: "parakeet-110m".into(),
            text: text.into(),
            starred,
        }
    }

    #[test]
    fn every_word_must_match_in_any_order_and_case() {
        let query = Query::new("  Meeting   NOTES ");
        assert!(query.matches("notes from the meeting"));
        assert!(!query.matches("notes from the call"));
        assert!(Query::new("").is_empty());
        assert!(Query::new("").matches("anything"));
    }

    #[test]
    fn highlights_are_merged_and_land_on_character_boundaries() {
        let query = Query::new("ca cat");
        assert_eq!(query.highlights("Cat café"), vec![0..3, 4..6]);
        let accented = Query::new("CAFÉ");
        let text = "un café";
        let ranges = accented.highlights(text);
        assert_eq!(ranges, vec![3..8]);
        assert_eq!(&text[ranges[0].clone()], "café");
    }

    #[test]
    fn formats_round_trip_through_their_extensions() {
        for format in Format::ALL {
            assert_eq!(Format::from_extension(format.extension()), Some(format));
        }
        assert_eq!(Format::from_extension("MD"), Some(Format::Markdown));
        assert_eq!(Format::from_extension("exe"), None);
    }

    #[test]
    fn exports_carry_text_time_and_stars() {
        let items = [item(1, "hello world", true), item(2, "second", false)];
        let time = |at: i64| format!("T{at}");
        let markdown = export(&items, Format::Markdown, &time).unwrap_or_default();
        assert!(markdown.contains("## T1765600001 ★\n\nhello world\n"));
        let text = export(&items, Format::Text, &time).unwrap_or_default();
        assert_eq!(text, "T1765600001\nhello world\n\nT1765600002\nsecond\n\n");
        let json = export(&items, Format::Json, &time).unwrap_or_default();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
        assert_eq!(parsed[0]["text"], "hello world");
        assert_eq!(parsed[1]["starred"], false);
    }

    #[test]
    fn csv_quotes_fields_and_defuses_formulas() {
        let items = [item(1, "=HYPERLINK(\"x\")", false)];
        let csv = export(&items, Format::Csv, &|_| "now".into()).unwrap_or_default();
        assert_eq!(
            csv,
            "time,seconds,model,starred,text\r\n\"now\",2.5,\"parakeet-110m\",false,\"'=HYPERLINK(\"\"x\"\")\"\r\n"
        );
    }
}
