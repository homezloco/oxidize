//! oxidation-sim: pure-Rust, deterministic tower-defense simulation.
//! No rendering dependencies — the macroquad app drives it via `Sim::tick()`
//! at a fixed 30 Hz and reads public state for rendering.

mod content;
mod sim;
mod types;

pub use content::*;
pub use sim::Sim;
pub use types::*;
