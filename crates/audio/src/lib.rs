//! Sound for the view: clips decoded from the installs' files, placed as
//! Jedi Academy places a sound (`spatial`), beds (music, ambience) kept
//! coded and decoded as they play (`Stream`), mixed by kira, to the sound
//! device or captured on the game's clock (`Mixer`), so a headless run has
//! its mix as a WAV file (`wav`).
//!
//! The sim never hears anything: what sounds is what the view reads from
//! the presented snapshots.

mod clip;
mod decode;
mod device;
mod ears;
mod hull;
mod mixer;
mod output;
#[cfg(feature = "probes")]
pub mod probes;
pub mod room;
pub mod spatial;
mod stream;
pub mod through;
pub mod wav;

pub use clip::Clip;
#[cfg(feature = "probes")]
pub use ears::late_by;
pub use hull::{HullWay, Passage};
pub use mixer::{Bed, Bus, CAPTURE_RATE, Channel, Hideable, Holder, Mixer, Output, Sound};
pub use spatial::{Emitter, Falloff, Listener};
pub use stream::Stream;
pub use through::Way;
