//! The way round people who stand still: past the corners of the room that
//! each of them takes, one after the other where several stand together.

use sim_world::math::Vec3;

use crate::heed::{BOXES, NEARLY_THERE};
use crate::plugin::Day;
use crate::view::{Body, flat, within};

/// Past the corners of how many people it looks for a way: of those who stand
/// in it, and of those nearest to them.
const MOST: usize = 9;
/// At which corners of the way it had it tries to come back to it: at so many
/// after the last one that somebody stands behind.
const CORNERS: usize = 4;
/// Nobody goes more than this (metres) out of their way for others: they wait
/// for them, or go somewhere else.
const FARTHER: f32 = 6.0;
/// How much farther off (metres) than it must be it passes, and where there
/// is less room.
const CLEAR: [f32; 2] = [0.15, 0.06];

/// A point on the way.
struct Spot {
    at: Vec3,
    /// Where it makes for to come here when this is the first one.
    aim: Vec3,
    /// How long (metres) the way here is, and from here to the end.
    long: f32,
    left: f32,
    before: Option<usize>,
    seen: bool,
}

impl Spot {
    fn new(at: Vec3, aim: Vec3, long: f32, left: f32) -> Spot {
        Spot {
            at,
            aim,
            long,
            left,
            before: None,
            seen: false,
        }
    }
}

fn far(a: Vec3, b: Vec3) -> f32 {
    flat(a[0] - b[0], a[1] - b[1])
}

impl Day<'_> {
    /// Where `actor` goes first on the shortest way to `to` round those who
    /// stand there: `to` itself while nobody stands in the way it has. None
    /// when they leave no way, or only a much longer one. It walks between
    /// two who talk with each other only when there is no other way.
    pub fn detour(&self, actor: usize, to: Vec3) -> Option<Vec3> {
        let lines = self.talk_lines(actor);
        match self.way_round(actor, to, &lines) {
            None if !lines.is_empty() => self.way_round(actor, to, &[]),
            way => way,
        }
    }

    /// The same, for one who crosses none of `lines`.
    fn way_round(&self, actor: usize, to: Vec3, lines: &[[Vec3; 2]]) -> Option<Vec3> {
        const FAR: f32 = f32::INFINITY;
        let body = self.body(actor);
        let from = body.at_floor();
        // All of them, however far: one whom it forgot while it walks round
        // them would have it turn back.
        let lie = self.stretched(actor);
        let stand: Vec<&Body> = (self.bodies.iter())
            .filter(|other| other.id != body.id && other.alive && !other.walks())
            .chain(&lie)
            .collect();
        let passes = |a: Vec3, b: Vec3| {
            stand.iter().all(|other| !in_way(other, a, b, to))
                && !lines.iter().any(|&line| crosses([a, b], line))
        };
        let free = |a: Vec3, b: Vec3| passes(a, b) && self.straight(a, b);
        let (way, without) = self.way_left(actor, to);
        let starts = std::iter::once(from).chain(way.iter().map(|leg| leg.0));
        let legs: Vec<(Vec3, Vec3)> = starts.zip(way.iter().map(|leg| leg.0)).collect();
        let hinders = |other: &Body| legs.iter().any(|&(a, b)| in_way(other, a, b, to));
        let cuts = |line: &[Vec3; 2]| legs.iter().any(|&(a, b)| crosses([a, b], *line));
        let hinder: Vec<Vec3> = (stand.iter())
            .filter(|other| hinders(other))
            .map(|other| other.at)
            .chain(lines.iter().copied().filter(cuts).flatten())
            .collect();
        if hinder.is_empty() {
            return Some(to);
        }
        let beside =
            |other: &Body| (hinder.iter().map(|&at| far(at, other.at))).fold(FAR, f32::min);
        let mut crowd = stand.clone();
        crowd.sort_by(|a, b| beside(a).total_cmp(&beside(b)));
        crowd.truncate(MOST);
        // How many points at the end of the way nobody stands between.
        let last = (way.windows(2).rev())
            .take_while(|leg| passes(leg[0].0, leg[1].0))
            .count();
        let open = way.len() - 1 - last;
        // It comes back to its way at one of those, and may use the others.
        let mut spots: Vec<Spot> = Vec::new();
        for (number, &(at, left)) in way.iter().enumerate() {
            let long = far(from, at);
            if long > NEARLY_THERE && number < open + CORNERS {
                spots.push(Spot::new(
                    at,
                    at,
                    if free(from, at) { long } else { FAR },
                    if number < open { FAR } else { left },
                ));
            }
        }
        for other in &crowd {
            for room in CLEAR.map(|clear| BOXES + clear) {
                for [x, y] in [[room, room], [room, -room], [-room, room], [-room, -room]] {
                    let at = [other.at[0] + x, other.at[1] + y, from[2]];
                    if self.on_ways(at) {
                        spots.extend(self.first(from, at, &free));
                        spots.push(Spot::new(at, at, FAR, FAR));
                    }
                }
            }
        }
        loop {
            // The nearest one that it has not gone on from yet.
            let (at, _) = (spots.iter().enumerate())
                .filter(|(_, spot)| !spot.seen && spot.long < FAR)
                .min_by(|a, b| a.1.long.total_cmp(&b.1.long))?;
            spots[at].seen = true;
            if spots[at].left < FAR {
                break;
            }
            let (here, long) = (spots[at].at, spots[at].long);
            for spot in spots.iter_mut().filter(|spot| !spot.seen) {
                let through = long + far(here, spot.at);
                if through < spot.long && free(here, spot.at) {
                    (spot.long, spot.before) = (through, Some(at));
                }
            }
        }
        let whole = |spot: &Spot| spot.long + spot.left;
        let (mut next, _) = (spots.iter().enumerate())
            .min_by(|a, b| whole(a.1).total_cmp(&whole(b.1)))
            .filter(|(_, spot)| whole(spot) < without + FARTHER)?;
        while let Some(before) = spots[next].before {
            next = before;
        }
        Some(spots[next].aim)
    }

    /// `corner` as the first point of the way. A walk ends a little before
    /// where it goes, so to come there it makes for a point farther on.
    fn first(&self, from: Vec3, corner: Vec3, free: &impl Fn(Vec3, Vec3) -> bool) -> Option<Spot> {
        /// Nearer than this (metres) it is there already.
        const THERE: f32 = 0.03;
        let long = far(from, corner);
        (long > THERE && free(from, corner)).then(|| {
            let by = (long + NEARLY_THERE) / long;
            let aim = [0, 1, 2].map(|axis| from[axis] + (corner[axis] - from[axis]) * by);
            Spot::new(corner, aim, long, f32::INFINITY)
        })
    }
}

/// Whether the two lines cross.
pub fn crosses([a, b]: [Vec3; 2], [c, d]: [Vec3; 2]) -> bool {
    let left = |from: Vec3, to: Vec3, of: Vec3| {
        (to[0] - from[0]) * (of[1] - from[1]) - (to[1] - from[1]) * (of[0] - from[0]) > 0.0
    };
    left(a, b, c) != left(a, b, d) && left(c, d, a) != left(c, d, b)
}

/// Whether `other` stands in the straight way from `a` to `b`. One who is
/// nearer than others pass already may walk off, and somebody at `to`, the
/// end of the whole way, is no hindrance there.
fn in_way(other: &Body, a: Vec3, b: Vec3, to: Vec3) -> bool {
    /// So much nearer (metres) than its end is to somebody it may come.
    const NEARER: f32 = 0.05;
    let gap = |from: Vec3| [other.at[0] - from[0], other.at[1] - from[1]];
    let apart = |[x, y]: [f32; 2]| x.abs().max(y.abs());
    let room = (BOXES.min(apart(gap(a)))).min(apart(gap(to)) - NEARER);
    within(gap(a), [b[0] - a[0], b[1] - a[1]], room, 1.0).is_some()
}
