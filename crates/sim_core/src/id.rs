//! The identity of an entity.

/// An entity's identity in the sim, stable across save, load and replay.
/// Handed out in order and never reused, so ordering by it is canonical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimId(pub u32);
