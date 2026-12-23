//! Auto-clean without the wait: sentences that can no longer change are cleaned
//! while the user is still speaking, so only the last few are left at the end.

use std::{
    io,
    thread::{self, JoinHandle},
};

use crate::{service::AutoCleanOptions, transform};

/// Auto-clean for one dictation in progress.
#[derive(Debug, Default)]
pub struct EarlyClean {
    /// How much of the settled text, in bytes, has been handed out.
    taken: usize,
    parts: Vec<Part>,
}

#[derive(Debug)]
struct Part {
    /// What was sent, as it must reappear at the start of the finished text.
    sent: String,
    reply: JoinHandle<io::Result<String>>,
}

/// The text to use, and why some of it was left as heard, if it was.
#[derive(Debug, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub problem: Option<String>,
}

impl EarlyClean {
    /// Starts cleaning whatever whole sentences `settled` has gained.
    pub fn hear(
        &mut self,
        settled: &str,
        options: &AutoCleanOptions,
        tidy: impl Fn(&str) -> String,
    ) {
        if !options.active() {
            return;
        }
        let fresh = settled.get(self.taken..).unwrap_or_default();
        let sentences = &fresh[..end_of_last_sentence(fresh)];
        if sentences.is_empty() {
            return;
        }
        self.taken += sentences.len();
        let sent = tidy(sentences).trim().to_owned();
        if sent.is_empty() {
            return;
        }
        let (options, text) = (options.clone(), sent.clone());
        self.parts.push(Part {
            sent,
            reply: thread::spawn(move || {
                transform::auto_clean(&options.backend, &text, &options.vocabulary, None)
            }),
        });
    }

    /// Puts the cleaned parts together and cleans the rest of `whole`, the
    /// finished and tidied dictation. A part that no longer matches (a spoken
    /// "scratch that" reached back into it) is cleaned again with the rest.
    pub fn finish(
        self,
        whole: &str,
        options: &AutoCleanOptions,
        connection: Option<transform::Connection>,
    ) -> Cleaned {
        let mut rest = whole.trim();
        if !options.active() || rest.is_empty() {
            return Cleaned {
                text: whole.to_owned(),
                problem: None,
            };
        }
        let mut text = String::with_capacity(rest.len());
        for part in self.parts {
            let Some(after) = rest.strip_prefix(part.sent.as_str()) else {
                break;
            };
            let reply = part
                .reply
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the clean-up stopped unexpectedly")));
            match reply {
                Ok(cleaned) => text.push_str(&cleaned),
                // Asking again would most likely fail again, and slowly.
                Err(e) => return as_heard(text, rest, &e),
            }
            // Keep the space or paragraph break between the parts.
            let next = after.trim_start();
            text.push_str(&after[..after.len() - next.len()]);
            rest = next;
        }
        if rest.is_empty() {
            text.truncate(text.trim_end().len());
            return Cleaned {
                text,
                problem: None,
            };
        }
        match transform::auto_clean(&options.backend, rest, &options.vocabulary, connection) {
            Ok(cleaned) => {
                text.push_str(&cleaned);
                Cleaned {
                    text,
                    problem: None,
                }
            }
            Err(e) => as_heard(text, rest, &e),
        }
    }
}

fn as_heard(mut text: String, rest: &str, why: &io::Error) -> Cleaned {
    text.push_str(rest);
    Cleaned {
        text,
        problem: Some(why.to_string()),
    }
}

/// Where the last complete sentence in `text` ends, including the space after it.
fn end_of_last_sentence(text: &str) -> usize {
    text.rmatch_indices(' ')
        .find(|(at, _)| text[..*at].ends_with(['.', '?', '!']))
        .map_or(0, |(at, space)| at + space.len())
}

#[cfg(test)]
mod tests {
    use super::{EarlyClean, end_of_last_sentence};
    use crate::{service::AutoCleanOptions, transform::TransformBackend};

    fn options(command: &str) -> AutoCleanOptions {
        AutoCleanOptions {
            enabled: true,
            backend: TransformBackend::Cli {
                command: command.into(),
            },
            vocabulary: Vec::new(),
        }
    }

    #[test]
    fn only_whole_sentences_are_cleaned_early() {
        assert_eq!(end_of_last_sentence("One. Two? And th"), 10);
        assert_eq!(end_of_last_sentence("no end yet "), 0);
        assert_eq!(end_of_last_sentence(""), 0);
    }

    #[test]
    fn early_parts_and_the_rest_come_together_in_order() {
        // Marks each call, so the test sees what was sent separately.
        let options = options("printf '<%s>' \"$(cat)\"");
        let mut early = EarlyClean::default();
        early.hear("One. Two. Thr", &options, str::to_owned);
        early.hear("One. Two. Three. ", &options, str::to_owned);
        let done = early.finish("One. Two.\n\nThree. Four. ", &options, None);
        assert_eq!(done.text, "<One. Two.>\n\n<Three.> <Four.>");
        assert_eq!(done.problem, None);
    }

    #[test]
    fn a_part_the_speaker_took_back_is_cleaned_again() {
        let options = options("printf '<%s>' \"$(cat)\"");
        let mut early = EarlyClean::default();
        early.hear("Wrong. ", &options, str::to_owned);
        let done = early.finish("Right.", &options, None);
        assert_eq!(done.text, "<Right.>");
    }

    #[test]
    fn a_failure_keeps_every_word_and_says_why() {
        let options = options("echo no such model >&2; exit 1");
        let mut early = EarlyClean::default();
        early.hear("One. ", &options, str::to_owned);
        let done = early.finish("One. Two.", &options, None);
        assert_eq!(done.text, "One. Two.");
        assert!(
            done.problem
                .is_some_and(|why| why.contains("no such model"))
        );
    }

    #[test]
    fn switched_off_it_changes_and_sends_nothing() {
        let options = AutoCleanOptions::default();
        let mut early = EarlyClean::default();
        early.hear("One. ", &options, str::to_owned);
        assert!(early.parts.is_empty());
        assert_eq!(early.finish("One. ", &options, None).text, "One. ");
    }
}
