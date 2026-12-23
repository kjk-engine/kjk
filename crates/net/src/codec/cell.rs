//! A snapshot in the cell form, which a large snapshot is sent in
//! (`session::parts`). A cell is one of the places a universe simulates at
//! once, and its frame says where it is. A classic session has one cell, at
//! the root.
//!
//! ```text
//! cell form = varint back      ticks back to the baseline; 0 for a keyframe
//!             check 8 bytes    of the snapshot and its cell's frame
//!             varint(len) exact
//! exact     = pack(blob(frame) delta)
//! ```
//!
//! `blob`, `delta` and `pack` are the ones of a classic frame. The check is
//! the first 8 bytes of the BLAKE3 of the snapshot's hash followed by the
//! frame's bytes. A session with several active cells has the same layout
//! with another check (`rows`).

use sim::Parts;

use super::frame::rebuilt;
use super::{
    Check, CodecError, FrameHeader, Reader, Rebuilt, decode, decode_blob, encode, encode_blob,
    put_varint, rebuild, unpack,
};

/// The frame of a classic session's only cell: 51 fixed bytes that both sides
/// know. They stand for cell 0 at the origin, and nobody decodes them. They
/// are not the bytes of a `sim::CellFrame`, whose encoding may change
/// (`rows` sends those).
const ROOT_FRAME: [u8; 51] = {
    let mut frame = [0; 51];
    let one = (1u32 << 30).to_le_bytes();
    let w = 4 + 1 + 1 + 3 * 8 + 3 * 4;
    let mut at = 0;
    while at < one.len() {
        frame[w + at] = one[at];
        at += 1;
    }
    frame
};

/// How a received snapshot's packed delta is coded, and what its check
/// covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// A classic frame (`encode_frame`): the snapshot alone.
    Classic,
    /// The cell form: the snapshot after its cell's frame.
    Cell,
}

impl Form {
    /// Rebuilds the snapshot of `header` from its packed delta against
    /// `base`, and checks it (`rebuild`).
    pub fn rebuild(
        self,
        header: &FrameHeader,
        packed: &[u8],
        base: Option<&Parts>,
    ) -> Result<Rebuilt, CodecError> {
        match self {
            Form::Classic => rebuild(header, packed, base),
            Form::Cell => rebuild_cell(header, packed, base),
        }
    }
}

/// Appends `now`, the snapshot of `tick`, in the cell form against `base`
/// (`(tick, parts)`, or `None` for a keyframe). Returns the length of the
/// delta before it was packed, which a client takes up to `MAX_DELTA`.
pub fn encode_cell(
    tick: u64,
    now: &Parts,
    base: Option<(u64, &Parts)>,
    out: &mut Vec<u8>,
) -> usize {
    let base = base.filter(|(at, _)| *at < tick);
    let made = check(now, &ROOT_FRAME);
    let mut exact = Vec::new();
    encode_blob(base.map(|_| &ROOT_FRAME[..]), &ROOT_FRAME, &mut exact);
    encode(base.map(|(_, parts)| parts), now, &mut exact);
    put_part(base.map_or(0, |(at, _)| tick - at), made, &exact, out)
}

/// Appends a snapshot in the cell form from its parts. Returns the length of
/// `exact`, which was not packed yet.
pub(super) fn put_part(back: u64, check: Check, exact: &[u8], out: &mut Vec<u8>) -> usize {
    let mut scratch = Vec::new();
    put_part_with_scratch(back, check, exact, &mut scratch, out)
}

/// [`put_part`] reusing `scratch` for LZ4 compression and writing directly to
/// `out` with one length patch instead of allocating a temporary packed buffer.
pub(super) fn put_part_with_scratch(
    back: u64,
    check: Check,
    exact: &[u8],
    scratch: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> usize {
    put_varint(out, back);
    out.extend_from_slice(&check.0);
    // Pack into a small staging slice? We need varint(packed.len()) BEFORE packed.
    // Most cell deltas pack under 16 KiB (varint len 1-2 bytes); write into
    // `out` with a 1-byte placeholder when small, or pack into `out` after
    // sizing via `lz4` in `scratch`.
    if exact.len() >= 16 {
        let max_len = lz4_flex::block::get_maximum_output_size(exact.len());
        if scratch.len() < max_len {
            scratch.resize(max_len, 0);
        }
        if let Ok(compressed_len) = lz4_flex::block::compress_into(exact, scratch) {
            let header_len = 1 + crate::wire::varint_len(exact.len() as u64);
            let packed_len = header_len + compressed_len;
            if packed_len < 1 + exact.len() {
                put_varint(out, packed_len as u64);
                out.reserve(packed_len);
                out.push(1); // LZ4
                put_varint(out, exact.len() as u64);
                out.extend_from_slice(&scratch[..compressed_len]);
                return exact.len();
            }
        }
    }
    let packed_len = 1 + exact.len();
    put_varint(out, packed_len as u64);
    out.reserve(packed_len);
    out.push(0); // RAW
    out.extend_from_slice(exact);
    exact.len()
}

fn check(parts: &Parts, frame: &[u8]) -> Check {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&parts.hash().0);
    hasher.update(frame);
    Check::first_of(hasher.finalize().as_bytes())
}

fn rebuild_cell(
    header: &FrameHeader,
    packed: &[u8],
    base: Option<&Parts>,
) -> Result<Rebuilt, CodecError> {
    let base = header.base(base)?;
    let exact = unpack(packed)?;
    let mut input = Reader {
        bytes: &exact,
        at: 0,
    };
    let frame = decode_blob(&mut input, base.map(|_| &ROOT_FRAME[..]), "cell frame")?;
    if frame != ROOT_FRAME {
        return Err(CodecError::Invalid {
            what: "cell frame",
            at: 0,
        });
    }
    let parts = decode(base, &exact[input.at..])?;
    let made = check(&parts, &frame);
    rebuilt(header, parts, made)
}
