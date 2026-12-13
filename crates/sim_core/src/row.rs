//! Typed per-entity component rows stored in a combat mode's component tables.

/// A typed per-entity component row owned by a combat mode.
///
/// The simulation stores each mode's component tables as raw byte rows so that
/// snapshots, network replication, and area transitions treat every mode's
/// state uniformly. A native mode implements this trait for each of its row
/// structs so reads and writes stay typed at the mode boundary.
pub trait ComponentRow: Sized {
    /// Zero-based index of this component within its owning mode.
    const INDEX: u16;
    /// Byte buffer returned by [`Self::encode_row`], such as `[u8; 32]`.
    type Bytes: AsRef<[u8]>;

    /// Encodes the row into its little-endian byte layout.
    fn encode_row(&self) -> Self::Bytes;

    /// Decodes a row from its stored bytes, or returns `None` when the bytes do
    /// not match a valid layout.
    fn decode_row(bytes: &[u8]) -> Option<Self>;
}
