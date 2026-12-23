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
//!
//! A row of a view can wait (`Pick::Kept`): the view then has the row's older
//! state from the base. Both sides know the tick of the state that each row
//! shows. A row that waits has the tick that it has in the base, and every
//! other row has the snapshot's own tick. So only the places of the rows that
//! wait are sent (`CellState::waiting`, `session::msg`). A client that gets a
//! row in an older state than it had before keeps the newer one
//! (`CellRebuilt::newest`).

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::sync::Arc;

use sim::{CellFrame, EntityPart, EntityState, Parts, Redacted, SimId, Snapshot};

use super::cell::put_part_with_scratch;
use super::frame::proved;
use super::{
    Check, CodecError, FrameHeader, Reader, Rebuilt, decode, decode_blob, encode_blob, encode_row,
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

/// A row that waits: the client is shown an older state of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting {
    /// The row's place in the state.
    pub at: u32,
    /// The tick of the state that the row shows.
    pub since: u64,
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
    /// The rows that wait, by rising place. Only a view has some.
    waiting: Arc<[Waiting]>,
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

    /// The state that `parts` are of. The host needs it when a player goes
    /// from the classic form to the cell form (`CellActivate::adopt`). The
    /// player's last classic snapshot was filtered, so it exists only as
    /// `Parts`. No row waits in it, because the classic form does not say
    /// which rows do.
    pub fn of(tick: u64, parts: Parts, frame: Arc<[u8]>, before: Option<&CellState>) -> CellState {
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
        thread_local! {
            static OUTLINE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }
        let check = OUTLINE.with_borrow_mut(|outline| {
            outline.clear();
            let need = 512 + frame.len() + parts.head.len() + parts.tail.len() + 20 * rows.len();
            if outline.capacity() < need {
                outline.reserve(need - outline.capacity());
            }
            put_bytes(outline, &frame);
            put_bytes(outline, &parts.head);
            put_varint(outline, rows.len() as u64);
            let mut entry = [0u8; 20];
            for (row, hash) in parts.entities.iter().zip(rows.iter()) {
                entry[..4].copy_from_slice(&row.id.0.to_le_bytes());
                entry[4..].copy_from_slice(hash);
                outline.extend_from_slice(&entry);
            }
            put_bytes(outline, &parts.tail);
            outline.extend_from_slice(shared.as_flattened());
            outline.extend_from_slice(&parts.stash.digest());
            outline.extend_from_slice(&parts.stash.ids_end().to_le_bytes());
            Check::first_of(blake3::hash(outline).as_bytes())
        });
        CellState {
            tick,
            check,
            parts: Arc::new(parts),
            frame,
            rows,
            shared,
            waiting: Arc::default(),
        }
    }

    /// The places of the rows that wait.
    pub fn waiting(&self) -> impl ExactSizeIterator<Item = u32> {
        self.waiting.iter().map(|row| row.at)
    }

    /// The tick of the state that the row at `at` shows.
    pub fn since(&self, at: usize) -> u64 {
        let found = (self.waiting).binary_search_by_key(&at, |row| row.at as usize);
        found.map_or(self.tick, |found| self.waiting[found].since)
    }

    /// A linear cursor for calling [`WaitingCursor::since`] in rising row order.
    pub fn waiting_cursor(&self) -> WaitingCursor<'_> {
        WaitingCursor {
            waiting: &self.waiting,
            tick: self.tick,
            at: 0,
        }
    }

    /// Whether the row at `at` has the bytes of the row at `other_at` of
    /// `other`.
    pub fn same_row(&self, at: usize, other: &CellState, other_at: usize) -> bool {
        self.rows[at] == other.rows[other_at]
    }

    /// Whether a client is shown the same with `other`: the same rows, shared
    /// parts, tail and frame. The head is not compared, because it has the tick
    /// and changes in every step.
    pub fn shows_what(&self, other: &CellState) -> bool {
        let (rows, others) = (&self.parts.entities, &other.parts.entities);
        self.rows == other.rows
            && self.shared == other.shared
            && self.parts.tail == other.parts.tail
            && self.frame == other.frame
            && (rows.iter().zip(others)).all(|(row, other)| row.id == other.id)
    }

    /// This state as one receiver is sent it, with only the rows of `picks`,
    /// in the order of their ids. `base` is the state that the receiver has.
    /// `redacted` is the tail for a receiver who may not know of some
    /// entities (`sim::Snapshot::redacted`). Without it the tail and the
    /// shared parts go as they are, and they can name an entity that `picks`
    /// leaves out.
    pub fn view(
        &self,
        base: Option<&CellState>,
        picks: &[Pick],
        redacted: Option<&Redacted>,
    ) -> CellState {
        let whole = redacted.is_none()
            && picks.len() == self.rows.len()
            && (picks.iter().enumerate()).all(|(at, pick)| *pick == Pick::Now(at));
        if whole {
            return self.clone();
        }
        let mut entities = Vec::with_capacity(picks.len());
        let (rows, waiting): (Arc<[PartHash]>, Arc<[Waiting]>) = if let Some(base) = base {
            thread_local! {
                static VIEW_SCRATCH: RefCell<(Vec<PartHash>, Vec<Waiting>)> =
                    const { RefCell::new((Vec::new(), Vec::new())) };
            }
            VIEW_SCRATCH.with_borrow_mut(|(row_hashes, waiting_buf)| {
                row_hashes.clear();
                waiting_buf.clear();
                row_hashes.reserve(picks.len());
                let mut cursor = base.waiting_cursor();
                for (out_at, pick) in picks.iter().enumerate() {
                    let (state, at) = match *pick {
                        Pick::Now(at) => (self, at),
                        Pick::Kept(had) => {
                            waiting_buf.push(Waiting {
                                at: out_at as u32,
                                since: cursor.since(had),
                            });
                            (base, had)
                        }
                    };
                    entities.push(state.parts.entities[at].clone());
                    row_hashes.push(state.rows[at]);
                }
                let rows = Arc::from(row_hashes.as_slice());
                let waiting = if waiting_buf.is_empty() {
                    Arc::default()
                } else {
                    Arc::from(waiting_buf.as_slice())
                };
                (rows, waiting)
            })
        } else {
            let mut row_hashes = Vec::with_capacity(picks.len());
            for pick in picks {
                if let Pick::Now(at) = *pick {
                    entities.push(self.parts.entities[at].clone());
                    row_hashes.push(self.rows[at]);
                }
            }
            (row_hashes.into(), Arc::default())
        };
        // A row names the sections of its mod components by their numbers, so
        // an old row is wrong under another list of sections.
        debug_assert!(
            waiting.is_empty()
                || base.is_some_and(|base| {
                    let lists = [&base.parts, &self.parts].map(|parts| &parts.mod_components);
                    sim::components::same_section_layout(lists[0], lists[1])
                }),
            "a row waits although the list of component sections changed"
        );
        let parts = parts_with(&self.parts, entities, redacted);
        CellState {
            waiting,
            ..CellState::with_rows(self.tick, parts, rows, self.frame.clone(), Some(self))
        }
    }
}

/// Linear-scan lookup of [`CellState::since`] when queried in rising row order.
pub struct WaitingCursor<'a> {
    waiting: &'a [Waiting],
    tick: u64,
    at: usize,
}

impl WaitingCursor<'_> {
    #[inline]
    pub fn since(&mut self, row: usize) -> u64 {
        let target = row as u32;
        while self.at < self.waiting.len() && self.waiting[self.at].at < target {
            self.at += 1;
        }
        if self.at < self.waiting.len() && self.waiting[self.at].at == target {
            self.waiting[self.at].since
        } else if self.at > 0 && self.waiting[self.at - 1].at >= target {
            let found = self.waiting.binary_search_by_key(&target, |entry| entry.at);
            found.map_or(self.tick, |found| self.waiting[found].since)
        } else {
            self.tick
        }
    }
}

/// `whole` as one receiver is sent it, with the rows `entities` in place of its
/// own. `redacted` is the tail for a receiver who may not know of some entities.
/// What no client is sent is left out.
pub fn parts_with(whole: &Parts, entities: Vec<EntityPart>, redacted: Option<&Redacted>) -> Parts {
    let mut mod_components = whole.mod_components.clone();
    if sim::components::has_mod_sections(&mod_components) {
        mod_components = sim::components::recompute_parts_headers(&mod_components, &entities);
    }
    Parts {
        head: whole.head.clone(),
        tail: redacted.map_or(&whole.tail, |told| &told.tail).clone(),
        tail_cold: match redacted {
            Some(redacted) => redacted.tail_cold(whole),
            None => whole.tail_cold.clone(),
        },
        mod_kv: whole.mod_kv.clone(),
        authority_components: sim::components::empty_sections_bytes(),
        authority_kv: sim::kv::empty_kv_bytes(),
        deferred_mod_events: sim::kv::empty_deferred_events_bytes(),
        stash: whole.stash.clone(),
        entities,
        mod_components,
    }
}

/// Fast non-cryptographic hasher for `[usize; 2]` pointer pairs.
#[derive(Default)]
struct PtrHasher(u64);

impl Hasher for PtrHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks_exact(8) {
            let v = u64::from_ne_bytes(chunk.try_into().unwrap());
            self.0 = (self.0 ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0 ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

/// Reusable backing storage for [`RowCache`] across send jobs.
#[derive(Debug)]
pub(crate) struct RowScratch {
    bytes: Vec<u8>,
    rows: HashMap<[usize; 2], Encoded, BuildHasherDefault<PtrHasher>>,
    exact: Vec<u8>,
    lz4: Vec<u8>,
}

impl Default for RowScratch {
    fn default() -> Self {
        Self {
            bytes: Vec::with_capacity(16 * 1024),
            rows: HashMap::with_capacity_and_hasher(512, BuildHasherDefault::default()),
            exact: Vec::with_capacity(4096),
            lz4: Vec::with_capacity(4096),
        }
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
    rows: HashMap<[usize; 2], Encoded, BuildHasherDefault<PtrHasher>>,
    exact: Vec<u8>,
    lz4: Vec<u8>,
    _borrow: std::marker::PhantomData<&'a EntityPart>,
}

/// A row that a receiver has, the row that it gets, and where the cache has
/// the bytes for it.
#[derive(Debug)]
struct Encoded {
    before: [usize; 3],
    after: [usize; 3],
    bytes: Range<usize>,
}

#[inline]
fn part_ptrs(row: &EntityPart) -> [usize; 3] {
    [
        Arc::as_ptr(&row.hot).cast::<u8>() as usize,
        Arc::as_ptr(&row.cold).cast::<u8>() as usize,
        Arc::as_ptr(&row.mods).cast::<u8>() as usize,
    ]
}

impl<'a> RowCache<'a> {
    /// Creates a row cache reusing the buffers and hash table from `scratch`.
    pub(crate) fn from_scratch(mut scratch: RowScratch) -> Self {
        scratch.bytes.clear();
        scratch.rows.clear();
        scratch.exact.clear();
        scratch.lz4.clear();
        RowCache {
            bytes: scratch.bytes,
            rows: scratch.rows,
            exact: scratch.exact,
            lz4: scratch.lz4,
            _borrow: std::marker::PhantomData,
        }
    }

    /// Clears and returns the reusable buffers and hash table.
    pub(crate) fn into_scratch(mut self) -> RowScratch {
        self.rows.clear();
        self.bytes.clear();
        RowScratch {
            bytes: self.bytes,
            rows: self.rows,
            exact: self.exact,
            lz4: self.lz4,
        }
    }

    /// Appends what `encode_row` writes for this row.
    fn put(&mut self, kind: u64, before: &'a EntityPart, after: &'a EntityPart, out: &mut Vec<u8>) {
        let before_ptrs = part_ptrs(before);
        let after_ptrs = part_ptrs(after);
        let key = [before_ptrs[0], after_ptrs[0]];
        let row = match self.rows.entry(key) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let start = self.bytes.len();
                encode_row(kind, before, after, &mut self.bytes);
                new.insert(Encoded {
                    before: before_ptrs,
                    after: after_ptrs,
                    bytes: start..self.bytes.len(),
                })
            }
        };
        if row.before == before_ptrs && row.after == after_ptrs && before.id == after.id {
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
    let mut exact = std::mem::take(&mut cache.exact);
    exact.clear();
    encode_blob(base.map(|base| &base.frame[..]), &now.frame, &mut exact);
    encode_with(
        base.map(|base| &*base.parts),
        &now.parts,
        |kind, before, after, out| cache.put(kind, before, after, out),
        &mut exact,
    );
    let back = base.map_or(0, |base| now.tick - base.tick);
    let len = put_part_with_scratch(back, now.check, &exact, &mut cache.lz4, out);
    cache.exact = exact;
    len
}

/// The newest state of an entity that a client has seen: either the row in
/// this snapshot (`entity: None`) or a shared copy of the newer entity from an
/// earlier snapshot so evicted snapshots are not pinned in memory.
#[derive(Debug, Clone)]
struct Seen {
    since: u64,
    entity: Option<Arc<EntityState>>,
}

/// A cell's snapshot that a client rebuilt and checked.
#[derive(Debug, Clone)]
pub struct CellRebuilt {
    pub state: CellState,
    pub frame: CellFrame,
    /// The snapshot as the host sent it, which is the base for later ones. A
    /// row that waits is older there than what the client may have drawn, so
    /// entities are drawn from `newest`.
    pub snapshot: Arc<Snapshot>,
    /// For each row of `state.waiting` the newest state that the client has
    /// seen up to this snapshot.
    seen: Vec<Seen>,
}

impl CellRebuilt {
    /// The snapshot that a client rebuilt last in the classic form, as the
    /// first one of its cell in the cell form (`CellActivate::adopt`). `frame`
    /// is the cell's frame in the activation.
    pub fn adopted(last: &Rebuilt, frame: CellFrame) -> CellRebuilt {
        let bytes = sim::cell_frame_bytes(&frame).into();
        let state = CellState::of(last.tick, (*last.parts).clone(), bytes, None);
        CellRebuilt {
            state,
            frame,
            snapshot: last.snapshot.clone(),
            seen: Vec::new(),
        }
    }

    /// The newest state of `entity` that the client has seen up to this
    /// snapshot, and its tick. None when the snapshot does not have it.
    pub fn newest(&self, entity: SimId) -> Option<(u64, &EntityState)> {
        let at = self.place(entity)?;
        let seen = self.seen_at(at);
        let entity = match seen.and_then(|seen| seen.entity.as_deref()) {
            Some(entity) => entity,
            None => &self.snapshot.entities[at],
        };
        Some((seen.map_or(self.state.tick, |seen| seen.since), entity))
    }

    fn place(&self, entity: SimId) -> Option<usize> {
        (self.snapshot.entities)
            .binary_search_by_key(&entity, |entity| entity.id)
            .ok()
    }

    /// What was seen of the row at `at`, if it waits.
    fn seen_at(&self, at: usize) -> Option<&Seen> {
        let found = (self.state.waiting).binary_search_by_key(&at, |row| row.at as usize);
        found.ok().map(|found| &self.seen[found])
    }

    /// Puts what `earlier` has newer of the rows that wait here into `seen`.
    /// Returns whether a snapshot before `earlier` can still have something
    /// newer, because `earlier` does not have one of the entities.
    fn learn(&self, seen: &mut [Seen], earlier: &CellRebuilt) -> bool {
        let mut more = false;
        for (row, seen) in self.state.waiting.iter().zip(seen) {
            if seen.since >= earlier.state.tick {
                continue;
            }
            let id = self.snapshot.entities[row.at as usize].id;
            let Some(at) = earlier.place(id) else {
                more = true;
                continue;
            };
            let (since, entity) = match earlier.seen_at(at) {
                Some(there) if there.since > seen.since => (
                    there.since,
                    Some(
                        there
                            .entity
                            .clone()
                            .unwrap_or_else(|| Arc::new(earlier.snapshot.entities[at])),
                    ),
                ),
                None if earlier.state.tick > seen.since => (
                    earlier.state.tick,
                    Some(Arc::new(earlier.snapshot.entities[at])),
                ),
                _ => continue,
            };
            *seen = Seen { since, entity };
        }
        more
    }
}

/// Tells the snapshots of `held` from place `from` on what the ones before
/// them have newer of the rows that wait. `held` are a cell's snapshots by
/// rising tick, and the one at `from` is new. It can have come after later
/// ones. What a snapshot was told stays with it when the ones before it are
/// forgotten.
pub(super) fn remember(held: &mut VecDeque<CellRebuilt>, from: usize) {
    for at in from..held.len() {
        let mut seen = std::mem::take(&mut held[at].seen);
        for earlier in held.range(..at).rev() {
            if !held[at].learn(&mut seen, earlier) {
                break;
            }
        }
        held[at].seen = seen;
    }
}

/// Rebuilds the snapshot of `cell` that `header` names from its packed
/// difference to `base`, and checks it. `waiting` are the places of the rows
/// that wait. Such a row must be the base's own.
pub fn rebuild_state(
    cell: u32,
    header: &FrameHeader,
    packed: &[u8],
    base: Option<&CellRebuilt>,
    waiting: &[u32],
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
    let mut state = CellState::of(
        header.tick,
        parts,
        bytes.into(),
        base.map(|base| &base.state),
    );
    state.waiting = kept_rows(&state, base.map(|base| &base.state), waiting)?;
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
    let snapshot = Arc::new(snapshot);
    let seen = (state.waiting.iter())
        .map(|row| Seen {
            since: row.since,
            entity: None,
        })
        .collect();
    Ok(CellRebuilt {
        state,
        frame,
        snapshot,
        seen,
    })
}

/// The rows of `now` at the places `waiting`, which rise, with the ticks that
/// they have in `base`.
fn kept_rows(
    now: &CellState,
    base: Option<&CellState>,
    waiting: &[u32],
) -> Result<Arc<[Waiting]>, CodecError> {
    if waiting.is_empty() {
        return Ok(Arc::default());
    }
    let wrong = |at: u32| CodecError::Invalid {
        what: "waiting row",
        at: at as usize,
    };
    let base = base.ok_or(wrong(waiting[0]))?;
    let rows = &now.parts.entities;
    let last = waiting.last().copied().unwrap_or(0);
    if last as usize >= rows.len() || !waiting.is_sorted_by(|a, b| a < b) {
        return Err(wrong(last));
    }
    let ids = waiting.iter().map(|at| rows[*at as usize].id);
    (waiting.iter().zip(sim::places(&base.parts.entities, ids)))
        .map(|(&at, had)| match had {
            Some(had) if now.same_row(at as usize, base, had) => Ok(Waiting {
                at,
                since: base.since(had),
            }),
            _ => Err(wrong(at)),
        })
        .collect()
}
