//! Which rows of its cells a player is sent in one send, in a session with
//! several active cells.
//!
//! ```text
//! the cell of the player's body   900 bytes of changed rows, all new rows
//! every other cell                300 bytes of changed rows
//! all other cells together        2,000 bytes of new rows, nearest first
//! ```
//!
//! A row that does not fit waits. The view then has the row as it is in the
//! base, which is the client's confirmed snapshot. The client is told which
//! rows wait and keeps the newest state that it has seen of each
//! (`codec::CellRebuilt::newest`). It does not know a new entity yet.
//!
//! A new row goes in every send until the client confirms a snapshot that has
//! it. With a base that is 8 sends old it goes 8 times, so the client gets the
//! rows behind it that much later.
//!
//! The rows that must go (`Wish::Always`) go first and are never left out. The
//! others go by their distance, until one of them has waited too long. It has
//! when it waited in `MAX_ENTITY_SKIPS` sends, or when its state in the base is
//! `OLD_STATE` ticks old. Such rows go before nearer ones, and one of them goes
//! even when there is no room.
//!
//! The sends since a row went are not enough to choose the row that has waited
//! longest. When the base is always 8 sends old, a send is built on the send 8
//! before it, so there are 8 chains of views that do not know of each other. A
//! row that goes in every eighth send is always in the same chain, and the
//! other 7 chains have an old state of it. If the client loses that chain, it
//! is shown the old state. The order therefore counts both times: the sends
//! since the row went, each as long as the base is old, and the age of the
//! row's state in the base.
//!
//! A row whose state in the base is `MAX_STATE_AGE` old always goes, also when
//! there is no room. So no view has an older state of a row than that.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use sim::{EntityPart, Portal, Snapshot};

use super::cells_msg::MAX_GATES;
use super::server::{MAX_ENTITY_SKIPS, MTU_ENTITY_BUDGET, est_entity_delta, min_entity_delta};
use crate::codec::{CellState, Pick, pack};

/// The most bytes of changed rows for a cell in which the body is not.
const OTHER_BYTES: usize = 300;
/// The most bytes of new rows for all cells in which the body is not. One new
/// row goes even when it is longer.
const NEW_BYTES: usize = 2_000;
/// The oldest state of a row, in ticks, that a view may have: 2 seconds.
pub const MAX_STATE_AGE: u64 = 250;
/// The age in ticks from which a row goes before nearer ones: 1 second.
const OLD_STATE: u64 = MAX_STATE_AGE / 2;
/// The most creatures of one cell. More need too much time in each step from
/// the host's world to the client's.
pub const MAX_CREATURES: usize = 200;

/// Why a cell cannot be a part of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooLarge {
    /// It has so many portals, more than `MAX_GATES`.
    Portals(usize),
    /// It has so many creatures, more than `MAX_CREATURES`.
    Creatures(usize),
}

/// Whether players can be in a cell with `portals`. The host asks when the
/// portals change, and with the cell's first snapshot when it begins to run.
/// The dead count too. A sheet does not tell a creature from a thing, because
/// a snapshot has only the sheets that are not in the module's data.
pub fn fits(portals: &[Portal], begins: Option<&Snapshot>) -> Result<(), TooLarge> {
    let entities = begins.map_or(&[][..], |snapshot| &snapshot.entities);
    let fighters = entities.iter().filter(|entity| entity.fighter.is_some());
    let creatures = fighters.count();
    if portals.len() > MAX_GATES {
        return Err(TooLarge::Portals(portals.len()));
    }
    if creatures > MAX_CREATURES {
        return Err(TooLarge::Creatures(creatures));
    }
    Ok(())
}

/// What a player is sent of an entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wish {
    /// Nothing. A client that has the entity is told to remove it.
    Hidden,
    /// Every change: the player's own body, and an entity that crossed and
    /// whose crossing the client has not confirmed.
    Always,
    /// Its changes as there is room. This is the square of its distance from
    /// the player's point of view.
    Near(f32),
}

/// In how many sends in a row an entity's change waited, sorted by entity id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skips(Vec<(u32, u8)>);

impl Skips {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn clear(&mut self) {
        self.0.clear();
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

/// Shared cache of [`est_entity_delta`] results across all receivers of one
/// send job, keyed by `(base.hot ptr, now.hot ptr)` for rows whose `cold` and
/// `mods` parts are pointer-identical.
#[derive(Default)]
pub(super) struct DeltaCache(HashMap<[usize; 2], usize, BuildHasherDefault<PtrHasher>>);

impl DeltaCache {
    pub(super) fn with_capacity(cap: usize) -> Self {
        Self(HashMap::with_capacity_and_hasher(
            cap,
            BuildHasherDefault::default(),
        ))
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    #[inline]
    fn est(&mut self, base: &EntityPart, now: &EntityPart) -> usize {
        if Arc::ptr_eq(&base.cold, &now.cold) && Arc::ptr_eq(&base.mods, &now.mods) {
            let key = [
                Arc::as_ptr(&base.hot).cast::<u8>() as usize,
                Arc::as_ptr(&now.hot).cast::<u8>() as usize,
            ];
            *self
                .0
                .entry(key)
                .or_insert_with(|| est_entity_delta(base, now))
        } else {
            est_entity_delta(base, now)
        }
    }
}

/// Reusable scratch buffers for [`choose_rows_cached`] across receivers in a job.
#[derive(Default)]
pub(super) struct ChooseScratch {
    waiting: Vec<Change>,
    new: Vec<(f32, usize, usize)>,
    chosen: Vec<Vec<Option<Pick>>>,
}

/// One cell in one player's send.
pub struct CellRows<'a> {
    /// The player's body is in the cell.
    pub own: bool,
    pub now: &'a CellState,
    /// What the client has. Without it the cell's keyframe goes.
    pub base: Option<&'a CellState>,
    /// One for each row of `now`.
    pub wishes: Vec<Wish>,
    pub skips: &'a mut Skips,
}

/// The rows of every cell for one send (`CellState::view`).
pub fn choose_rows(cells: &mut [CellRows<'_>]) -> Vec<Vec<Pick>> {
    let mut cache = DeltaCache::default();
    let mut scratch = ChooseScratch::default();
    choose_rows_cached(cells, &mut cache, &mut scratch)
}

/// [`choose_rows`] sharing delta estimates and scratch buffers across receivers.
pub(super) fn choose_rows_cached(
    cells: &mut [CellRows<'_>],
    cache: &mut DeltaCache,
    scratch: &mut ChooseScratch,
) -> Vec<Vec<Pick>> {
    if scratch.chosen.len() < cells.len() {
        scratch.chosen.resize_with(cells.len(), Vec::new);
    }
    scratch.new.clear();
    for (index, cell) in cells.iter_mut().enumerate() {
        let own = cell.own;
        let limit = if own { MTU_ENTITY_BUDGET } else { OTHER_BYTES };
        let picks_buf = &mut scratch.chosen[index];
        changed_rows(
            cell,
            limit,
            cache,
            &mut scratch.waiting,
            picks_buf,
            |distance, at| {
                if !own {
                    scratch.new.push((distance, index, at));
                }
                own
            },
        );
    }
    if !scratch.new.is_empty() {
        scratch
            .new
            .sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut used = 0;
        for &(_, index, at) in &scratch.new {
            let row = &cells[index].now.parts.entities[at];
            let bytes = pack(&[&row.hot[..], &row.cold, &row.mods].concat()).len();
            if used > 0 && used + bytes > NEW_BYTES {
                break;
            }
            used += bytes;
            scratch.chosen[index][at] = Some(Pick::Now(at));
        }
    }
    (0..cells.len())
        .map(|index| {
            let src = &scratch.chosen[index];
            let mut out = Vec::with_capacity(src.len());
            for pick in src {
                if let Some(p) = *pick {
                    out.push(p);
                }
            }
            out
        })
        .collect()
}

/// A row that the client has and that changed since then.
struct Change {
    /// Its place in the new state, and in the base.
    at: usize,
    had: usize,
    /// How long it has waited, or 0 while its distance decides.
    overdue: u64,
    distance: f32,
}

/// Chooses among the rows of one cell that the client has, and asks `new`
/// about each that it does not have, by its distance and its place.
///
/// A row names the sections of its mod components by their numbers in the
/// cell's list of sections. An old row under a new list would show the values
/// of another mod, or none. So nothing waits when the list has changed.
fn changed_rows(
    cell: &mut CellRows<'_>,
    limit: usize,
    cache: &mut DeltaCache,
    waiting: &mut Vec<Change>,
    picks: &mut Vec<Option<Pick>>,
    mut new: impl FnMut(f32, usize) -> bool,
) {
    let rows = &cell.now.parts.entities;
    picks.clear();
    picks.reserve(rows.len());
    let same_sections = |base: &&CellState| {
        let lists = [&base.parts, &cell.now.parts].map(|parts| &parts.mod_components);
        sim::components::same_section_layout(lists[0], lists[1])
    };
    let Some(base) = cell.base.filter(same_sections) else {
        cell.skips.clear();
        for (at, wish) in cell.wishes.iter().enumerate() {
            picks.push((*wish != Wish::Hidden).then_some(Pick::Now(at)));
        }
        return;
    };
    let before = &base.parts.entities;
    let back = cell.now.tick.saturating_sub(base.tick);
    let mut used = 0;
    waiting.clear();
    let old_skips = &cell.skips.0;
    let mut skip_cur = 0usize;
    let mut since_cur = base.waiting_cursor();
    let mut base_cur = 0usize;
    let same_len = before.len() == rows.len();
    for (at, row) in rows.iter().enumerate() {
        let id = row.id;
        let had = if same_len && before[at].id == id {
            base_cur = at + 1;
            Some(at)
        } else {
            while base_cur < before.len() && before[base_cur].id < id {
                base_cur += 1;
            }
            if base_cur < before.len() && before[base_cur].id == id {
                let found = base_cur;
                base_cur += 1;
                Some(found)
            } else {
                None
            }
        };
        let changed = had.filter(|&had| !cell.now.same_row(at, base, had));
        let pick = match (cell.wishes[at], had) {
            (Wish::Hidden, _) => None,
            (Wish::Near(distance), None) => new(distance, at).then_some(Pick::Now(at)),
            (Wish::Near(distance), Some(had)) if changed.is_some() => {
                let id_raw = id.0;
                while skip_cur < old_skips.len() && old_skips[skip_cur].0 < id_raw {
                    skip_cur += 1;
                }
                let skipped = if skip_cur < old_skips.len() && old_skips[skip_cur].0 == id_raw {
                    old_skips[skip_cur].1
                } else {
                    0
                };
                let age = cell.now.tick.saturating_sub(since_cur.since(had));
                if age < MAX_STATE_AGE {
                    let late = skipped >= MAX_ENTITY_SKIPS || age >= OLD_STATE;
                    waiting.push(Change {
                        at,
                        had,
                        overdue: u64::from(late) * (u64::from(skipped) * back + age),
                        distance,
                    });
                    None
                } else {
                    used += cache.est(&before[had], row);
                    Some(Pick::Now(at))
                }
            }
            _ => {
                if let Some(had) = changed {
                    used += cache.est(&before[had], row);
                }
                Some(Pick::Now(at))
            }
        };
        picks.push(pick);
    }
    // `a.at.cmp(&b.at)` is a strict total order, so unstable sort matches stable sort.
    // Partial-sort top K first; once budget is exhausted, remaining rows are kept in any order.
    const PARTIAL_K: usize = 64;
    let cmp = |a: &Change, b: &Change| {
        (b.overdue.cmp(&a.overdue))
            .then(a.distance.total_cmp(&b.distance))
            .then(a.at.cmp(&b.at))
    };
    let mut sorted_end = waiting.len();
    if waiting.len() > PARTIAL_K {
        waiting.select_nth_unstable_by(PARTIAL_K - 1, cmp);
        waiting[..PARTIAL_K].sort_unstable_by(cmp);
        sorted_end = PARTIAL_K;
    } else {
        waiting.sort_unstable_by(cmp);
    }
    let mut first = true;
    let mut kept_count = 0usize;
    let mut idx = 0usize;
    let total_waiting = waiting.len();
    while idx < total_waiting {
        if !first && used + 2 > limit {
            for row in &waiting[idx..] {
                picks[row.at] = Some(Pick::Kept(row.had));
            }
            kept_count += total_waiting - idx;
            break;
        }
        if idx == sorted_end {
            waiting[sorted_end..].sort_unstable_by(cmp);
            sorted_end = total_waiting;
        }
        let row = &waiting[idx];
        let must = first && (used < limit || row.overdue > 0);
        let send = if must {
            used += cache.est(&before[row.had], &rows[row.at]);
            first = false;
            true
        } else if used + min_entity_delta(&before[row.had], &rows[row.at]) > limit {
            false
        } else {
            let bytes = cache.est(&before[row.had], &rows[row.at]);
            if used + bytes <= limit {
                used += bytes;
                first = false;
                true
            } else {
                false
            }
        };
        picks[row.at] = if send {
            Some(Pick::Now(row.at))
        } else {
            kept_count += 1;
            Some(Pick::Kept(row.had))
        };
        idx += 1;
    }
    if kept_count == 0 {
        cell.skips.clear();
    } else {
        let mut next_skips = Vec::with_capacity(kept_count);
        let mut cur = 0usize;
        for (at, pick) in picks.iter().enumerate() {
            if matches!(pick, Some(Pick::Kept(_))) {
                let id = rows[at].id.0;
                while cur < old_skips.len() && old_skips[cur].0 < id {
                    cur += 1;
                }
                let skipped = if cur < old_skips.len() && old_skips[cur].0 == id {
                    old_skips[cur].1
                } else {
                    0
                };
                next_skips.push((id, skipped.saturating_add(1)));
            }
        }
        cell.skips.0 = next_skips;
    }
}
