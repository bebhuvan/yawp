//! Finds a misheard name in what the user changed after dictating, so that it can
//! be offered for the word list (DECISIONS.md D85). `core/Corrections.kt` in the
//! Android app holds the same rules.

use crate::text::{fold, trimmed};

/// The word the user put in, and what had been heard instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub heard: String,
    pub word: String,
}

/// A page as it was when words were spoken into it: the text around them, and them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub before: String,
    pub spoken: String,
    pub after: String,
}

/// How alike two words must sound, by their spelling. "EAP" and "Yawp" are at 0.72.
const ALIKE: f64 = 0.64;

/// Longer changes than this are rewriting, not correcting, and slow to compare.
const MOST_CELLS: usize = 300_000;

/// Words that are never offered, on either side: replacing them everywhere would
/// spoil ordinary sentences. Kept strictly sorted for `binary_search`.
const COMMON: &[&str] = &[
    "a", "about", "after", "all", "also", "always", "am", "an", "and", "any", "are", "as", "at",
    "back", "be", "because", "been", "before", "being", "but", "by", "can", "could", "day", "did",
    "do", "does", "down", "each", "even", "every", "few", "first", "for", "from", "get", "go",
    "going", "good", "got", "had", "has", "have", "he", "hello", "her", "here", "hers", "hi",
    "him", "his", "how", "i", "if", "in", "into", "is", "it", "its", "just", "know", "last", "let",
    "like", "little", "look", "made", "make", "many", "may", "me", "mean", "might", "mine", "more",
    "most", "much", "must", "my", "need", "new", "next", "no", "not", "now", "of", "off", "ok",
    "okay", "old", "on", "once", "one", "only", "or", "other", "our", "ours", "out", "over", "own",
    "people", "please", "put", "really", "right", "said", "same", "say", "see", "she", "should",
    "so", "some", "still", "such", "sure", "take", "than", "thank", "thanks", "that", "the",
    "their", "theirs", "them", "then", "there", "these", "they", "thing", "think", "this", "those",
    "though", "through", "time", "to", "today", "too", "two", "under", "up", "us", "use", "used",
    "very", "want", "was", "way", "we", "well", "were", "what", "when", "where", "which", "while",
    "who", "whom", "whose", "why", "will", "with", "work", "would", "yes", "yet", "you", "your",
    "yours",
];

/// The names and terms the user has corrected in `passage`, which now reads `now`,
/// in reading order.
///
/// Only a single word that looks like a name counts, one with a capital or a digit, in
/// place of one or two that sound like it. A sentence that was reworded gives nothing.
#[must_use]
pub fn corrections(passage: &Passage, now: &str) -> Vec<Correction> {
    let mut old = words(&passage.before);
    let first = old.len();
    old.extend(words(&passage.spoken));
    let spoken = first..old.len();
    old.extend(words(&passage.after));
    let new = words(now);

    let mut found: Vec<Correction> = Vec::new();
    for (was, is) in changes(&old, &new) {
        // A change that reaches beyond the spoken words is not about them.
        if was.start < spoken.start || was.end > spoken.end {
            continue;
        }
        let (was, is) = (&old[was], &new[is]);
        let pairs: Vec<(&[&str], &str)> = if was.len() == is.len() {
            was.chunks(1).zip(is.iter().copied()).collect()
        } else if was.len() == 2 && is.len() == 1 {
            vec![(was, is[0])]
        } else {
            continue;
        };
        for correction in pairs
            .into_iter()
            .filter_map(|(heard, word)| correction(heard, word))
        {
            if !found.contains(&correction) {
                found.push(correction);
            }
        }
    }
    found
}

/// The words of `text` without the punctuation around them, as replacements match them.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(trimmed)
        .filter(|word| !word.is_empty())
        .collect()
}

type Span = std::ops::Range<usize>;

/// The runs of words that differ, as places in `old` and in `new`.
fn changes(old: &[&str], new: &[&str]) -> Vec<(Span, Span)> {
    let same = |(a, b): &(&&str, &&str)| a == b;
    let head = old.iter().zip(new).take_while(same).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(same)
        .count();
    let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let width = new.len() + 1;
    if (old.len() + 1).saturating_mul(width) > MOST_CELLS {
        return Vec::new();
    }

    // The longest common run of words from each place to the end.
    let mut common = vec![0_u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i * width + j] = if old[i] == new[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }

    let mut found = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut from_i, mut from_j) = (0, 0);
    loop {
        let ended = i == old.len() && j == new.len();
        let matches = i < old.len() && j < new.len() && old[i] == new[j];
        if ended || matches {
            if from_i < i && from_j < j {
                found.push((head + from_i..head + i, head + from_j..head + j));
            }
            if ended {
                return found;
            }
            i += 1;
            j += 1;
            (from_i, from_j) = (i, j);
        } else if j == new.len()
            || (i < old.len() && common[(i + 1) * width + j] >= common[i * width + j + 1])
        {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// `heard` corrected to `word`, if that is worth remembering.
fn correction(heard: &[&str], word: &str) -> Option<Correction> {
    let heard = heard.join(" ");
    let (heard, word) = match (possessive(&heard), possessive(word)) {
        (Some(heard), Some(word)) => (heard, word),
        (None, None) => (heard.as_str(), word),
        _ => return None,
    };
    let (sounded, meant) = (fold(heard).replace(' ', ""), fold(word));
    if sounded.chars().count() < 2 || meant.chars().count() < 2 {
        return None;
    }
    let worth_it = if sounded == meant {
        // "github" to "GitHub". A capital at the front alone is mostly a sentence that now
        // starts there. "Git Hub" to "Github" joins two words, which is always worth it.
        heard.contains(' ') || word.chars().skip(1).any(char::is_uppercase)
    } else {
        word.chars().any(char::is_alphabetic)
            && word.chars().any(|c| c.is_uppercase() || c.is_numeric())
            && !is_common(&meant)
            && !heard.split(' ').any(|part| is_common(&fold(part)))
            && alike(&sounded, &meant) >= ALIKE
    };
    worth_it.then(|| Correction {
        heard: heard.to_owned(),
        word: word.to_owned(),
    })
}

/// `word` without its "'s"; `None` when it has none.
fn possessive(word: &str) -> Option<&str> {
    word.strip_suffix("'s")
        .or_else(|| word.strip_suffix("’s"))
        .filter(|rest| !rest.is_empty())
}

/// Whether `word`, in lowercase, is too ordinary to be taken for a name.
pub(crate) fn is_common(word: &str) -> bool {
    COMMON.binary_search(&word).is_ok()
}

/// Jaro-Winkler similarity, 0 to 1: shared letters in nearly the same order, with more
/// weight on how the words begin.
fn alike(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let reach = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut taken = vec![false; b.len()];
    let mut from_a = Vec::new();
    for (i, letter) in a.iter().enumerate() {
        let near = i.saturating_sub(reach)..b.len().min(i + reach + 1);
        if let Some(j) = near.into_iter().find(|&j| !taken[j] && b[j] == *letter) {
            taken[j] = true;
            from_a.push(*letter);
        }
    }
    if from_a.is_empty() {
        return 0.0;
    }
    let from_b = b.iter().zip(&taken).filter(|(_, taken)| **taken);
    let moved = from_a
        .iter()
        .zip(from_b)
        .filter(|(a, (b, _))| a != b)
        .count();
    let start = a.iter().zip(&b).take(4).take_while(|(a, b)| a == b).count();
    let count = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    let shared = count(from_a.len());
    let jaro = (shared / count(a.len())
        + shared / count(b.len())
        + (shared - count(moved) / 2.0) / shared)
        / 3.0;
    jaro + count(start) * 0.1 * (1.0 - jaro)
}

#[cfg(test)]
mod tests {
    use super::{Correction, Passage, alike, corrections};

    fn found(spoken: &str, now: &str) -> Vec<(String, String)> {
        found_in("", spoken, "", now)
    }

    fn found_in(before: &str, spoken: &str, after: &str, now: &str) -> Vec<(String, String)> {
        let passage = Passage {
            before: before.into(),
            spoken: spoken.into(),
            after: after.into(),
        };
        corrections(&passage, now)
            .into_iter()
            .map(|Correction { heard, word }| (heard, word))
            .collect()
    }

    fn pair(heard: &str, word: &str) -> Vec<(String, String)> {
        vec![(heard.into(), word.into())]
    }

    #[test]
    fn a_corrected_name_is_found() {
        assert_eq!(
            found("I opened EAP, and spoke.", "I opened Yawp, and spoke."),
            pair("EAP", "Yawp")
        );
        assert_eq!(found("EAP", "Yawp"), pair("EAP", "Yawp"));
        assert_eq!(
            found("ask car thick about it", "ask Karthik about it"),
            pair("car thick", "Karthik")
        );
        assert_eq!(
            found("push it to github today", "push it to GitHub today"),
            pair("github", "GitHub")
        );
        assert_eq!(
            found("push it to git hub today", "push it to Github today"),
            pair("git hub", "Github")
        );
        assert_eq!(
            found("that is EAP's icon", "that is Yawp's icon"),
            pair("EAP", "Yawp")
        );
    }

    #[test]
    fn each_of_several_is_found_once() {
        assert_eq!(
            found(
                "EAP by Bhuvin. EAP is free, says Bhuvin.",
                "Yawp by Bhuvan. Yawp is free, says Bhuvan."
            ),
            [pair("EAP", "Yawp"), pair("Bhuvin", "Bhuvan")].concat()
        );
        // Two words next to each other.
        assert_eq!(
            found("met Bhuvin Kamat there", "met Bhuvan Kamath there"),
            [pair("Bhuvin", "Bhuvan"), pair("Kamat", "Kamath")].concat()
        );
    }

    #[test]
    fn ordinary_editing_is_not_a_correction() {
        for (spoken, now) in [
            ("the affect was small", "the effect was small"),
            ("over there house", "over their house"),
            ("There it is", "Their it is"),
            ("we ran. then we ate", "we ran. Then we ate"),
            ("the meeting is on", "the meetings are on"),
            ("I like the app", "I like Bengaluru"),
            ("I like it", "I like it a lot, Karthik"),
            ("I like it a lot", "I like it"),
            ("Yawp icon", "Yawp's icon"),
            ("room 12 is free", "room 13 is free"),
            ("nothing changed", "nothing changed"),
            ("some words", ""),
            ("", "Yawp"),
        ] {
            assert_eq!(found(spoken, now), [], "{spoken} -> {now}");
        }
    }

    #[test]
    fn common_list_is_sorted_for_binary_search() {
        assert!(super::COMMON.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_common_word_is_never_swapped_everywhere() {
        assert_eq!(found("give it to them now", "give it to Theo now"), []);
        assert_eq!(found("open you up now", "open Yup now"), []);
    }

    #[test]
    fn only_the_spoken_words_count() {
        let (before, spoken, after) = ("About EAP.\n\n", "I like EAP a lot.", "\n\nEAP again.");
        assert_eq!(
            found_in(
                before,
                spoken,
                after,
                "About Yawp.\n\nI like EAP a lot.\n\nYawp again."
            ),
            []
        );
        // Elsewhere the page may change as it likes.
        assert_eq!(
            found_in(
                before,
                spoken,
                after,
                "All about EAP, for you.\n\nI like Yawp a lot.\n\nEAP again and again."
            ),
            pair("EAP", "Yawp")
        );
    }

    #[test]
    fn a_rewritten_page_is_left_alone() {
        let old = "one two ".repeat(400);
        let new = "three four ".repeat(400);
        assert_eq!(found(&old, &new), []);
    }

    #[test]
    fn likeness_follows_the_usual_measure() {
        let near = |a, b, want: f64| assert!((alike(a, b) - want).abs() < 0.001, "{a} {b}");
        near("martha", "marhta", 0.961);
        near("dixon", "dicksonx", 0.813);
        near("eap", "yawp", 0.722);
        near("abc", "xyz", 0.0);
        near("same", "same", 1.0);
    }
}
