//! What every yawp front end shares: loading a speech model, turning 16 kHz mono
//! audio into text (whole, or live phrase by phrase), tidying that text for typing,
//! and scoring it for benchmarks.
//!
//! Nothing here touches a microphone, a keyboard or a socket; the platform crates do.

mod engine;
mod live;
mod score;
mod text;
mod wav;

pub use engine::{Engine, EngineError, SAMPLE_RATE};
pub use live::{Live, PhraseDetector, PhraseRules};
pub use score::{WordErrors, word_errors};
pub use text::for_typing;
pub use wav::{WavError, read_wav};
