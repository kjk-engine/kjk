//! Which rows of its cells a player is sent in one send, in a session with
//! several active cells.
//!
//! ```text
//! the cell of the player's body   3,600 bytes of changed rows, or 900 in a
//!                                 session with more than 4 seats; all new rows
//! every other cell                300 bytes of changed rows
//! all other cells together        2,000 bytes of new rows, nearest first
//! ```
//!
//! A character in a fight needs 150 to 450 bytes when the base is 280 ms old.
//! With 900 bytes for 16 fighters most of them would be a second old, and the
//! client would predict its own body wrongly twice as often as in the classic
//! form, which has no limit for up to 4 seats (`kjk net cells --only
//! bad_link`).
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

use std::collections::BTreeMap;
use std::fmt;

use sim::{Portal, Snapshot, Visitors};

use super::cells_msg::MAX_GATES;
use super::server::{MAX_ENTITY_SKIPS, MTU_ENTITY_BUDGET, est_entity_delta};
use crate::codec::{CellState, MAX_SENT_VISITORS, Pick, pack};

/// The most bytes of changed rows for the cell of the player's body.
pub fn own_bytes(has_many_seats: bool) -> usize {
    if has_many_seats {
        MTU_ENTITY_BUDGET
    } else {
        3_600
    }
}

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
    /// So many came to it from other cells, more than `MAX_SENT_VISITORS`.
    Visitors(usize),
}

impl fmt::Display for TooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (count, what, most) = match self {
            TooLarge::Portals(count) => (count, "portals", MAX_GATES),
            TooLarge::Creatures(count) => (count, "creatures", MAX_CREATURES),
            TooLarge::Visitors(count) => (count, "visitors from other cells", MAX_SENT_VISITORS),
        };
        write!(f, "it has {count} {what}, and {most} are allowed")
    }
}

/// Whether players can be in a cell with `portals` and `visitors`. The host
/// asks when one of them changes, and with the cell's first snapshot when it
/// begins to run. The dead count too. A sheet does not tell a creature from a
/// thing, because a snapshot has only the sheets that are not in the module's
/// data.
pub fn fits(
    portals: &[Portal],
    visitors: &Visitors,
    begins: Option<&Snapshot>,
) -> Result<(), TooLarge> {
    let visitors = visitors.here.len();
    let entities = begins.map_or(&[][..], |snapshot| &snapshot.entities);
    let fighters = entities.iter().filter(|entity| entity.fighter.is_some());
    let creatures = fighters.count();
    if portals.len() > MAX_GATES {
        return Err(TooLarge::Portals(portals.len()));
    }
    if creatures > MAX_CREATURES {
        return Err(TooLarge::Creatures(creatures));
    }
    if visitors > MAX_SENT_VISITORS {
        return Err(TooLarge::Visitors(visitors));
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
    /// The player's body is in the cell.
    pub own: bool,
    pub now: &'a CellState,
    /// What the client has. Without it the cell's keyframe goes.
    pub base: Option<&'a CellState>,
    /// One for each row of `now`.
    pub wishes: Vec<Wish>,
    pub skips: &'a mut Skips,
}

/// The rows of every cell for one send (`CellState::view`). The cell of the
/// player's body has `own_bytes` for changed rows.
pub fn choose_rows(cells: &mut [CellRows<'_>], own_bytes: usize) -> Vec<Vec<Pick>> {
    let mut chosen: Vec<Vec<Option<Pick>>> = Vec::with_capacity(cells.len());
    // New rows of the other cells: distance, cell, place.
    let mut new: Vec<(f32, usize, usize)> = Vec::new();
    for (index, cell) in cells.iter_mut().enumerate() {
        let own = cell.own;
        let limit = if own { own_bytes } else { OTHER_BYTES };
        chosen.push(changed_rows(cell, limit, |distance, at| {
            if !own {
                new.push((distance, index, at));
            }
            own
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

/// A row that the client has and that changed since then.
struct Change {
    /// Its place in the new state, and in the base.
    at: usize,
    had: usize,
    /// About the bytes that it needs.
    bytes: usize,
    /// How long it has waited, or 0 while its distance decides.
    overdue: u64,
    distance: f32,
}

/// Chooses among the rows of one cell that the client has, and asks `new`
/// about each that it does not have, by its distance and its place.
///
/// A row names the sections of its mod components by their numbers in the
/// cell's list of sections. An old row under a new list would show the values
/// of another mod, or none. So nothing waits when the list has changed. In the
/// same way a row names its object by a number, and the row of an object that
/// has another number now does not wait.
fn changed_rows(
    cell: &mut CellRows<'_>,
    limit: usize,
    mut new: impl FnMut(f32, usize) -> bool,
) -> Vec<Option<Pick>> {
    let rows = &cell.now.parts.entities;
    let same_sections = |base: &&CellState| {
        let lists = [&base.parts, &cell.now.parts].map(|parts| &parts.mod_components);
        sim::components::same_section_layout(lists[0], lists[1])
    };
    let Some(base) = cell.base.filter(same_sections) else {
        cell.skips.clear();
        let seen = cell.wishes.iter().enumerate();
        return seen
            .map(|(at, wish)| (*wish != Wish::Hidden).then_some(Pick::Now(at)))
            .collect();
    };
    let before = &base.parts.entities;
    let back = cell.now.tick.saturating_sub(base.tick);
    let mut used = 0;
    let mut waiting: Vec<Change> = Vec::new();
    let mut skips = Skips::new();
    let places = sim::places(before, rows.iter().map(|row| row.id));
    let mut picks: Vec<Option<Pick>> = (places.enumerate())
        .map(|(at, had)| {
            let changed = had.filter(|&had| !cell.now.same_row(at, base, had));
            let bytes = changed.map_or(0, |had| est_entity_delta(&before[had], &rows[at]));
            let sent = match (cell.wishes[at], had) {
                (Wish::Hidden, _) => false,
                (Wish::Near(distance), None) => new(distance, at),
                (Wish::Near(distance), Some(had))
                    if changed.is_some() && cell.now.same_number(rows[at].id, base) =>
                {
                    let skipped = cell.skips.get(&rows[at].id.0).copied().unwrap_or(0);
                    let age = cell.now.tick.saturating_sub(base.since(had));
                    if age < MAX_STATE_AGE {
                        let late = skipped >= MAX_ENTITY_SKIPS || age >= OLD_STATE;
                        waiting.push(Change {
                            at,
                            had,
                            bytes,
                            overdue: u64::from(late) * (u64::from(skipped) * back + age),
                            distance,
                        });
                        return None;
                    }
                    used += bytes;
                    true
                }
                _ => {
                    used += bytes;
                    true
                }
            };
            sent.then_some(Pick::Now(at))
        })
        .collect();
    waiting.sort_by(|a, b| {
        (b.overdue.cmp(&a.overdue))
            .then(a.distance.total_cmp(&b.distance))
            .then(a.at.cmp(&b.at))
    });
    let mut first = true;
    for row in waiting {
        let fits = used + row.bytes <= limit;
        picks[row.at] = if fits || (first && (used < limit || row.overdue > 0)) {
            used += row.bytes;
            first = false;
            Some(Pick::Now(row.at))
        } else {
            let id = rows[row.at].id.0;
            let skipped = cell.skips.get(&id).copied().unwrap_or(0);
            skips.insert(id, skipped.saturating_add(1));
            Some(Pick::Kept(row.had))
        };
    }
    *cell.skips = skips;
    picks
}
