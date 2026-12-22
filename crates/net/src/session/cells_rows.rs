//! Which rows of its cells a player is sent in one send, in a session with
//! several active cells.
//!
//! ```text
//! the cell of the player's body   900 bytes of changed rows, all new rows
//! every other cell                300 bytes of changed rows
//! all other cells together        2,000 bytes of new rows, nearest first
//! ```
//!
//! A row that does not fit waits. The client keeps the row that it has, and
//! does not know a new entity yet. The rows that must go (`Wish::Always`) go
//! first and are never left out. A row that waited in `MAX_ENTITY_SKIPS` sends
//! goes before nearer ones, the longest waiting first, and one of them goes
//! even when there is no room. So every row goes in the end.

use std::collections::BTreeMap;

use sim::{PortalSpec, Snapshot};

use super::cells_msg::MAX_GATES;
use super::server::{MAX_ENTITY_SKIPS, MTU_ENTITY_BUDGET, est_entity_delta};
use crate::codec::{CellState, Pick, pack};

/// The most bytes of changed rows for a cell in which the body is not.
const OTHER_BYTES: usize = 300;
/// The most bytes of new rows for all cells in which the body is not. One new
/// row goes even when it is longer.
const NEW_BYTES: usize = 2_000;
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

/// Whether players can be in the cell of `snapshot`, which has `portals`. The
/// host asks before it makes the cell active.
pub fn fits(portals: &[PortalSpec], snapshot: &Snapshot) -> Result<(), TooLarge> {
    let creatures = (snapshot.entities.iter())
        .filter(|entity| entity.sheet.is_some())
        .count();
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

/// In how many sends in a row an entity's change waited, by the entity's id.
pub type Skips = BTreeMap<u32, u8>;

/// One cell in one player's send.
pub struct CellRows<'a> {
    pub now: &'a CellState,
    /// What the client has. Without it the cell's keyframe goes.
    pub base: Option<&'a CellState>,
    /// One for each row of `now`.
    pub wishes: Vec<Wish>,
    pub skips: &'a mut Skips,
}

/// The rows of every cell for one send (`CellState::view`). The first cell is
/// the one of the player's body.
pub fn choose_rows(cells: &mut [CellRows<'_>]) -> Vec<Vec<Pick>> {
    let mut chosen: Vec<Vec<Option<Pick>>> = Vec::with_capacity(cells.len());
    // New rows of the other cells: distance, cell, place.
    let mut new: Vec<(f32, usize, usize)> = Vec::new();
    for (index, cell) in cells.iter_mut().enumerate() {
        let limit = if index == 0 {
            MTU_ENTITY_BUDGET
        } else {
            OTHER_BYTES
        };
        chosen.push(changed_rows(cell, limit, |distance, at| {
            if index > 0 {
                new.push((distance, index, at));
            }
            index == 0
        }));
    }
    new.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut used = 0;
    for (_, index, at) in new {
        let row = &cells[index].now.parts.entities[at];
        let bytes = pack(&[&row.hot[..], &row.cold, &row.mods].concat()).len();
        if used > 0 && used + bytes > NEW_BYTES {
            break;
        }
        used += bytes;
        chosen[index][at] = Some(Pick::Now(at));
    }
    (chosen.into_iter())
        .map(|rows| rows.into_iter().flatten().collect())
        .collect()
}

/// Chooses among the rows of one cell that the client has, and asks `new`
/// about each that it does not have, by its distance and its place.
fn changed_rows(
    cell: &mut CellRows<'_>,
    limit: usize,
    mut new: impl FnMut(f32, usize) -> bool,
) -> Vec<Option<Pick>> {
    let rows = &cell.now.parts.entities;
    let Some(base) = cell.base else {
        cell.skips.clear();
        let seen = cell.wishes.iter().enumerate();
        return seen
            .map(|(at, wish)| (*wish != Wish::Hidden).then_some(Pick::Now(at)))
            .collect();
    };
    let before = &base.parts.entities;
    let mut used = 0;
    // Rows that may wait: how long they waited, the distance, and the places.
    let mut waiting: Vec<(u8, f32, usize, usize, usize)> = Vec::new();
    let mut skips = Skips::new();
    let places = sim::places(before, rows.iter().map(|row| row.id));
    let mut picks: Vec<Option<Pick>> = (places.enumerate())
        .map(|(at, had)| {
            let changed = had.filter(|&had| !cell.now.same_row(at, base, had));
            let bytes = changed.map_or(0, |had| est_entity_delta(&before[had], &rows[at]));
            let sent = match (cell.wishes[at], had) {
                (Wish::Hidden, _) => false,
                (Wish::Near(distance), None) => new(distance, at),
                (Wish::Near(distance), Some(had)) if changed.is_some() => {
                    let skipped = cell.skips.get(&rows[at].id.0).copied().unwrap_or(0);
                    let overdue = if skipped >= MAX_ENTITY_SKIPS {
                        skipped
                    } else {
                        0
                    };
                    waiting.push((overdue, distance, at, had, bytes));
                    return Some(Pick::Kept(had));
                }
                _ => {
                    used += bytes;
                    true
                }
            };
            sent.then_some(Pick::Now(at))
        })
        .collect();
    waiting.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut first = true;
    for (overdue, _, at, _, bytes) in waiting {
        if used + bytes <= limit || (first && (used < limit || overdue > 0)) {
            used += bytes;
            first = false;
            picks[at] = Some(Pick::Now(at));
        } else {
            let id = rows[at].id.0;
            let skipped = cell.skips.get(&id).copied().unwrap_or(0);
            skips.insert(id, skipped.saturating_add(1));
        }
    }
    *cell.skips = skips;
    picks
}
