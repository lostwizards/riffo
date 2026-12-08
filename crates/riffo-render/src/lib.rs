//! Riffo tab rendering: layout (geometry) and drawing with egui.

pub mod draw;
pub mod layout;

pub use draw::{Theme, View};
pub use layout::{layout, Metrics, TabLayout};
