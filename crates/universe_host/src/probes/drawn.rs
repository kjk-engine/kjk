//! What the game's client draws in each frame, compared with the worlds that
//! the host stepped.

use std::collections::{BTreeMap, BTreeSet};

use collision::UNIT;
use net::session::Frame;
use net::session::clock::{tick_at, time_us};
use sim::{CellFrame, CellId, Presented, RigidXform, Seat, SimId, TickRate};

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

impl Seen {
    /// Nothing jumped. The link itself can lose up to 120 ms in a row.
    pub fn is_smooth(&self) -> bool {
        self.frames > 0 && self.jump_m < 0.15
    }
}

/// How well a player saw its own character, which its client moves ahead of the
/// host.
#[derive(Debug, Default)]
pub struct Own {
    pub frames: u32,
    /// The farthest that it went between two frames, in metres.
    pub step_m: f64,
    /// The largest correction, in metres. The client hides it by and by.
    pub correction_m: f64,
}

/// A place in the frame that a cell had at a tick.
type Shown = ((CellId, u64), [f32; 3]);

/// What a player saw, frame by frame.
#[derive(Default)]
pub struct Drawn {
    pub own: Own,
    /// Where the last frame had the player's own character.
    own_last: Option<Shown>,
    /// The entities that every frame must have once, from the first frame on
    /// that has one of them, while the host has it.
    pub watched: BTreeSet<SimId>,
    /// For each of them where the last frame had it, and where the host had it
    /// then.
    last: BTreeMap<SimId, (Place, Place)>,
    pub seen: Seen,
    /// How often an open doorway led into a cell that was drawn too, and how far the middle of the
    /// doorway was at most from the same place in the picture of that cell, in metres.
    pub doorways: (u32, f64),
    pub faults: BTreeMap<&'static str, u32>,
}

impl Drawn {
    fn fault(&mut self, what: &'static str) {
        *self.faults.entry(what).or_default() += 1;
    }

    /// Looks at the player's own character in a frame of the cell form.
    pub fn look_at_own(&mut self, frame: &Frame<'_>, past: &Worlds, seat: Seat) {
        let Some(home) = frame.cell else {
            return;
        };
        let ends = [frame.predicted.previous(), frame.predicted.current()];
        let [Some(from), Some(to)] = ends.map(|end| end.body(seat)) else {
            self.fault("a frame without the player's character");
            return;
        };
        let part = frame.predicted.alpha();
        let correction = frame.correction.map(|units| units * UNIT);
        let at = [0, 1, 2].map(|axis| {
            let way = to.position[axis] - from.position[axis];
            from.position[axis] + way * part + correction[axis]
        });
        let of = (home, frame.remote.current().tick);
        let us = shown_at(frame.remote);
        // Where the cells are now, so that nothing moves with a cell.
        let now = |(of, at)| in_universe(past, of, at, us);
        if let Some((last, at)) = (self.own_last.and_then(now)).zip(now((of, at))) {
            self.own.step_m = self.own.step_m.max(away(last, at));
        }
        self.own_last = Some((of, at));
        self.own.frames += 1;
        let correction = away(correction.map(f64::from), [0.0; 3]);
        self.own.correction_m = self.own.correction_m.max(correction);
    }

    /// Looks at the doorways in a frame of the cell form.
    pub fn look_at_doorways(&mut self, frame: &Frame<'_>) {
        for doorway in frame.doorways {
            let mut cells = frame.cells.iter();
            let Some(there) = cells.find(|one| one.cell == doorway.cell) else {
                continue;
            };
            let here = doorway.at.apply_metres([0.0; 3]);
            let drawn = (there.way).apply_metres(doorway.way.inverse().apply_metres(here));
            let off = away(here.map(f64::from), drawn.map(f64::from));
            self.doorways = (self.doorways.0 + 1, self.doorways.1.max(off));
        }
    }

    /// Looks at the watched entities in a frame of the cell form.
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
