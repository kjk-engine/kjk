//! The hash of a snapshot.

use std::fmt;

/// BLAKE3 of a snapshot's encoding but the stash's bytes, which the
/// stash's digest in its tail stands for: equal hashes mean equal states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotHash(pub [u8; 32]);

impl SnapshotHash {
    /// The first 8 bytes in hex, enough to tell runs apart in a report.
    pub fn short(&self) -> String {
        self.0[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

impl fmt::Display for SnapshotHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
