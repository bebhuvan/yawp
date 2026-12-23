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
    /// "scratch that" reached back into it) is cleaned again with the rest. A part
    /// that failed is kept as heard.
    pub fn finish(
        self,
        whole: &str,
        options: &AutoCleanOptions,
        connection: Option<transform::Connection>,
    ) -> Cleaned {
        let spoken = whole.trim();
        if !options.active() || spoken.is_empty() {
            return Cleaned {
                text: whole.to_owned(),
                problem: None,
            };
        }
        let mut rest = spoken;
        let mut early = Vec::new();
        for part in self.parts {
            let Some(after) = rest.strip_prefix(part.sent.as_str()) else {
                break;
            };
            let next = after.trim_start();
            // Keep the space or paragraph break between the parts.
            early.push((part, &after[..after.len() - next.len()]));
            rest = next;
        }
        // Asked for before waiting on the earlier parts, so the waits overlap.
        let last = if rest.is_empty() {
            Ok(String::new())
        } else {
            transform::auto_clean(&options.backend, rest, &options.vocabulary, connection)
        };
        let mut text = String::with_capacity(spoken.len());
        let mut problem = None;
        let mut add = |reply: io::Result<String>, heard: &str, space: &str| {
            match reply {
                Ok(cleaned) => text.push_str(&cleaned),
                Err(e) => {
                    text.push_str(heard);
                    problem.get_or_insert_with(|| e.to_string());
                }
            }
            text.push_str(space);
        };
        for (part, space) in early {
            let reply = part
                .reply
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the clean-up stopped unexpectedly")));
            add(reply, &part.sent, space);
        }
        add(last, rest, "");
        text.truncate(text.trim_end().len());
        Cleaned { text, problem }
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
    fn a_failed_part_does_not_spoil_the_others() {
        let options = options("grep Two || { echo offline >&2; exit 1; }");
        let mut early = EarlyClean::default();
        early.hear("One. ", &options, str::to_owned);
        let done = early.finish("One. Two.", &options, None);
        assert_eq!(done.text, "One. Two.");
        assert!(done.problem.is_some_and(|why| why.contains("offline")));
    }

    #[test]
    fn the_last_sentences_do_not_wait_for_the_early_ones() {
        let options = options("sleep 0.6; cat");
        let mut early = EarlyClean::default();
        early.hear("One. ", &options, str::to_owned);
        let started = std::time::Instant::now();
        assert_eq!(early.finish("One. Two.", &options, None).text, "One. Two.");
        assert!(started.elapsed().as_millis() < 1100);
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
