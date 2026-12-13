//! Word error rate, the standard accuracy measure for speech recognition:
//! the fewest word substitutions, deletions and insertions that turn the
//! hypothesis into the reference, divided by the reference's word count.

/// Edit counts for one or more utterances; add them up, then read `rate()`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WordErrors {
    pub errors: usize,
    pub reference_words: usize,
}

impl WordErrors {
    /// Errors per reference word. With no reference words, any error at all is
    /// an infinite rate, so an empty reference can never make output look perfect.
    #[must_use]
    pub fn rate(self) -> f64 {
        if self.reference_words == 0 {
            return if self.errors == 0 { 0.0 } else { f64::INFINITY };
        }
        #[expect(clippy::cast_precision_loss, reason = "word counts are far below 2^52")]
        let rate = self.errors as f64 / self.reference_words as f64;
        rate
    }
}

impl std::ops::Add for WordErrors {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            errors: self.errors + other.errors,
            reference_words: self.reference_words + other.reference_words,
        }
    }
}

/// Compares after lowercasing and dropping punctuation, so a model is not
/// penalised for formatting that the reference transcripts lack.
#[must_use]
pub fn word_errors(reference: &str, hypothesis: &str) -> WordErrors {
    let reference = normalise(reference);
    let hypothesis = normalise(hypothesis);

    // One row of the Levenshtein table at a time, over words.
    let mut previous: Vec<usize> = (0..=hypothesis.len()).collect();
    let mut current = vec![0; hypothesis.len() + 1];
    for (i, ref_word) in reference.iter().enumerate() {
        current[0] = i + 1;
        for (j, hyp_word) in hypothesis.iter().enumerate() {
            let substitution = previous[j] + usize::from(ref_word != hyp_word);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    WordErrors {
        errors: previous[hypothesis.len()],
        reference_words: reference.len(),
    }
}

fn normalise(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{WordErrors, word_errors};

    fn count(reference: &str, hypothesis: &str) -> usize {
        word_errors(reference, hypothesis).errors
    }

    #[test]
    fn identical_text_has_no_errors() {
        assert_eq!(count("the cat sat", "the cat sat"), 0);
    }

    #[test]
    fn counts_substitution_deletion_and_insertion() {
        assert_eq!(count("the cat sat", "the bat sat"), 1);
        assert_eq!(count("the cat sat", "the sat"), 1);
        assert_eq!(count("the cat sat", "the cat sat down"), 1);
    }

    #[test]
    fn ignores_case_and_punctuation_but_keeps_apostrophes() {
        assert_eq!(count("IT'S A DOG", "It's a dog."), 0);
        assert_eq!(count("its a dog", "it's a dog"), 1);
    }

    #[test]
    fn empty_hypothesis_misses_every_word() {
        assert_eq!(
            word_errors("one two three", ""),
            WordErrors {
                errors: 3,
                reference_words: 3
            }
        );
    }

    #[test]
    fn rate_pools_utterances_by_word_count() {
        let total = word_errors("a b c d", "a b c x") + word_errors("e f", "e f");
        assert!((total.rate() - 1.0 / 6.0).abs() < 1e-12);
        assert!(WordErrors::default().rate().abs() < f64::EPSILON);
        assert!(word_errors("", "extra words").rate().is_infinite());
    }
}
