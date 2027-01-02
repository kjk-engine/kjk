//! Which rows of its cells a player is sent in one send, in a session with
//! several active cells.
//!
//! ```text
//! the cell of the player's body   3,600 bytes of changed rows, or less on a
//!                                 slow link (`OwnLimit`), or 900 in a session
//!                                 with more than 4 seats; all new rows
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

use std::cmp::Reverse;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use sim::{EntityPart, Portal, SimId, Snapshot, Visitors};

use super::cells_msg::MAX_GATES;
use super::server::{MAX_ENTITY_SKIPS, MTU_ENTITY_BUDGET, est_entity_delta};
use crate::NetTime;
use crate::codec::{ByAddress, CellState, MAX_SENT_VISITORS, Pick, hot_addresses, pack};
use crate::link::Stats;

/// The most bytes of changed rows for the cell of the player's body, from a slow
/// link to a fast one. A session with more than 4 seats always has the least.
pub const OWN_BYTES: [usize; 3] = [MTU_ENTITY_BUDGET, 1_800, 3_600];

/// Which of `OWN_BYTES` a player's link lets through. In a fight of 4 players
/// with 12 creatures, each player needs a link of 2 Mbit/s for the most. On a
/// slower link the packets would wait in a queue, and the player would see a
/// world that is more than a second old.
///
/// The limit begins with the most. When packets wait on their way, or many of
/// them are lost, it falls to the least at once, so that the queue empties. After
/// a pause it rises by one step. If that is too much, the next pause is twice as
/// long.
#[derive(Debug, Clone)]
pub struct OwnLimit {
    step: usize,
    /// When the step changed, or when the link was slow for the last time.
    since: NetTime,
    pause_us: u64,
    /// When the losses were judged, and the packets sent and lost until then.
    judged: (NetTime, u64, u64),
}

/// The first pause before the limit rises, and the longest.
const PAUSES_US: [u64; 2] = [15_000_000, 240_000_000];
/// Packets wait on their way when the round trip is longer than the shortest one
/// by its half, and by this. A link in a home has a round trip of 2 ms, and
/// single packets that take 20 ms.
const WAITS_US: u64 = 60_000;
/// Losses are judged so often. A bad radio link loses 8% of the packets in
/// groups, whatever is sent. In 2 seconds it can lose a quarter of them, and in
/// this time it does not.
const JUDGED_US: u64 = 8_000_000;
const MOST_LOST_PERCENT: u64 = 20;

impl Default for OwnLimit {
    fn default() -> OwnLimit {
        OwnLimit {
            step: OWN_BYTES.len() - 1,
            since: NetTime(0),
            pause_us: PAUSES_US[0],
            judged: (NetTime(0), 0, 0),
        }
    }
}

impl OwnLimit {
    /// The most bytes for a send at `now` on a link with these measures.
    pub fn at(&mut self, now: NetTime, link: &Stats) -> usize {
        let since = now.since(self.since);
        if waits(link) || self.loses(now, link) {
            if self.step > 0 {
                let [first, longest] = PAUSES_US;
                let was_too_much = since < self.pause_us;
                self.pause_us = if was_too_much {
                    (2 * self.pause_us).min(longest)
                } else {
                    first
                };
            }
            (self.step, self.since) = (0, now);
        } else if since >= self.pause_us && self.step + 1 < OWN_BYTES.len() {
            (self.step, self.since) = (self.step + 1, now);
        }
        OWN_BYTES[self.step]
    }

    /// Whether too many packets were lost when they were judged now.
    fn loses(&mut self, now: NetTime, link: &Stats) -> bool {
        let (then, sent, lost) = self.judged;
        if now.since(then) < JUDGED_US {
            return false;
        }
        self.judged = (now, link.packets_sent, link.declared_lost);
        let [sent, lost] = [link.packets_sent - sent, link.declared_lost - lost];
        lost * 100 > MOST_LOST_PERCENT * sent
    }
}

/// Whether packets wait in a queue on their way.
fn waits(link: &Stats) -> bool {
    let shortest = link.rtt_min_us;
    let longer = link.rtt_us.saturating_sub(shortest);
    shortest > 0 && longer > WAITS_US.max(shortest / 2)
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
    /// Nothing about its place, because it is a craft that the player only sees and whose body
    /// does not go (`super::drawn`). What mods store about it always goes.
    Drawn,
}

/// In how many sends in a row an entity's change waited, by rising id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skips(Vec<(SimId, u8)>);

impl Skips {
    /// The number of an entity, for ids that are asked for in rising order.
    fn rising(&self) -> impl FnMut(SimId) -> u8 {
        let mut skips = self.0.iter().peekable();
        move |id| {
            while skips.next_if(|(earlier, _)| *earlier < id).is_some() {}
            (skips.peek().filter(|(found, _)| *found == id)).map_or(0, |(_, count)| *count)
        }
    }
}

/// How many bytes a changed row needs, for all receivers of one job. Most of
/// them have the same row before the change. The cache borrows the rows, so no
/// address can be used again while the cache is there.
#[derive(Debug, Default)]
pub struct Estimates<'a> {
    known: ByAddress<usize>,
    _rows: PhantomData<&'a EntityPart>,
}

impl<'a> Estimates<'a> {
    fn of(&mut self, before: &'a EntityPart, now: &'a EntityPart) -> usize {
        let only_hot = Arc::ptr_eq(&before.cold, &now.cold) && Arc::ptr_eq(&before.mods, &now.mods);
        let estimate = || est_entity_delta(before, now);
        match only_hot {
            true => *(self.known.entry(hot_addresses(before, now))).or_insert_with(estimate),
            false => estimate(),
        }
    }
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

/// The rows of every cell for one send (`CellState::view`). The cell of the
/// player's body has `own_bytes` for changed rows (`OWN_BYTES`).
pub fn choose_rows<'a>(
    cells: &mut [CellRows<'a>],
    own_bytes: usize,
    estimates: &mut Estimates<'a>,
) -> Vec<Vec<Pick>> {
    let mut chosen: Vec<Vec<Option<Pick>>> = Vec::with_capacity(cells.len());
    // New rows of the other cells: distance, cell, place.
    let mut new: Vec<(f32, usize, usize)> = Vec::new();
    for (index, cell) in cells.iter_mut().enumerate() {
        let own = cell.own;
        let limit = if own { own_bytes } else { OTHER_BYTES };
        chosen.push(changed_rows(cell, limit, estimates, |distance, at| {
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

/// The least bytes that a changed row needs.
const LEAST_BYTES: usize = 4;

/// A number that rises with the distance in the order of `f32::total_cmp`.
fn rising(distance: f32) -> u32 {
    let bits = distance.to_bits();
    match distance.is_sign_negative() {
        true => !bits,
        false => bits | 1 << 31,
    }
}

/// A row that the client has and that changed since then.
struct Change {
    /// How long it has waited, or 0 while its distance decides.
    overdue: u64,
    /// `rising` of its distance, and then its place in the new state.
    order: u64,
    /// Its place in the base.
    had: usize,
}

/// Chooses among the rows of one cell that the client has, and asks `new`
/// about each that it does not have, by its distance and its place.
///
/// A row names the sections of its mod components by their numbers in the
/// cell's list of sections. An old row under a new list would show the values
/// of another mod, or none. So nothing waits when the list has changed. In the
/// same way a row names its object by a number, and the row of an object that
/// has another number now does not wait.
fn changed_rows<'a>(
    cell: &mut CellRows<'a>,
    limit: usize,
    estimates: &mut Estimates<'a>,
    mut new: impl FnMut(f32, usize) -> bool,
) -> Vec<Option<Pick>> {
    let rows = &cell.now.parts.entities;
    let same_sections = |base: &&CellState| {
        let lists = [&base.parts, &cell.now.parts].map(|parts| &parts.mod_components);
        sim::components::same_section_layout(lists[0], lists[1])
    };
    let Some(base) = cell.base.filter(same_sections) else {
        cell.skips.0.clear();
        let seen = cell.wishes.iter().enumerate();
        return seen
            .map(|(at, wish)| (*wish != Wish::Hidden).then_some(Pick::Now(at)))
            .collect();
    };
    let before = &base.parts.entities;
    let back = cell.now.tick.saturating_sub(base.tick);
    let mut used = 0;
    let mut waiting: Vec<Change> = Vec::new();
    let earlier = std::mem::take(cell.skips);
    let mut skipped = earlier.rising();
    let mut since = base.since_rising();
    let places = sim::places(before, rows.iter().map(|row| row.id));
    let mut picks: Vec<Option<Pick>> = (places.enumerate())
        .map(|(at, had)| {
            let row = &rows[at];
            let changed = had.filter(|&had| !cell.now.same_row(at, base, had));
            let sent = match (cell.wishes[at], had, changed) {
                (Wish::Hidden, _, _) => false,
                (Wish::Drawn, _, Some(had))
                    if row.cold == before[had].cold
                        && row.mods == before[had].mods
                        && cell.now.same_number(row.id, base) =>
                {
                    return Some(Pick::Drawn(had));
                }
                (Wish::Near(distance), None, _) => new(distance, at),
                (Wish::Near(distance), _, Some(had)) if cell.now.same_number(row.id, base) => {
                    let age = cell.now.tick.saturating_sub(since(had));
                    if age < MAX_STATE_AGE {
                        let skipped = skipped(row.id);
                        let late = skipped >= MAX_ENTITY_SKIPS || age >= OLD_STATE;
                        waiting.push(Change {
                            overdue: u64::from(late) * (u64::from(skipped) * back + age),
                            order: u64::from(rising(distance)) << 32 | at as u64,
                            had,
                        });
                        return None;
                    }
                    true
                }
                _ => true,
            };
            if let (true, Some(had)) = (sent, changed) {
                used += estimates.of(&before[had], row);
            }
            sent.then_some(Pick::Now(at))
        })
        .collect();
    waiting.sort_unstable_by_key(|row| (Reverse(row.overdue), row.order));
    let mut first = true;
    for row in waiting {
        let at = row.order as u32 as usize;
        let must = first && (used < limit || row.overdue > 0);
        // Most rows wait. When there is no room for the shortest row, nobody
        // needs to know how long this one is.
        let bytes = (must || used + LEAST_BYTES <= limit)
            .then(|| estimates.of(&before[row.had], &rows[at]))
            .filter(|bytes| must || used + bytes <= limit);
        picks[at] = Some(match bytes {
            Some(bytes) => {
                used += bytes;
                first = false;
                Pick::Now(at)
            }
            None => Pick::Kept(row.had),
        });
    }
    let mut skipped = earlier.rising();
    let skips = (rows.iter().zip(&picks))
        .filter(|(_, pick)| matches!(pick, Some(Pick::Kept(_))))
        .map(|(row, _)| (row.id, skipped(row.id).saturating_add(1)))
        .collect();
    *cell.skips = Skips(skips);
    picks
}
