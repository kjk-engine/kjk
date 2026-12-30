//! What is drawn of the host's snapshots, in a session with several active
//! cells.
//!
//! Each cell has its own picture: its two snapshots around remote time, in the
//! cell's own frame, and the way from there to the view, the frame that
//! everything is shown in. The view is a frame of the cell with the player's
//! body. Most entities are drawn from these snapshots as they are.
//!
//! An entity is **moved** when the snapshots alone would draw it twice, never,
//! or at an old place: it goes from one cell to another (`crossings`), its row
//! waits (`codec::CellRebuilt::newest`), or two cells have it. Such an entity
//! is taken out of all pictures and put into the picture of the cell that
//! `crossings::drawn` names. It goes in a straight line from its last known
//! place to its next one. Each place is converted with the frames of its own
//! tick, so an entity that steps off a moving ship does not jump.
//!
//! When the client learns later than it drew where a moved entity was, the
//! picture does not jump either: the difference shrinks to nothing within
//! `SMOOTH_US`.
//!
//! Places are compared in metres from where the origin of a cell was before it
//! ever moved (`CellFrame::moved_steps`), so a moved origin changes nothing.
//!
//! A snapshot with moved entities is a copy, which takes time. So a picture
//! that has the same moved entities at the same places as before is not made
//! again (`Painted`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim::{
    CellFrame, CellId, DetQuat, EntityState, FRAME_STEP_MM, Presented, Rebase, RigidXform, SimId,
    Snapshot, TickRate,
};

use super::super::cells_msg::MAX_CELLS;
use super::super::crossings::{ClientCrossings, drawn};
use super::super::spots::{Joints, Spot};
use super::{SNAP_UNITS, UNITS_PER_METRE, tick_at, time_us};
use crate::codec::{CellRebuilt, ClientRing};

/// How long the picture of an entity needs to reach a place that the client
/// learned late.
const SMOOTH_US: i64 = 100_000;
/// How long a cell goes on as before while the client does not know the cell that it is
/// measured from. It is as long as for a craft that the player only sees.
const GOES_ON_US: i64 = 1_500_000;
/// A smaller difference than this is not smoothed, in metres.
const SAME_M: f64 = 0.001;

/// A cell as it is drawn, besides the one with the player's body.
#[derive(Debug, Clone)]
pub struct CellPicture {
    pub cell: CellId,
    /// The host's snapshots around remote time, in the cell's own frame.
    pub shown: Presented,
    /// The way from there to the view, at remote time.
    pub way: RigidXform,
}

/// A place in metres, seen from where the origin of a cell was before it ever
/// moved.
type Place = [f64; 3];

fn plus(a: Place, b: Place) -> Place {
    std::array::from_fn(|axis| a[axis] + b[axis])
}

/// The way from `b` to `a`.
fn minus(a: Place, b: Place) -> Place {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn blend(from: Place, to: Place, alpha: f64) -> Place {
    std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * alpha)
}

fn length(way: Place) -> f64 {
    way.iter().map(|axis| axis * axis).sum::<f64>().sqrt()
}

fn is_same(a: Place, b: Place) -> bool {
    length(minus(a, b)) <= SAME_M
}

fn metres(mm: [i64; 3]) -> Place {
    mm.map(|mm| mm as f64 / 1000.0)
}

fn way_of(metres: Place) -> RigidXform {
    RigidXform::by_mm(metres.map(|axis| (axis * 1000.0).round() as i64))
}

/// Where a frame is in another one or in the universe.
#[derive(Debug, Clone, Copy, Default)]
struct Pose {
    at: Place,
    rot: DetQuat,
}

impl Pose {
    /// The frame of a cell in the frame of its parent.
    fn of(frame: &CellFrame) -> Pose {
        let less = frame.origin_um.map(|um| f64::from(um) / 1e6);
        Pose {
            at: plus(metres(frame.origin_mm), less),
            rot: frame.rot,
        }
    }

    /// The frame that `way` leads from, in the one that it leads to.
    fn along(way: RigidXform) -> Pose {
        let less = way.delta_um.map(|um| f64::from(um) / 1e6);
        Pose {
            at: way.to.inverse().turn(plus(metres(way.delta_mm), less)),
            rot: way.rotation(),
        }
    }

    /// A place in this frame, seen from the outer one.
    fn apply(self, place: Place) -> Place {
        plus(self.at, self.rot.turn(place))
    }

    /// This frame, when the outer one is itself at `outer`.
    fn within(self, outer: Pose) -> Pose {
        Pose {
            at: outer.apply(self.at),
            rot: outer.rot.after(self.rot),
        }
    }

    /// This frame seen from the frame `to`, when both are in the same outer one.
    fn seen_from(self, to: Pose) -> Pose {
        let back = to.rot.inverse();
        Pose {
            at: back.turn(minus(self.at, to.at)),
            rot: match self.rot == to.rot {
                true => DetQuat::IDENTITY,
                false => back.after(self.rot),
            },
        }
    }

    /// Where the frame is `ways` times the way from here to `to`, when it goes on as before.
    /// `ways` is 1 or more.
    fn beyond(self, to: Pose, ways: f64) -> Pose {
        let turn = to.rot.after(self.rot.inverse());
        let (mut rot, mut left) = (to.rot, ways - 1.0);
        while to.rot != self.rot && left > 0.0 {
            rot = rot.towards(turn.after(rot), left);
            left -= 1.0;
        }
        Pose {
            at: blend(self.at, to.at, ways),
            rot,
        }
    }

    fn towards(self, to: Pose, alpha: f64) -> Pose {
        Pose {
            at: blend(self.at, to.at, alpha),
            rot: match self.rot == to.rot {
                true => self.rot,
                false => self.rot.towards(to.rot, alpha),
            },
        }
    }
}

/// The way from a frame whose origin was moved by `steps` to the frame as it
/// was before.
fn back(steps: [i32; 3]) -> Place {
    metres(steps.map(|steps| i64::from(steps) * FRAME_STEP_MM))
}

/// How far `at_us` is on the way from the time `from` to the time `to`, from 0
/// to 1.
fn alpha(at_us: i64, from: i64, to: i64) -> f64 {
    ((at_us - from) as f64 / (to - from).max(1) as f64).clamp(0.0, 1.0)
}

/// What the client has of all cells.
pub(super) struct Known<'a> {
    pub rate: TickRate,
    pub rings: Vec<(CellId, &'a ClientRing<CellRebuilt>)>,
    pub crossings: &'a ClientCrossings,
    pub joints: &'a Joints,
}

/// The two snapshots that the picture of a cell is between. They are the same
/// one when the client has none on one side.
type Ends<'a> = [&'a CellRebuilt; 2];

/// Which state of an entity it is: the one in this cell at this tick.
type Source = (CellId, u64);

/// The two states that an entity is drawn between.
type Way = (Source, Option<Source>);

/// The state of an entity in one snapshot.
#[derive(Clone, Copy)]
struct Seen<'a> {
    source: Source,
    /// The time of that tick.
    us: i64,
    state: &'a EntityState,
    place: Place,
    /// It turns the axes of the cell of `source` into those of `place`.
    rot: DetQuat,
}

/// The way of a moved entity from its last known place to the next, in the
/// frame of the cell where it was last.
struct Line<'a> {
    from: Seen<'a>,
    to: Option<Seen<'a>>,
}

impl Line<'_> {
    fn at(&self, us: i64) -> Place {
        self.to.as_ref().map_or(self.from.place, |to| {
            blend(self.from.place, to.place, alpha(us, self.from.us, to.us))
        })
    }

    fn cell(&self) -> CellId {
        self.from.source.0
    }

    fn sources(&self) -> Way {
        (self.from.source, self.to.as_ref().map(|to| to.source))
    }
}

impl<'a> Known<'a> {
    fn ring(&self, cell: CellId) -> Option<&'a ClientRing<CellRebuilt>> {
        let mut rings = self.rings.iter();
        rings.find(|(id, _)| *id == cell).map(|(_, ring)| *ring)
    }

    fn ends(&self, cell: CellId, us: i64) -> Option<Ends<'a>> {
        let (before, after) = self.ring(cell)?.around(tick_at(self.rate, us));
        Some([before.or(after)?, after.or(before)?])
    }

    /// Where the origin of `cell` is in the universe at `tick`, if it had never
    /// been moved. The client needs the frames of all its parents at the same
    /// tick, because a parent whose origin moves changes the places in it.
    fn origin_at(&self, cell: CellId, tick: u64) -> Option<Pose> {
        let mut frame = &self.ring(cell)?.get(tick)?.frame;
        let mut origin = Pose::of(frame);
        origin.at = origin.apply(back(frame.moved_steps).map(|axis| -axis));
        // More parents than cells would go in a circle.
        for _ in 0..MAX_CELLS {
            let Some(parent) = frame.parent else {
                return Some(origin);
            };
            frame = &self.ring(parent)?.get(tick)?.frame;
            origin = origin.within(Pose::of(frame));
        }
        None
    }

    /// The same at `us`, between the two nearest ticks at which it is known. A ship can go into
    /// a cell that the client does not have yet. The cell inside of it then goes on as before.
    fn origin(&self, cell: CellId, us: i64) -> Option<Pose> {
        let at = |made: &CellRebuilt| {
            let tick = made.state.tick;
            Some((time_us(self.rate, tick), self.origin_at(cell, tick)?))
        };
        let (ring, tick) = (self.ring(cell)?, tick_at(self.rate, us));
        let mut earlier = ring.before(tick + 1).filter_map(at);
        let before = earlier.next();
        let after = ring.after(tick).find_map(at);
        let newest = ring
            .newest()
            .map(|made| time_us(self.rate, made.state.tick));
        if after.is_none()
            && let Some(last) = before.filter(|last| newest > Some(last.0))
            && let Some(first) = earlier.next()
        {
            let us = us.min(last.0 + GOES_ON_US);
            let ways = (us - first.0) as f64 / (last.0 - first.0) as f64;
            return Some(first.1.beyond(last.1, ways));
        }
        let [from, to] = [before.or(after)?, after.or(before)?];
        Some(from.1.towards(to.1, alpha(us, from.0, to.0)))
    }

    /// The frame of `cell` seen from that of `to` at `us`, both as they were
    /// before their origins ever moved. An opening between the two says it itself.
    /// The way to or from an area behind the port of a station goes through the
    /// ship at that port.
    fn way(&self, cell: CellId, to: CellId, us: i64) -> Option<Pose> {
        if cell == to {
            return Some(Pose::default());
        }
        if let Some(way) = self.joints.way(cell, to) {
            return Some(Pose::along(way));
        }
        if self.top(cell, us) != self.top(to, us) {
            if let Some((ship, way)) = self.ship_at(to, us) {
                return Some(self.way(cell, ship, us)?.within(Pose::along(way)));
            }
            if let Some((ship, way)) = self.ship_at(cell, us) {
                let back = Pose::along(way.inverse());
                return Some(back.within(self.way(ship, to, us)?));
            }
        }
        Some(self.origin(cell, us)?.seen_from(self.origin(to, us)?))
    }

    /// The outermost cell around `cell` at `us`. It is `cell` itself when that is in no other one.
    fn top(&self, cell: CellId, us: i64) -> Option<CellId> {
        let mut top = cell;
        // More parents than cells would go in a circle.
        for _ in 0..MAX_CELLS {
            let [now, _] = self.ends(top, us)?;
            let Some(parent) = now.frame.parent else {
                return Some(top);
            };
            top = parent;
        }
        None
    }

    /// The inside of a ship that is at a port into `area` at `us`, and the way from there to the
    /// area. Such an area is in no other cell, and the ship is not in the area.
    fn ship_at(&self, area: CellId, us: i64) -> Option<(CellId, RigidXform)> {
        if self.top(area, us) != Some(area) {
            return None;
        }
        let is_elsewhere = |ship: &CellId| {
            let top = self.top(*ship, us);
            top.is_some_and(|top| top != area && top != *ship)
        };
        let ship = self.joints.joined(area).find(is_elsewhere)?;
        Some((ship, self.joints.way(ship, area)?))
    }

    /// The newest frame of `cell`.
    pub fn newest(&self, cell: CellId) -> Option<&'a CellFrame> {
        Some(&self.ring(cell)?.newest()?.frame)
    }

    /// The frame in which the picture of `cell` is painted at `us`, unless the cell is shown.
    pub fn spot(&self, cell: CellId, us: i64) -> Option<Spot> {
        Some(Spot::of(&self.ends(cell, us)?[1].frame))
    }

    /// The way from one frame to another at `us`.
    pub fn way_between(&self, from: Spot, to: Spot, us: i64) -> Option<RigidXform> {
        let way = self.way(from.cell?, to.cell?, us)?;
        let at = minus(way.apply(back(from.moved_steps)), back(to.moved_steps));
        Some(RigidXform {
            from: way.rot,
            ..way_of(at)
        })
    }

    /// The snapshots of the cell of `view` after the tick `last` and before
    /// `next`, in that frame.
    pub fn between(&self, view: Spot, last: u64, next: u64) -> impl Iterator<Item = Arc<Snapshot>> {
        let later = view.cell.and_then(|cell| self.ring(cell)).into_iter();
        let later = later.flat_map(move |ring| ring.after(last));
        (later.take_while(move |made| made.state.tick < next))
            .map(move |made| paint(made, view, &[], &[]))
    }

    /// The last snapshot of the cell of `view` before `next`, in that frame.
    pub fn before(&self, view: Spot, next: u64) -> Option<Arc<Snapshot>> {
        let made = self.ring(view.cell?)?.before(next).next()?;
        Some(paint(made, view, &[], &[]))
    }

    /// The newest state of `id` in the snapshot of `cell` at `tick`.
    fn seen(&self, id: SimId, cell: CellId, tick: u64) -> Option<Seen<'a>> {
        let made = self.ring(cell)?.get(tick)?;
        let (since, state) = made.newest(id)?;
        let place = made.newest_place(id)?;
        Some(Seen {
            source: (cell, since),
            us: time_us(self.rate, since),
            state,
            place: plus(place.at.map(f64::from), back(place.moved_steps)),
            rot: DetQuat::IDENTITY,
        })
    }

    /// The way of `id` at `us`, or nothing when it is in no cell then.
    fn line(&self, id: SimId, us: i64) -> Option<Line<'a>> {
        let find = |tick| {
            let shown = |made: &CellRebuilt, id| Some(made.newest(id)?.0);
            drawn(id, tick, self.crossings, &self.rings, shown)
        };
        let tick = tick_at(self.rate, us);
        let now = find(tick)?;
        let from = self.seen(id, now.cell, now.tick)?;
        let crosses = || self.crossings.entities().any(|other| other == id);
        let to = match now.next {
            Some(next) => self.seen(id, now.cell, next),
            None if crosses() => {
                let later = self.rings.iter().flat_map(|(_, ring)| ring.after(tick));
                let ticks: BTreeSet<u64> = later.map(|made| made.state.tick).collect();
                let mut later = ticks.into_iter().filter_map(find);
                let there = later.find(|there| there.cell != now.cell);
                there.and_then(|there| self.seen(id, there.cell, there.tick))
            }
            None => None,
        };
        let to = to.and_then(|to| {
            let way = self.way(to.source.0, now.cell, to.us)?;
            Some(Seen {
                place: way.apply(to.place),
                rot: way.rot,
                ..to
            })
        });
        Some(Line { from, to })
    }
}

/// How far an entity is drawn from its real place.
#[derive(Debug, Clone, Copy)]
struct Offset {
    begun_us: i64,
    way: Place,
}

impl Offset {
    fn at(&self, us: i64) -> Place {
        let left = 1.0 - (us - self.begun_us) as f64 / SMOOTH_US as f64;
        self.way.map(|axis| axis * left.max(0.0))
    }
}

/// A moved entity in a snapshot of its picture.
#[derive(Clone, Copy)]
struct Put<'a> {
    id: SimId,
    source: Source,
    state: &'a EntityState,
    /// In the frame of the picture.
    place: Place,
    /// It turns the axes of the cell of `source` into those of the picture.
    rot: DetQuat,
}

/// A snapshot of a picture, and what was changed in it.
#[derive(Debug, Clone)]
struct Painted {
    tick: u64,
    moved_steps: [i32; 3],
    /// The entities that were put into it, by rising id.
    put: Vec<(SimId, Source, Place)>,
    /// The entities that were taken out of it, by rising id.
    gone: Vec<SimId>,
    snapshot: Arc<Snapshot>,
}

impl Painted {
    fn new(made: &CellRebuilt, spot: Spot, put: &[Put<'_>], gone: Vec<SimId>) -> Painted {
        Painted {
            tick: made.state.tick,
            moved_steps: spot.moved_steps,
            put: (put.iter())
                .map(|put| (put.id, put.source, put.place))
                .collect(),
            snapshot: paint(made, spot, put, &gone),
            gone,
        }
    }

    /// Whether a new one with these parts would be the same.
    fn is(&self, tick: u64, spot: Spot, put: &[Put<'_>], gone: &[SimId]) -> bool {
        self.tick == tick
            && self.moved_steps == spot.moved_steps
            && self.gone == gone
            && self.put.len() == put.len()
            && (self.put.iter().zip(put)).all(|((id, source, place), put)| {
                (*id, *source) == (put.id, put.source) && is_same(*place, put.place)
            })
    }
}

/// The snapshot `made` in the frame `spot` of the same cell, with the entities
/// of `put` and without those of `gone`.
fn paint(made: &CellRebuilt, spot: Spot, put: &[Put<'_>], gone: &[SimId]) -> Arc<Snapshot> {
    let way = spot.since(made.frame.moved_steps);
    if way == RigidXform::IDENTITY && put.is_empty() && gone.is_empty() {
        return made.shown.clone();
    }
    let mut snapshot = (*made.shown).clone();
    if way != RigidXform::IDENTITY {
        snapshot.rebase(way);
    }
    let entities = &mut snapshot.entities;
    if !gone.is_empty() {
        entities.retain(|entity| gone.binary_search(&entity.id).is_err());
    }
    for put in put {
        let mut state = *put.state;
        if put.rot != DetQuat::IDENTITY {
            state.rebase(RigidXform {
                from: put.rot,
                ..RigidXform::IDENTITY
            });
        }
        let way = minus(put.place, state.position.map(f64::from));
        state.rebase(way_of(way));
        match entities.binary_search_by_key(&put.id, |entity| entity.id) {
            Ok(at) => entities[at] = state,
            Err(at) => entities.insert(at, state),
        }
    }
    Arc::new(snapshot)
}

/// The picture of one cell between two of its snapshots.
#[derive(Debug, Clone)]
struct Picture {
    cell: CellId,
    /// The frame that both snapshots are in. It is the view for the cell that
    /// is shown, and for the others their frame in the later snapshot.
    spot: Spot,
    ends: [Painted; 2],
}

impl Picture {
    fn ticks(&self) -> [u64; 2] {
        self.ends.each_ref().map(|end| end.tick)
    }

    /// How far the picture is from the first snapshot to the second at `us`.
    fn alpha(&self, rate: TickRate, us: i64) -> f64 {
        let [begins, stops] = self.ticks().map(|tick| time_us(rate, tick));
        alpha(us, begins, stops)
    }

    /// Where the picture has `id` at `us`.
    fn place(&self, rate: TickRate, id: SimId, us: i64) -> Option<Place> {
        let to = self.ends[1].snapshot.get(id)?;
        let from = self.ends[0].snapshot.get(id).unwrap_or(to);
        let [from, to] = [from, to].map(|state| state.position.map(f64::from));
        let place = blend(from, to, self.alpha(rate, us));
        Some(plus(place, back(self.spot.moved_steps)))
    }
}

/// A cell whose picture is made, the two snapshots of it, and the frame that
/// they are painted in.
type Pair<'a> = (CellId, Ends<'a>, Spot);

/// The entities that two lists of rows have both. Both lists rise by id.
fn in_both<'a>(a: &'a CellRebuilt, b: &'a CellRebuilt) -> impl Iterator<Item = SimId> + 'a {
    let ids = |made: &'a CellRebuilt| made.state.parts.entities.iter().map(|row| row.id);
    let mut others = ids(b).peekable();
    ids(a).filter(move |id| {
        while others.next_if(|other| other < id).is_some() {}
        others.peek() == Some(id)
    })
}

/// The pictures of all cells at one time.
#[derive(Debug, Default)]
pub(super) struct Pictures {
    cells: Vec<Picture>,
    /// How the moved entities of `cells` went.
    ways: BTreeMap<SimId, Way>,
    offsets: BTreeMap<SimId, Offset>,
    /// What the client knew when it made `cells`.
    news: u64,
    /// Goes up when the pictures are made again.
    pub version: u64,
    /// The time of the last `draw`.
    us: i64,
    /// The cells besides the one with the player's body.
    pub others: Vec<CellPicture>,
}

impl Pictures {
    /// Moves the pictures on to `us`. `news` changes whenever the client learns
    /// something. The cell of `view` is painted in that frame.
    pub fn draw(&mut self, known: &Known<'_>, news: u64, us: i64, view: Spot) {
        let pair = |(cell, _): &(CellId, _)| {
            let ends = known.ends(*cell, us)?;
            let spot = match view.cell == Some(*cell) {
                true => view,
                false => Spot::of(&ends[1].frame),
            };
            Some((*cell, ends, spot))
        };
        let pairs: Vec<Pair<'_>> = known.rings.iter().filter_map(pair).collect();
        let drawn = self.cells.iter().map(|one| (one.spot, one.ticks()));
        let wanted = (pairs.iter()).map(|(_, ends, spot)| (*spot, ends.map(|end| end.state.tick)));
        if !drawn.eq(wanted) || (self.news != news && self.is_elsewhere(known, us)) {
            self.make(known, &pairs, us);
            self.version += 1;
        }
        self.news = news;
        self.us = us;
        self.show_others(known, us, view);
    }

    /// Whether an entity is now in another cell than in its picture. Everything
    /// else that is new can wait for the next two snapshots.
    fn is_elsewhere(&self, known: &Known<'_>, us: i64) -> bool {
        known.crossings.entities().any(|id| {
            let now = known.line(id, us).map(|line| line.cell());
            now != self.ways.get(&id).map(|((cell, _), _)| *cell)
        })
    }

    /// The two snapshots of the picture that is painted in the frame `view`.
    pub fn of(&self, view: Spot) -> Option<[&Arc<Snapshot>; 2]> {
        let picture = self.cells.iter().find(|one| one.spot == view)?;
        Some(picture.ends.each_ref().map(|end| &end.snapshot))
    }

    /// The entities that the snapshots of `pairs` alone would draw wrong, by
    /// rising id.
    fn moved(&self, known: &Known<'_>, pairs: &[Pair<'_>]) -> Vec<SimId> {
        let mut moved: Vec<SimId> = known.crossings.entities().collect();
        moved.extend(self.offsets.keys());
        for (at, (_, ends, _)) in pairs.iter().enumerate() {
            for end in ends {
                let rows = &end.state.parts.entities;
                moved.extend(end.state.waiting().map(|at| rows[at as usize].id));
                for (_, others, _) in &pairs[..at] {
                    moved.extend(others.iter().flat_map(|other| in_both(end, other)));
                }
            }
        }
        moved.sort_unstable();
        moved.dedup();
        moved
    }

    /// Makes the picture of each cell of `pairs`.
    fn make(&mut self, known: &Known<'_>, pairs: &[Pair<'_>], us: i64) {
        let moved = self.moved(known, pairs);
        let mut put: Vec<[Vec<Put<'_>>; 2]> = vec![Default::default(); pairs.len()];
        let mut ways = BTreeMap::new();
        for id in &moved {
            let line = known.line(*id, us);
            let offset = line
                .as_ref()
                .and_then(|line| self.offset(known, *id, line, us));
            match offset {
                Some(offset) => self.offsets.insert(*id, offset),
                None => self.offsets.remove(id),
            };
            let Some(line) = line else {
                continue;
            };
            ways.insert(*id, line.sources());
            let Some(at) = pairs.iter().position(|(cell, ..)| *cell == line.cell()) else {
                continue;
            };
            let (_, ends, spot) = &pairs[at];
            for (end, put) in ends.iter().zip(&mut put[at]) {
                let there = time_us(known.rate, end.state.tick);
                let smooth = offset.map_or(Place::default(), |offset| offset.at(there));
                let seen = line.to.filter(|to| to.us <= there).unwrap_or(line.from);
                put.push(Put {
                    id: *id,
                    source: seen.source,
                    state: seen.state,
                    rot: seen.rot,
                    place: minus(plus(line.at(there), smooth), back(spot.moved_steps)),
                });
            }
        }
        let pictures = (pairs.iter().zip(&put))
            .map(|(pair, put)| self.picture(pair, put, &moved))
            .collect();
        self.cells = pictures;
        self.ways = ways;
    }

    /// The picture of `pair` without the entities `moved`, but with those of
    /// `put`.
    fn picture(&self, pair: &Pair<'_>, put: &[Vec<Put<'_>>; 2], moved: &[SimId]) -> Picture {
        let (cell, ends, spot) = *pair;
        let mut had: Vec<&Painted> = (self.cells.iter())
            .filter(|one| one.cell == cell)
            .flat_map(|one| &one.ends)
            .collect();
        let paint = |end: usize, had: &[&Painted]| {
            let (made, put) = (ends[end], &put[end][..]);
            let is_put = |id: &SimId| put.binary_search_by_key(id, |put| put.id).is_ok();
            let is_gone = |id: &&SimId| !is_put(id) && made.newest(**id).is_some();
            let gone: Vec<SimId> = moved.iter().filter(is_gone).copied().collect();
            // Those that the snapshot has just so stay as they are.
            let way = spot.since(made.frame.moved_steps);
            let is_there = |put: &&Put<'_>| {
                let there = way.apply_metres(put.state.position).map(f64::from);
                put.source == (cell, made.state.tick) && is_same(put.place, there)
            };
            let put: Vec<Put<'_>> = put.iter().filter(|put| !is_there(put)).copied().collect();
            let mut had = had.iter();
            let same = had.find(|had| had.is(made.state.tick, spot, &put, &gone));
            same.map_or_else(
                || Painted::new(made, spot, &put, gone),
                |same| (*same).clone(),
            )
        };
        let later = paint(1, &had);
        had.push(&later);
        let earlier = paint(0, &had);
        Picture {
            cell,
            spot,
            ends: [earlier, later],
        }
    }

    /// How far `id` has to be drawn from its real place, so that it does not
    /// jump from where it was drawn until now. `line` is its way from now on.
    fn offset(&self, known: &Known<'_>, id: SimId, line: &Line<'_>, us: i64) -> Option<Offset> {
        let old = self.offsets.get(&id).copied();
        let has = |one: &&Picture| one.ends[1].snapshot.get(id).is_some();
        let changed = || {
            let picture = self.cells.iter().find(has)?;
            let ticks = picture.ticks();
            let plain = ((picture.cell, ticks[0]), Some((picture.cell, ticks[1])));
            let went = self.ways.get(&id).copied().unwrap_or(plain);
            let goes_on = went.1 == Some(line.from.source) && line.from.us <= us;
            if went == line.sources() || goes_on {
                return None;
            }
            // The last time at which the old picture was right.
            let last = self.us.max(time_us(known.rate, ticks[1]).min(us));
            let line = known.line(id, last)?;
            let way = known.way(picture.cell, line.cell(), last)?;
            let was = way.apply(picture.place(known.rate, id, last)?);
            let way = minus(was, line.at(last));
            let expected = old.map_or(Place::default(), |old| old.at(last));
            (!is_same(way, expected)).then_some(Offset {
                begun_us: last,
                way,
            })
        };
        let far = f64::from(SNAP_UNITS / UNITS_PER_METRE);
        let is_left = |offset: &Offset| us - offset.begun_us < SMOOTH_US;
        (changed().or(old)).filter(|offset| is_left(offset) && length(offset.way) < far)
    }

    fn show_others(&mut self, known: &Known<'_>, us: i64, view: Spot) {
        let show = |one: &Picture| {
            let way = known.way_between(one.spot, view, us)?;
            let [from, current] = one.ends.each_ref().map(|end| end.snapshot.clone());
            Some(CellPicture {
                cell: one.cell,
                shown: Presented::between(from, current, one.alpha(known.rate, us) as f32),
                way,
            })
        };
        let others = self.cells.iter().filter(|one| view.cell != Some(one.cell));
        self.others = others.filter_map(show).collect();
    }
}

/// Checks for `kjk net probes`.
#[cfg(feature = "probes")]
pub(crate) mod probes {
    use sim::{CellKind, SimWorld, WorldConfig};

    use super::*;
    use crate::codec::{CELL_RING, Rebuilt};
    use crate::probes::Probes;

    /// The space around a station, the room inside of a ship with the player, and the cell that
    /// the ship gets for its journey.
    const STATION: CellId = CellId(0);
    const ROOM: CellId = CellId(1);
    const JOURNEY: CellId = CellId(2);
    /// The area behind the port of the station. It is far away from the station.
    const AREA: CellId = CellId(3);
    const AREA_MM: i64 = 90_000_000;
    /// The ship goes into that cell in this tick.
    const GOES: u64 = 10;
    const LAST: u64 = 24;
    /// The origins of the two cells in space, and where the ship begins, in millimetres.
    const ORIGINS_MM: [i64; 2] = [0, 1_000_000];
    const BEGINS_MM: i64 = 500_000;
    /// The ship flies 100 m in a second, so it flies this far in a microsecond and in a tick.
    const MM_A_US: f64 = 0.1;
    const MM_A_TICK: i64 = 800;

    /// The frame of `cell` at `tick`. The room is measured from the cell that the ship is in.
    fn frame(cell: CellId, tick: u64) -> CellFrame {
        let ship = BEGINS_MM + MM_A_TICK * tick as i64;
        let (parent, x) = match (cell, tick < GOES) {
            (STATION, _) => (None, ORIGINS_MM[0]),
            (JOURNEY, _) => (None, ORIGINS_MM[1]),
            (AREA, _) => (None, AREA_MM),
            (_, true) => (Some(STATION), ship - ORIGINS_MM[0]),
            (_, false) => (Some(JOURNEY), ship - ORIGINS_MM[1]),
        };
        let kind = match parent {
            Some(_) => CellKind::Interior,
            None => CellKind::Space,
        };
        CellFrame {
            parent,
            origin_mm: [x, 0, 0],
            ..CellFrame::root(cell).of_kind(kind)
        }
    }

    /// The snapshots of `cell` from the tick `from` on.
    fn ring(cell: CellId, from: u64) -> Result<ClientRing<CellRebuilt>, String> {
        let level = sim::determinism::proving_ground();
        let world = SimWorld::new(WorldConfig::one_seat(), level);
        let snapshot = world.map_err(|error| error.to_string())?.snapshot();
        let mut ring = ClientRing::new(1, CELL_RING);
        for tick in (from..=LAST).step_by(2) {
            let mut then = snapshot.clone();
            then.tick = tick;
            let made = CellRebuilt::adopted(&Rebuilt::of(then), frame(cell, tick), None);
            (ring.keep_cell(made)).map_err(|error| format!("{error:?}"))?;
        }
        Ok(ring)
    }

    /// How far from their places the client draws the two cells in space, in millimetres at
    /// most, and in how many pictures it had both of them and only one of them. It gets the
    /// snapshots of the ship's new cell from the tick `from` on.
    fn draws(from: u64) -> Result<(f64, [usize; 2]), String> {
        let rings = [ring(STATION, 2)?, ring(ROOM, 2)?, ring(JOURNEY, from)?];
        let (crossings, joints) = (ClientCrossings::default(), Joints::default());
        let (rate, mut pictures) = (TickRate::default(), Pictures::default());
        let view = Spot::of(&frame(ROOM, LAST));
        let (mut most_mm, mut seen) = (0.0_f64, [0; 2]);
        for (news, us) in (time_us(rate, 2)..=time_us(rate, LAST))
            .step_by(3_000)
            .enumerate()
        {
            // Later snapshots have not arrived yet.
            let known = |cell: CellId, ring: &ClientRing<CellRebuilt>| {
                let first = ring.after(0).next().map_or(0, |made| made.state.tick);
                cell != JOURNEY || time_us(rate, first) <= us + time_us(rate, 2)
            };
            let known = Known {
                rate,
                rings: ([STATION, ROOM, JOURNEY].into_iter().zip(&rings))
                    .filter(|(cell, ring)| known(*cell, ring))
                    .collect(),
                crossings: &crossings,
                joints: &joints,
            };
            pictures.draw(&known, news as u64, us, view);
            if pictures.of(view).is_none() {
                return Err(format!("the room is not drawn at {us} µs"));
            }
            let ship = BEGINS_MM as f64 + us as f64 * MM_A_US;
            for other in &pictures.others {
                let own = ORIGINS_MM[usize::from(other.cell == JOURNEY)];
                let at = other
                    .way
                    .apply_metres([0.0; 3])
                    .map(|part| f64::from(part) * 1e3);
                most_mm = most_mm.max((at[0] - (own as f64 - ship)).abs());
            }
            match pictures.others.len() {
                2 => seen[0] += 1,
                1 => seen[1] += 1,
                _ => {}
            }
        }
        Ok((most_mm, seen))
    }

    /// The ship is at the port of the station that leads into the area. The answer says how far
    /// from its place the client draws a point of the space there for somebody in the area, and a
    /// point of the area for somebody in space, in millimetres.
    fn draws_at_port() -> Result<[f64; 2], String> {
        const TICK: u64 = 6;
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let into_area = RigidXform {
            from: DetQuat::about([0.0, 0.0, 1.0], half, half),
            ..RigidXform::by_mm([7_000, -3_000, 1_000])
        };
        let into_room = RigidXform::by_mm([-(BEGINS_MM + MM_A_TICK * TICK as i64), 0, 0]);
        let joints = Joints::of(&[(ROOM, AREA, into_area)]);
        let rings = [ring(STATION, 2)?, ring(ROOM, 2)?, ring(AREA, 2)?];
        let (crossings, rate) = (ClientCrossings::default(), TickRate::default());
        let off = |view: CellId, other: CellId, wanted: RigidXform| {
            let known = Known {
                rate,
                rings: [STATION, ROOM, AREA].into_iter().zip(&rings).collect(),
                crossings: &crossings,
                joints: &joints,
            };
            let mut pictures = Pictures::default();
            let us = time_us(rate, TICK);
            pictures.draw(&known, 1, us, Spot::of(&frame(view, TICK)));
            let mut others = pictures.others.iter();
            let drawn = others.find(|picture| picture.cell == other);
            let drawn = drawn.ok_or("a cell is not drawn")?;
            let at = [3.0, 2.0, 1.0];
            let [is, wanted] = [drawn.way, wanted].map(|way| way.apply_metres(at).map(f64::from));
            Ok::<f64, String>(length(minus(is, wanted)) * 1e3)
        };
        let whole = into_room.then(into_area).ok_or("too far")?;
        Ok([
            off(AREA, STATION, whole)?,
            off(STATION, AREA, whole.inverse())?,
        ])
    }

    /// A ship leaves the cell at a station. The room inside of it is then measured from another
    /// cell than before.
    pub(crate) fn probes(probes: &mut Probes) {
        let (early, late) = (draws(2), draws(GOES + 6));
        let is_right = |made: &Result<(f64, [usize; 2]), String>| {
            made.as_ref().is_ok_and(|(most_mm, _)| *most_mm < 1.0)
        };
        let all = matches!(early, Ok((_, [both, 0])) if both > 0);
        let some = matches!(late, Ok((_, [both, one])) if both > 0 && one > 0);
        probes.check(
            "a ship with a room goes into another cell",
            "the client draws both cells within 1 mm of their places, also when it gets the new cell late",
            is_right(&early) && is_right(&late) && all && some,
            format!(
                "farthest off in mm, and pictures with both cells and with one: {early:?}; with the new cell 6 ticks late {late:?}"
            ),
        );
        let at_port = draws_at_port();
        probes.check(
            "the space around a ship at a port",
            "somebody in the area behind the port is drawn the space at its place outside of the ship, and the other way round",
            at_port.as_ref().is_ok_and(|off| off.iter().all(|mm| *mm < 1.0)),
            format!("off by so many mm for somebody in the area and in space: {at_port:?}"),
        );
    }
}
