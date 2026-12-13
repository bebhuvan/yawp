/// Turns raw model output into what gets typed: whitespace collapsed, and one
/// trailing space so back-to-back dictations read as separate words.
/// Returns an empty string when nothing was said, so nothing is typed.
#[must_use]
pub fn for_typing(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 1);
    for word in raw.split_whitespace() {
        out.push_str(word);
        out.push(' ');
    }
    out
}

/// Replaces whole words or phrases, matched without regard to case or to
/// punctuation around them: with `("handy hex", "Handy, Hex")`, "handy hex?"
/// becomes "Handy, Hex?". Longer phrases win over shorter ones. The result has
/// single spaces between words.
#[must_use]
pub fn replace_words(text: &str, rules: &[(String, String)]) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut rules: Vec<(Vec<String>, &str)> = rules
        .iter()
        .map(|(from, to)| (from.split_whitespace().map(fold).collect(), to.trim()))
        // A rule of only punctuation would match every lone dash or dot.
        .filter(|(from, _): &(Vec<String>, &str)| {
            !from.is_empty() && from.iter().all(|word| !word.is_empty())
        })
        .collect();
    rules.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let found = rules.iter().find(|(from, _)| {
            words.len() - i >= from.len()
                && from
                    .iter()
                    .zip(&words[i..])
                    .all(|(want, word)| *want == fold(word))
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

/// Punctuation around a word, not part of it.
fn edge(c: char) -> bool {
    !c.is_alphanumeric()
}

/// A word as compared: punctuation around it removed, lower case.
fn fold(word: &str) -> String {
    word.trim_matches(edge).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::{for_typing, replace_words};

    #[test]
    fn collapses_whitespace_and_adds_one_trailing_space() {
        assert_eq!(for_typing("  Hello,\n world. "), "Hello, world. ");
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
}
