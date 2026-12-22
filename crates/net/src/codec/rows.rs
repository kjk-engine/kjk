//! A cell's snapshots in a session with several active cells. They have the
//! layout of the cell form (`cell`) and another check. It is made of one hash
//! for each row, so a row that did not change is not hashed again, and the
//! client keeps the entity that it decoded before.
//!
//! ```text
//! check   = the first 8 bytes of BLAKE3(outline)
//! outline = varint(len) frame
//!           varint(len) head
//!           varint(count), then for each row u32 id and its hash
//!           varint(len) tail
//!           the hashes of the 9 shared parts (`sim::Parts::shared`)
//!           the digest and the highest id of the modules left
//! hash    = the first 16 bytes of the BLAKE3 of varint(len) bytes for each
//!           of the row's three parts, or of a shared part's bytes
//! ```
//!
//! `CellState` is what both sides keep of a snapshot. The host makes one from
//! each snapshot that it sends (`CellState::stepped`) and a view of it for
//! each receiver (`CellState::view`). `encode_state` writes the difference
//! between two of them. `RowCache` lets the receivers of one send share the
//! rows that changed. `rebuild_state` is the client's side.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::sync::Arc;

use sim::{CellFrame, EntityPart, Parts, Snapshot};

use super::cell::put_part;
use super::frame::proved;
use super::{
    Check, CodecError, FrameHeader, Reader, decode, decode_blob, encode_blob, encode_row,
    encode_with, put_varint, unpack,
};

/// The first 16 bytes of a BLAKE3 hash.
type PartHash = [u8; 16];

fn part_hash(bytes: &[u8]) -> PartHash {
    let mut first = [0; 16];
    first.copy_from_slice(&blake3::hash(bytes).as_bytes()[..16]);
    first
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// A snapshot of a cell and the cell's frame at that tick, with the hashes
/// that its check is made of. A copy shares everything.
#[derive(Debug, Clone)]
pub struct CellState {
    pub tick: u64,
    pub parts: Arc<Parts>,
    /// The frame's bytes (`sim::cell_frame_bytes`).
    pub frame: Arc<[u8]>,
    pub check: Check,
    /// The hash of each row of `parts`.
    rows: Arc<[PartHash]>,
    /// The hashes of `Parts::shared`.
    shared: [PartHash; 9],
}

/// Where a receiver's view takes a row from, by its place there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// The newest state.
    Now(usize),
    /// The state that the receiver has already. The row's change waits.
    Kept(usize),
}

impl CellState {
    /// The state of `snapshot` with its cell's frame. `before` is an earlier
    /// state of the same cell. What did not change since then is shared with
    /// it and not hashed again.
    pub fn stepped(snapshot: &Snapshot, frame: Arc<[u8]>, before: Option<&CellState>) -> CellState {
        let parts = match before {
            Some(before) => snapshot.split_onto(&before.parts),
            None => snapshot.split(),
        };
        CellState::of(snapshot.tick, parts, frame, before)
    }

    pub(super) fn of(
        tick: u64,
        parts: Parts,
        frame: Arc<[u8]>,
        before: Option<&CellState>,
    ) -> CellState {
        let known: &[EntityPart] = before.map_or(&[], |before| &before.parts.entities);
        let ids = parts.entities.iter().map(|row| row.id);
        let mut record = Vec::new();
        let rows = (parts.entities.iter().zip(sim::places(known, ids)))
            .map(|(row, at)| match (before, at) {
                (Some(before), Some(at)) if known[at].is(row) => before.rows[at],
                _ => {
                    record.clear();
                    for part in [&row.hot, &row.cold, &row.mods] {
                        put_bytes(&mut record, part);
                    }
                    part_hash(&record)
                }
            })
            .collect();
        CellState::with_rows(tick, parts, rows, frame, before)
    }

    /// `of`, with the hashes of the rows known.
    fn with_rows(
        tick: u64,
        parts: Parts,
        rows: Arc<[PartHash]>,
        frame: Arc<[u8]>,
        before: Option<&CellState>,
    ) -> CellState {
        let now = parts.shared();
        let shared = std::array::from_fn(|at| match before {
            Some(before) if Arc::ptr_eq(before.parts.shared()[at], now[at]) => before.shared[at],
            _ => part_hash(now[at]),
        });
        let mut outline = Vec::with_capacity(
            512 + frame.len() + parts.head.len() + parts.tail.len() + 20 * rows.len(),
        );
        put_bytes(&mut outline, &frame);
        put_bytes(&mut outline, &parts.head);
        put_varint(&mut outline, rows.len() as u64);
        for (row, hash) in parts.entities.iter().zip(rows.iter()) {
            outline.extend_from_slice(&row.id.0.to_le_bytes());
            outline.extend_from_slice(hash);
        }
        put_bytes(&mut outline, &parts.tail);
        outline.extend_from_slice(shared.as_flattened());
        outline.extend_from_slice(&parts.stash.digest());
        outline.extend_from_slice(&parts.stash.ids_end().to_le_bytes());
        CellState {
            tick,
            check: Check::first_of(blake3::hash(&outline).as_bytes()),
            parts: Arc::new(parts),
            frame,
            rows,
            shared,
        }
    }

    /// Whether the row at `at` has the bytes of the row at `other_at` of
    /// `other`.
    pub fn same_row(&self, at: usize, other: &CellState, other_at: usize) -> bool {
        self.rows[at] == other.rows[other_at]
    }

    /// This state as one receiver is sent it, with only the rows of `picks`,
    /// in the order of their ids. `base` is the state that the receiver has.
    pub fn view(&self, base: Option<&CellState>, picks: &[Pick]) -> CellState {
        let whole = picks.len() == self.rows.len()
            && (picks.iter().enumerate()).all(|(at, pick)| *pick == Pick::Now(at));
        if whole {
            return self.clone();
        }
        let (entities, rows): (Vec<EntityPart>, Vec<PartHash>) = (picks.iter())
            .filter_map(|pick| match *pick {
                Pick::Now(at) => Some((self, at)),
                Pick::Kept(at) => base.map(|base| (base, at)),
            })
            .map(|(state, at)| (state.parts.entities[at].clone(), state.rows[at]))
            .unzip();
        let mut mod_components = self.parts.mod_components.clone();
        if sim::components::has_mod_sections(&mod_components) {
            mod_components = sim::components::recompute_parts_headers(&mod_components, &entities);
        }
        let parts = Parts {
            head: self.parts.head.clone(),
            tail: self.parts.tail.clone(),
            tail_cold: self.parts.tail_cold.clone(),
            mod_kv: self.parts.mod_kv.clone(),
            stash: self.parts.stash.clone(),
            entities,
            mod_components,
            ..Parts::default()
        };
        CellState::with_rows(
            self.tick,
            parts,
            rows.into(),
            self.frame.clone(),
            Some(self),
        )
    }
}

/// The rows that changed, each encoded once for all receivers of one send.
///
/// Two receivers share an entry when they have the same row and get the same
/// row, in the same memory (`EntityPart::is`). An entry is found by the
/// addresses of the two hot parts, which are the parts that change. The cache
/// borrows the rows, so no address can be used again while the cache is there.
#[derive(Debug, Default)]
pub struct RowCache<'a> {
    bytes: Vec<u8>,
    rows: HashMap<[usize; 2], Encoded<'a>>,
}

/// A row that a receiver has, the row that it gets, and where the cache has
/// the bytes for it.
#[derive(Debug)]
struct Encoded<'a> {
    before: &'a EntityPart,
    after: &'a EntityPart,
    bytes: Range<usize>,
}

impl<'a> RowCache<'a> {
    /// Appends what `encode_row` writes for this row.
    fn put(&mut self, kind: u64, before: &'a EntityPart, after: &'a EntityPart, out: &mut Vec<u8>) {
        let key = [before, after].map(|row| Arc::as_ptr(&row.hot).cast::<u8>() as usize);
        let row = match self.rows.entry(key) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let start = self.bytes.len();
                encode_row(kind, before, after, &mut self.bytes);
                new.insert(Encoded {
                    before,
                    after,
                    bytes: start..self.bytes.len(),
                })
            }
        };
        if row.before.is(before) && row.after.is(after) {
            out.extend_from_slice(&self.bytes[row.bytes.clone()]);
        } else {
            encode_row(kind, before, after, out);
        }
    }
}

/// Appends `now` in the cell form against `base`, or as a keyframe without a
/// base that is older. Returns the length of the difference before it was
/// packed, which a client takes up to `MAX_DELTA`.
pub fn encode_state<'a>(
    now: &'a CellState,
    base: Option<&'a CellState>,
    cache: &mut RowCache<'a>,
    out: &mut Vec<u8>,
) -> usize {
    let base = base.filter(|base| base.tick < now.tick);
    let mut exact = Vec::new();
    encode_blob(base.map(|base| &base.frame[..]), &now.frame, &mut exact);
    encode_with(
        base.map(|base| &*base.parts),
        &now.parts,
        |kind, before, after, out| cache.put(kind, before, after, out),
        &mut exact,
    );
    let back = base.map_or(0, |base| now.tick - base.tick);
    put_part(back, now.check, &exact, out)
}

/// A cell's snapshot that a client rebuilt and checked.
#[derive(Debug, Clone)]
pub struct CellRebuilt {
    pub state: CellState,
    pub frame: CellFrame,
    pub snapshot: Arc<Snapshot>,
}

/// Rebuilds the snapshot of `cell` that `header` names from its packed
/// difference to `base`, and checks it.
pub fn rebuild_state(
    cell: u32,
    header: &FrameHeader,
    packed: &[u8],
    base: Option<&CellRebuilt>,
) -> Result<CellRebuilt, CodecError> {
    let base = header.base(base)?;
    let exact = unpack(packed)?;
    let mut input = Reader {
        bytes: &exact,
        at: 0,
    };
    let bytes = decode_blob(
        &mut input,
        base.map(|base| &base.state.frame[..]),
        "cell frame",
    )?;
    let parts = decode(base.map(|base| &*base.state.parts), &exact[input.at..])?;
    let state = CellState::of(
        header.tick,
        parts,
        bytes.into(),
        base.map(|base| &base.state),
    );
    let snapshot = proved(header, &state.parts, state.check, |parts| match base {
        Some(base) => Snapshot::join_onto(parts, (&base.state.parts, &base.snapshot)),
        None => Snapshot::join(parts),
    })?;
    let frame = sim::read_cell_frame(&state.frame).map_err(CodecError::Snapshot)?;
    if frame.id.0 != cell {
        return Err(CodecError::Invalid {
            what: "cell of a frame",
            at: 0,
        });
    }
    Ok(CellRebuilt {
        state,
        frame,
        snapshot: Arc::new(snapshot),
    })
}
