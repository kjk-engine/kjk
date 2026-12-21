//! Entity and cell identities.

/// An entity's identity in the sim, stable across save, load and replay.
/// Handed out in order and never reused, so ordering by it is canonical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimId(pub u32);

/// A module's cell identity in the sim, stable across save, load, stash and
/// replay. Handed out in order the first time the party enters a module and
/// kept when the module is stashed and entered again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CellId(pub u32);

impl CellId {
    /// The root / single-cell identity (`CellId(0)`).
    pub const ROOT: CellId = CellId(0);
}
