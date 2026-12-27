//! What is safe for somebody who is afraid: which points and which ways keep
//! clear of whom they fear, where they go, and when they come back.

use sim_world::math::{self, Vec3};

use crate::area::Temper;
use crate::plugin::Day;
use crate::state::{Doing, Load, NONE};
use crate::view::{Body, Who, flat, floor};

/// How much farther off (metres) than it keeps from somebody it feels at ease.
const EASY: f32 = 2.0;

impl Body {
    /// Whether everybody keeps well away from it. A weapon that somebody has
    /// had in the hand for a while, and does nothing with, is no danger.
    pub fn dangerous(&self) -> bool {
        self.alive && (self.armed && self.hot || self.fights)
    }
}

/// How near (metres) the straight way from `a` to `b` comes to `point`.
pub fn off_leg(a: Vec3, b: Vec3, point: Vec3) -> f32 {
    let [x, y, _] = nearest_on(a, b, point);
    flat(point[0] - x, point[1] - y)
}

/// The point of the straight way from `a` to `b` that is nearest to `point`.
fn nearest_on(a: Vec3, b: Vec3, point: Vec3) -> Vec3 {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let [px, py] = [point[0] - a[0], point[1] - a[1]];
    let along = ((px * dx + py * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0.0, 1.0);
    [a[0] + along * dx, a[1] + along * dy, a[2]]
}

/// The points round `from` that are so many `steps` (metres) off, toward `yaw`
/// and so far (degrees) to its sides, and with each how far that is.
pub fn round_from(
    [x, y, z]: Vec3,
    yaw: f32,
    steps: &[f32],
    round: &[f32],
) -> impl Iterator<Item = (Vec3, f32)> {
    steps.iter().flat_map(move |far| {
        round.iter().map(move |off| {
            let (sin, cos) = math::sin_cos_deg(yaw + off);
            ([x + cos * far, y + sin * far, z], *off)
        })
    })
}

/// How far (metres) one goes to be out of somebody's way, and how far one
/// runs who has nowhere to hide.
const STEPS_ASIDE: &[f32] = &[3.0, 4.5, 6.0, 8.0];
const RUNS_ASIDE: &[f32] = &[6.0, 8.0, 10.0];

impl Day<'_> {
    /// Whom `actor` has been afraid of, while it still is.
    pub fn feared(&self, actor: usize) -> Option<&Body> {
        const STILL: f32 = 80.0;
        let person = &self.actors[actor].person;
        (self.body_with(person.of)).filter(|_| person.fear(self.now) > STILL)
    }

    /// Those who are dangerous now and whom `actor` keeps away from.
    pub fn dangers(&self, actor: usize) -> impl Iterator<Item = &Body> {
        let shunned = self.shuns(actor).map(|(of, _)| of);
        (self.feared(actor).into_iter())
            .chain(shunned)
            .filter(|of| of.dangerous())
    }

    /// Whether `point` is too near to somebody `actor` is afraid of or keeps
    /// away from.
    pub fn worries(&self, actor: usize, point: Vec3) -> bool {
        /// How near (metres) that is while they are dangerous, and afterwards.
        const FAR: [f32; 2] = [12.0, 4.0];
        let feared = (self.feared(actor)).map(|of| (of, FAR[usize::from(!of.dangerous())]));
        let shunned = self.shuns(actor).map(|(of, berth)| (of, berth + EASY));
        (feared.into_iter().chain(shunned)).any(|(of, far)| of.way(point).0 < far)
    }

    /// Whether the whole way of `actor` to `to` keeps clear of `of`: it comes
    /// no nearer to them than `actor` is now, or never near enough to matter.
    pub fn keeps_clear(&self, actor: usize, to: Vec3, of: &Body) -> bool {
        /// So much nearer (metres) nobody notices.
        const NEARER: f32 = 0.3;
        self.passes_by(actor, to, of, NEARER)
    }

    /// As `keeps_clear`, but it may come `nearer` (metres) than it is now,
    /// though never within their reach, nor close by in front of them.
    fn passes_by(&self, actor: usize, to: Vec3, of: &Body, nearer: f32) -> bool {
        const MATTERS: f32 = 6.0;
        const REACH: f32 = 2.2;
        /// How far (metres) that is, and how far round (degrees) from the way
        /// they face.
        const BEFORE: f32 = 4.5;
        const FRONT: f32 = 70.0;
        let steps = self.on_steps(actor).map(|(begins, out)| [out, begins]);
        let way = self.way_of(actor, to);
        let away = self.body(actor).way(of.at).0;
        let least = (away.min(MATTERS) - nearer).max((away - 0.1).min(REACH));
        let before = (away - 0.1).min(BEFORE).max(least);
        let clear = |point: Vec3| {
            let (far, yaw) = of.way(point);
            far >= if of.off(yaw).abs() < FRONT {
                before
            } else {
                least
            }
        };
        let mut from = self.body(actor).at_floor();
        !way.is_empty()
            && (steps.into_iter().flatten().chain(way).chain([to])).all(|corner| {
                let passes = clear(nearest_on(from, corner, of.at));
                from = corner;
                passes
            })
    }

    /// Whether the way of `actor` to `to` keeps clear of everybody who is
    /// dangerous to it.
    pub fn safe_way(&self, actor: usize, to: Vec3) -> bool {
        self.dangers(actor)
            .all(|of| self.keeps_clear(actor, to, of))
    }

    /// `actor` leaves its place in a fright. It goes back there later, unless
    /// it was driven off a moment after it had done that. Whoever was at work
    /// goes on with that before it rests.
    pub fn driven_off(&mut self, actor: usize) {
        const AGAIN: u64 = 60_000;
        let now = self.now;
        let worked = self.works(actor);
        let person = self.person(actor);
        person.shifts = person.shifts.max(u8::from(worked));
        let again = person.backed != 0 && now < person.backed + AGAIN;
        if person.place != NONE && person.load == Load::None && !again {
            person.back = person.place;
        }
        person.leaves();
        person.next = NONE;
    }

    /// The place that a fright drove `actor` from, once it may go back.
    pub fn returns_to(&self, actor: usize) -> Option<usize> {
        let back = usize::from(self.actors[actor].person.back);
        let place = self.area.places.get(back)?;
        let may = self.free(actor, back)
            && !self.worries(actor, place.at)
            && self.safe_way(actor, place.begins());
        may.then_some(back)
    }

    /// Whether somebody `actor` keeps away from is too near for it to be at
    /// ease.
    fn is_too_near(&self, actor: usize) -> bool {
        (self.shuns(actor)).is_some_and(|(of, berth)| self.body(actor).way(of.at).0 < berth + EASY)
    }

    /// While somebody it keeps away from is near, `actor` gets out of their
    /// way, and watches them from there until it can go back to what it did.
    /// Whether it does so.
    pub fn stays_off(&mut self, actor: usize) -> bool {
        /// How long (ms) it waits for that before it finds something else.
        const WAITS: u64 = 40_000;
        /// The same for one who had to leave its work.
        const WAITS_TO_WORK: u64 = 100_000;
        if self.body(actor).who == Who::Companion {
            return false;
        }
        if self.on_guard(actor) {
            return true;
        }
        if self.is_too_near(actor) {
            self.slips_away(actor);
            return true;
        }
        let person = &self.actors[actor].person;
        let waits = person.back != NONE || person.load == Load::Dropped;
        let works = self.is_work(actor, person.back);
        let danger = self.dangers(actor).next().is_some();
        let long = if works { WAITS_TO_WORK } else { WAITS };
        waits
            && self.now < person.backed + long
            && (danger || works && self.returns_to(actor).is_none())
            && self.watches(actor)
    }

    /// Whether `actor`, who only got out of somebody's way, can go back.
    pub fn is_over(&self, actor: usize) -> bool {
        let person = &self.actors[actor].person;
        let waits = person.back != NONE || person.load == Load::Dropped;
        person.place == NONE
            && waits
            && !self.goes_to_box(actor)
            && self.dangers(actor).next().is_none()
            && !self.is_too_near(actor)
    }

    /// It walks to where nobody is whom it keeps away from.
    pub fn slips_away(&mut self, actor: usize) {
        match self.way_off(actor) {
            Some(to) => self.slips_to(actor, to),
            None => self.stand(actor, [1.0, 3.0]),
        }
    }

    /// Where one goes who only gets out of somebody's way.
    pub fn way_off(&self, actor: usize) -> Option<Vec3> {
        self.aside(actor).or_else(|| self.refuge(actor))
    }

    pub fn slips_to(&mut self, actor: usize, to: Vec3) {
        self.person(actor).leaves();
        if self.hurries_off(actor, to) {
            return;
        }
        let now = self.now;
        let person = self.person(actor);
        person.begin(Doing::Walk, now, 30_000);
        self.heads_for(actor, to);
        self.rest(actor);
    }

    /// `actor`, who watches somebody dangerous from some way off, thinks
    /// better of it: the timid go where they are not seen, and others a few
    /// steps farther. Whether it does.
    pub fn draws_back(&mut self, actor: usize) -> bool {
        /// How near (metres) one still does so, and how often.
        const NEAR: f32 = 11.0;
        const GOES: f32 = 0.35;
        let Some((of, _)) = self.shuns(actor) else {
            return false;
        };
        let body = self.body(actor);
        let to = match self.temper(actor) {
            Temper::Timid if self.sees(of, body) => self.refuge(actor),
            _ if body.way(of.at).0 < NEAR && self.roll(actor, 167) < GOES => self.aside(actor),
            _ => None,
        };
        to.inspect(|&to| self.slips_to(actor, to)).is_some()
    }

    /// Where somebody in a panic runs: to a refuge, or only farther from what
    /// it fears.
    pub fn way_from_it(&self, actor: usize) -> Option<Vec3> {
        (self.refuge(actor))
            .or_else(|| self.farther(actor, RUNS_ASIDE))
            .or_else(|| self.aside(actor))
    }

    /// A point a few steps farther from whom `actor` keeps away from, where
    /// it is in nobody's way.
    fn aside(&self, actor: usize) -> Option<Vec3> {
        self.farther(actor, STEPS_ASIDE)
    }

    /// The same, `steps` metres off.
    fn farther(&self, actor: usize, steps: &[f32]) -> Option<Vec3> {
        /// How far round (degrees) from the way straight away from them.
        const ROUND: [f32; 7] = [0.0, 25.0, -25.0, 50.0, -50.0, 80.0, -80.0];
        /// How much room (metres) there is to the next who stands there.
        const ROOM: f32 = 1.4;
        /// So far (metres) from them is far enough, for one or for another.
        const ENOUGH: [f32; 2] = [7.0, 12.0];
        let (of, berth) = self.shuns(actor)?;
        let enough = ENOUGH[0] + (ENOUGH[1] - ENOUGH[0]) * self.roll(actor, 169);
        let body = self.body(actor);
        let (_, away) = of.way(body.at);
        round_from(body.at_floor(), away, steps, &ROUND)
            .enumerate()
            .filter(|(_, (point, _))| of.way(*point).0 >= berth + EASY)
            .filter(|(_, (point, _))| {
                self.on_ways(*point)
                    && self.straight(body.at_floor(), *point)
                    && self.has_room(actor, *point, ROOM)
                    && self.leaves_a_way(*point)
            })
            .map(|(at, (point, round))| {
                let far = of.way(point).0.min(enough);
                let score = far - round.abs() / 60.0 + 2.5 * self.roll(actor, 170 + at as u64);
                (point, score)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(point, _)| floor(&self.level, point))
    }

    /// Whether nobody else stands within `room` metres of `point` or is on
    /// the way there.
    pub fn has_room(&self, actor: usize, point: Vec3, room: f32) -> bool {
        !self.occupied(actor, point, room) && !self.somebody_goes_to(actor, point, room)
    }

    /// Whether somebody else is on the way to a point less than `room`
    /// metres from `point`.
    fn somebody_goes_to(&self, actor: usize, [x, y, _]: Vec3, room: f32) -> bool {
        (self.actors.iter().enumerate()).any(|(other, them)| {
            let [tx, ty, _] = them.person.to;
            other != actor
                && matches!(them.person.doing, Doing::Walk | Doing::Flee | Doing::Yield)
                && flat(tx - x, ty - y) < room
        })
    }

    /// The refuge that is far from what it fears, by a way that keeps clear
    /// of it. One who is hemmed in goes past it at some distance.
    pub fn refuge(&self, actor: usize) -> Option<Vec3> {
        /// So much nearer (metres) to it one comes at most.
        const NEARER: [f32; 2] = [0.3, 2.0];
        (NEARER.into_iter()).find_map(|nearer| self.refuge_past(actor, nearer))
    }

    fn refuge_past(&self, actor: usize, nearer: f32) -> Option<Vec3> {
        /// Nearer than this (metres) it is there already.
        const THERE: f32 = 4.5;
        /// How far (metres) from the fearful thing is far enough.
        const ENOUGH: f32 = 24.0;
        /// Nobody runs much farther than this (metres) when there is a refuge
        /// nearer by.
        const LONG: f32 = 18.0;
        let of = self.actors[actor].person.of;
        let of = self.body_with(of);
        let clear = |to: Vec3| of.is_none_or(|of| self.passes_by(actor, to, of, nearer));
        let best = (self.refuges.iter().enumerate())
            .map(|(at, (point, _))| (at, *point))
            .filter(|(_, point)| clear(*point))
            .map(|(at, point)| (at, point, self.way_left(actor, point).1))
            .filter(|(_, _, long)| *long > THERE)
            .map(|(at, point, long)| {
                let from = of.map_or(ENOUGH, |of| of.way(point).0.min(ENOUGH));
                let hidden = of.is_some_and(|of| !self.sees_point(of, point));
                // Not all run the same way.
                let full = self.crowd(actor, point);
                let long = long * 0.6 + (long - LONG).max(0.0);
                let score = from - long + if hidden { 9.0 } else { 0.0 } - full * 9.0;
                (point, score + self.roll(actor, 64 + at as u64) * 6.0)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        Some(floor(&self.level, self.apart_from_others(actor, best)))
    }

    /// How many others are at `point` or on the way there.
    fn crowd(&self, actor: usize, point: Vec3) -> f32 {
        /// How near (metres) that is.
        const ROUND: f32 = 3.5;
        let there = |other: &usize| {
            let them = &self.actors[*other].person;
            let goes = matches!(them.doing, Doing::Walk | Doing::Flee);
            let at = if goes { them.to } else { self.body(*other).at };
            *other != actor && flat(at[0] - point[0], at[1] - point[1]) < ROUND
        };
        (0..self.actors.len()).filter(there).count() as f32
    }

    /// A spot near `point` where `actor` has some room to those who stand
    /// there or are on the way, or `point` itself.
    fn apart_from_others(&self, actor: usize, point: Vec3) -> Vec3 {
        /// How far (metres) from the next one it is.
        const ROOM: f32 = 1.4;
        let first = self.roll(actor, 80) * 360.0;
        (0..16_u8)
            .map(|nth| {
                let far = 0.6 + 0.12 * f32::from(nth);
                let (sin, cos) = math::sin_cos_deg(first + 137.5 * f32::from(nth));
                [point[0] + cos * far, point[1] + sin * far, point[2]]
            })
            .find(|&spot| {
                self.on_ways(spot) && self.straight(point, spot) && self.has_room(actor, spot, ROOM)
            })
            .unwrap_or(point)
    }
}
