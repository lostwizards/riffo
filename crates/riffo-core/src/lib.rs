//! Riffo core: everything that doesn't need a window or a sound card.

pub mod demo;
pub mod history;
pub mod instrument;
pub mod library;
pub mod practice;
pub mod progress_file;
pub mod score;
pub mod score_file;
pub mod settings;
pub mod tuning;

pub use score::*;
