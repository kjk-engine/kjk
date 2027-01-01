//! How a face moves while its owner speaks and feels. This crate turns a
//! spoken line and its acting into a performance (`Take`): the lips from the
//! sounds of the recording, the head from its pitch and loudness, and the
//! eyes, brows and expressions from a script with one entry for each word
//! that matters. It knows nothing of models or of the engine
//! (docs/FACE.md).

pub mod act;
pub mod cues;
pub mod direct;
pub mod laugh;
pub mod line;
pub mod lips;
pub mod muscles;
pub mod take;

pub use act::perform;
pub use line::Line;
pub use take::Take;
