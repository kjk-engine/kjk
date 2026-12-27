//! What people take notice of while they do something else: who talks to
//! them or walks by, who stands together and is not to be walked through,
//! and whom they keep away from.

use std::collections::BTreeMap;

use collision::nav::NavProfile;
use collision::{Contents, Extents, UNIT};
use sim_core::rng::hashed;
use sim_world::ObjectKind;
use sim_world::math::Vec3;
use sim_world::motion::{HALF_WIDTH, SOLE_Z, STAND_HEIGHT};

use crate::area::Temper;
use crate::danger::off_leg;
use crate::plugin::Day;
use crate::react::HEARS;
use crate::state::{Doing, Lies, NOBODY, Stage};
use crate::view::{Body, FLOOR, Who, flat, turn};

/// How far apart (metres) two who talk with each other stand at most.
const TOGETHER: f32 = 3.2;
/// How far apart (metres, along the axes) the middles of two bodies are that
/// just pass each other: the boxes they walk with never turn.
pub const BOXES: f32 = 0.79;
/// Nearer (metres) than this to a point beside somebody it is there: a walk
/// turns to the next corner about so far from the last one.
pub const NEARLY_THERE: f32 = 0.31;

/// Whether `a` and `b` are the same point of a way.
fn is_near(a: Vec3, [x, y]: [f32; 2]) -> bool {
    const NEAR: f32 = 0.3;
    flat(a[0] - x, a[1] - y) < NEAR
}

/// How long (metres) the way from `from` past `corners` is.
fn length(from: Vec3, corners: &[Vec3]) -> f32 {
    let legs = std::iter::once(&from).chain(corners).zip(corners);
    legs.map(|(a, b)| flat(a[0] - b[0], a[1] - b[1])).sum()
}

/// Where a walk from `from` to `point` ends.
pub fn short_of(from: Vec3, point: Vec3) -> Vec3 {
    let long = flat(point[0] - from[0], point[1] - from[1]);
    toward(from, point, long - NEARLY_THERE)
}

/// The point `far` (metres) from `from` on the way to `point`, or `point`.
pub fn toward(from: Vec3, point: Vec3, far: f32) -> Vec3 {
    let long = flat(point[0] - from[0], point[1] - from[1]).max(0.01);
    let by = (far / long).clamp(0.0, 1.0);
    [0, 1, 2].map(|axis| from[axis] + (point[axis] - from[axis]) * by)
}

/// How far (metres) a drawn weapon worries people.
pub const SEES_ARMS: f32 = 9.0;
/// How far one sees what somebody with a weapon does.
const WATCHES: f32 = 14.0;

impl Day<'_> {
    /// The lines between those who stand and talk with each other, which
    /// `actor` does not walk through.
    pub fn talk_lines(&self, actor: usize) -> Vec<[Vec3; 2]> {
        let mut groups: BTreeMap<&str, Vec<&Body>> = BTreeMap::new();
        for other in 0..self.actors.len() {
            let person = &self.actors[other].person;
            let talks = person.doing == Doing::Stay
                && (self.activity(other))
                    .is_some_and(|does| !does.seated && !does.speak.is_empty());
            if let Some(group) = self.group(other).filter(|_| talks) {
                groups.entry(group).or_default().push(self.body(other));
            }
        }
        let scenes = self.showings.iter().filter(|showing| showing.beat > 0);
        let casts = scenes.map(|showing| {
            (self.bodies.iter())
                .filter(|body| showing.cast.contains(&body.id))
                .filter(|body| flat(body.speed[0], body.speed[1]) < 0.3)
                .collect()
        });
        let talks = self.bodies.iter().filter(|body| body.talks).collect();
        let own = self.body(actor).id;
        let mut lines = Vec::new();
        for who in groups.into_values().chain(casts).chain([talks]) {
            let who: Vec<&Body> = who.into_iter().filter(|body| body.id != own).collect();
            for (nth, one) in who.iter().enumerate() {
                let near = who[..nth]
                    .iter()
                    .filter(|other| one.way(other.at).0 < TOGETHER);
                lines.extend(near.map(|other| [one.at, other.at]));
            }
        }
        lines
    }

    /// Whether everybody else waits for a conversation or a cutscene. They do
    /// not for one with the law's own people, whom others get out of the way
    /// of.
    pub fn others_wait(&self) -> bool {
        self.held && self.trouble.stage != Stage::Talk
    }

    /// The group `actor` belongs to where it is.
    pub fn group(&self, actor: usize) -> Option<&str> {
        match self.body(actor).who {
            Who::Native(at) => self.area.natives[at].group.as_deref(),
            Who::Companion | Who::Other => None,
            Who::Resident(_) => {
                let place = usize::from(self.actors[actor].person.place);
                self.area.places.get(place)?.group.as_deref()
            }
        }
    }

    /// Whom `actor` keeps away from, and how far (metres): those of the
    /// players' who are dangerous now, and one whom the law looks for, as long
    /// as `actor` is afraid of them.
    pub fn shuns(&self, actor: usize) -> Option<(&Body, f32)> {
        /// Somebody with less fear than this is not.
        const AFRAID: f32 = 200.0;
        let lawful = (self.area.law.as_ref()).is_some_and(|law| law.sends == self.kind(actor));
        let body = self.body(actor);
        let berth = match self.temper(actor) {
            _ if lawful || body.who == Who::Companion => return None,
            Temper::Rough => return None,
            Temper::Proud => 3.8,
            Temper::Calm => 4.6,
            Temper::Timid => 5.6,
        };
        let person = &self.actors[actor].person;
        let (of, fear) = (person.of, person.fear(self.now));
        let hunted = matches!(self.trouble.stage, Stage::Hunt | Stage::Talk) && fear > AFRAID;
        let wanted = |other: &Body| hunted && other.id == of && other.id == self.trouble.culprit;
        let dangerous = |other: &Body| {
            other.dangerous()
                && body.way(other.at).0 < SEES_ARMS
                && (of == other.id && fear > 0.0 || self.sees(body, other))
        };
        (self.bodies.iter())
            .filter(|other| other.party && other.alive)
            .filter_map(|other| match () {
                () if dangerous(other) => Some((other, berth)),
                () if wanted(other) => Some((other, berth * 0.8)),
                () => None,
            })
            .min_by(|a, b| body.way(a.0.at).0.total_cmp(&body.way(b.0.at).0))
    }

    /// The point `actor` makes for on its way to `to`: `to` itself, or one
    /// beside whom it keeps away from.
    pub fn round(&self, actor: usize, to: Vec3) -> Vec3 {
        /// How much farther out (metres) than it needs to be the point is.
        const CLEAR: f32 = 0.35;
        /// Farther off (metres) than this they do not matter yet.
        const AHEAD: f32 = 9.0;
        let Some((of, berth)) = self.shuns(actor) else {
            return to;
        };
        let from = self.body(actor).at_floor();
        let aim = self.corner(actor, to);
        let [dx, dy] = [aim[0] - from[0], aim[1] - from[1]];
        let long = flat(dx, dy).max(0.01);
        let [dx, dy] = [dx / long, dy / long];
        let [x, y] = [of.at[0] - from[0], of.at[1] - from[1]];
        // How far along the way they are, and how far to the left of it.
        let (along, left) = (x * dx + y * dy, dx * y - dy * x);
        let ahead = along > 0.05 && along < long + berth * 0.6 && along < AHEAD;
        if !ahead || left.abs() >= berth {
            return to;
        }
        let sides = if left > 0.0 { [-1.0, 1.0] } else { [1.0, -1.0] };
        (sides.into_iter())
            .map(|side| {
                let off = side * (berth + CLEAR);
                [of.at[0] - dy * off, of.at[1] + dx * off, from[2]]
            })
            .find(|&beside| {
                !self.goes_back(actor, beside)
                    && self.on_ways(beside)
                    && self.straight(from, beside)
            })
            .unwrap_or(to)
    }

    /// Whether `actor`, who walks or walked round somebody lately, goes back
    /// when it makes for `point`: to where it was, or where it came from.
    fn goes_back(&self, actor: usize, point: Vec3) -> bool {
        /// Lately (ms), and what is where it was (metres).
        const LATELY: u64 = 4000;
        const BACK: f32 = 0.6;
        /// Farther round (degrees) than this is no way on.
        const ROUND: f32 = 100.0;
        let (body, person) = (self.body(actor), &self.actors[actor].person);
        let lately = self.now < person.besides.min(self.now) + LATELY;
        let [x, y] = person.beside;
        lately && flat(x - point[0], y - point[1]) < BACK
            || (lately || body.walks()) && body.off(body.way(point).1).abs() > ROUND
    }

    /// The point `actor` makes for in this moment on its way to `to`: `to`
    /// itself, or one beside whoever it would walk into. Two who walk toward
    /// each other both keep to the right, and one whose way another crosses
    /// passes behind them. It neither goes back to the point it was at last
    /// for that nor turns round. None when there is no room beside somebody
    /// right in front.
    pub fn past_people(&self, actor: usize, to: Vec3) -> Option<Vec3> {
        /// How much farther off (metres) than it must be the point is.
        const CLEAR: f32 = 0.06;
        /// Nearer than this (metres) a point is no way round anybody: a walk
        /// ends about so far from where it goes.
        const SHORT: f32 = 0.35;
        /// Whom it meets later than this (seconds) does not matter yet, and
        /// whom it meets sooner than this is right in front.
        const SOON: f32 = 2.5;
        const NOW: f32 = 0.7;
        let body = self.body(actor);
        let from = body.at_floor();
        if !self.on_ways(from) {
            return Some(to);
        }
        let aim = self.corner(actor, to);
        let nearest = (self.bodies.iter())
            .filter_map(|other| Some((self.walks_into(actor, other, aim, SOON)?, other)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let unless_near = (nearest.is_none_or(|(soon, _)| soon > NOW)).then_some(to);
        let Some((soon, other)) = nearest.filter(|(_, other)| other.walks()) else {
            // Those who stand it sees from farther off.
            let round = self.detour(actor, to).filter(|&point| {
                let point = if point == to { aim } else { point };
                self.way_free(actor, point, NOW)
            });
            return round.or(unless_near);
        };
        let [x, y] = [aim[0] - from[0], aim[1] - from[1]];
        let long = flat(x, y).max(0.01);
        let [x, y] = [x / long, y / long];
        let [vx, vy] = other.speed;
        let (along, left) = (x * vx + y * vy, x * vy - y * vx);
        let side = match () {
            () if left.abs() > along.abs() => -left,
            () if along < 0.0 => -1.0,
            () => y * (other.at[0] - from[0]) - x * (other.at[1] - from[1]),
        };
        let side = if side > 0.0 { 1.0 } else { -1.0 };
        let there = (body.fast() * soon).max(SHORT);
        let off = side * (BOXES + CLEAR) * (x.abs() + y.abs());
        // Nobody goes far out of their way for one who only crosses it: a
        // moment later that one is gone.
        let sides: &[f32] = match left.abs() > along.abs() {
            true => &[1.0, 1.5, -1.0],
            false => &[1.0, 1.5, 2.2, -1.0, -1.5, -2.2],
        };
        let points = (sides.iter())
            .flat_map(|by| [1.0, 0.5].map(|along| (along * there, by * off)))
            .map(|(on, off)| {
                [
                    from[0] + x * on - y * off,
                    from[1] + y * on + x * off,
                    from[2],
                ]
            });
        let mut beside = points.filter(|&point| {
            body.way(point).0 > SHORT
                && !self.goes_back(actor, point)
                && self.on_ways(point)
                && self.straight(from, point)
                && self.way_free(actor, point, SOON)
        });
        beside.next().or(unless_near)
    }

    /// Whether `actor` meets nobody within `soon` seconds on the straight way
    /// to `point`, which ends where a walk there does.
    pub fn way_free(&self, actor: usize, point: Vec3, soon: f32) -> bool {
        let point = short_of(self.body(actor).at, point);
        !(self.bodies.iter()).any(|other| self.walks_into(actor, other, point, soon).is_some())
    }

    /// In how many seconds, `soon` at most, `actor` walks into `other` on the
    /// straight way to `point`. Somebody at the very end of its way is no
    /// hindrance.
    fn walks_into(&self, actor: usize, other: &Body, point: Vec3, soon: f32) -> Option<f32> {
        /// So much nearer (metres) than the end of its way is to somebody
        /// may it come to them, and than it is to them already, as long as
        /// the boxes do not touch.
        const NEARER: f32 = 0.05;
        const TOUCH: f32 = 0.765;
        let body = self.body(actor);
        if other.id == body.id || !other.alive {
            return None;
        }
        let end = self.actors[actor].person.to;
        let ends = (other.at[0] - end[0])
            .abs()
            .max((other.at[1] - end[1]).abs());
        let room = BOXES.min(body.apart(other) - NEARER).max(TOUCH);
        body.meets(other, point, room.min(ends - NEARER), soon)
    }

    /// The point `near` metres from `to` where `actor` can stand: on its own
    /// side when there is room, or as little round them as it takes.
    pub fn next_to(&self, actor: usize, to: &Body, near: f32) -> Option<Vec3> {
        const ROUND: [f32; 8] = [0.0, 40.0, -40.0, 80.0, -80.0, 120.0, -120.0, 180.0];
        /// How far (metres) from everybody else that is.
        const ROOM: f32 = 0.42;
        let body = self.body(actor);
        (ROUND.iter())
            .map(|&round| to.beside(body, near, round))
            .find(|&point| self.on_ways(point) && !self.occupied(actor, point, near.min(ROOM)))
    }

    /// Whether somebody other than `actor` stands less than `room` metres
    /// from `point`, or stays there.
    pub fn occupied(&self, actor: usize, point: Vec3, room: f32) -> bool {
        /// Who is faster than this (metres a second) goes away again.
        const STAYS: f32 = 0.3;
        let own = self.body(actor).id;
        (self.bodies.iter())
            .filter(|other| other.id != own && flat(other.speed[0], other.speed[1]) < STAYS)
            .any(|other| other.way(point).0 < room)
    }

    /// The first corner of the way of `actor` to `to`.
    pub fn corner(&self, actor: usize, to: Vec3) -> Vec3 {
        /// Nearer than this (metres) a corner is no direction yet.
        const NEAR: f32 = 0.6;
        let body = self.body(actor);
        (self.way_of(actor, to).into_iter())
            .find(|corner| body.way(*corner).0 > NEAR)
            .unwrap_or(to)
    }

    /// The corners of the way of `actor` to `to`: of the one it walks, or of
    /// the shortest when that is shorter.
    pub fn way_of(&self, actor: usize, to: Vec3) -> Vec<Vec3> {
        /// So much shorter (metres) it is at least.
        const SHORTER: f32 = 0.5;
        let body = self.body(actor);
        let beside = self.actors[actor].person.beside;
        let onto = self.way_onto(to).map_or(to, |(_, onto)| onto);
        let walks = (body.goal).is_some_and(|goal| is_near(goal, [onto[0], onto[1]]));
        let from = body.at_floor();
        // Who comes out from between things starts where the steps end.
        let from = match self.on_steps(actor) {
            Some((begins, _)) => begins,
            None => self.way_onto(from).map_or(from, |(_, onto)| onto),
        };
        let shortest = self.way(from, onto);
        (body.ahead[0].filter(|&corner| walks && !is_near(corner, beside)))
            .filter(|&corner| self.straight(from, corner))
            .map(|corner| {
                let then = self.way(corner, onto);
                self.pulled(from, &[&[corner], &then[..]].concat())
            })
            .filter(|own: &Vec<Vec3>| {
                shortest.is_empty() || length(from, own) < length(from, &shortest) + SHORTER
            })
            .unwrap_or(shortest)
    }

    /// The first corner of the way of `actor` to `to` when it walks another
    /// one, which is longer.
    pub fn strays(&self, actor: usize, to: Vec3) -> Option<Vec3> {
        let body = self.body(actor);
        let (own, first) = (body.ahead[0]?, *self.way_of(actor, to).first()?);
        (!is_near(own, [first[0], first[1]]) && body.way(first).0 > NEARLY_THERE).then_some(first)
    }

    /// Whether the straight way from `from` to `to` is free of walls and of
    /// all that stands there but doors that open.
    pub fn straight(&self, from: Vec3, to: Vec3) -> bool {
        (self.level.nav.as_ref()).is_none_or(|nav| {
            let door = |index| self.lets_by(index);
            nav.keeps_to_through_profile(from, to, &door, &|_| false, NavProfile::Walkmesh)
        })
    }

    /// Whether a body gets from `from` to `to` in one straight line past all
    /// that is solid and past those who lie there, also where nobody finds a
    /// way.
    pub fn free_to_step(&self, actor: usize, from: Vec3, to: Vec3) -> bool {
        /// How deep (metres) it may touch something, and what is lower than
        /// this it steps over.
        const TOUCHES: f32 = 0.03;
        const LOW: f32 = 0.25;
        let side = HALF_WIDTH * UNIT - TOUCHES;
        let high = (STAND_HEIGHT - SOLE_Z) * UNIT;
        self.free_between(from, to, [side, LOW, high])
            && !(self.stretched(actor).iter()).any(|other| over(other, from, to))
    }

    /// Whether nothing solid is on the straight line from `from` to `to`, so
    /// far (metres) to its sides, from so high up to so high up.
    pub fn free_between(&self, from: Vec3, to: Vec3, [side, low, high]: [f32; 3]) -> bool {
        let room = Extents {
            mins: [-side, -side, low],
            maxs: [side, side, high],
        };
        let trace = (self.level.collision).trace(from, to, &room, Contents::PLAYER_SOLID);
        !trace.start_solid && trace.fraction >= 1.0
    }

    /// Whether the area's thing `index` is a door that they go through.
    fn lets_by(&self, index: u32) -> bool {
        let placed = self.level.placed.get(index as usize);
        placed.is_some_and(|object| object.kind == ObjectKind::Door) && !self.shut.contains(&index)
    }

    /// Whether there is a way from where `actor` is to where it goes.
    pub fn has_way(&self, actor: usize) -> bool {
        let to = self.actors[actor].person.to;
        let onto = self.way_onto(to).map_or(to, |(_, onto)| onto);
        !self.way(self.body(actor).at_floor(), onto).is_empty()
    }

    /// The corners of the shortest way that is found from `from` to `to`. The
    /// one found from the other end is sometimes much shorter, and sometimes
    /// it begins through a thing right beside `from`.
    fn way(&self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        let way = self.pulled(from, &self.way_found(from, to));
        let mut back = self.way_found(to, from);
        if back.pop().is_none() {
            return way;
        }
        back.reverse();
        back.push(to);
        let back = self.pulled(from, &back);
        let shorter = length(from, &back) < length(from, &way);
        let best = match way.is_empty() || shorter && self.straight(from, back[0]) {
            true => back,
            false => way,
        };
        self.past_the_middle(from, to, length(from, &best))
            .unwrap_or(best)
    }

    /// A way from `from` to `to` that is much shorter than `long` (metres),
    /// the way found from both ends. The search sometimes goes round the far
    /// side of a thing, but it finds the near side when it is asked for a way
    /// past a point there.
    fn past_the_middle(&self, from: Vec3, to: Vec3, long: f32) -> Option<Vec<Vec3>> {
        /// How much longer (metres) than the straight line a way is before
        /// anybody asks for another, and how much shorter the other is.
        const MUCH: f32 = 3.0;
        const SHORTER: f32 = 1.5;
        /// How far (metres) to the left of the straight line the points are.
        const BESIDE: [f32; 5] = [0.0, 1.5, -1.5, 3.0, -3.0];
        let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
        let straight = flat(dx, dy);
        if long < straight + MUCH {
            return None;
        }
        let past = |aside: f32| {
            let aside = aside / straight.max(0.01);
            let point = [
                from[0] + dx / 2.0 - dy * aside,
                from[1] + dy / 2.0 + dx * aside,
                (from[2] + to[2]) / 2.0,
            ];
            let (first, then) = (self.way_found(from, point), self.way_found(point, to));
            let found = !first.is_empty() && !then.is_empty();
            found.then(|| self.pulled(from, &[first, then].concat()))
        };
        (BESIDE.into_iter().filter_map(past))
            .map(|way| (length(from, &way), way))
            .filter(|(length, _)| *length < long - SHORTER)
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, way)| way)
    }

    /// `way` without the corners that nobody needs to go to, for what comes
    /// after them is in sight before.
    fn pulled(&self, from: Vec3, way: &[Vec3]) -> Vec<Vec3> {
        let (mut at, mut left, mut pulled) = (from, way, Vec::new());
        while let Some(&next) = left.first() {
            let sees = (1..left.len()).rfind(|&far| self.straight(at, left[far]));
            at = sees.map_or(next, |far| left[far]);
            left = &left[sees.unwrap_or(0) + 1..];
            pulled.push(at);
        }
        pulled
    }

    /// The corners of the way that a walker finds from `from` to `to`, both
    /// on the floor. None when there is no way.
    fn way_found(&self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        let door = |index| self.lets_by(index);
        let profile = NavProfile::Walkmesh;
        let nav = (self.level.nav.as_ref()).filter(|nav| {
            [from, to]
                .iter()
                .all(|&point| nav.height(point, FLOOR, FLOOR).is_some())
        });
        nav.and_then(|nav| {
            nav.route_round_profile(from, to, false, &door, &|_| false, profile, self.costs)
        })
        .unwrap_or(Vec::new())
    }

    /// The points of the way of `actor` to `to`, each with how far (metres)
    /// it is from there to the end, and how long the whole way is.
    pub fn way_left(&self, actor: usize, to: Vec3) -> (Vec<(Vec3, f32)>, f32) {
        let mut points: Vec<(Vec3, f32)> = Vec::new();
        let (mut last, mut left) = (to, 0.0);
        for at in std::iter::once(to).chain(self.way_of(actor, to).into_iter().rev()) {
            left += flat(last[0] - at[0], last[1] - at[1]);
            points.push((at, left));
            last = at;
        }
        points.reverse();
        (points, left + self.body(actor).way(last).0)
    }

    /// Whether `body` looks up from what it does for something loud that
    /// happened at the time `loud`: each does a little sooner or later.
    fn looks_up(&self, body: &Body, loud: u64) -> bool {
        /// How soon (ms) after it, and for how long.
        const SOON: f32 = 120.0;
        const LATE: f32 = 700.0;
        const LOOKS: f32 = 3_200.0;
        let since = self.now.saturating_sub(loud) as f32;
        let starts = SOON + LATE * hashed(loud, body.id, 187);
        loud != 0 && (starts..starts + LOOKS).contains(&since)
    }

    /// Who has just struck, been struck or fired where `body` hears it.
    fn noise(&self, body: &Body) -> Option<&Body> {
        self.bodies.iter().find(|other| {
            other.id != body.id && self.looks_up(body, other.loud) && body.way(other.at).0 < HEARS
        })
    }

    /// Who has just let something fall near `body`.
    fn clumsy(&self, body: &Body) -> Option<&Body> {
        /// How near (metres) that is.
        const FELL: f32 = 7.0;
        (self.boxes.iter())
            .filter(|lies| lies.lies == Lies::Fallen && self.looks_up(body, lies.since))
            .filter(|lies| body.way(lies.at).0 < FELL)
            .filter_map(|lies| {
                let away = |other: &Body| other.way(lies.at).0;
                (self.bodies.iter()).min_by(|a, b| away(a).total_cmp(&away(b)))
            })
            .find(|other| other.id != body.id)
    }

    /// Whom `actor` looks at now, by id.
    pub fn heeds(&self, actor: usize) -> u32 {
        /// How far (metres) one looks up for a quarrel, for somebody on the
        /// ground, and for who walks by.
        const QUARREL: f32 = 6.5;
        const HURT: f32 = 8.0;
        const PASSES: f32 = 1.9;
        /// How long (ms) one looks before one thinks of something else.
        const LOOKS_MS: u64 = 2_600;
        /// How long (ms) after a bump those within so many metres look at who
        /// did it.
        const BUMPED_MS: u64 = 4_500;
        const BESIDE: f32 = 3.0;
        let body = self.body(actor);
        let person = &self.actors[actor].person;
        let away = person.doing == Doing::Flee || body.talks || body.fights;
        if away || !body.alive || body.floored || self.lies(actor) {
            return NOBODY;
        }
        if let Some(teller) = self.hears_of_it(body.id) {
            return teller;
        }
        let ahead = |other: &Body, wide: f32| {
            let (_, yaw) = body.way(other.at);
            body.off(yaw).abs() < wide
        };
        let dangerous = (self.bodies.iter())
            .filter(|other| other.party && other.dangerous())
            .map(|other| (other, body.way(other.at).0))
            .filter(|(other, away)| {
                *away < WATCHES && ahead(other, 115.0) && self.sees(body, other)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((other, _)) = dangerous {
            return other.id;
        }
        if let Some(other) = self.noise(body).filter(|other| ahead(other, 115.0)) {
            return other.id;
        }
        if person.doing == Doing::Scene {
            return person.of;
        }
        // What one looks up for, one does not look at all the time.
        let looks = hashed(self.now / LOOKS_MS, body.id, 141);
        let hurt = (0..self.actors.len())
            .filter(|&other| other != actor && self.is_fallen(other))
            .map(|other| self.body(other))
            .find(|other| body.way(other.at).0 < HURT && ahead(other, 100.0));
        if let Some(other) = hurt.filter(|_| looks < 0.75) {
            return other.id;
        }
        if let Some(other) = self.clumsy(body).filter(|other| ahead(other, 115.0)) {
            return other.id;
        }
        // Whoever runs into one of them has the eyes of those beside them.
        let rude = (self.actors.iter())
            .filter(|them| {
                let bumped = them.person.bumps > 0 && self.now < them.person.bumped + BUMPED_MS;
                bumped && body.way(self.bodies[them.body].at).0 < BESIDE
            })
            .find_map(|them| self.body_with(them.person.of));
        if let Some(other) = rude.filter(|other| other.party && ahead(other, 115.0)) {
            return other.id;
        }
        if let Some(player) = self.has_in_mind(actor, looks) {
            return player;
        }
        if person.doing == Doing::Stay
            && let Some((speaker, _)) = self.speaker(actor)
            && looks < 0.86
        {
            return speaker;
        }
        if person.doing == Doing::Stay
            && looks < 0.6
            && let Some(watched) = self.watched(actor)
        {
            return watched;
        }
        let quarrels = (self.area.scenes.iter().zip(&self.showings))
            .filter(|(scene, showing)| scene.loud && showing.beat > 1)
            .flat_map(|(_, showing)| showing.cast)
            .filter_map(|id| self.body_with(id))
            .find(|other| body.way(other.at).0 < QUARREL && ahead(other, 100.0));
        if let Some(other) = quarrels.filter(|_| looks < 0.7) {
            return other.id;
        }
        let passes = (self.bodies.iter())
            .filter(|other| other.id != body.id && ahead(other, 85.0))
            .filter(|other| flat(other.speed[0], other.speed[1]) > 0.5)
            .map(|other| (other, body.way(other.at).0))
            .filter(|(_, away)| *away < PASSES)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match passes {
            Some((other, _)) if looks < 0.6 => other.id,
            _ if person.doing == Doing::Stay && !self.works(actor) => self
                .glances(actor, self.now / (2 * LOOKS_MS))
                .unwrap_or(NOBODY),
            _ => NOBODY,
        }
    }

    /// Whom `actor`, who has nothing to look at, looks at in the span `nth`
    /// of time: now and then somebody else in the area.
    fn glances(&self, actor: usize, nth: u64) -> Option<u32> {
        /// How far (metres) off, how far round (degrees), and how often.
        const FAR: f32 = 12.0;
        const ROUND: f32 = 65.0;
        const OFTEN: f32 = 0.4;
        let body = self.body(actor);
        if hashed(nth, body.id, 143) > OFTEN {
            return None;
        }
        let ahead: Vec<&Body> = (self.others(actor))
            .map(|other| self.body(other))
            .filter(|other| {
                let (away, yaw) = body.way(other.at);
                away < FAR && body.off(yaw).abs() < ROUND
            })
            .collect();
        let which = hashed(nth, body.id, 144) * ahead.len() as f32;
        (ahead.get(which as usize))
            .filter(|other| self.sees_point(body, other.at))
            .map(|other| other.id)
    }

    /// Whom `actor` listens to in its group, or speaks to when it has the
    /// word itself, and how long (ms) that goes on.
    pub fn speaker(&self, actor: usize) -> Option<(u32, u64)> {
        let group = self.group(actor)?;
        let (speaker, left) = self.word(actor, group)?;
        let id = self.body(actor).id;
        if speaker != actor {
            return Some((self.body(speaker).id, left));
        }
        let others: Vec<u32> = (self.members(group))
            .filter(|&other| other != actor)
            .map(|other| self.body(other).id)
            .collect();
        let to = hashed(self.now / 4_300, id, 142) * others.len() as f32;
        Some((*others.get(to as usize)?, left))
    }

    /// Whom `actor` looks at while it waits where people meet and nobody else
    /// is there: the next one who does something at a place.
    fn watched(&self, actor: usize) -> Option<u32> {
        /// How near (metres) that is.
        const NEAR: f32 = 4.5;
        self.group(actor)?;
        let body = self.body(actor);
        (self.others(actor))
            .filter(|&other| self.doing(other) == Doing::Stay)
            .map(|other| (self.body(other), body.way(self.body(other).at).0))
            .filter(|(other, away)| *away < NEAR && self.sees_point(body, other.at))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(other, _)| other.id)
    }

    /// Whether it faces whom it talks with, near enough.
    pub fn faces_talk(&mut self, actor: usize) -> bool {
        /// How far round (degrees) from them one still talks with them.
        const ASIDE: f32 = 32.0;
        let speaker = self.speaker(actor).map(|(id, _)| id);
        let Some(other) = speaker.or_else(|| self.watched(actor)) else {
            return true;
        };
        let Some(other) = self.body_with(other) else {
            return true;
        };
        let (_, yaw) = self.body(actor).way(other.at);
        let off = self.body(actor).off(yaw);
        let turning = self.steps_round(actor);
        if off.abs() < if turning { 8.0 } else { ASIDE } {
            return true;
        }
        self.turn(actor, self.body(actor).yaw + turn(0.0, off));
        false
    }
}

/// Whether who goes straight from `from` to `to` steps on `lies`, a part of
/// one who lies there, that it does not stand at already.
fn over(lies: &Body, from: Vec3, to: Vec3) -> bool {
    /// How far (metres) from the middle of them the feet pass.
    const PASSES: f32 = 0.35;
    off_leg(from, to, lies.at) < PASSES.min(lies.way(from).0 - 0.01)
}
