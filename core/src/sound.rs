//! Writes a word of the vocabulary where the model spelled it another way that sounds
//! the same, in English (DECISIONS.md D86). `core/SoundAlike.kt` in the Android app
//! holds the same rules.
//!
//! Adapted from Hex's `src/dictation/sound_alike.rs` (<https://github.com/anomalyco/hex>,
//! MIT, Copyright (c) 2026 Christopher Langton; `licenses/hex.txt`). Text alone cannot
//! tell what was said, so only what the model shows it guessed at is changed:
//!
//! - A **name**, a capitalized word of three or more letters, replaces a word that the
//!   model capitalized in mid-sentence and that sounds the same with at most two edits
//!   ("Zeroda" for "Zerodha"), or that only differs in interchangeable spellings
//!   ("Karthick" for "Karthik").
//! - A **compound**, a word with a capital inside or a lowercase one of six or more
//!   letters, replaces two or three words that spell it when joined ("open code" for
//!   `OpenCode`).
//!
//! Hex also corrects names at the start of a sentence, and compounds that only sound
//! right. In 1.2 million words of ordinary English that made "Any" into "Anna" and
//! "way and" into "wayland", so neither is done here.
//!
//! Vocabulary with anything but the letters A to Z, or digits in a compound, is left out.

use std::collections::{HashMap, HashSet};

use crate::correction::is_common;

/// Most edits between a heard word and the one it sounds like.
const MAX_EDITS: usize = 2;
/// Shortest compound without a capital: "into" and "maybe" are ordinary words.
const LONG_COMPOUND: usize = 6;
/// Most words joined into one compound.
const MAX_SPAN: usize = 3;

/// The names and compounds of a vocabulary, made ready to be looked for.
#[derive(Debug, Default)]
pub struct SoundAlike {
    /// Every entry in lowercase: what is spelled like one of them is right already.
    listed: HashSet<String>,
    names: Vec<Term>,
    by_folded: HashMap<String, Vec<usize>>,
    by_sound: HashMap<Sound, Vec<usize>>,
    /// Lowercase compound letters -> preferred spelling (first listed wins).
    compounds: HashMap<String, String>,
}

#[derive(Debug)]
struct Term {
    text: String,
    letters: String,
    folded: String,
    sound: Sound,
}

impl Term {
    fn new(text: &str) -> Self {
        let letters = text.to_ascii_lowercase();
        Self {
            text: text.to_owned(),
            folded: folded(&letters),
            sound: Sound::of(&letters),
            letters,
        }
    }
}

impl SoundAlike {
    #[must_use]
    pub fn new(vocabulary: &[String]) -> Self {
        let mut this = Self::default();
        for text in vocabulary.iter().map(|text| text.trim()) {
            this.listed.insert(text.to_lowercase());
            let has = |kind: fn(&char) -> bool| text.chars().any(|c| kind(&c));
            let lower = has(char::is_ascii_lowercase);
            if text.len() >= 3
                && text.chars().all(|c| c.is_ascii_alphabetic())
                && text.starts_with(|c: char| c.is_ascii_uppercase())
                && lower
            {
                let idx = this.names.len();
                let term = Term::new(text);
                this.by_folded
                    .entry(term.folded.clone())
                    .or_default()
                    .push(idx);
                this.by_sound
                    .entry(term.sound.clone())
                    .or_default()
                    .push(idx);
                this.names.push(term);
            }
            let capital_inside = lower && text.chars().skip(1).any(|c| c.is_ascii_uppercase());
            if text.len() >= 4
                && text.chars().all(|c| c.is_ascii_alphanumeric())
                && (capital_inside
                    || (!has(char::is_ascii_uppercase) && text.len() >= LONG_COMPOUND))
            {
                this.compounds
                    .entry(text.to_ascii_lowercase())
                    .or_insert_with(|| text.to_owned());
            }
        }
        this
    }

    /// `text` with the vocabulary's spelling where it sounds the same.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        if self.names.is_empty() && self.compounds.is_empty() {
            return text.to_owned();
        }
        let words = words(text);
        let mut out = String::with_capacity(text.len());
        let (mut copied, mut i) = (0, 0);
        while i < words.len() {
            let found = self
                .compound_at(&words, i, text)
                .or_else(|| self.name_at(&words, i, text).map(|term| (term, 1)));
            let Some((term, span)) = found else {
                i += 1;
                continue;
            };
            out.push_str(&text[copied..words[i].start]);
            out.push_str(term);
            // What follows the stem, such as "'s", stays.
            copied = words[i + span - 1].stem_end();
            i += span;
        }
        out.push_str(&text[copied..]);
        out
    }

    /// The compound that the two or three words at `i` spell, and how many they are.
    fn compound_at(&self, words: &[Word], i: usize, text: &str) -> Option<(&str, usize)> {
        (2..=MAX_SPAN).rev().find_map(|span| {
            let group = words.get(i..i + span)?;
            let joinable = group.iter().all(|word| !word.locked)
                && group
                    .windows(2)
                    .all(|pair| matches!(&text[pair[0].stem_end()..pair[1].start], " " | "-"));
            if !joinable {
                return None;
            }
            let glued: String = group.iter().map(|w| w.stem.to_ascii_lowercase()).collect();
            let term = self.compounds.get(&glued)?;
            Some((term.as_str(), span))
        })
    }

    /// The name that the word at `i` should be spelled as.
    fn name_at(&self, words: &[Word], i: usize, text: &str) -> Option<&str> {
        let word = &words[i];
        if word.locked
            || word.stem.len() < 3
            || !word.stem.chars().all(|c| c.is_ascii_alphabetic())
            || !word.capitalized()
            || !word.stem.chars().any(|c| c.is_ascii_lowercase())
            || self.lists(word.stem)
            || is_common(&word.stem.to_ascii_lowercase())
        {
            return None;
        }
        // A capital says nothing there: "Any" and "Grow" would become "Anna" and "Groww".
        if opens_sentence(word.start, text) {
            return None;
        }
        // Nor in a title, such as "A Study in Scarlet", but there the spelling still does.
        let in_title =
            i > 0 && words[i - 1].capitalized() && !opens_sentence(words[i - 1].start, text);
        let heard = word.stem.to_ascii_lowercase();
        let spelling = folded(&heard);
        if let Some(indices) = self.by_folded.get(&spelling) {
            return nearest(indices.iter().map(|&idx| (&self.names[idx], 0)))
                .map(|(term, _)| term.text.as_str());
        }
        if in_title {
            return None;
        }
        let sound = Sound::of(&heard);
        let indices = self.by_sound.get(&sound)?;
        nearest(indices.iter().filter_map(|&idx| {
            let term = &self.names[idx];
            edits(&heard, &term.letters, MAX_EDITS).map(|edits| (term, 1 + edits))
        }))
        .map(|(term, _)| term.text.as_str())
    }

    fn lists(&self, stem: &str) -> bool {
        self.listed.contains(&stem.to_lowercase())
    }
}

/// The term with the lowest rank; none when two different ones share it.
fn nearest<'a>(found: impl Iterator<Item = (&'a Term, usize)>) -> Option<(&'a Term, usize)> {
    let mut best: Option<(&Term, usize)> = None;
    let mut tied = false;
    for (term, rank) in found {
        match best {
            Some((other, lowest)) if rank >= lowest => {
                tied |= rank == lowest && term.text != other.text;
            }
            _ => (best, tied) = (Some((term, rank)), false),
        }
    }
    best.filter(|_| !tied)
}

struct Word<'a> {
    start: usize,
    /// Without "'s".
    stem: &'a str,
    /// Part of an address, a path or an identifier, which is never changed.
    locked: bool,
}

impl Word<'_> {
    fn stem_end(&self) -> usize {
        self.start + self.stem.len()
    }

    fn capitalized(&self) -> bool {
        self.stem.starts_with(char::is_uppercase)
    }
}

/// The runs of letters, digits and apostrophes in `text` that start with a letter,
/// without contractions such as "don't".
fn words(text: &str) -> Vec<Word<'_>> {
    let apostrophe = |c: char| matches!(c, '\'' | '’');
    let part = |c: char| c.is_alphanumeric() || apostrophe(c);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find(part).map(|at| from + at) {
        let end = text[start..]
            .find(|c| !part(c))
            .map_or(text.len(), |at| start + at);
        from = end;
        let raw = text[start..end].trim_end_matches(apostrophe);
        let stem = raw
            .strip_suffix("'s")
            .or_else(|| raw.strip_suffix("’s"))
            .unwrap_or(raw);
        if stem.starts_with(char::is_alphabetic) && !stem.contains(apostrophe) {
            found.push(Word {
                start,
                stem,
                locked: joined_up(text, start, end),
            });
        }
    }
    found
}

/// Whether a mark ties the word at `start..end` to what is next to it, as in
/// "example.com" or `snake_case`. A full stop before a space ties nothing.
fn joined_up(text: &str, start: usize, end: usize) -> bool {
    let ties = |c: char| "/\\@_.:#=~*&+<>".contains(c);
    let mut after = text[end..].chars();
    text[..start].ends_with(ties)
        || (after.next().is_some_and(ties) && after.next().is_some_and(|c| !c.is_whitespace()))
}

/// Whether nothing but spaces, quotes and brackets is between `at` and the start of the
/// text or the end of a sentence.
fn opens_sentence(at: usize, text: &str) -> bool {
    text[..at]
        .trim_end_matches([' ', '\t', '"', '“', '”', '\'', '‘', '('])
        .chars()
        .next_back()
        .is_none_or(|c| ".!?…:\n".contains(c))
}

fn is_vowel(c: u8) -> bool {
    b"aeiou".contains(&c)
}

/// Evens out what English names spell either way: "ph" and "f", "ck" and "k", a final
/// "ey", "ie" or "ee" and "i", a silent "h", doubled letters.
fn folded(letters: &str) -> String {
    let mut even = letters
        .replace("ph", "f")
        .replace("chr", "kr")
        .replace("ck", "k");
    if let Some(rest) = even.strip_prefix("ai") {
        even = format!("a{rest}");
    }
    let bytes = even.as_bytes();
    let hard_and_soft: String = even
        .char_indices()
        .map(|(i, c)| match (c, bytes.get(i + 1)) {
            ('c', Some(b'e' | b'i' | b'y')) => 's',
            ('c', next) if next != Some(&b'h') => 'k',
            _ => c,
        })
        .collect();
    let mut even = hard_and_soft.replace("ae", "e");
    if even.len() > 3 && ["ey", "ie", "ee"].iter().any(|end| even.ends_with(end)) {
        even.truncate(even.len() - 2);
        even.push('i');
    }
    let even = even.replace('y', "i");
    let bytes = even.as_bytes();
    let mut kept = String::with_capacity(even.len());
    for (i, c) in even.char_indices() {
        if c == 'h' && i > 0 {
            let vowel_follows = bytes.get(i + 1).is_some_and(|c| is_vowel(*c));
            let before = bytes[i - 1];
            if (is_vowel(before) && !vowel_follows) || b"gkrdbjw".contains(&before) {
                continue;
            }
        }
        if !kept.ends_with(c) {
            kept.push(c);
        }
    }
    kept
}

/// Roughly how a word sounds: the consonants of Metaphone (Lawrence Philips, 1990) with
/// "b" and "p", "d" and "t" kept apart, the first vowel, whether a vowel ends it, and the
/// number of syllables.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Sound {
    consonants: String,
    first_vowel: &'static str,
    ends_on_vowel: bool,
    syllables: usize,
}

impl Sound {
    fn of(letters: &str) -> Self {
        let all: Vec<u8> = letters.bytes().filter(u8::is_ascii_lowercase).collect();
        let vowel = |(i, c): (usize, &u8)| is_vowel(*c) || (*c == b'y' && i > 0);
        // Which letters are vowels, without a silent "h" at the end.
        let mut w = all.as_slice();
        let vowels: Vec<bool> = w.iter().enumerate().map(vowel).collect();
        let start = vowels.iter().position(|v| *v).unwrap_or(w.len());
        let length = vowels[start..].iter().take_while(|v| **v).count();
        let first_vowel = vowel_sound(&w[start..start + length]);

        if let [rest @ .., before, b'h'] = w
            && !rest.is_empty()
            && is_vowel(*before)
        {
            w = &w[..w.len() - 1];
        }
        let vowels = &vowels[..w.len()];
        let mut syllables = (0..w.len())
            .filter(|&i| vowels[i] && (i == 0 || !vowels[i - 1]))
            .count();
        let mut ends_on_vowel = w.last().is_some_and(|c| b"aiouy".contains(c));
        if let [rest @ .., before, b'e'] = w {
            ends_on_vowel = is_vowel(*before);
            // The "e" of "code" is silent.
            if !rest.is_empty() && !is_vowel(*before) && syllables > 1 {
                syllables -= 1;
            }
        }
        Self {
            consonants: consonants(all.clone()),
            first_vowel,
            ends_on_vowel,
            syllables,
        }
    }
}

/// The sound of a group of vowels, by its first two letters.
fn vowel_sound(group: &[u8]) -> &'static str {
    match group {
        [b'a', b'u' | b'w', ..] => "o",
        [b'o', b'i' | b'y', ..] => "oi",
        [b'o', b'u' | b'w', ..] => "ou",
        [b'o', b'o', ..] | [b'u', ..] => "u",
        [b'y', b'a' | b'i' | b'o', ..] | [b'i' | b'y', ..] => "i",
        [b'a', ..] => "a",
        [b'e', ..] => "e",
        [b'o', ..] => "o",
        _ => "",
    }
}

fn consonants(mut w: Vec<u8>) -> String {
    match w.as_slice() {
        [b'k' | b'g' | b'p', b'n', ..] | [b'a', b'e', ..] | [b'w', b'r', ..] => {
            w.remove(0);
        }
        [b'x', ..] => w[0] = b's',
        _ => {}
    }
    if w.starts_with(b"wh") {
        w.remove(1);
    }
    w.dedup_by(|b, a| a == b && *a != b'c');

    let mut out = String::new();
    for (i, &c) in w.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| w[i]);
        let next = w.get(i + 1).copied();
        let after = w.get(i + 2).copied();
        let vowel = |c: Option<u8>| c.is_some_and(|c| is_vowel(c) || c == b'y');
        let soft = |c: Option<u8>| matches!(c, Some(b'e' | b'i' | b'y'));
        let hushed = next == Some(b'i') && matches!(after, Some(b'a' | b'o'));
        let sound = match c {
            _ if is_vowel(c) || (c == b'y' && i > 0) => {
                if i > 0 {
                    continue;
                }
                char::from(c)
            }
            b'b' if before == Some(b'm') && next.is_none() => continue,
            b'c' if next == Some(b'h') && (before == Some(b's') || after == Some(b'r')) => 'k',
            b'c' if next == Some(b'h') || (next == Some(b'i') && after == Some(b'a')) => 'x',
            b'c' if soft(next) && before == Some(b's') => continue,
            b'c' if soft(next) => 's',
            b'c' | b'q' => 'k',
            b'd' if next == Some(b'g') && soft(after) => 'j',
            // Silent in "night", "sign" and "edge".
            b'g' if next == Some(b'h') && after.is_some() && !vowel(after) => continue,
            b'g' if next == Some(b'n') && after.is_none() => continue,
            b'g' if soft(next) && before == Some(b'd') => continue,
            b'g' if soft(next) => 'j',
            b'h' if before.is_some_and(|c| b"cspgt".contains(&c)) => continue,
            b'h' if i > 0 && !vowel(next) => continue,
            b'k' if before == Some(b'c') => continue,
            b'p' if next == Some(b'h') => 'f',
            b's' if next == Some(b'h') || hushed => 'x',
            b't' if hushed => 'x',
            b't' if next == Some(b'h') => '0',
            b't' if next == Some(b'c') && after == Some(b'h') => continue,
            b'w' | b'y' if !vowel(next) => continue,
            b'x' => {
                if !out.ends_with('k') {
                    out.push('k');
                }
                's'
            }
            b'z' => 's',
            _ => char::from(c),
        };
        if !out.ends_with(sound) {
            out.push(sound);
        }
    }
    out
}

/// Letters to insert, delete, change or swap to get from `a` to `b`; none past `limit`.
fn edits(a: &str, b: &str, limit: usize) -> Option<usize> {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let cols = b.len() + 1;
    let mut prev2 = vec![0; cols];
    let mut prev1: Vec<usize> = (0..cols).collect();
    let mut curr = vec![0; cols];
    for i in 1..=a.len() {
        curr[0] = i;
        for j in 1..=b.len() {
            let changed = prev1[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = changed.min(prev1[j] + 1).min(curr[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(prev2[j - 2] + 1);
            }
            curr[j] = least;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    Some(prev1[b.len()]).filter(|edits| *edits <= limit)
}

#[cfg(test)]
mod tests {
    use super::SoundAlike;

    fn heard(text: &str) -> String {
        let vocabulary = [
            "Yawp",
            "Zerodha",
            "Bhuvan",
            "Karthik",
            "OpenCode",
            "kubectl",
            "Bengaluru",
            "UPI",
            "Anna",
        ];
        SoundAlike::new(&vocabulary.map(String::from)).apply(text)
    }

    #[test]
    fn a_name_that_sounds_the_same_is_spelled_as_listed() {
        for (text, wanted) in [
            ("I work at Zeroda now.", "I work at Zerodha now."),
            (
                "Ask Buvan's team, or Karthick.",
                "Ask Bhuvan's team, or Karthik.",
            ),
            ("Open Yap, then speak.", "Open Yawp, then speak."),
            (
                "Try open code or Open-Code today.",
                "Try OpenCode or OpenCode today.",
            ),
            ("Run kube ctl on it.", "Run kubectl on it."),
            (
                "I met Venkat Karthick there.",
                "I met Venkat Karthik there.",
            ),
        ] {
            assert_eq!(heard(text), wanted);
        }
    }

    #[test]
    fn ordinary_words_are_left_alone() {
        for text in [
            "Yawn. I gave a yawn, a big Yawn, and a yap.",
            "Yap is how a sentence can start. Karthick too. Yep, said the Young One.",
            "He will open the code, and the open door coded it. The open core is open.",
            "Is there Any other? Only Will knows.",
            "We met on Monday in Bangalore with Kathy and Bevan.",
            "See zeroda.com, @Zeroda and my_Zeroda, or C:\\Zeroda.",
            "Don't. It's Parakeet's, isn't it?",
            "UPI, Yawp and Zerodha are right already.\n\nNaïve café, नमस्ते।",
            "",
        ] {
            assert_eq!(heard(text), text);
        }
    }

    #[test]
    fn two_names_that_fit_equally_leave_the_word_alone() {
        let both = ["Stacey", "Stacie"].map(String::from);
        assert_eq!(SoundAlike::new(&both).apply("I met Stacy."), "I met Stacy.");
        let one = ["Stacey"].map(String::from);
        assert_eq!(SoundAlike::new(&one).apply("I met Stacy."), "I met Stacey.");
    }

    #[test]
    fn without_a_vocabulary_nothing_changes() {
        assert_eq!(SoundAlike::new(&[]).apply("I met Stacy."), "I met Stacy.");
    }
}
