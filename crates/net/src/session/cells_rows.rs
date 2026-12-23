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
use super::server::{
    MAX_ENTITY_SKIPS, MTU_ENTITY_BUDGET, est_entity_delta, est_entity_delta_if_le, min_entity_delta,
};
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

    fn est_if_le(&mut self, base: &EntityPart, now: &EntityPart, max_cost: usize) -> Option<usize> {
        if Arc::ptr_eq(&base.cold, &now.cold) && Arc::ptr_eq(&base.mods, &now.mods) {
            let key = [
                Arc::as_ptr(&base.hot).cast::<u8>() as usize,
                Arc::as_ptr(&now.hot).cast::<u8>() as usize,
            ];
            if let Some(&cached) = self.0.get(&key) {
                return (cached <= max_cost).then_some(cached);
            }
            let cost = est_entity_delta_if_le(base, now, max_cost)?;
            self.0.insert(key, cost);
            Some(cost)
        } else {
            est_entity_delta_if_le(base, now, max_cost)
        }
    }
}

/// Reusable scratch buffers for [`choose_rows_into`] across receivers in a job.
#[derive(Default)]
pub(super) struct ChooseScratch {
    late: Vec<LateChange>,
    normal: Vec<NormalChange>,
    tail: Vec<NormalChange>,
    new: Vec<(f32, usize, usize)>,
    chosen: Vec<Vec<Option<Pick>>>,
    picks: Vec<Vec<Pick>>,
    next_skips: Vec<(u32, u8)>,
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
    choose_rows_into(cells, &mut cache, &mut scratch);
    scratch.picks.drain(..cells.len()).collect()
}

/// [`choose_rows`] sharing delta estimates and scratch buffers across receivers.
/// Writes the resulting pick lists into `scratch.picks[..cells.len()]`.
pub(super) fn choose_rows_into<'s>(
    cells: &mut [CellRows<'_>],
    cache: &mut DeltaCache,
    scratch: &'s mut ChooseScratch,
) -> &'s [Vec<Pick>] {
    if scratch.chosen.len() < cells.len() {
        scratch.chosen.resize_with(cells.len(), Vec::new);
    }
    if scratch.picks.len() < cells.len() {
        scratch.picks.resize_with(cells.len(), Vec::new);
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
            &mut scratch.late,
            &mut scratch.normal,
            &mut scratch.tail,
            &mut scratch.next_skips,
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
    for index in 0..cells.len() {
        let src = &scratch.chosen[index];
        let out = &mut scratch.picks[index];
        out.clear();
        out.reserve(src.len());
        for pick in src {
            if let Some(p) = *pick {
                out.push(p);
            }
        }
    }
    &scratch.picks[..cells.len()]
}

/// Converts an `f32` to a `u32` whose unsigned ordering matches `f32::total_cmp`.
fn sortable_f32(d: f32) -> u32 {
    let b = d.to_bits();
    let mask = ((b as i32) >> 31) as u32;
    b ^ (mask | 0x8000_0000)
}

/// A changed row that has waited past the overdue threshold.
struct LateChange {
    overdue: u64,
    dist: u32,
    at: u32,
    had: u32,
}

/// A changed row ordered strictly by `(sortable_f32(distance), at)` packed in `key`.
#[derive(Clone, Copy)]
struct NormalChange {
    key: u64,
    had: u32,
}

/// Chooses among the rows of one cell that the client has, and asks `new`
/// about each that it does not have, by its distance and its place.
///
/// A row names the sections of its mod components by their numbers in the
/// cell's list of sections. An old row under a new list would show the values
/// of another mod, or none. So nothing waits when the list has changed.
#[allow(clippy::too_many_arguments)]
fn changed_rows(
    cell: &mut CellRows<'_>,
    limit: usize,
    cache: &mut DeltaCache,
    late: &mut Vec<LateChange>,
    normal: &mut Vec<NormalChange>,
    tail: &mut Vec<NormalChange>,
    next_skips: &mut Vec<(u32, u8)>,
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
    late.clear();
    normal.clear();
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
                    let dist = sortable_f32(distance);
                    let is_late = skipped >= MAX_ENTITY_SKIPS || age >= OLD_STATE;
                    if is_late {
                        let overdue = u64::from(skipped) * back + age;
                        if overdue > 0 {
                            late.push(LateChange {
                                overdue,
                                dist,
                                at: at as u32,
                                had: had as u32,
                            });
                        } else {
                            normal.push(NormalChange {
                                key: (u64::from(dist) << 32) | (at as u64),
                                had: had as u32,
                            });
                        }
                    } else {
                        normal.push(NormalChange {
                            key: (u64::from(dist) << 32) | (at as u64),
                            had: had as u32,
                        });
                    }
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

    let mut first = true;
    let mut kept_count = 0usize;

    if !late.is_empty() {
        late.sort_unstable_by(|a, b| {
            b.overdue
                .cmp(&a.overdue)
                .then(a.dist.cmp(&b.dist))
                .then(a.at.cmp(&b.at))
        });
        for row in late.iter() {
            let (at, had) = (row.at as usize, row.had as usize);
            let send = if first {
                used += cache.est(&before[had], &rows[at]);
                first = false;
                true
            } else if used + min_entity_delta(&before[had], &rows[at]) > limit {
                false
            } else if let Some(bytes) = cache.est_if_le(&before[had], &rows[at], limit - used) {
                used += bytes;
                true
            } else {
                false
            };
            picks[at] = if send {
                Some(Pick::Now(at))
            } else {
                kept_count += 1;
                Some(Pick::Kept(had))
            };
        }
    }

    if !normal.is_empty() {
        if used >= limit {
            for row in normal.iter() {
                let at = (row.key & 0xffff_ffff) as usize;
                picks[at] = Some(Pick::Kept(row.had as usize));
            }
            kept_count += normal.len();
        } else {
            const PARTIAL_K: usize = 48;
            let head_end = if normal.len() > PARTIAL_K {
                normal.select_nth_unstable_by_key(PARTIAL_K - 1, |c| c.key);
                normal[..PARTIAL_K].sort_unstable_by_key(|c| c.key);
                PARTIAL_K
            } else {
                normal.sort_unstable_by_key(|c| c.key);
                normal.len()
            };
            let mut broke_early = false;
            for (idx, row) in normal[..head_end].iter().enumerate() {
                if !first && used + 4 > limit {
                    for rest in &normal[idx..] {
                        let at = (rest.key & 0xffff_ffff) as usize;
                        picks[at] = Some(Pick::Kept(rest.had as usize));
                    }
                    kept_count += normal.len() - idx;
                    broke_early = true;
                    break;
                }
                let at = (row.key & 0xffff_ffff) as usize;
                let had = row.had as usize;
                let must = first && used < limit;
                let send = if must {
                    used += cache.est(&before[had], &rows[at]);
                    first = false;
                    true
                } else if used + min_entity_delta(&before[had], &rows[at]) > limit {
                    false
                } else if let Some(bytes) = cache.est_if_le(&before[had], &rows[at], limit - used) {
                    used += bytes;
                    first = false;
                    true
                } else {
                    false
                };
                picks[at] = if send {
                    Some(Pick::Now(at))
                } else {
                    kept_count += 1;
                    Some(Pick::Kept(had))
                };
            }
            if !broke_early && head_end < normal.len() {
                if used + 4 > limit {
                    for rest in &normal[head_end..] {
                        let at = (rest.key & 0xffff_ffff) as usize;
                        picks[at] = Some(Pick::Kept(rest.had as usize));
                    }
                    kept_count += normal.len() - head_end;
                } else {
                    let remaining = limit - used;
                    tail.clear();
                    for &row in &normal[head_end..] {
                        let at = (row.key & 0xffff_ffff) as usize;
                        let had = row.had as usize;
                        if min_entity_delta(&before[had], &rows[at]) <= remaining
                            && cache
                                .est_if_le(&before[had], &rows[at], remaining)
                                .is_some()
                        {
                            tail.push(row);
                        } else {
                            picks[at] = Some(Pick::Kept(had));
                            kept_count += 1;
                        }
                    }
                    if !tail.is_empty() {
                        tail.sort_unstable_by_key(|c| c.key);
                        for (idx, row) in tail.iter().enumerate() {
                            if used + 4 > limit {
                                for rest in &tail[idx..] {
                                    let at = (rest.key & 0xffff_ffff) as usize;
                                    picks[at] = Some(Pick::Kept(rest.had as usize));
                                }
                                kept_count += tail.len() - idx;
                                break;
                            }
                            let at = (row.key & 0xffff_ffff) as usize;
                            let had = row.had as usize;
                            let send = if used + min_entity_delta(&before[had], &rows[at]) > limit {
                                false
                            } else if let Some(bytes) =
                                cache.est_if_le(&before[had], &rows[at], limit - used)
                            {
                                used += bytes;
                                true
                            } else {
                                false
                            };
                            picks[at] = if send {
                                Some(Pick::Now(at))
                            } else {
                                kept_count += 1;
                                Some(Pick::Kept(had))
                            };
                        }
                    }
                }
            }
        }
    }

    if kept_count == 0 {
        cell.skips.clear();
    } else {
        next_skips.clear();
        next_skips.reserve(kept_count);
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
        cell.skips.0.clear();
        cell.skips.0.extend_from_slice(next_skips);
    }
}
