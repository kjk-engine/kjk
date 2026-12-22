//! What the game's client draws in each frame, compared with the worlds that
//! the host stepped.

use std::collections::{BTreeMap, BTreeSet};

use net::session::Frame;
use net::session::clock::{tick_at, time_us};
use sim::{CellFrame, CellId, Presented, RigidXform, SimId, TickRate};

use super::compared::World;

/// A place in the universe, in metres.
type Place = [f64; 3];

/// The worlds of the host.
type Worlds = BTreeMap<CellId, World>;

fn away(a: Place, b: Place) -> f64 {
    let squares = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b));
    squares.sum::<f64>().sqrt()
}

/// The time of `tick` in microseconds.
fn at_us(tick: u64) -> i64 {
    time_us(TickRate::default(), tick)
}

/// The time that a picture shows.
fn shown_at(shown: &Presented) -> i64 {
    let [from, to] = [shown.previous().tick, shown.current().tick].map(at_us);
    from + ((to - from) as f64 * f64::from(shown.alpha())) as i64
}

/// A place at the time `us`, from the places at the ticks around it.
fn between(us: i64, at: impl Fn(u64) -> Option<Place>) -> Option<Place> {
    let tick = tick_at(TickRate::default(), us);
    let from = at(tick)?;
    let to = at(tick + 1).unwrap_or(from);
    let part = (us - at_us(tick)) as f64 / (at_us(tick + 1) - at_us(tick)) as f64;
    Some([0, 1, 2].map(|axis| from[axis] + (to[axis] - from[axis]) * part))
}

/// The frames of all cells at `tick`.
fn frames(past: &Worlds, tick: u64) -> BTreeMap<CellId, CellFrame> {
    let worlds = past
        .iter()
        .filter_map(|(cell, world)| Some((*cell, &world.past.at(tick)?.0.frame)));
    let read = |bytes| sim::read_cell_frame(bytes).expect("the host's own bytes");
    worlds.map(|(cell, bytes)| (cell, read(bytes))).collect()
}

/// Where `at` is in the universe at the time `us`. It is a place in `cell` with
/// the cell's frame as it was at the tick `of`.
fn in_universe(past: &Worlds, (cell, of): (CellId, u64), at: [f32; 3], us: i64) -> Option<Place> {
    let moved = frames(past, of).get(&cell)?.moved_steps;
    let origin = between(us, |tick| {
        let frames = frames(past, tick);
        let way = frames.get(&cell)?.since(moved).delta_mm;
        let origin = sim::world_origin_mm(&frames, cell)?;
        Some([0, 1, 2].map(|axis| (origin[axis] + way[axis]) as f64 / 1000.0))
    })?;
    Some([0, 1, 2].map(|axis| origin[axis] + f64::from(at[axis])))
}

/// Where the host had `id` at the time `us`.
fn on_host(past: &Worlds, id: SimId, us: i64) -> Option<Place> {
    between(us, |tick| {
        past.iter().find_map(|(cell, world)| {
            let state = world.past.at(tick)?.1.get(id)?;
            in_universe(past, (*cell, tick), state.position, at_us(tick))
        })
    })
}

/// How well the watched entities were drawn.
#[derive(Debug, Default)]
pub struct Seen {
    pub frames: u32,
    /// The farthest that one of them was from its place on the host, in metres.
    pub off_m: f64,
    /// The farthest that one of them went between two frames besides what the
    /// host moved it, in metres.
    pub jump_m: f64,
}

/// What a player saw of the others, frame by frame.
#[derive(Default)]
pub struct Drawn {
    /// The entities that every frame must have once, from the first frame on
    /// that has one of them, while the host has it.
    pub watched: BTreeSet<SimId>,
    /// For each of them where the last frame had it, and where the host had it
    /// then.
    last: BTreeMap<SimId, (Place, Place)>,
    pub seen: Seen,
    pub faults: BTreeMap<&'static str, u32>,
}

impl Drawn {
    fn fault(&mut self, what: &'static str) {
        *self.faults.entry(what).or_default() += 1;
    }

    /// Looks at a frame of the cell form.
    pub fn look(&mut self, frame: &Frame<'_>, past: &Worlds) {
        let Some(home) = frame.cell.filter(|_| !self.watched.is_empty()) else {
            return;
        };
        self.seen.frames += 1;
        let mut found: BTreeMap<SimId, (Place, i64)> = BTreeMap::new();
        let of = (home, frame.remote.current().tick);
        let others = frame.cells.iter().map(|one| (&one.shown, one.way));
        for (shown, way) in others.chain([(frame.remote, RigidXform::IDENTITY)]) {
            let us = shown_at(shown);
            let watched = shown.entities();
            for entity in watched.filter(|entity| self.watched.contains(&entity.id)) {
                let at = in_universe(past, of, way.apply_metres(entity.position), us);
                let at = at.expect("the client draws ticks that the host stepped");
                if found.insert(entity.id, (at, us)).is_some() {
                    *self
                        .faults
                        .entry("an entity that is drawn twice")
                        .or_default() += 1;
                }
            }
        }
        for id in self.watched.clone() {
            let Some((at, us)) = found.get(&id).copied() else {
                let ends = [frame.remote.previous(), frame.remote.current()];
                let lives = (ends.iter()).all(|end| on_host(past, id, at_us(end.tick)).is_some());
                if self.last.contains_key(&id) && lives {
                    self.fault("an entity that is not drawn");
                }
                continue;
            };
            let Some(host) = on_host(past, id, us) else {
                self.fault("an entity that the host does not have");
                continue;
            };
            let seen = &mut self.seen;
            seen.off_m = seen.off_m.max(away(at, host));
            if let Some((before, there)) = self.last.insert(id, (at, host)) {
                let moved = [0, 1, 2].map(|axis| before[axis] + host[axis] - there[axis]);
                seen.jump_m = seen.jump_m.max(away(at, moved));
            }
        }
    }
}
