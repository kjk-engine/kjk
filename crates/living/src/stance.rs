//! How people stand before somebody dangerous: tense and with their eyes on
//! them, for as long as they are near. One by one they step back without
//! turning round, and those who are afraid go away after that.

use sim_core::rng::hashed;
use sim_world::math::Vec3;

use crate::area::Temper;
use crate::book::{Entry, Family};
use crate::danger::round_from;
use crate::plugin::Day;
use crate::react::WATCHES;
use crate::state::{Doing, NONE};
use crate::view::{Body, Order, Who, floor};

/// The clip families of the stances, by `Person::stance`: open hands that ask
/// for calm, arms that fright has drawn in, and the stance of one who does not
/// give way.
pub const STANCES: [&str; 3] = ["guard", "frozen", "braced"];
const GUARD: u8 = 0;
const FROZEN: u8 = 1;
const BRACED: u8 = 2;
/// What the upper body does over the walk of one who steps back.
const BACK: &str = "guard_back";
/// Whoever holds up the hands needs no start to stand so.
pub const RAISED: &str = "hands_up";
/// How near (metres) somebody dangerous is for one to stand so, and how far
/// off they are before one is at ease again.
const NEAR: f32 = 9.5;
const FAR: f32 = 12.0;
/// Who comes this near (metres) makes one step back soon, or go aside when
/// there is no room for that.
const CLOSE: f32 = 2.8;
/// How long (seconds) after the danger is over one lets go: not all at once.
const EASES: [f32; 2] = [0.6, 2.8];
/// How long (seconds) one stands so before the first step back, and between
/// one step and the next.
const FIRST: [f32; 2] = [0.4, 2.4];
const NEXT: [f32; 2] = [2.0, 5.0];

impl Temper {
    /// The stances of one of this temper, who has seen the worst or not.
    fn stances(self, shocked: bool) -> &'static [u8] {
        match self {
            Temper::Timid => &[FROZEN, GUARD],
            Temper::Calm if shocked => &[FROZEN, GUARD],
            Temper::Calm => &[GUARD, FROZEN],
            Temper::Proud => &[BRACED, GUARD],
            Temper::Rough => &[BRACED],
        }
    }

    /// Whom this near (metres) one gives way to, and how many times one steps
    /// back before one goes, if one is of those who go.
    fn gives_way(self) -> (f32, u8) {
        match self {
            Temper::Timid => (8.5, 1),
            Temper::Calm => (7.0, 2),
            Temper::Proud => (4.5, 2),
            Temper::Rough => (3.2, 3),
        }
    }

    fn goes_away(self) -> bool {
        matches!(self, Temper::Timid | Temper::Calm)
    }
}

impl<'a> Day<'a> {
    /// Whether `actor` stands tense now, or steps back so.
    pub fn is_tense(&self, actor: usize) -> bool {
        matches!(self.doing(actor), Doing::Guard | Doing::Yield)
    }

    /// The nearest of those who are dangerous and whom `actor` sees within
    /// `far` metres, and how far off they are.
    fn danger_near(&self, actor: usize, far: f32) -> Option<(&Body, f32)> {
        let body = self.body(actor);
        (self.bodies.iter())
            .filter(|other| other.id != body.id && other.dangerous())
            .map(|other| (other, body.way(other.at).0))
            .filter(|(other, away)| *away < far && self.sees(body, other))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The stance `actor` takes: one that nobody near shows, if it can.
    fn stance(&self, actor: usize) -> u8 {
        /// How near (metres) that is.
        const BESIDE: f32 = 7.0;
        let stances = self.temper(actor).stances(self.sees_fallen(actor));
        let body = self.body(actor);
        let shown = |stance: &u8| {
            self.others(actor).any(|other| {
                self.is_tense(other)
                    && self.actors[other].person.stance == *stance
                    && body.way(self.body(other).at).0 < BESIDE
            })
        };
        let new = stances.iter().find(|stance| !shown(stance));
        let any = (self.roll(actor, 180) * stances.len() as f32) as usize;
        *new.unwrap_or(&stances[any.min(stances.len() - 1)])
    }

    /// The clips of the stance in which `actor` stands.
    fn stands_in(&self, actor: usize) -> Family<'a> {
        let stance = self.actors[actor].person.stance;
        self.book.family(STANCES[usize::from(stance)])
    }

    /// Whether `actor` holds up its hands.
    pub fn holds_up(&self, actor: usize) -> bool {
        let clip = self.actors[actor].person.clip;
        (self.book.family(RAISED).goes_on).is_some_and(|raised| raised.animation == clip)
    }

    /// The clip with which `actor`, who sits or leans, is on its feet: the
    /// one its activity has for a fright, which ends in the open hands, or
    /// the end of what it does. Whether it is the first.
    fn gets_on_its_feet(&self, actor: usize) -> Option<(&'a Entry, bool)> {
        if self.doing(actor) != Doing::Stay || !self.seated(actor) {
            return None;
        }
        let does = self.activity(actor)?;
        let slow = matches!(self.temper(actor), Temper::Proud | Temper::Rough);
        let jumps = (does.rises.as_ref().filter(|_| slow))
            .or(does.jumps.as_ref())
            .and_then(|name| self.book.get(name));
        let ends = || self.book.family(does.clips.first()?).end;
        jumps
            .map(|clip| (clip, true))
            .or_else(|| ends().map(|clip| (clip, false)))
    }

    /// `actor`, who sits or leans, gets up at once in a fright.
    pub fn jumps_up(&mut self, actor: usize) {
        let up = self.gets_on_its_feet(actor).map(|(clip, _)| clip);
        self.leaves_with(actor, up);
    }

    /// `actor` stands tense before the nearest dangerous one it sees, if there
    /// is anybody. Whether it does.
    pub fn on_guard(&mut self, actor: usize) -> bool {
        if self.is_tense(actor) {
            return true;
        }
        if self.body(actor).who == Who::Companion {
            return false;
        }
        let Some(of) = self.danger_near(actor, NEAR).map(|(of, _)| of.id) else {
            return false;
        };
        let (now, stance) = (self.now, self.stance(actor));
        let raised = self.holds_up(actor);
        let start = self.book.family(STANCES[usize::from(stance)]).start;
        let first = match self.gets_on_its_feet(actor) {
            Some((jumps, true)) => [Some(jumps), None],
            Some((ends, false)) => [Some(ends), start],
            None => [start.filter(|_| !raised), None],
        };
        let first = first.map(|clip| clip.map_or(NONE, |clip| clip.animation));
        self.drops(actor);
        self.driven_off(actor);
        self.lets_go(actor);
        self.halt(actor);
        let person = self.person(actor);
        person.begin(Doing::Guard, now, 0);
        person.queue[..2].copy_from_slice(&first);
        person.turn = now;
        person.tries = 0;
        person.stance = stance;
        person.of = of;
        person.backed = now;
        person.alarm = person.alarm.max(WATCHES);
        true
    }

    /// Whether `actor` is still in the first fright, in which one does nothing
    /// yet.
    pub fn takes_it_in(&self, actor: usize) -> bool {
        /// How long (ms) that is right beside it, how much longer for one who
        /// is so far off (metres) or farther, and how far apart people are in
        /// that.
        const LEAST: f32 = 200.0;
        const FARTHER: f32 = 700.0;
        const FAR: f32 = 10.0;
        const APART: f32 = 1_100.0;
        let person = &self.actors[actor].person;
        let away = (self.body_with(person.of)).map_or(FAR, |of| self.body(actor).way(of.at).0);
        // A start is cut short by those who run at once. Nobody runs before
        // they are on their feet.
        let starts = self.book.get("startled").map(|clip| clip.animation) == Some(person.clip);
        let once = self.plays_once(actor) && !starts;
        let long = hashed(person.since, self.body(actor).id, 184);
        let long = LEAST + FARTHER * (away / FAR).min(1.0) + APART * long;
        self.is_tense(actor)
            && (once && self.now < person.turn
                || self.now < person.since + long as u64
                || self.squeezed(actor).is_some_and(|(_, free)| free))
    }

    /// `actor`, who stands tense, sees somebody struck down: it starts a
    /// moment later, and the fright begins anew.
    pub fn flinches(&mut self, actor: usize) {
        const SOON: [f32; 2] = [0.03, 0.32];
        let (now, soon) = (self.now, self.some_ms(actor, 185, SOON));
        let shows = self.book.get("startled").map(|clip| clip.animation);
        let shocked = self.temper(actor).stances(true);
        let person = self.person(actor);
        if !shocked.contains(&person.stance) {
            person.stance = shocked[0];
        }
        person.begin(Doing::Guard, now, 0);
        person.queue[0] = shows.unwrap_or(NONE);
        person.turn = now + soon;
    }

    /// `actor` turns to whom it stands before, as soon as they are a good
    /// deal to its side.
    fn keeps_facing(&mut self, actor: usize) {
        /// How far round (degrees) that is.
        const ASIDE: f32 = 14.0;
        let person = &self.actors[actor].person;
        let body = self.body(actor);
        let of = self.body_with(person.of);
        let yaw = of.map_or(body.yaw, |of| body.way(of.at).1);
        let native = matches!(body.who, Who::Native(_));
        let (at, was) = (body.at, body.yaw);
        let turns = body.off(yaw).abs() > ASIDE || self.steps_round(actor);
        let next = match turns {
            true => self.turns_toward(actor, yaw, false),
            false => was,
        };
        if native {
            self.order(actor, Order::Hold { at, yaw: next });
        } else if next != was {
            self.order(actor, Order::Face(next));
        }
    }

    /// `actor` stands tense for as long as somebody dangerous is near.
    pub fn guarded(&mut self, actor: usize) {
        /// How soon (ms) one steps back from somebody who is that near.
        const SOON: u64 = 350;
        let now = self.now;
        if self.looks_now(actor)
            && let Some((of, away)) = self.danger_near(actor, FAR)
        {
            let of = of.id;
            let until = now + self.some_ms(actor, 181, EASES);
            let stands = self.stands_so(actor);
            let person = self.person(actor);
            (person.of, person.until) = (of, person.until.max(until));
            if away < CLOSE && stands {
                person.turn = person.turn.min(now + SOON);
            }
        }
        let squeezed = self.squeezed(actor);
        if squeezed.is_none() {
            self.keeps_facing(actor);
        }
        let person = self.actors[actor].person;
        let once = self.plays_once(actor);
        if now < person.turn && (once || person.queue[0] != NONE) {
            return;
        }
        if let Some((to, true)) = squeezed {
            return self.steps_back(actor, to);
        }
        if self.play_next(actor) || self.steps_round(actor) {
            return;
        }
        if !self.stands_so(actor) {
            self.play(actor, self.stands_in(actor).goes_on);
            if person.turn <= now {
                self.person(actor).turn = now + self.some_ms(actor, 182, FIRST);
            }
        } else if now >= person.until {
            self.relaxes_again(actor);
        } else if now >= person.turn {
            self.gives_way(actor);
        }
    }

    /// Whether it is in the loop of its stance.
    fn stands_so(&self, actor: usize) -> bool {
        let clip = self.actors[actor].person.clip;
        (self.stands_in(actor).goes_on).is_some_and(|stands| stands.animation == clip)
    }

    /// The danger is over, and it goes on with its day.
    fn relaxes_again(&mut self, actor: usize) {
        let (now, yaw) = (self.now, self.body(actor).yaw);
        let end = (self.stands_in(actor).end).map_or(NONE, |clip| clip.animation);
        let person = self.person(actor);
        person.begin(Doing::Act, now, u64::MAX);
        (person.turn, person.yaw, person.queue[0]) = (now, yaw, end);
    }

    /// It has stood there for a while: it steps back, goes away, or stays.
    fn gives_way(&mut self, actor: usize) {
        let again = self.now + self.some_ms(actor, 183, NEXT);
        self.person(actor).turn = again;
        let temper = self.temper(actor);
        let (berth, most) = temper.gives_way();
        let near = self.danger_near(actor, berth);
        // One of the game's own characters stays on its spot, unless a script
        // has it stroll about.
        let body = self.body(actor);
        let native = matches!(body.who, Who::Native(_));
        let Some((of, away)) = near.filter(|_| !native || body.strolls) else {
            return;
        };
        let steps = self.actors[actor].person.tries;
        if steps < most
            && let Some(to) = self.step_from(actor, of)
        {
            self.steps_back(actor, to);
            self.person(actor).tries = steps + 1;
        } else if !native
            && (temper.goes_away() || away < CLOSE)
            && let Some(to) = self.way_off(actor)
        {
            self.slips_to(actor, to);
        }
    }

    /// `actor`, who stands tense, steps back to `to`.
    fn steps_back(&mut self, actor: usize, to: Vec3) {
        let now = self.now;
        let person = self.person(actor);
        // It moves again, however frightened it is.
        if person.stance == FROZEN {
            person.stance = GUARD;
        }
        person.begin(Doing::Yield, now, 4_000);
        person.to = to;
        self.play(actor, self.book.family(BACK).goes_on);
    }

    /// A point one or a few steps straight away from `of`.
    fn step_from(&self, actor: usize, of: &Body) -> Option<Vec3> {
        const STEPS: [f32; 4] = [2.3, 1.7, 1.2, 0.8];
        const ROUND: [f32; 5] = [0.0, 22.0, -22.0, 45.0, -45.0];
        /// How much room (metres) there is to the next who stands there.
        const ROOM: f32 = 0.95;
        let from = self.body(actor).at_floor();
        let (_, away) = of.way(from);
        let least = usize::from(self.roll(actor, 186) < 0.5);
        round_from(from, away, &STEPS[least..], &ROUND)
            .map(|(point, _)| point)
            .find(|&point| {
                self.on_ways(point)
                    && self.straight(from, point)
                    && self.free_to_step(actor, from, point)
                    && self.has_room(actor, point, ROOM)
            })
            .map(|point| floor(&self.level, point))
    }

    /// `actor` steps back, and faces whom it steps back from.
    pub fn yields(&mut self, actor: usize) {
        /// Nearer than this (metres) it is there, or to somebody who has come
        /// into its way.
        const THERE: f32 = 0.05;
        const MEETS: f32 = 0.75;
        /// Degrees a second.
        const TURNS: f32 = 60.0;
        let (now, person) = (self.now, self.actors[actor].person);
        let body = self.body(actor);
        let (left, _) = body.way(person.to);
        let blocked = self.looks_now(actor) && !self.has_room(actor, person.to, MEETS);
        if left <= THERE || blocked || now >= person.until {
            let person = self.person(actor);
            let steps = person.tries;
            person.begin(Doing::Guard, now, 1_500);
            (person.turn, person.tries) = (now, steps);
            return;
        }
        let of = self.body_with(person.of);
        let off = of.map_or(0.0, |of| body.off(body.way(of.at).1));
        // Not between a table and its stool.
        let most = match self.squeezed(actor) {
            Some(_) => 0.0,
            None => TURNS * self.dt,
        };
        let yaw = body.yaw + off.clamp(-most, most);
        self.order(actor, Order::Back { to: person.to, yaw });
    }
}
