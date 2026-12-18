//! What every yawp front end shares: loading a speech model, turning 16 kHz mono
//! audio into text (whole, or live phrase by phrase), tidying that text for typing,
//! searching and exporting the history of dictations, and scoring for benchmarks.
//!
//! Nothing here touches a microphone, a keyboard or a socket; the platform crates do.

mod engine;
mod history;
mod live;
mod score;
mod text;
mod wav;

pub use engine::{Engine, EngineError, SAMPLE_RATE};
pub use history::{Dictation, Format, Query, export};
pub use live::{Live, PhraseDetector, PhraseRules};
pub use score::{WordErrors, word_errors};
pub use text::{apply_spoken_commands, for_typing, replace_words};
pub use wav::{WavError, read_wav};
