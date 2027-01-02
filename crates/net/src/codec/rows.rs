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
//!           varint(count), then for each craft u32 id and its hash
//!           varint(len) shots, varint(len) tail end
//!           the hashes of the 9 shared parts (`sim::Parts::shared`)
//!           the digest and the highest id of the modules left
//!           the hash of the visitors, if there are any (`visitors`)
//! hash    = the first 16 bytes of the BLAKE3 of varint(len) bytes for each
//!           of the row's three parts, or of a shared part's or the visitors'
//!           bytes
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
//!
//! A craft that the receiver only sees keeps the body that it has in the base (`CraftPick`).
//! Its rounded place goes behind the check (`session::drawn`), and the client puts it into
//! `CellRebuilt::shown`.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::sync::Arc;

use sim::{
    CellFrame, EntityPart, EntityState, FramePos, Parts, Rebase, Redacted, RigidXform, SimId,
    Snapshot,
};

use super::cell::put_part;
use super::frame::proved;
use super::visitors::RowVisitors;
use super::{
    Check, CodecError, FrameHeader, Reader, Rebuilt, decode, decode_blob, encode_blob, encode_row,
    encode_with, put_varint, some_shots, unpack,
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
    /// The hash of each row of `parts`, and of each of its crafts.
    rows: Arc<[PartHash]>,
    crafts: Arc<[PartHash]>,
    visitors: RowVisitors,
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
    /// The same for a craft that the receiver only sees. The client is not told that the row
    /// waits, because it works out the row from the craft.
    Drawn(usize),
}

/// What a receiver's view has of a craft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftPick {
    /// The newest state.
    Now,
    /// The body that the receiver has already. This is the craft's place there. With `rest` the
    /// newest state of the other components goes, which has to be of the same components.
    Drawn { had: usize, rest: bool },
}

/// The hashes of `rows`. `known` are lists of rows with their hashes. A row that is in one of
/// them in the same memory is not hashed again.
fn row_hashes(rows: &[EntityPart], known: &[(&[EntityPart], &[PartHash])]) -> Arc<[PartHash]> {
    let mut record = Vec::new();
    let ids = || rows.iter().map(|row| row.id);
    let mut places: Vec<_> = (known.iter())
        .map(|(rows, hashes)| (rows, hashes, sim::places(rows, ids())))
        .collect();
    (rows.iter())
        .map(|row| {
            let mut found = None;
            for (rows, hashes, places) in &mut places {
                let at = places.next().flatten();
                let same = at.filter(|&at| rows[at].is(row));
                found = found.or(same.map(|at| hashes[at]));
            }
            found.unwrap_or_else(|| {
                record.clear();
                for part in [&row.hot, &row.cold, &row.mods] {
                    put_bytes(&mut record, part);
                }
                part_hash(&record)
            })
        })
        .collect()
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
        let known = before.map(|before| &before.visitors);
        let visitors = RowVisitors::among(&snapshot.visitors, &parts.entities, known);
        CellState::made(snapshot.tick, parts, visitors, frame, before)
    }

    /// The state that `parts` are of. The host needs it when a player goes
    /// from the classic form to the cell form (`CellActivate::adopt`). The
    /// player's last classic snapshot was filtered, so it exists only as
    /// `Parts`. No row waits in it, because the classic form does not say
    /// which rows do. That form does not have visitors either.
    pub fn of(tick: u64, parts: Parts, frame: Arc<[u8]>, before: Option<&CellState>) -> CellState {
        CellState::made(tick, parts, RowVisitors::default(), frame, before)
    }

    pub(super) fn made(
        tick: u64,
        parts: Parts,
        visitors: RowVisitors,
        frame: Arc<[u8]>,
        before: Option<&CellState>,
    ) -> CellState {
        let known = before.map(|before| (&before.parts.entities[..], &before.rows[..]));
        let rows = row_hashes(&parts.entities, known.as_slice());
        let known = before.map(|before| (&before.parts.crafts[..], &before.crafts[..]));
        let crafts = row_hashes(&parts.crafts, known.as_slice());
        CellState::with_rows(tick, parts, [rows, crafts], visitors, frame, before)
    }

    /// `made`, with the hashes of the rows and of the crafts known.
    fn with_rows(
        tick: u64,
        parts: Parts,
        [rows, crafts]: [Arc<[PartHash]>; 2],
        visitors: RowVisitors,
        frame: Arc<[u8]>,
        before: Option<&CellState>,
    ) -> CellState {
        let now = parts.shared();
        let shared = std::array::from_fn(|at| match before {
            Some(before) if Arc::ptr_eq(before.parts.shared()[at], now[at]) => before.shared[at],
            _ => part_hash(now[at]),
        });
        thread_local! {
            static OUTLINE: RefCell<Vec<u8>> = RefCell::default();
        }
        let check = OUTLINE.with_borrow_mut(|outline| {
            outline.clear();
            put_bytes(outline, &frame);
            put_bytes(outline, &parts.head);
            let put_rows = |rows: &[EntityPart], hashes: &[PartHash], outline: &mut Vec<u8>| {
                put_varint(outline, rows.len() as u64);
                for (row, hash) in rows.iter().zip(hashes) {
                    outline.extend_from_slice(&row.id.0.to_le_bytes());
                    outline.extend_from_slice(hash);
                }
            };
            put_rows(&parts.entities, &rows, outline);
            put_bytes(outline, &parts.tail);
            put_rows(&parts.crafts, &crafts, outline);
            put_bytes(outline, &parts.shots);
            put_bytes(outline, &parts.tail_end);
            outline.extend_from_slice(shared.as_flattened());
            outline.extend_from_slice(&parts.stash.digest());
            outline.extend_from_slice(&parts.stash.ids_end().to_le_bytes());
            if !visitors.bytes.is_empty() {
                outline.extend_from_slice(&part_hash(&visitors.bytes));
            }
            Check::first_of(blake3::hash(outline).as_bytes())
        });
        CellState {
            tick,
            check,
            parts: Arc::new(parts),
            frame,
            rows,
            crafts,
            visitors,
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

    /// `since` for rows that are asked for by rising place. It goes through the
    /// rows that wait only once.
    pub fn since_rising(&self) -> impl FnMut(usize) -> u64 {
        let mut waiting = self.waiting.iter().peekable();
        move |at| {
            while waiting.next_if(|row| (row.at as usize) < at).is_some() {}
            let found = waiting.peek().filter(|row| row.at as usize == at);
            found.map_or(self.tick, |row| row.since)
        }
    }

    /// Whether the row at `at` has the bytes of the row at `other_at` of
    /// `other`.
    pub fn same_row(&self, at: usize, other: &CellState, other_at: usize) -> bool {
        self.rows[at] == other.rows[other_at]
    }

    /// Whether the entity `id` has the number in this state that it has in
    /// `other`. The number of an object changes when the object leaves the cell
    /// and comes back.
    pub fn same_number(&self, id: SimId, other: &CellState) -> bool {
        Arc::ptr_eq(&self.visitors.who, &other.visitors.who)
            || self.visitors.number_of(id) == other.visitors.number_of(id)
    }

    /// How many bytes the facts of the visitors take.
    pub fn visitor_bytes(&self) -> usize {
        self.visitors.bytes.len()
    }

    /// Whether a client is shown the same with `other`: the same rows,
    /// visitors, shared parts, tail and frame. The head is not compared, because
    /// it has the tick and changes in every step.
    pub fn shows_what(&self, other: &CellState) -> bool {
        let (rows, others) = (&self.parts.entities, &other.parts.entities);
        self.rows == other.rows
            && self.crafts == other.crafts
            && self.parts.shots == other.parts.shots
            && self.parts.tail_end == other.parts.tail_end
            && self.visitors.bytes == other.visitors.bytes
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
        self.view_drawn(base, picks, (&[], None), redacted)
    }

    /// `view` for a receiver who only sees some of the crafts. `crafts` has a pick for each craft
    /// of `redacted`, or of this state without it. It is empty when all of them go as they are.
    /// `shots` are the places of the shots that go, or None when all of them do.
    pub fn view_drawn(
        &self,
        base: Option<&CellState>,
        picks: &[Pick],
        (crafts, shots): (&[CraftPick], Option<&[usize]>),
        redacted: Option<&Redacted>,
    ) -> CellState {
        let whole = redacted.is_none()
            && shots.is_none()
            && crafts.iter().all(|pick| *pick == CraftPick::Now)
            && picks.len() == self.rows.len()
            && (picks.iter().enumerate()).all(|(at, pick)| *pick == Pick::Now(at));
        if whole {
            return self.clone();
        }
        let mut entities = Vec::with_capacity(picks.len());
        let mut rows = Vec::with_capacity(picks.len());
        let mut waiting = Vec::new();
        let mut since = base.map(CellState::since_rising);
        for pick in picks {
            let (state, at) = match (*pick, base, &mut since) {
                (Pick::Now(at), _, _) => (self, at),
                (Pick::Kept(at), Some(base), Some(since)) => {
                    waiting.push(Waiting {
                        at: entities.len() as u32,
                        since: since(at),
                    });
                    (base, at)
                }
                (Pick::Drawn(at), Some(base), _) => (base, at),
                (Pick::Kept(_) | Pick::Drawn(_), _, _) => continue,
            };
            entities.push(state.parts.entities[at].clone());
            rows.push(state.rows[at]);
        }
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
        let known = base.map(|base| &base.visitors);
        let visitors = RowVisitors::among(&self.visitors.who, &entities, known);
        let mut parts = parts_with(&self.parts, entities, redacted);
        for (row, pick) in parts.crafts.iter_mut().zip(crafts) {
            if let (CraftPick::Drawn { had, rest }, Some(base)) = (pick, base) {
                let old = &base.parts.crafts[*had];
                row.hot = old.hot.clone();
                if !rest {
                    row.cold = old.cold.clone();
                }
            }
        }
        if let Some(shots) = shots {
            parts.shots = some_shots(&parts.shots, shots);
        }
        let own = (&self.parts.crafts[..], &self.crafts[..]);
        let known = base.map(|base| (&base.parts.crafts[..], &base.crafts[..]));
        let crafts = match known {
            Some(known) => row_hashes(&parts.crafts, &[own, known]),
            None => row_hashes(&parts.crafts, &[own]),
        };
        CellState {
            waiting: waiting.into(),
            ..CellState::with_rows(
                self.tick,
                parts,
                [rows.into(), crafts],
                visitors,
                self.frame.clone(),
                Some(self),
            )
        }
    }
}

/// `whole` as one receiver is sent it, with the rows `entities` in place of its
/// own. `redacted` is the tail for a receiver who may not know of some entities.
/// What no client is sent is left out.
pub fn parts_with(whole: &Parts, entities: Vec<EntityPart>, redacted: Option<&Redacted>) -> Parts {
    let mut mod_components = whole.mod_components.clone();
    if sim::components::has_mod_sections(&mod_components) {
        mod_components = match redacted {
            Some(told) => told.mod_components(whole, &entities),
            None => sim::components::recompute_parts_headers(&mod_components, &entities, |_| true),
        };
    }
    Parts {
        head: redacted.map_or_else(|| whole.head.clone(), |told| told.head(whole)),
        tail: redacted.map_or(&whole.tail, |told| &told.tail).clone(),
        crafts: redacted.map_or(&whole.crafts, |told| &told.crafts).clone(),
        shots: redacted.map_or(&whole.shots, |told| &told.shots).clone(),
        tail_end: whole.tail_end.clone(),
        tail_cold: match redacted {
            Some(redacted) => redacted.tail_cold(whole),
            None => whole.tail_cold.clone(),
        },
        mod_kv: whole.mod_kv.clone(),
        authority_components: sim::components::empty_sections_bytes(),
        authority_kv: sim::kv::empty_kv_bytes(),
        deferred_mod_events: sim::kv::empty_deferred_events_bytes(),
        contacts: Parts::default().contacts,
        mod_data: Default::default(),
        stash: whole.stash.clone(),
        entities,
        mod_components,
    }
}

/// A table that is found by the addresses of two parts of rows. Whoever has one
/// keeps the rows alive, so that no address is used again.
pub(crate) type ByAddress<T> = HashMap<[usize; 2], T, BuildHasherDefault<AddressHasher>>;

/// Mixes addresses. They come from this process, so nobody can choose them to
/// make a table slow.
#[derive(Default)]
pub(crate) struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(size_of::<usize>()) {
            let mut address = [0; size_of::<usize>()];
            address[..part.len()].copy_from_slice(part);
            self.write_usize(usize::from_ne_bytes(address));
        }
    }

    fn write_usize(&mut self, address: usize) {
        self.0 = (self.0 ^ address as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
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
    rows: ByAddress<Encoded<'a>>,
    /// The memory for a state before and after it is packed.
    exact: Vec<u8>,
    packed: Vec<u8>,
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
        let row = match self.rows.entry(hot_addresses(before, after)) {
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

/// The addresses of the hot parts of a row that a receiver has and of the one
/// that it gets.
pub(crate) fn hot_addresses(before: &EntityPart, after: &EntityPart) -> [usize; 2] {
    [before, after].map(|row| Arc::as_ptr(&row.hot).addr())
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
    (now.visitors).put(base.map(|base| &base.visitors), &mut exact);
    encode_blob(base.map(|base| &base.frame[..]), &now.frame, &mut exact);
    encode_with(
        base.map(|base| &*base.parts),
        &now.parts,
        |kind, before, after, out| cache.put(kind, before, after, out),
        &mut exact,
    );
    let back = base.map_or(0, |base| now.tick - base.tick);
    let len = put_part(back, now.check, &exact, &mut cache.packed, out);
    cache.exact = exact;
    len
}

/// The newest state of an entity that a client has seen. It is a copy, so that
/// it does not keep the whole snapshot that it is from in memory.
#[derive(Debug, Clone)]
struct Seen {
    since: u64,
    /// `CellFrame::moved_steps` of the cell at that tick.
    moved_steps: [i32; 3],
    entity: Arc<EntityState>,
}

/// A cell's snapshot that a client rebuilt and checked.
#[derive(Debug, Clone)]
pub struct CellRebuilt {
    pub state: CellState,
    pub frame: CellFrame,
    /// The snapshot as the host sent it, which is the base for later ones. A
    /// row that waits is older there than what the client may have drawn, so
    /// entities are drawn from `newest`. The crafts that the player only sees
    /// have old places there.
    pub snapshot: Arc<Snapshot>,
    /// `snapshot` with the places of those crafts (`session::drawn`). It is
    /// what the client draws, and what it predicts from.
    pub shown: Arc<Snapshot>,
    /// For each row of `state.waiting` the newest state that the client has
    /// seen up to this snapshot.
    seen: Vec<Seen>,
}

impl CellRebuilt {
    /// The snapshot that a client rebuilt last in the classic form, as the
    /// first one of its cell in the cell form (`CellActivate::adopt`). `frame`
    /// is the cell's frame in the activation. `before` is an earlier snapshot
    /// that was adopted. What did not change since then is not hashed again.
    pub fn adopted(last: &Rebuilt, frame: CellFrame, before: Option<&CellRebuilt>) -> CellRebuilt {
        let bytes = sim::cell_frame_bytes(&frame).into();
        let before = before.map(|before| &before.state);
        let state = CellState::of(last.tick, (*last.parts).clone(), bytes, before);
        CellRebuilt {
            state,
            frame,
            snapshot: last.snapshot.clone(),
            shown: last.snapshot.clone(),
            seen: Vec::new(),
        }
    }

    /// The newest state of `entity` that the client has seen up to this
    /// snapshot, and its tick. None when the snapshot does not have it.
    pub fn newest(&self, entity: SimId) -> Option<(u64, &EntityState)> {
        Some(self.newest_at(self.place(entity)?))
    }

    fn newest_at(&self, at: usize) -> (u64, &EntityState) {
        match self.seen_at(at) {
            Some(seen) => (seen.since, &seen.entity),
            None => (self.state.tick, &self.shown.entities[at]),
        }
    }

    /// The place of the state that `newest` returns. The origin of the cell can
    /// have moved since that state.
    pub fn newest_place(&self, entity: SimId) -> Option<FramePos> {
        let seen = self.seen_at(self.place(entity)?);
        Some(FramePos {
            cell: self.frame.id,
            moved_steps: seen.map_or(self.frame.moved_steps, |seen| seen.moved_steps),
            at: self.newest(entity)?.1.position,
        })
    }

    /// The snapshot with only what is near the player's body `own`
    /// (`sim::interest::near`), each entity in the newest state seen. The
    /// places are in the cell's frame as it is when its origin was moved by
    /// `moved_steps`. So is `enters`, where the body enters the cell.
    pub fn near(
        &self,
        own: Option<SimId>,
        enters: Option<[f32; 3]>,
        moved_steps: [i32; 3],
    ) -> Snapshot {
        let now = CellFrame {
            moved_steps,
            ..self.frame
        };
        let way = now.since(self.frame.moved_steps);
        let enters = enters.map(|at| way.inverse().apply_metres(at));
        let mut few = sim::interest::near(&self.shown, own, enters);
        for entity in &mut few.entities {
            let seen = self.place(entity.id).and_then(|at| self.seen_at(at));
            if let Some(seen) = seen {
                *entity = *seen.entity;
                entity.rebase(self.frame.since(seen.moved_steps));
            }
        }
        if way != RigidXform::IDENTITY {
            few.rebase(way);
        }
        few
    }

    /// The newest state of the entity at `at` that the client has seen up to
    /// this snapshot, to keep.
    fn seen_of(&self, at: usize) -> Seen {
        self.seen_at(at).cloned().unwrap_or_else(|| Seen {
            since: self.state.tick,
            moved_steps: self.frame.moved_steps,
            entity: Arc::new(self.shown.entities[at]),
        })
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
            let entity = &self.snapshot.entities[row.at as usize];
            let Some(at) = earlier.place(entity.id) else {
                more = true;
                continue;
            };
            // It can have been another object of the table in between.
            let (since, there) = earlier.newest_at(at);
            if since > seen.since && there.kind == entity.kind {
                *seen = earlier.seen_of(at);
            }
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
    let visitors = RowVisitors::take(&mut input, base.map(|base| &base.state.visitors))?;
    let bytes = decode_blob(
        &mut input,
        base.map(|base| &base.state.frame[..]),
        "cell frame",
    )?;
    let parts = decode(base.map(|base| &*base.state.parts), &exact[input.at..])?;
    let mut state = CellState::made(
        header.tick,
        parts,
        visitors,
        bytes.into(),
        base.map(|base| &base.state),
    );
    state.waiting = kept_rows(&state, base.map(|base| &base.state), waiting)?;
    let mut snapshot = proved(header, &state.parts, state.check, |parts| match base {
        Some(base) => Snapshot::join_onto(parts, (&base.state.parts, &base.snapshot)),
        None => Snapshot::join(parts),
    })?;
    if !state.visitors.fit(&snapshot) {
        return Err(CodecError::Invalid {
            what: "visitors",
            at: 0,
        });
    }
    snapshot.visitors = state.visitors.who.clone();
    let frame = sim::read_cell_frame(&state.frame).map_err(CodecError::Snapshot)?;
    if frame.id.0 != cell {
        return Err(CodecError::Invalid {
            what: "cell of a frame",
            at: 0,
        });
    }
    let seen = (state.waiting.iter())
        .map(|row| {
            let entity = state.parts.entities[row.at as usize].id;
            let seen = base.and_then(|base| Some(base.seen_of(base.place(entity)?)));
            seen.expect("a row that waits is the base's own")
        })
        .collect();
    let snapshot = Arc::new(snapshot);
    Ok(CellRebuilt {
        state,
        frame,
        shown: snapshot.clone(),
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
