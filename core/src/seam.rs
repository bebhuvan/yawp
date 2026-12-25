//! The stop and the capital where two separately decoded passages meet (DECISIONS.md D83).
//!
//! The model often ends a passage with a full stop, or starts one with a capital, in
//! the middle of a sentence. Where the two sides contradict each other, one of them is
//! wrong; which one is decided by what is heard when both are decoded together.

/// Whether one side says that a sentence ends here and the other that it goes on.
pub fn looks_wrong(before: &str, after: &str) -> bool {
    let (Some(last), Some(first)) = (last_word(before), first_word(after)) else {
        return false;
    };
    match first.chars().find(|c| c.is_alphabetic()) {
        Some(letter) if letter.is_lowercase() => ends_sentence(last),
        Some(letter) if letter.is_uppercase() => {
            !ends_sentence(last) && first != "I" && !first.starts_with("I'")
        }
        _ => false,
    }
}

/// Takes the punctuation and the capital between `before` and `after` from `heard`, one
/// decode across both. Only if it has the same two words side by side: no word ever changes.
pub fn mend(before: &mut String, after: &mut String, heard: &str) {
    let (Some(last), Some(first)) = (last_word(before), first_word(after)) else {
        return;
    };
    let words: Vec<&str> = heard.split_whitespace().collect();
    let Some((heard_last, heard_first)) = words
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .find(|(a, b)| same_word(a, last) && same_word(b, first))
    else {
        return;
    };
    let first = with_first_letter_of(first, heard_first);
    let last_now = format!("{}{}", split_end(last).0, split_end(heard_last).1);
    let kept = before.trim_end().len() - last.len();
    before.replace_range(kept..kept + last.len(), &last_now);
    let start = after.len() - after.trim_start().len();
    let end = start + first_word(after).map_or(0, str::len);
    after.replace_range(start..end, &first);
}

/// `text` with `word` in place of its last one.
pub fn with_last_word(text: &str, word: &str) -> String {
    format!("{}{word} ", without_last_word(text))
}

/// `text` up to its last word, which a later mend may still change.
pub fn without_last_word(text: &str) -> &str {
    &text[..text.trim_end().len() - last_word(text).map_or(0, str::len)]
}

pub fn last_word(text: &str) -> Option<&str> {
    text.split_whitespace().next_back()
}

fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '”', '’', ')'])
        .ends_with(['.', '?', '!'])
}

/// A word, and the punctuation after it.
fn split_end(word: &str) -> (&str, &str) {
    word.split_at(word.trim_end_matches(|c: char| !c.is_alphanumeric()).len())
}

fn same_word(a: &str, b: &str) -> bool {
    let letters = |w: &str| {
        w.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let a = letters(a);
    !a.is_empty() && a == letters(b)
}

/// `word`, with its first letter as large or small as that of `model`, the same word. A word
/// whose other letters differ in size, such as NASA and nasa, is left as it is.
fn with_first_letter_of(word: &str, model: &str) -> String {
    let is_letter = |c: char| c.is_alphabetic();
    let (Some(at), Some(letter)) = (word.find(is_letter), model.chars().find(|c| is_letter(*c)))
    else {
        return word.to_owned();
    };
    let old = word[at..].chars().next().map_or(0, char::len_utf8);
    let same_rest = word[at + old..]
        .chars()
        .filter(|c| is_letter(*c))
        .eq(model.chars().filter(|c| is_letter(*c)).skip(1));
    if !same_rest {
        return word.to_owned();
    }
    format!("{}{letter}{}", &word[..at], &word[at + old..])
}

#[cfg(test)]
mod tests {
    use super::{looks_wrong, mend, without_last_word};

    fn mended(before: &str, after: &str, heard: &str) -> String {
        let (mut before, mut after) = (before.to_owned(), after.to_owned());
        mend(&mut before, &mut after, heard);
        format!("{before}|{after}")
    }

    #[test]
    fn a_seam_looks_wrong_when_its_sides_disagree() {
        assert!(looks_wrong("The kettle is. ", "very hot"));
        assert!(looks_wrong("I wonder ", "How it works"));
        assert!(!looks_wrong("The kettle is hot. ", "Pour it"));
        assert!(!looks_wrong("The kettle ", "is hot"));
        assert!(!looks_wrong("Then ", "I left"));
        assert!(!looks_wrong("Then ", "I'll go"));
        assert!(looks_wrong("He said \"stop.\" ", "and left"));
        // Nothing to compare: no text, or a script without capitals.
        assert!(!looks_wrong("", "Hello"));
        assert!(!looks_wrong("Hello ", " "));
        assert!(!looks_wrong("名前。", "猫である"));
    }

    #[test]
    fn a_seam_is_mended_from_what_is_heard_across_it() {
        assert_eq!(
            mended("The kettle is. ", "very hot", "kettle is very"),
            "The kettle is |very hot"
        );
        assert_eq!(
            mended("I wonder ", "How it works", "wonder how it"),
            "I wonder |how it works"
        );
        // The capital was right, and the stop was missing.
        assert_eq!(
            mended("It is late ", "We go", "is late. We go"),
            "It is late. |We go"
        );
        // Names keep their capital, on either side.
        assert_eq!(
            mended("met Asha. ", "and left", "met asha and"),
            "met Asha |and left"
        );
        assert_eq!(
            mended("we met ", "Asha there", "met Asha there"),
            "we met |Asha there"
        );
        assert_eq!(mended("un ", "Été chaud", "un été"), "un |été chaud");
        // Capitals inside a word are not a sentence's, and stay.
        assert_eq!(
            mended("I asked ", "NASA about it", "asked nasa about"),
            "I asked |NASA about it"
        );
        assert_eq!(
            mended("please tell. ", "us that", "tell US that"),
            "please tell |us that"
        );
    }

    #[test]
    fn a_seam_heard_differently_is_left_alone() {
        for heard in ["", "kettle", "a kettle was very hot", "is quite very"] {
            assert_eq!(
                mended("The kettle is. ", "very hot", heard),
                "The kettle is. |very hot"
            );
        }
        // A dash is no word to match by.
        assert_eq!(mended("so - ", "Then", "so - then"), "so - |Then");
    }

    #[test]
    fn the_word_that_may_change_is_held_back() {
        assert_eq!(without_last_word("One. Two three. "), "One. Two ");
        assert_eq!(without_last_word("One "), "");
        assert_eq!(without_last_word(""), "");
    }
}
