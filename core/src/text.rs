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

#[cfg(test)]
mod tests {
    use super::for_typing;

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
}
