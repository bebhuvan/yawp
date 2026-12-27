use std::collections::HashMap;

/// Turns raw model output into what gets typed: whitespace collapsed per line
/// (preserving explicit newlines from spoken commands), and one trailing space
/// so back-to-back dictations read as separate words.
/// Returns an empty string when nothing was said, so nothing is typed.
#[must_use]
pub fn for_typing(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 1);
    let mut has_content = false;
    for (line_idx, line) in raw.split('\n').enumerate() {
        let trimmed: Vec<&str> = line.split_whitespace().collect();
        if line_idx > 0 && has_content {
            out.push('\n');
        }
        if !trimmed.is_empty() {
            for (word_idx, word) in trimmed.iter().enumerate() {
                if word_idx > 0 {
                    out.push(' ');
                }
                out.push_str(word);
            }
            has_content = true;
        }
    }
    if !has_content {
        return String::new();
    }
    if !out.ends_with('\n') {
        out.push(' ');
    }
    out
}

/// Applies deterministic, zero-latency spoken formatting and editing commands:
/// - `"new paragraph"` -> blank line (`\n\n`)
/// - `"new line"` -> line break (`\n`)
/// - `"scratch that"` -> drops the preceding clause back to the last sentence
///   boundary or newline
///
/// Optionally strips common English filler words (`um`, `uh`, `er`, `hmm`).
#[must_use]
pub fn apply_spoken_commands(text: &str, drop_fillers: bool) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        if i + 1 < words.len() {
            let a = fold(words[i]);
            let b = fold(words[i + 1]);
            if a == "new" && b == "paragraph" {
                trim_trailing_breaks(&mut out);
                if !out.is_empty() {
                    out.push("\n\n".into());
                }
                i += 2;
                continue;
            }
            if a == "new" && b == "line" {
                trim_trailing_breaks(&mut out);
                if !out.is_empty() {
                    out.push("\n".into());
                }
                i += 2;
                continue;
            }
            if a == "scratch" && b == "that" {
                scratch_previous_clause(&mut out);
                i += 2;
                continue;
            }
        }
        if drop_fillers && is_filler(&fold(words[i])) {
            i += 1;
            continue;
        }
        out.push(words[i].to_owned());
        i += 1;
    }
    trim_trailing_breaks(&mut out);
    join_tokens(&out)
}

/// Sounds that are not words, removed when the user asks for it.
pub const FILLERS: [&str; 7] = ["um", "umm", "uh", "uhh", "er", "erm", "hmm"];

fn is_filler(word: &str) -> bool {
    FILLERS.contains(&word)
}

fn is_break(token: &str) -> bool {
    token == "\n" || token == "\n\n"
}

fn trim_trailing_breaks(tokens: &mut Vec<String>) {
    while tokens.last().is_some_and(|t| is_break(t)) {
        tokens.pop();
    }
}

/// Removes the most recent clause back to the previous sentence-ending
/// punctuation or line break. If the most recent token is a line or paragraph
/// break, removes only that break instead of crossing into the prior line.
fn scratch_previous_clause(tokens: &mut Vec<String>) {
    if tokens.last().is_some_and(|last| is_break(last)) {
        tokens.pop();
        return;
    }
    while let Some(last) = tokens.pop() {
        if is_break(&last) {
            tokens.push(last);
            break;
        }
        if tokens
            .last()
            .is_some_and(|prev| prev.ends_with(['.', '?', '!', '।']) || is_break(prev))
        {
            break;
        }
    }
}

fn join_tokens(tokens: &[String]) -> String {
    let mut out = String::new();
    for token in tokens {
        if is_break(token) {
            out.push_str(token);
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(token);
        }
    }
    out
}

/// Precompiled word/phrase replacement rules, indexed by their first folded
/// token and ordered longest-first within each bucket so applying them across
/// lines or dictations avoids re-parsing and re-sorting on every call.
#[derive(Debug, Default)]
pub struct Replacements {
    by_first: HashMap<String, Vec<(Vec<String>, String)>>,
}

impl Replacements {
    #[must_use]
    pub fn new(rules: &[(String, String)]) -> Self {
        let mut by_first: HashMap<String, Vec<(Vec<String>, String)>> = HashMap::new();
        for (from, to) in rules {
            let tokens: Vec<String> = from.split_whitespace().map(fold).collect();
            // A rule of only punctuation would match every lone dash or dot.
            if tokens.is_empty() || tokens.iter().any(String::is_empty) {
                continue;
            }
            by_first
                .entry(tokens[0].clone())
                .or_default()
                .push((tokens, to.trim().to_owned()));
        }
        for bucket in by_first.values_mut() {
            bucket.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        }
        Self { by_first }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_first.is_empty()
    }

    /// Replaces whole words or phrases on a single line, collapsing runs of whitespace
    /// to single spaces.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return String::new();
        }
        if self.by_first.is_empty() {
            return words.join(" ");
        }
        let folded: Vec<String> = words.iter().map(|word| fold(word)).collect();
        let mut out: Vec<String> = Vec::with_capacity(words.len());
        let mut i = 0;
        while i < words.len() {
            let found = self.by_first.get(&folded[i]).and_then(|bucket| {
                bucket.iter().find(|(from, _)| {
                    folded.len() - i >= from.len()
                        && from
                            .iter()
                            .zip(&folded[i..])
                            .all(|(want, have)| want == have)
                })
            });
            if let Some((from, to)) = found {
                let last = words[i + from.len() - 1];
                let before = &words[i][..words[i].len() - words[i].trim_start_matches(edge).len()];
                let after = &last[last.trim_end_matches(edge).len()..];
                // An empty replacement removes the words with their punctuation.
                if !to.is_empty() {
                    out.push(format!("{before}{to}{after}"));
                }
                i += from.len();
            } else {
                out.push(words[i].to_owned());
                i += 1;
            }
        }
        out.join(" ")
    }

    /// Applies replacements to each `\n`-delimited line while preserving line breaks.
    #[must_use]
    pub fn apply_multiline(&self, text: &str) -> String {
        if self.by_first.is_empty() {
            return text.to_owned();
        }
        text.split('\n')
            .map(|line| self.apply(line))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Replaces whole words or phrases, matched without regard to case or to
/// punctuation around them: with `("handy hex", "Handy, Hex")`, "handy hex?"
/// becomes "Handy, Hex?". Longer phrases win over shorter ones. The result has
/// single spaces between words.
#[must_use]
pub fn replace_words(text: &str, rules: &[(String, String)]) -> String {
    Replacements::new(rules).apply(text)
}

/// Punctuation around a word, not part of it. Keeps letters, digits, and
/// Indic word-internal marks (virama/halant, nukta, ZWJ/ZWNJ) that Rust's
/// `is_alphanumeric` excludes, while still treating danda (`।`, `॥`) and
/// ordinary punctuation as edges.
fn edge(c: char) -> bool {
    !c.is_alphanumeric() && !is_indic_word_mark(c)
}

fn is_indic_word_mark(c: char) -> bool {
    matches!(
        c,
        '\u{093C}' // Devanagari nukta
        | '\u{094D}' // Devanagari virama
        | '\u{09BC}' // Bengali nukta
        | '\u{09CD}' // Bengali virama
        | '\u{0A3C}' // Gurmukhi nukta
        | '\u{0A4D}' // Gurmukhi virama
        | '\u{0ABC}' // Gujarati nukta
        | '\u{0ACD}' // Gujarati virama
        | '\u{0B3C}' // Oriya nukta
        | '\u{0B4D}' // Oriya virama
        | '\u{0BCD}' // Tamil virama (pulli)
        | '\u{0C4D}' // Telugu virama
        | '\u{0CCD}' // Kannada virama
        | '\u{0D4D}' // Malayalam virama
        | '\u{200C}' // ZWNJ
        | '\u{200D}' // ZWJ
    )
}

/// A word as compared: punctuation around it removed, lower case.
pub(crate) fn fold(word: &str) -> String {
    trimmed(word).to_lowercase()
}

/// `word` without the punctuation around it.
pub(crate) fn trimmed(word: &str) -> &str {
    word.trim_matches(edge)
}

#[cfg(test)]
mod tests {
    use super::{apply_spoken_commands, for_typing, replace_words};

    #[test]
    fn collapses_whitespace_preserving_explicit_newlines() {
        assert_eq!(for_typing("  Hello,   world. "), "Hello, world. ");
        assert_eq!(
            for_typing("  First line.\n\n  Second   line. "),
            "First line.\n\nSecond line. "
        );
    }

    #[test]
    fn spoken_commands_insert_breaks_scratch_clauses_and_drop_fillers() {
        assert_eq!(
            apply_spoken_commands("Hello world. New paragraph Second thought.", false),
            "Hello world.\n\nSecond thought."
        );
        assert_eq!(
            apply_spoken_commands("Line one new line line two", false),
            "Line one\nline two"
        );
        assert_eq!(
            apply_spoken_commands("First sentence. Wrong idea scratch that Right idea.", false),
            "First sentence. Right idea."
        );
        assert_eq!(
            apply_spoken_commands("Um so uh I think hmm yes", true),
            "so I think yes"
        );
        assert_eq!(
            apply_spoken_commands("Um so I think", false),
            "Um so I think"
        );
    }

    #[test]
    fn scratch_that_does_not_cross_new_paragraph_or_new_line_boundaries() {
        assert_eq!(
            apply_spoken_commands("Hello world. New paragraph scratch that", false),
            "Hello world."
        );
        assert_eq!(
            apply_spoken_commands("Hello world new line scratch that", false),
            "Hello world"
        );
        assert_eq!(
            apply_spoken_commands(
                "Hello world. New paragraph scratch that Next sentence.",
                false
            ),
            "Hello world. Next sentence."
        );
        assert_eq!(
            apply_spoken_commands(
                "Hello world. New paragraph wrong phrase scratch that right phrase.",
                false
            ),
            "Hello world.\n\nright phrase."
        );
    }

    #[test]
    fn silence_types_nothing() {
        assert_eq!(for_typing(""), "");
        assert_eq!(for_typing(" \t\n"), "");
    }

    #[test]
    fn keeps_non_latin_text_intact() {
        assert_eq!(for_typing("नमस्ते  दुनिया"), "नमस्ते दुनिया ");
    }

    fn rules(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
            .collect()
    }

    #[test]
    fn replaces_whole_words_in_any_case_keeping_punctuation() {
        let rules = rules(&[("hex", "Hex"), ("bhuvan", "Bhuvanesh")]);
        assert_eq!(
            replace_words("Try hex, HEX and hexagon. Bhuvan?", &rules),
            "Try Hex, Hex and hexagon. Bhuvanesh?"
        );
    }

    #[test]
    fn phrases_match_across_words_and_longer_ones_win() {
        let rules = rules(&[("handy", "Handy"), ("handy hex", "Handy, Hex")]);
        assert_eq!(
            replace_words("check handy hex. handy too", &rules),
            "check Handy, Hex. Handy too"
        );
    }

    #[test]
    fn empty_rules_and_text_change_nothing_but_spacing() {
        assert_eq!(replace_words("  two   words ", &[]), "two words");
        assert_eq!(replace_words("", &rules(&[("a", "b")])), "");
        assert_eq!(replace_words("keep it", &rules(&[("  ", "x")])), "keep it");
        assert_eq!(replace_words("a - b", &rules(&[("-", "x")])), "a - b");
    }

    #[test]
    fn a_replacement_can_remove_a_word() {
        let rules = rules(&[("um", "")]);
        assert_eq!(replace_words("um so we go", &rules), "so we go");
        assert_eq!(replace_words("So, um, we go", &rules), "So, we go");
    }

    #[test]
    fn indic_virama_stays_part_of_word_while_danda_is_punctuation() {
        let rules = rules(&[("सत्", "सत्य"), ("தமிழ்", "தமிழ்நாடு")]);
        assert_eq!(replace_words("सत्।", &rules), "सत्य।");
        assert_eq!(replace_words("தமிழ்,", &rules), "தமிழ்நாடு,");
    }

    #[test]
    fn indic_combining_marks_stay_part_of_word_while_dandas_are_edges() {
        assert_eq!(super::trimmed("है"), "है");
        assert_eq!(super::trimmed("हो"), "हो");
        assert_ne!(super::fold("है"), super::fold("हो"));
        assert_eq!(super::trimmed("माँ"), "माँ");
        assert_eq!(super::trimmed("हिंदी"), "हिंदी");
        assert_eq!(super::trimmed("।प्रातः॥"), "प्रातः");
        let rules = rules(&[("नमस्ते", "Namaste")]);
        assert_eq!(replace_words("नमस्ते।", &rules), "Namaste।");
        assert_eq!(replace_words("नमस्ते॥", &rules), "Namaste॥");
        assert_eq!(super::trimmed("☺️"), "");
        assert_eq!(super::trimmed("a\u{0301}"), "a");
        assert_eq!(super::trimmed("ดี"), "ดี");
        assert_eq!(super::trimmed("ดู"), "ดู");
        assert_ne!(super::fold("ดี"), super::fold("ดู"));
    }
}
