//! The day of a person nobody disturbs: it picks a place, walks there, does
//! what one does there for a few minutes, and picks another.

use std::collections::BTreeMap;

use sim_core::rng::hashed;
use sim_world::math;

use crate::area::{Activity, Place};
use crate::book::{Entry, LEAVES};
use crate::companion::LOOKS;
use crate::danger::{off_leg, round_from};
use crate::detour::crosses;
use crate::heed::{BOXES, short_of, toward};
use crate::plugin::Day;
use crate::scene::WAITS;
use crate::state::{Doing, Load, NONE, NOTHING, Person, QUEUE};
use crate::view::{ARRIVES, FLOOR, Order, Who, flat, floor, stands_at};

/// How long (ms) one has the word in a conversation, about.
const WORD_MS: u64 = 11_000;
/// By how much of that a turn begins later, at most. So nobody can foresee
/// when the next one has it.
const WORD_LATE: f32 = 0.6;
/// How often one who has the word is heard, and not only seen, to talk.
const SPEAKS_UP: f32 = 0.7;
/// How long (s) a clip goes on before the next of its activity's.
const CHANGES_S: [f32; 2] = [9.0, 24.0];
/// From how far (metres) a body that something holds up steps into its
/// place.
const NEAR: f32 = 0.7;
/// How far (metres) the last step into a place is at most, when nothing
/// holds the body up.
const STEPS_IN: f32 = 0.25;
/// Nearer than this it has arrived.
const THERE: f32 = 0.004;
/// How far (metres) a way may end from a place that has none to it.
const REACHES: f32 = 1.6;
/// Whom it answers, it follows with the body as long as they are this near
/// (metres).
const SPEAKS_TO: f32 = 4.0;
/// Nearer than this (metres) to a place somebody who stands there is in it.
pub const TAKEN: f32 = 0.6;

pub fn step(to: math::Vec3, leaves: bool) -> Order {
    Order::Step {
        to,
        leaves,
        anew: true,
        runs: false,
    }
}

/// The points `far` (metres) from `point`, `ways` of them, all round it.
fn round([x, y, z]: math::Vec3, far: f32, ways: u8) -> impl Iterator<Item = math::Vec3> {
    (0..ways).map(move |way| {
        let (sin, cos) = math::sin_cos_deg(f32::from(way) * 360.0 / f32::from(ways));
        [x + cos * far, y + sin * far, z]
    })
}

impl Day<'_> {
    /// `actor` goes on with what it does.
    pub fn live(&mut self, actor: usize) {
        let body = self.body(actor).clone();
        if !body.alive || body.floored {
            if self.person(actor).doing != Doing::Down {
                let now = self.now;
                let person = self.person(actor);
                person.leaves();
                person.begin(Doing::Down, now, 0);
                self.drops(actor);
                self.lets_go(actor);
                self.halt(actor);
                self.rest(actor);
                if !body.alive {
                    // Whatever it meant to do, somebody else may.
                    let person = self.person(actor);
                    (person.next, person.back, person.brings) = (NONE, NONE, NONE);
                    person.load = Load::None;
                }
            }
            return;
        }
        if let Who::Native(_) = body.who {
            return self.live_native(actor);
        }
        if body.who == Who::Companion && !self.at_ease(actor) {
            return;
        }
        let now = self.now;
        let due = now >= self.person(actor).until;
        match self.person(actor).doing {
            Doing::New => self.appear(actor),
            Doing::Down => self.stand(actor, [0.4, 1.0]),
            Doing::Stand => {
                if due && !self.others_wait() {
                    self.choose(actor);
                }
            }
            Doing::Walk => self.walk(actor),
            Doing::Settle => self.settle(actor),
            Doing::Stay => self.stay(actor),
            Doing::Lift => self.lifting(actor),
            Doing::Leave => {
                self.putting(actor);
                self.handles(actor);
                if due {
                    self.person(actor).leaves();
                    self.stand(actor, [0.0, 0.1]);
                }
            }
            Doing::Act => self.act(actor),
            Doing::Flee => self.flee(actor),
            Doing::Scene => self.awaits_cue(actor),
            Doing::Report => self.reports(actor),
            Doing::Duty => self.on_duty(actor),
            Doing::Help => self.helps(actor),
            Doing::Guard => self.guarded(actor),
            Doing::Yield => self.yields(actor),
        }
    }

    /// It stands for a moment (seconds), doing nothing. One of the residents
    /// looks round when that is longer than a moment.
    pub fn stand(&mut self, actor: usize, for_s: [f32; 2]) {
        /// How long (ms) that is.
        const LONG: u64 = 1_400;
        let (now, ms) = (self.now, self.some_ms(actor, 11, for_s));
        self.person(actor).begin(Doing::Stand, now, ms);
        let idles = ms >= LONG
            && matches!(self.body(actor).who, Who::Resident(_))
            && self.carries_as(actor).is_none();
        match (self.book.family("look_around").goes_on).filter(|_| idles) {
            Some(looks) if looks.animation == self.actors[actor].person.clip => {}
            Some(looks) => {
                self.play(actor, Some(looks));
            }
            None => self.rest(actor),
        }
    }

    /// The activity `actor` does at its place.
    pub fn activity(&self, actor: usize) -> Option<&Activity> {
        let person = &self.actors[actor].person;
        let does = match self.body(actor).who {
            Who::Native(at) => &self.area.natives[at].does,
            Who::Companion if person.place == NONE => &self.area.companions,
            _ => &self.area.places.get(usize::from(person.place))?.does,
        };
        (self.area.activities).get(does.get(usize::from(person.does))?)
    }

    /// The first time the area is seen: everybody is at a place already, in
    /// the middle of what they do there.
    fn appear(&mut self, actor: usize) {
        let Who::Resident(at) = self.body(actor).who else {
            return self.stand(actor, [4.0, 12.0]);
        };
        let home = self.area.residents[at].home.as_deref();
        let home = (home.and_then(|home| self.area.place(home)))
            .filter(|&at| self.free(actor, at))
            .or_else(|| self.pick(actor, true));
        let Some(place) = home else {
            return self.stand(actor, [1.0, 4.0]);
        };
        self.take(actor, place);
        // It has worked for a while already, or rested.
        if let Some(role) = self.role(actor).filter(|_| self.works(actor)) {
            let left = self.roll(actor, 25) * f32::from(role.shifts[1]);
            self.person(actor).shifts = (left as u8).max(1);
        }
        let spot = &self.area.places[place];
        let at = floor(&self.level, spot.at);
        // It may come from a save with a walk of its own.
        self.order(actor, Order::Halt);
        self.order(actor, Order::Put(at));
        let (at, yaw) = (stands_at(at), spot.yaw);
        self.order(actor, Order::Hold { at, yaw });
        if (self.activity(actor)).is_some_and(|does| does.haul.is_some() || does.takes.is_some()) {
            return self.begin_stay(actor);
        }
        // Somewhere in the middle: it has been here for a while.
        let stays = self.activity(actor).map_or([20.0, 90.0], |does| does.stay);
        let left = self.some_ms(actor, 3, [8.0, stays[1]]);
        let now = self.now;
        self.person(actor).begin(Doing::Stay, now, left);
        let name = self.activity(actor).and_then(|does| does.clips.first());
        let clip = name.and_then(|name| self.book.family(name).goes_on);
        let turn = self.some_ms(actor, 4, CHANGES_S);
        self.person(actor).turn = now + turn;
        self.takes_tool(actor);
        if let Some(clip) = clip {
            let into = (self.roll(actor, 5) * clip.ms as f32) as u64;
            self.play_from(actor, clip, into);
        }
    }

    /// Whether `place` is for people of `actor`'s kind, and for its body.
    pub fn suits(&self, actor: usize, place: &Place) -> bool {
        (place.who.is_empty() || place.who.iter().any(|who| who == self.kind(actor)))
            && self.chances(actor, place, None).next().is_some()
    }

    /// Whether `actor` still feels that it was struck down.
    pub fn is_hurt(&self, actor: usize) -> bool {
        self.now < self.actors[actor].person.hurt
    }

    /// What `actor` may do at `place`, by its number there, and how often it
    /// chooses that: of its work, of what it does between, or of both. One
    /// who is hurt does nothing but rest.
    fn chances<'b>(
        &'b self,
        actor: usize,
        place: &'b Place,
        work: Option<bool>,
    ) -> impl Iterator<Item = (usize, f32)> + 'b {
        let (role, avoids) = (self.role(actor), self.avoids(actor));
        let hurt = self.is_hurt(actor);
        let eases = |name: &String| (self.area.activities.get(name)).is_some_and(|does| does.eases);
        (place.does.iter().enumerate())
            .filter(|(_, name)| !avoids.contains(name))
            .filter(move |(_, name)| {
                (self.area.activities.get(*name))
                    .is_some_and(|does| self.is_ready_for(actor, place, does))
            })
            .filter_map(move |(at, name)| {
                if hurt {
                    return (work != Some(true) && eases(name)).then_some((at, 1.0));
                }
                let Some(role) = role else {
                    return Some((at, 1.0));
                };
                let of = |table: &BTreeMap<String, f32>| table.get(name).copied();
                let chance = match work {
                    Some(true) => of(&role.works),
                    Some(false) => of(&role.rests),
                    None => of(&role.works).or_else(|| of(&role.rests)),
                };
                Some((at, chance.filter(|chance| *chance > 0.0)?))
            })
    }

    /// Whether what `actor` does at its place is its work.
    pub fn works(&self, actor: usize) -> bool {
        let person = &self.actors[actor].person;
        let place = self.area.places.get(usize::from(person.place));
        let does = place.and_then(|place| place.does.get(usize::from(person.does)));
        does.zip(self.role(actor))
            .is_some_and(|(does, role)| role.works.contains_key(does))
    }

    /// Whether the place with the number `at` is one where `actor`'s kind
    /// works.
    pub fn is_work(&self, actor: usize, at: u16) -> bool {
        (self.area.places.get(usize::from(at)))
            .zip(self.role(actor))
            .is_some_and(|(place, role)| {
                (place.does.iter()).any(|does| role.works.contains_key(does))
            })
    }

    /// Whether nobody else has taken place `at` or just stands there, and
    /// `actor` may use it.
    pub fn free(&self, actor: usize, at: usize) -> bool {
        let place = &self.area.places[at];
        self.has_work(at)
            && self.has_server(at)
            && self.roams_to(actor, place)
            && self.suits(actor, place)
            && self.is_empty(actor, at)
    }

    /// Whether nobody is at the place `at`, or on the way there, and `actor`
    /// gets to it.
    pub fn is_empty(&self, actor: usize, at: usize) -> bool {
        let place = &self.area.places[at];
        !place.scene_only
            && self.within_reach(actor, place.at)
            && !self.occupied(actor, place.at, TAKEN)
            && !self.somebody_lies_near(place.at)
            && self.actors.iter().enumerate().all(|(other, them)| {
                other == actor || !them.person.keeps_free().map(usize::from).contains(&at)
            })
    }

    /// Whether `place` is as near to `actor`'s home as its kind goes. One who
    /// is hurt goes wherever there is a seat.
    fn roams_to(&self, actor: usize, place: &Place) -> bool {
        let roams = (self.role(actor).and_then(|role| role.roams)).filter(|_| !self.is_hurt(actor));
        let home = match self.body(actor).who {
            Who::Resident(at) => self.area.residents[at].home.as_deref(),
            _ => None,
        };
        let home = home.and_then(|home| self.area.place(home));
        roams.zip(home).is_none_or(|(roams, home)| {
            let home = self.area.places[home].at;
            flat(home[0] - place.at[0], home[1] - place.at[1]) <= roams
        })
    }

    /// Whether `actor` would work now, or rest: it works as many shifts as it
    /// has left, and then it rests. When there is nothing to do, or nowhere
    /// to rest, it does the second of the two.
    fn wants(&self, actor: usize) -> [Option<bool>; 2] {
        match self.role(actor) {
            Some(_) => {
                let works = self.actors[actor].person.shifts > 0;
                [Some(works), Some(!works)]
            }
            None => [None; 2],
        }
    }

    /// A place `actor` would go to now. One who `must` go somewhere goes back
    /// to a place it just came from, or did not get to, rather than stand
    /// about.
    fn pick(&self, actor: usize, must: bool) -> Option<usize> {
        ([false, true].into_iter().take(1 + usize::from(must)))
            .flat_map(|again| self.wants(actor).map(|work| (work, again)))
            .find_map(|(work, again)| self.pick_for(actor, work, again))
    }

    /// A place to work at, or to rest: one `actor` likes, not too far, in
    /// company rather than alone, and not one it just came from, unless
    /// `again`. The way there is free, and safe, and nobody stands where the
    /// last steps to it begin.
    fn pick_for(&self, actor: usize, work: Option<bool>, again: bool) -> Option<usize> {
        const FAR: f32 = 14.0;
        /// One who did not get where it wanted goes on rather than back:
        /// farther round (degrees) than this is back, and so much less
        /// likely.
        const BACK: f32 = 100.0;
        const TURNS_BACK: f32 = 0.15;
        /// At how many places' ways it looks.
        const WAYS: u64 = 4;
        let person = &self.actors[actor].person;
        let body = self.body(actor);
        // One comes back to one's work after a break.
        let lately: Vec<u16> = ([person.place].into_iter().chain(person.last))
            .filter(|&place| place != NONE)
            .take(if work == Some(true) { 1 } else { 2 })
            .collect();
        let mut weights: Vec<(usize, f32)> = (self.area.places.iter().enumerate())
            .filter(|&(at, _)| person.missed != at as u16 && self.free(actor, at))
            .filter(|&(at, place)| {
                again
                    || !lately.contains(&(at as u16))
                        && (work == Some(true) || !self.is_beside(lately.first(), place))
            })
            .filter(|(_, place)| !self.worries(actor, place.at))
            .map(|(at, place)| {
                let (away, yaw) = body.way(place.at);
                let company = self.company(place.group.as_deref(), actor);
                let chances = self.chances(actor, place, work).map(|(_, chance)| chance);
                let liked = place.liked * chances.sum::<f32>() * (1.0 + 2.2 * company as f32);
                let alone = company == 0 && self.meets(place);
                let liked = liked
                    * match body.who {
                        _ if alone && self.comes_along(actor, at).is_none() => 0.0,
                        Who::Companion => self.relaxes(place),
                        _ => 1.0,
                    };
                let back = person.missed != NONE && body.off(yaw).abs() > BACK;
                let liked = if back { liked * TURNS_BACK } else { liked };
                (at, liked / (1.0 + (away / FAR) * (away / FAR)))
            })
            .collect();
        (0..WAYS).find_map(|nth| {
            let at = self.weighed(actor, 21 + (nth << 8), &weights)?;
            weights.retain(|&(other, _)| other != at);
            let begins = self.area.places[at].begins();
            (!self.occupied(actor, begins, TAKEN) && self.way_open(actor, begins)).then_some(at)
        })
    }

    /// How much more or less likely a companion of the player chooses
    /// `place`: it would rather sit than stand.
    fn relaxes(&self, place: &Place) -> f32 {
        const SITS: f32 = 4.0;
        if self.does_at(place).any(|does| does.eases) {
            SITS
        } else {
            1.0
        }
    }

    fn does_at<'b>(&'b self, place: &'b Place) -> impl Iterator<Item = &'b Activity> {
        (place.does.iter()).filter_map(|name| self.area.activities.get(name))
    }

    /// Whether people only stand at `place` to be with others.
    fn meets(&self, place: &Place) -> bool {
        place.group.is_some() && self.does_at(place).all(|does| does.faces)
    }

    /// Whether `actor` stands where people meet, and the others are gone.
    fn is_left_alone(&self, actor: usize) -> bool {
        /// How long (s) it waits for somebody to come.
        const WAITS: [f32; 2] = [6.0, 15.0];
        let person = &self.actors[actor].person;
        let Some(place) = self.area.places.get(usize::from(person.place)) else {
            return false;
        };
        let comes = |them: &crate::state::Person| {
            (self.area.places.get(usize::from(them.place)))
                .is_some_and(|theirs| theirs.group == place.group)
        };
        self.meets(place)
            && self.now >= person.since + self.some_ms(actor, 55, WAITS)
            && !(self.others(actor)).any(|other| comes(&self.actors[other].person))
    }

    /// Whether `place` belongs to the same table or the same company as `was`:
    /// nobody gets up from one stool to sit down on the next.
    fn is_beside(&self, was: Option<&u16>, place: &Place) -> bool {
        let was = was.and_then(|&was| self.area.places.get(usize::from(was)));
        was.is_some_and(|was| was.group.is_some() && was.group == place.group)
    }

    /// Whether `actor` gets to `to` now: nobody stands in the way, and nobody
    /// whom it has to keep away from is near it.
    pub fn way_open(&self, actor: usize, to: math::Vec3) -> bool {
        // Those who sit between things step out of there first.
        let sits = !self.on_ways(self.body(actor).at_floor());
        let gets_out = || match self.on_steps(actor) {
            Some((begins, _)) => !self.occupied(actor, begins, BOXES),
            None => true,
        };
        self.safe_way(actor, to)
            && self.stays_near(actor, to)
            && match sits {
                true => gets_out(),
                false => self.detour(actor, to).is_some(),
            }
    }

    /// One of `weights`, the heavier the likelier.
    fn weighed(&self, actor: usize, salt: u64, weights: &[(usize, f32)]) -> Option<usize> {
        let mut left =
            self.roll(actor, salt) * weights.iter().map(|(_, weight)| weight).sum::<f32>();
        (weights.iter())
            .filter(|(_, weight)| *weight > 0.0)
            .find(|(_, weight)| {
                left -= weight;
                left <= 0.0
            })
            .or(weights.iter().rfind(|(_, weight)| *weight > 0.0))
            .map(|&(at, _)| at)
    }

    /// How many others are at places of `group`.
    fn company(&self, group: Option<&str>, but: usize) -> usize {
        group.map_or(0, |group| {
            self.members(group).filter(|&who| who != but).count()
        })
    }

    /// Those who are at places of `group`, in their order.
    pub fn members<'b>(&'b self, group: &'b str) -> impl Iterator<Item = usize> + 'b {
        (self.actors.iter().enumerate())
            .filter(move |(actor, them)| match self.body(*actor).who {
                Who::Native(at) => {
                    them.person.doing == Doing::Stay
                        && self.area.natives[at].group.as_deref() == Some(group)
                }
                Who::Companion => false,
                _ => {
                    them.person.doing == Doing::Stay
                        && (self.area.places.get(usize::from(them.person.place)))
                            .is_some_and(|place| place.group.as_deref() == Some(group))
                }
            })
            .map(|(actor, _)| actor)
    }

    /// `actor` takes place `at` and one of the things to do there.
    pub fn take(&mut self, actor: usize, at: usize) {
        let chances: Vec<(usize, f32)> = (self.wants(actor).into_iter())
            .map(|work| (self.chances(actor, &self.area.places[at], work)).collect())
            .find(|chances: &Vec<_>| !chances.is_empty())
            .unwrap_or(Vec::new());
        let does = self.weighed(actor, 22, &chances).unwrap_or(0);
        // Who rests because it cannot go back to its work yet still means to.
        let back = self.actors[actor].person.back;
        let back = match back != at as u16 && self.is_work(actor, back) {
            true => back,
            false => NONE,
        };
        let person = self.person(actor);
        person.place = at as u16;
        person.does = does as u8;
        (person.next, person.back) = (NONE, back);
        self.person(actor).brings = self.brings_to(actor);
        let Some(role) = self.role(actor).filter(|role| !role.works.is_empty()) else {
            return;
        };
        let [least, most] = role.shifts;
        let shifts = match self.works(actor) {
            true => self.actors[actor].person.shifts.saturating_sub(1),
            false => least + (self.roll(actor, 26) * f32::from(most - least + 1)) as u8,
        };
        self.person(actor).shifts = shifts.min(most);
    }

    fn choose(&mut self, actor: usize) {
        /// How often a companion stays where it stands.
        const STAYS: f32 = 0.35;
        /// Somebody who left so long ago (ms) is out of the way.
        const LEFT: u64 = 1_800;
        if self.stays_off(actor) || self.stays_to_look(actor) {
            return;
        }
        if self.actors[actor].person.load == Load::Dropped {
            if self.fetches(actor) {
                return;
            }
            if self.actors[actor].person.load == Load::Dropped {
                // Not while somebody dangerous is beside the box.
                return self.stand(actor, [1.0, 3.0]);
            }
        }
        if self.goes_to_give_back(actor) {
            return;
        }
        let companion = self.body(actor).who == Who::Companion;
        let knows = self.actors[actor].person.next != NONE;
        if companion && !knows && self.roll(actor, 23) < STAYS {
            return self.on_the_spot(actor);
        }
        if self.somebody_sets_off(actor, LEFT) {
            return self.stand(actor, [0.2, 0.6]);
        }
        let back = self.returns_to(actor);
        let next = usize::from(std::mem::replace(&mut self.person(actor).next, NONE));
        let next = (next < self.area.places.len())
            .then_some(next)
            .filter(|&at| self.free(actor, at) && !self.worries(actor, self.area.places[at].at));
        let must = matches!(self.body(actor).who, Who::Resident(_));
        let Some(place) = back.or(next).or_else(|| self.pick(actor, must)) else {
            if companion {
                return self.on_the_spot(actor);
            }
            // As long as nowhere is safe enough, it keeps an eye on them.
            if self.watches(actor) {
                return;
            }
            return self.stand(actor, [2.0, 6.0]);
        };
        self.take(actor, place);
        self.set_out(actor);
        if back.is_none() && !self.works(actor) {
            self.takes_along(actor, place);
        }
    }

    /// Now and then somebody comes along with `actor` to where it goes, and
    /// always when there is nobody yet with whom it would talk there.
    fn takes_along(&mut self, actor: usize, to: usize) {
        const COMES: f32 = 0.45;
        let place = &self.area.places[to];
        let alone = self.meets(place) && self.company(place.group.as_deref(), actor) == 0;
        let comes = (self.comes_along(actor, to)).filter(|_| alone || self.roll(actor, 24) < COMES);
        if let Some((other, beside)) = comes {
            self.person(other).next = beside as u16;
            self.get_up(other);
        }
    }

    /// Somebody who stands near `actor`, has nothing to do and would come
    /// along to the place `to`, and the free place beside that one.
    fn comes_along(&self, actor: usize, to: usize) -> Option<(usize, usize)> {
        /// How near (metres) they stand, and for how long (ms) they do so
        /// already at least.
        const NEAR: f32 = 4.0;
        const STOOD: u64 = 25_000;
        let group = self.area.places[to].group.as_ref()?;
        let body = self.body(actor);
        let other = self.others(actor).find(|&other| {
            let person = &self.actors[other].person;
            matches!(self.body(other).who, Who::Resident(_))
                && person.doing == Doing::Stay
                && self.now >= person.since + STOOD
                && person.free()
                && !self.seated(other)
                && !self.works(other)
                && body.way(self.body(other).at).0 < NEAR
        })?;
        let person = &self.actors[other].person;
        let mut places = self.area.places.iter().enumerate();
        let (beside, _) = places.find(|&(at, place)| {
            at != to
                && place.group.as_ref() == Some(group)
                && ![person.place, person.last[0]].contains(&(at as u16))
                && self.free(other, at)
                && (self.chances(other, place, Some(false)).next()).is_some()
        })?;
        Some((other, beside))
    }

    /// It walks to its place.
    pub fn set_out(&mut self, actor: usize) {
        const SLOWEST: f32 = 0.7;
        let place = &self.area.places[usize::from(self.actors[actor].person.place)];
        let (to, yaw) = (place.begins(), place.yaw);
        let (_, long) = self.way_left(actor, to);
        let ms = 12_000 + (long / SLOWEST * 1000.0) as u64;
        let now = self.now;
        let person = self.person(actor);
        person.yaw = yaw;
        person.begin(Doing::Walk, now, ms);
        self.rest(actor);
        self.heads_for(actor, to);
    }

    fn walk(&mut self, actor: usize) {
        /// From how far (metres) one sees that somebody stands in the place.
        const SEES_TAKEN: f32 = 2.5;
        let body = self.body(actor).clone();
        let person = self.actors[actor].person;
        let (left, _) = body.way(person.to);
        let blocked = body.stuck || !body.goes;
        let near = self
            .way_onto(person.to)
            .map_or(ARRIVES, |(gap, _)| gap + ARRIVES);
        let place = self.area.places.get(usize::from(person.place));
        // Not one who goes to fetch what it dropped.
        let place = place.filter(|_| person.load != Load::Dropped);
        let sees = left < SEES_TAKEN;
        let taken = sees
            && self.looks_now(actor)
            && place.is_some_and(|place| {
                [place.at, person.to]
                    .iter()
                    .any(|&point| self.occupied(actor, point, TAKEN))
            });
        let waits = sees
            && self.now < person.until
            && (self.steps_begin(actor)).is_some_and(|begins| self.steps_used(actor, begins));
        if taken {
            self.thinks_again(actor);
        } else if waits {
            self.halt(actor);
        } else if self.is_over(actor) {
            // It went out of somebody's way who is gone now.
            self.halt(actor);
            self.stand(actor, [0.4, 3.0]);
        } else if left <= near + STEPS_IN || (left <= NEAR && blocked) {
            let to = place.map_or(person.to, |place| place.next(person.to));
            self.halt(actor);
            self.steps_to(actor, to);
        } else if body.stuck || self.now >= person.until || self.leads_too_near(actor) {
            // Something stands in the way.
            self.thinks_again(actor);
        } else {
            self.goes_on_to(actor, false);
        }
    }

    /// Somebody shuts the way to its place: it goes to another one of the
    /// same company that it gets to now, such as the next side of a fire.
    pub fn goes_beside(&mut self, actor: usize) -> bool {
        /// How near (metres) it is when it sees that.
        const SEES: f32 = 5.0;
        let person = self.actors[actor].person;
        let sees = self.body(actor).way(person.to).0 < SEES && person.load == Load::None;
        let was = (self.area.places.get(usize::from(person.place)))
            .filter(|was| sees && was.group.is_some() && !self.way_open(actor, was.begins()));
        let (Some(was), work) = (was, Some(self.works(actor))) else {
            return false;
        };
        let next = (self.area.places.iter().enumerate())
            .filter(|(at, place)| {
                place.group == was.group && ![person.place, person.missed].contains(&(*at as u16))
            })
            .filter(|&(at, place)| self.free(actor, at) && self.way_open(actor, place.begins()))
            .find_map(|(at, place)| Some((at, self.chances(actor, place, work).next()?.0)));
        let Some((at, does)) = next else {
            return false;
        };
        let person = self.person(actor);
        (person.missed, person.waits) = (person.place, 0);
        (person.place, person.does) = (at as u16, does as u8);
        self.person(actor).brings = self.brings_to(actor);
        self.set_out(actor);
        true
    }

    /// It does not get to its place: another one, a little later.
    pub fn thinks_again(&mut self, actor: usize) {
        self.halt(actor);
        let person = self.person(actor);
        person.tries = person.tries.saturating_add(1);
        person.waits = 0;
        if person.load == Load::Carries {
            return self.put_down(actor);
        }
        person.leaves();
        self.stand(actor, [0.6, 2.5]);
    }

    /// It walks straight to `to`, a step of its last ones.
    fn steps_to(&mut self, actor: usize, to: math::Vec3) {
        const STEP_MS: u64 = 4_000;
        let now = self.now;
        let person = self.person(actor);
        person.begin(Doing::Settle, now, STEP_MS);
        person.to = to;
    }

    /// Whether somebody it keeps away from has come to where it goes, or
    /// stands with a weapon beside the way there.
    fn leads_too_near(&self, actor: usize) -> bool {
        let to = self.actors[actor].person.to;
        self.looks_now(actor)
            && ((self.shuns(actor)).is_some_and(|(of, berth)| of.way(to).0 < berth)
                || !self.safe_way(actor, to))
    }

    /// The last steps into the place, and the turn to the way it faces.
    fn settle(&mut self, actor: usize) {
        /// So near (metres) to a point it only passes it goes on.
        const PASSES: f32 = 0.06;
        let person = self.actors[actor].person;
        let body = self.body(actor).clone();
        let (left, _) = body.way(person.to);
        let place = self.area.places.get(usize::from(person.place));
        let next = place.map_or(person.to, |place| place.next(person.to));
        if next[..2] != person.to[..2] && person.load != Load::Dropped {
            if left <= PASSES {
                self.steps_to(actor, next);
            }
            return self.order(actor, step(person.to, false));
        }
        let there = left <= THERE;
        self.order(actor, step(person.to, false));
        let faces = left <= ARRIVES && self.turn(actor, person.yaw);
        if there && faces || self.now >= person.until {
            self.halt(actor);
            if person.load != Load::Dropped {
                self.person(actor).tries = 0;
            }
            if body.off(person.yaw).abs() > 1.0 {
                self.order(actor, Order::Face(person.yaw));
            }
            match self.actors[actor].person.load {
                Load::Carries => self.put_down(actor),
                Load::Dropped if self.box_ahead(actor) => self.lifts_again(actor),
                _ => self.begin_stay(actor),
            }
        }
    }

    /// How far (metres) from `point` the ground begins that ways are found
    /// on, and a point of it, when `point` is too near to something solid for
    /// that. The corners left between a table and its stools have no way
    /// out, so it is the ground that a refuge is on, the nearest one.
    pub fn way_onto(&self, point: math::Vec3) -> Option<(f32, math::Vec3)> {
        /// How far (metres) onto it, for its edge is not on it.
        const ONTO: f32 = 0.02;
        let nav = self.level.nav.as_ref()?;
        let ground = self.off_ways(point)?;
        let [x, y, z] = nav.nearest_point(point, (FLOOR, FLOOR), REACHES, Some(ground))?;
        let (dx, dy) = (x - point[0], y - point[1]);
        let gap = flat(dx, dy).max(0.001);
        let on = ONTO / gap;
        Some((gap, [x + dx * on, y + dy * on, z]))
    }

    /// The ground that ways are found on, when `point` is not on it.
    fn off_ways(&self, point: math::Vec3) -> Option<u32> {
        let nav = self.level.nav.as_ref()?;
        let own = nav.island_at(point, FLOOR, FLOOR);
        if self.refuges.iter().any(|(_, ground)| own == Some(*ground)) {
            return None;
        }
        let far = |[x, y, z]: math::Vec3| {
            let up = (z - point[2]).abs();
            flat(x - point[0], y - point[1]) + if up > FLOOR { 1_000.0 } else { 0.0 }
        };
        let nearest = (self.refuges.iter()).min_by(|a, b| far(a.0).total_cmp(&far(b.0)));
        nearest.map(|(_, ground)| *ground)
    }

    /// Whether somebody finds a way to `point`.
    pub fn on_ways(&self, point: math::Vec3) -> bool {
        self.off_ways(point).is_none()
    }

    /// A walker who starts between a table and its stool steps out to where
    /// there is a way. One who finds none steps to the nearest point that
    /// the people use, and one whom a corner holds up steps past it.
    pub fn gets_out(&mut self, actor: usize) {
        if let Some(mut order) = self.way_out(actor) {
            if let Order::Step { runs, .. } = &mut order {
                *runs = self.runs(actor);
            }
            self.order(actor, order);
        }
    }

    /// Whether others still get by when two stand together at `point`: what
    /// is not open ground round them is on one side of them only.
    pub fn leaves_a_way(&self, point: math::Vec3) -> bool {
        /// How far (metres) from the two somebody passes them.
        const PASSES: f32 = 1.6;
        let open: Vec<bool> = (round(point, PASSES, 16))
            .map(|point| self.on_ways(point))
            .collect();
        let next = open.iter().cycle().skip(1);
        let ends = open
            .iter()
            .zip(next)
            .filter(|(here, next)| **here && !**next);
        open.contains(&true) && ends.count() <= 1
    }

    fn way_out(&self, actor: usize) -> Option<Order> {
        /// Others push a walker this far (metres) off its way.
        const PUSHED: f32 = 0.05;
        /// Slower than this (metres a second) it has only begun to walk.
        const BEGINS: f32 = 0.35;
        let walks = self.actors[actor].person.doing != Doing::Settle;
        if !self.body(actor).goes || !walks {
            return None;
        }
        if let Some(to) = self.first_steps(actor) {
            return Some(step(to, true));
        }
        if let Some(order) = self.past_corner(actor) {
            return Some(order);
        }
        let body = self.body(actor);
        if let Some((gap, onto)) = self.way_onto(body.at_floor())
            && (gap > PUSHED || flat(body.speed[0], body.speed[1]) < BEGINS)
        {
            return Some(step(onto, false));
        }
        // A walker has no way either for the moment in which it plans anew.
        if !body.lost || self.has_way(actor) {
            return None;
        }
        let floor = body.at_floor()[2];
        let doors = self.area.places.iter().map(Place::begins);
        let used = (doors.chain(self.refuges.iter().map(|(at, _)| *at)))
            .filter(|point| (point[2] - floor).abs() < FLOOR && body.way(*point).0 > BEGINS)
            .filter(|point| self.on_ways(*point) && !self.occupied(actor, *point, TAKEN))
            .min_by(|a, b| body.way(*a).0.total_cmp(&body.way(*b).0));
        used.map(|to| step(to, true))
    }

    /// Where one steps first who sets out from between things or from what it
    /// leaned against.
    pub fn first_steps(&self, actor: usize) -> Option<math::Vec3> {
        let out = self.on_steps(actor).map(|(_, out)| out);
        out.or_else(|| self.steps_clear(actor))
    }

    /// Where `actor` steps to who stands between a table and its stool, where
    /// there is no room to turn round, and whether nobody else is there or on
    /// the way.
    pub fn squeezed(&self, actor: usize) -> Option<(math::Vec3, bool)> {
        /// How near (metres) to the place that is, and how near somebody else
        /// is there.
        const NEAR: f32 = 0.4;
        const ROOM: f32 = 0.75;
        let body = self.body(actor);
        (self.area.places.iter())
            .any(|place| !place.out.is_empty() && body.way(place.at).0 < NEAR)
            .then(|| self.on_steps(actor))
            .flatten()
            .map(|(_, out)| (out, self.has_room(actor, out, ROOM)))
    }

    /// Whether the steps between things lead `actor`, who walks, in this
    /// moment.
    pub fn is_led_out(&self, actor: usize) -> bool {
        self.way_out(actor).is_some()
    }

    /// Where `actor` goes first who sets out to `to` by way of `next`.
    pub fn first_point(&self, actor: usize, next: math::Vec3, to: math::Vec3) -> math::Vec3 {
        /// Farther (metres) than this from the ways it turns to them.
        const OFF: f32 = 0.3;
        let onto = self.way_onto(self.body(actor).at_floor());
        (self.first_steps(actor))
            .or(onto.filter(|(gap, _)| *gap > OFF).map(|(_, onto)| onto))
            .unwrap_or_else(|| match next == to {
                true => self.corner(actor, to),
                false => next,
            })
    }

    /// Whether somebody else is on the steps that `actor` would leave by now.
    pub fn lets_in(&self, actor: usize) -> bool {
        /// Who is nearer (metres) than this to where they begin comes first.
        const COMES: f32 = 1.3;
        self.on_steps(actor).is_some_and(|(begins, _)| {
            self.steps_used(actor, begins)
                || self.others(actor).any(|other| {
                    self.actors[other].person.doing == Doing::Walk
                        && self.body(other).way(begins).0 < COMES
                        && self.steps_begin(other) == Some(begins)
                })
        })
    }

    pub fn others(&self, actor: usize) -> impl Iterator<Item = usize> + use<> {
        (0..self.actors.len()).filter(move |&other| other != actor)
    }

    /// Whether somebody else is on the steps between things that begin at
    /// `begins`, on the way in or out.
    fn steps_used(&self, actor: usize, begins: math::Vec3) -> bool {
        self.others(actor).any(|other| {
            let used = match self.actors[other].person.doing {
                Doing::Settle => self.steps_begin(other),
                _ if self.body(other).goes => self.on_steps(other).map(|(begins, _)| begins),
                _ => None,
            };
            used == Some(begins)
        })
    }

    /// Where the steps to the place of `actor` begin, when there are any.
    fn steps_begin(&self, actor: usize) -> Option<math::Vec3> {
        let place = usize::from(self.actors[actor].person.place);
        (self.area.places.get(place))
            .filter(|place| !place.steps.is_empty())
            .map(Place::begins)
    }

    /// The steps between things (`Place::ways`) that `actor` stands on: where
    /// they begin, and the next point on the way out.
    pub fn on_steps(&self, actor: usize) -> Option<(math::Vec3, math::Vec3)> {
        /// Farther (metres) than the first from every step it is not on one,
        /// and nearer than the second to a point it goes on to the next.
        const OFF: f32 = 0.6;
        const PASSES: f32 = 0.06;
        /// Who is nearer (metres) than this to the ways has left them.
        const LEFT: f32 = 0.1;
        /// Nearer (metres) than this to a place it can still take each of the
        /// ways out of it.
        const AT: f32 = 0.2;
        let body = self.body(actor);
        let onto = self.way_onto(body.at_floor());
        if self.on_ways(body.at_floor()) || onto.is_some_and(|(gap, _)| gap < LEFT) {
            return None;
        }
        let place = (self.area.places.iter())
            .find(|place| !place.out.is_empty() && body.way(place.at).0 < AT);
        if let Some(way) = place.and_then(|place| self.leaves_by(actor, place)) {
            return Some((*way.first()?, *way.last()?));
        }
        let legs = (self.area.places.iter()).flat_map(|place| {
            place.ways().flat_map(|way| {
                let inner = way.iter().skip(1).chain([&place.at]);
                let legs = way.iter().zip(inner);
                legs.map(|(&out, &inner)| (way[0], out, inner))
            })
        });
        legs.filter(|(_, out, _)| body.way(*out).0 > PASSES)
            .map(|(begins, out, [x, y, _])| {
                let ([dx, dy], [bx, by]) =
                    ([out[0] - x, out[1] - y], [body.at[0] - x, body.at[1] - y]);
                let along = (bx * dx + by * dy) / (dx * dx + dy * dy).max(0.001);
                let along = along.clamp(0.0, 1.0);
                (flat(bx - along * dx, by - along * dy), (begins, out))
            })
            .filter(|(off, _)| *off < OFF)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, steps)| steps)
    }

    /// The way out of `place` that `actor` takes: the one that keeps farthest
    /// from whom it fears, or else the one that begins nearest to where it
    /// goes, and where nobody stands if there is one.
    fn leaves_by<'b>(&self, actor: usize, place: &'b Place) -> Option<&'b [math::Vec3]> {
        let danger = self.dangers(actor).next();
        let to = self.actors[actor].person.to;
        let far = |[x, y, _]: math::Vec3| flat(x - to[0], y - to[1]);
        let cost = |way: &[math::Vec3]| match danger {
            Some(of) => {
                let inner = way.iter().skip(1).chain([&place.at]);
                let legs = way.iter().zip(inner);
                let near = legs.map(|(&out, &inner)| off_leg(inner, out, of.at));
                -near.fold(f32::MAX, f32::min) - of.way(way[0]).0
            }
            None if self.occupied(actor, way[0], BOXES) => f32::MAX,
            None => far(way[0]),
        };
        (place.ways())
            .filter(|way| self.on_ways(way[0]))
            .min_by(|a, b| cost(a).total_cmp(&cost(b)))
    }

    /// The point ahead of the place it was at last where a body's box is
    /// clear of what one leans against or sits on there.
    fn steps_clear(&self, actor: usize) -> Option<math::Vec3> {
        /// How far (metres) from the place that is.
        const CLEAR: f32 = 0.35;
        const NEARLY: f32 = 0.02;
        let body = self.body(actor);
        let [last, _] = self.actors[actor].person.last;
        // Who is not on the ways yet goes all the way to the point.
        let clear = match self.on_ways(body.at_floor()) {
            true => CLEAR - NEARLY,
            false => CLEAR + NEARLY,
        };
        let place = (self.area.places.get(usize::from(last)))
            .filter(|place| place.steps.is_empty() && body.way(place.at).0 < clear)?;
        let (_, [x, y, z]) = self.way_onto(place.at)?;
        let [px, py, _] = place.at;
        let gap = flat(x - px, y - py).max(0.001);
        let out = CLEAR / gap;
        let point = [px + (x - px) * out, py + (y - py) * out, z];
        self.on_ways(point).then_some(point)
    }

    /// A step to where its way goes on, for one whom a corner of the room
    /// holds up: right beside it the way may lead a centimetre inside the
    /// wall, and straight into it. It never steps back for that: from there
    /// the way would lead it here again.
    fn past_corner(&self, actor: usize) -> Option<Order> {
        /// How far off (metres) it looks for that.
        const NEAR: [f32; 5] = [0.03, 0.06, 0.1, 0.16, 0.25];
        /// How far (metres) ahead of it the way has to be free.
        const AHEAD: f32 = 0.6;
        let body = self.body(actor);
        let from = body.at_floor();
        let corner = body.ahead[0]?;
        let free = |point| self.straight(point, toward(point, short_of(point, corner), AHEAD));
        if free(from) {
            return None;
        }
        let [on_x, on_y, _] = toward([0.0; 3], math::sub(corner, from), 1.0);
        let back = |[x, y, _]: math::Vec3| (x - from[0]) * on_x + (y - from[1]) * on_y < -0.01;
        (NEAR.into_iter())
            .flat_map(|far| round(from, far, 16))
            .find(|&point| !back(point) && self.on_ways(point) && free(point))
            .map(|to| Order::Step {
                to,
                leaves: false,
                anew: false,
                runs: false,
            })
    }

    pub fn begin_stay(&mut self, actor: usize) {
        let now = self.now;
        let Some(does) = self.activity(actor).cloned() else {
            return self.stand(actor, [1.0, 3.0]);
        };
        if let Some(haul) = &does.haul {
            return self.lift(actor, haul);
        }
        let keeps = self.actors[actor].person.keeps != NOTHING;
        if let Some(takes) = does.takes.as_ref().filter(|_| keeps) {
            return self.gives_back(actor, takes);
        }
        let breaks = self.role(actor).filter(|_| !self.works(actor));
        let stay = match self.is_on_the_spot(actor) {
            true => LOOKS,
            false => breaks.and_then(|role| role.breaks).unwrap_or(does.stay),
        };
        let stay = self.some_ms(actor, 31, stay);
        self.person(actor).begin(Doing::Stay, now, stay);
        let family = (does.clips.first()).map(|name| self.book.family(name));
        // Who has the tool in the hand still goes on at once.
        let first = match keeps && does.brought.is_none() {
            true => family.and_then(|family| family.goes_on),
            false => family.and_then(|family| family.start.or(family.goes_on)),
        };
        let begins = first.map(|clip| clip.animation);
        if !keeps && self.asks(actor, begins) {
            return;
        }
        let over = self.play(actor, first);
        self.person(actor).turn = over;
        self.is_greeted(actor);
    }

    fn stay(&mut self, actor: usize) {
        /// How long (ms) after one of a company the next one leaves, and how
        /// long after somebody else who was beside it.
        const NEXT: u64 = 7_000;
        const AWAY: u64 = 1_800;
        let person = self.actors[actor].person;
        let Some(does) = self.activity(actor).cloned() else {
            return self.stand(actor, [0.5, 1.0]);
        };
        if self.is_off_its_place(actor) {
            self.person(actor).leaves();
            return self.stand(actor, [0.3, 1.0]);
        }
        self.handles(actor);
        if self.now < person.turn || self.play_next(actor) {
            return;
        }
        if let Some(takes) = &does.takes {
            return self.takes_away(actor, takes);
        }
        let back = self.returns_to(actor).is_some();
        let over = back || self.now >= person.until || self.is_left_alone(actor);
        let just = if person.place == NONE { AWAY } else { NEXT };
        if over && !self.somebody_sets_off(actor, just) && (back || self.knows_where_to(actor)) {
            return self.get_up(actor);
        }
        if !self.sets_anew(actor) {
            self.go_on(actor, &does);
        }
    }

    /// While one of a scene's cast waits for its cue it goes on with what it
    /// does, for a gesture that the scene found it in ends some time.
    fn awaits_cue(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        let waits = person.tries == WAITS && self.stays(actor);
        let once = self.plays_once(actor);
        if waits && once && self.now >= person.turn {
            let family = (self.activity(actor))
                .and_then(|does| does.clips.first())
                .and_then(|name| self.book.family(name).goes_on);
            self.play(actor, family);
        }
    }

    /// Whether somebody beside `actor` has left in the last `just` ms: a
    /// company does not break up all at once, and nobody walks into the back
    /// of another.
    fn somebody_sets_off(&self, actor: usize, just: u64) -> bool {
        const BESIDE: f32 = 2.6;
        let body = self.body(actor);
        (self.actors.iter().enumerate()).any(|(other, them)| {
            other != actor
                && matches!(them.person.doing, Doing::Leave | Doing::Walk)
                && self.now < them.person.since + just
                && body.way(self.body(other).at).0 < BESIDE
        })
    }

    /// Whether `actor` has somewhere else to go when it leaves its place:
    /// nobody gets up to stand about, or to sit down at the same table again.
    /// Without that it stays for a while longer, unless it stands there all
    /// alone.
    fn knows_where_to(&mut self, actor: usize) -> bool {
        const LONGER: [f32; 2] = [15.0, 40.0];
        match self.pick(actor, self.is_left_alone(actor)) {
            Some(place) => self.person(actor).next = place as u16,
            None => {
                let until = self.now + self.some_ms(actor, 32, LONGER);
                self.person(actor).until = until;
            }
        }
        self.actors[actor].person.next != NONE
    }

    /// Whether `actor` has been moved away from its place: somebody pushed it,
    /// or a save was fitted to an area that has changed. Nobody sits on where
    /// a seat is not.
    fn is_off_its_place(&self, actor: usize) -> bool {
        const OFF: f32 = 0.6;
        let place = usize::from(self.actors[actor].person.place);
        let place = self.area.places.get(place);
        place.is_some_and(|place| self.body(actor).way(place.at).0 > OFF)
    }

    /// Whether `actor` is at its place.
    pub fn stays(&self, actor: usize) -> bool {
        let person = &self.actors[actor].person;
        let place = self.area.places.get(usize::from(person.place));
        place.is_some_and(|place| self.body(actor).way(place.at).0 < 0.3)
    }

    /// `actor` stays where it is in this step when nothing has it move, and
    /// slips to its exact place when it is a little beside it. A walker who
    /// comes by moves one who sits or leans there no more than a post.
    pub fn keeps_still(&mut self, actor: usize) {
        /// Metres a second it slips, and from how far (metres).
        const SLIPS: f32 = 0.4;
        const NEARLY: f32 = 0.1;
        /// Who is faster than this (metres a second) has been pushed: a step
        /// is slower.
        const PUSHED: f32 = 1.0;
        let which = self.actors[actor].body;
        let body = &self.bodies[which];
        let person = &self.actors[actor].person;
        let stays = self.stays(actor);
        let own = match body.who {
            Who::Resident(_) => person.doing != Doing::Down,
            Who::Companion => stays && matches!(person.doing, Doing::Stay | Doing::Leave),
            _ => false,
        };
        let moves = body.goes || body.taken || body.fights || body.floored || !body.alive;
        let ordered = self.orders.iter().any(|(who, order)| {
            let moves = matches!(
                order,
                Order::Push(_)
                    | Order::Step { .. }
                    | Order::Back { .. }
                    | Order::Hold { .. }
                    | Order::Hostile(_)
            );
            *who == which && moves
        });
        let sits = stays
            && person.doing == Doing::Stay
            && self.activity(actor).is_some_and(|does| does.seated);
        if !own || moves || ordered || !sits && flat(body.speed[0], body.speed[1]) >= PUSHED {
            return;
        }
        let [x, y, z] = body.at;
        let place = self.area.places.get(usize::from(person.place));
        let [dx, dy] = place
            .filter(|_| stays)
            .map_or([0.0; 2], |place| [place.at[0] - x, place.at[1] - y]);
        let gap = flat(dx, dy);
        let by = match sits || gap < NEARLY {
            true => (SLIPS * self.dt / gap.max(0.0001)).min(1.0),
            false => 0.0,
        };
        let at = [x + dx * by, y + dy * by, z];
        let yaw = place.map_or(person.yaw, |place| place.yaw);
        self.order(
            actor,
            match sits {
                true => Order::Hold { at, yaw },
                false => Order::Keep(at),
            },
        );
    }

    /// The next clip of what it does: in company it talks when it has the
    /// word and listens when another has, alone it changes what it does now
    /// and then.
    fn go_on(&mut self, actor: usize, does: &Activity) {
        /// So near (ms) to its end a loop is over.
        const ENDS: u64 = 100;
        if does.faces && !self.faces_talk(actor) {
            // It turns to them first.
            self.person(actor).turn = self.now;
            return;
        }
        let now = self.now;
        // Who has nothing to say here goes on as if it were alone.
        let word = (self.group(actor))
            .filter(|_| !does.speak.is_empty())
            .and_then(|group| self.word(actor, group));
        let speaks = word.is_some_and(|(speaker, _)| speaker == actor);
        let (names, ms) = match word {
            Some((_, left)) => {
                let names = if speaks { &does.speak } else { &does.listen };
                let names = if names.is_empty() { &does.clips } else { names };
                (names, left)
            }
            None => (&does.clips, self.some_ms(actor, 41, CHANGES_S)),
        };
        let Person {
            clip: playing,
            began,
            ..
        } = self.actors[actor].person;
        let plays = self.book.played_by(playing);
        // Who is alone, or sits and does not have the word, comes to the end
        // of a loop before it goes on with another.
        let ends_it = word.is_none() || does.seated && !speaks;
        if let Some(round) = (plays.filter(|clip| clip.loops && ends_it))
            .map(|clip| u64::from(clip.ms.max(1)))
            .filter(|round| (ENDS..round - ENDS).contains(&((now - began) % round)))
        {
            self.person(actor).turn = now + ms.min(round - (now - began) % round);
            return;
        }
        let gestured = plays.is_some_and(|clip| !clip.loops);
        // Every other time one of its loops, so that one short gesture does
        // not follow another.
        let loops: Vec<_> = (does.clips.iter())
            .map(|name| self.book.family(name))
            .filter(|family| family.goes_on.is_some_and(|clip| clip.loops))
            .collect();
        let pick = (self.roll(actor, 44) * loops.len() as f32) as usize;
        let between = loops.get(pick).copied();
        // Something else than it does now, when there is anything.
        let families: Vec<_> = (names.iter()).map(|name| self.book.family(name)).collect();
        let others = families.iter().filter(|family| {
            (family.goes_on.or(family.start))
                .is_some_and(|clip| clip.animation != playing && !self.echoes(actor, clip))
        });
        let count = others.clone().count();
        let pick = (self.roll(actor, 42) * count as f32) as usize;
        let family = others.copied().nth(pick).or(families.first().copied());
        let family = between.filter(|_| gestured).or(family);
        let Some(clip) = family.and_then(|family| family.goes_on.or(family.start)) else {
            self.person(actor).turn = now + ms.max(1_000);
            return;
        };
        if speaks && !gestured && self.roll(actor, 43) < SPEAKS_UP {
            self.voice(actor, "talk");
        }
        let clip = clip.clone();
        if clip.loops {
            if self.actors[actor].person.clip != clip.animation {
                self.play(actor, Some(&clip));
            }
            let person = self.person(actor);
            person.turn = now + ms.max(400);
            if word.is_none() {
                // Alone it goes on until the loop is back where it began.
                let (round, on) = (u64::from(clip.ms.max(1)), person.turn - person.began);
                person.turn = person.began + on.div_ceil(round) * round;
            }
        } else {
            let over = self.play(actor, Some(&clip));
            self.person(actor).turn = over;
        }
    }

    /// Whether somebody near `actor` makes the gesture `clip` right now, so
    /// that the two of them would move as one.
    fn echoes(&self, actor: usize, clip: &Entry) -> bool {
        /// How near (metres) that is.
        const NEAR: f32 = 9.0;
        let body = self.body(actor);
        !clip.loops
            && self.others(actor).any(|other| {
                self.actors[other].person.clip == clip.animation
                    && body.way(self.body(other).at).0 < NEAR
            })
    }

    /// Who has the word in `group` for all that `actor` notices, and for how
    /// long (ms) that goes on; `None` where nobody else is there. Each of
    /// them notices a moment later than the last, so they do not move as one.
    pub fn word(&self, actor: usize, group: &str) -> Option<(usize, u64)> {
        let members: Vec<usize> = self.members(group).collect();
        if members.len() < 2 || !members.contains(&actor) {
            return None;
        }
        let late = u64::from(self.body(actor).id % 7) * 130;
        let salt = u64::from(self.body(members[0]).id);
        let time = self.now.saturating_sub(late) + salt * 977 + WORD_MS;
        let some = |nth: u64, of: u64| hashed(nth, members[0] as u32, salt + of);
        let begins = |nth: u64| nth * WORD_MS + (some(nth, 0) * WORD_LATE * WORD_MS as f32) as u64;
        let turn = time / WORD_MS;
        let turn = turn - u64::from(time < begins(turn));
        // It goes round, and each round begins with somebody else.
        let count = members.len() as u64;
        let first = (some(turn / count, 1) * count as f32) as u64;
        let has = (first + turn % count) % count;
        let speaker = *members.get(has as usize)?;
        let heard = match speaker == actor {
            true => (members.iter()).any(|&other| other != actor && self.is_heard(actor, other)),
            false => self.is_heard(actor, speaker),
        };
        heard.then(|| (speaker, begins(turn + 1) - time))
    }

    /// Whether `actor` and `other` stand or sit so that they talk with each
    /// other: near, and neither of them behind the back of the other.
    fn is_heard(&self, actor: usize, other: usize) -> bool {
        /// How near (metres), and how far round (degrees) from the way one
        /// faces.
        const NEAR: f32 = 3.2;
        const ROUND: f32 = 115.0;
        let (body, other) = (self.body(actor), self.body(other));
        let (away, yaw) = body.way(other.at);
        away < NEAR && body.off(yaw).abs() < ROUND && other.off(yaw + 180.0).abs() < ROUND
    }

    /// It ends what it does at its place.
    pub fn get_up(&mut self, actor: usize) {
        let end = (self.activity(actor))
            .and_then(|does| does.clips.first())
            .and_then(|name| self.book.family(name).end);
        self.leaves_with(actor, end);
    }

    /// `actor` leaves its place with `clip`.
    pub fn leaves_with(&mut self, actor: usize, clip: Option<&Entry>) {
        /// So long (ms) before the end of the clip it is on its feet, and
        /// what it does next goes on from there. It has put down what it had
        /// so long (ms) before that.
        const READY: u64 = 380;
        const EMPTY: u64 = 200;
        let over = self.play(actor, clip);
        let now = self.now;
        let puts = clip.and_then(|clip| clip.when(&LEAVES));
        let puts = puts.map_or(0, |ms| now + u64::from(ms) + EMPTY);
        let until = over.saturating_sub(READY).max(puts).min(over);
        (self.person(actor)).begin(Doing::Leave, now, until.saturating_sub(now));
    }

    /// Plays the clips of `families` one after another, loops for `loop_ms`
    /// in all, and turns to `yaw` once `turns_at` has come.
    pub fn play_all(
        &mut self,
        actor: usize,
        families: &[&str],
        loop_ms: u32,
        (yaw, turns_at): (f32, u64),
    ) {
        /// One is startled or thrown the way one stands, and turns after it.
        const AT_ONCE: [&str; 2] = ["startled", "stumble"];
        let now = self.now;
        let first = (families.first())
            .filter(|family| AT_ONCE.iter().any(|name| family.starts_with(name)))
            .and_then(|family| self.book.family(family).parts().next());
        let turns_at = turns_at.max(first.map_or(0, |clip| now + u64::from(clip.ms)));
        self.drops(actor);
        self.leaves_there(actor);
        self.person(actor).begin(Doing::Act, now, 0);
        self.queue(actor, families, loop_ms);
        let person = self.person(actor);
        person.until = turns_at;
        person.turn = now;
        person.yaw = yaw;
        self.halt(actor);
    }

    /// Puts the clips of `families` into `actor`'s queue.
    pub fn queue(&mut self, actor: usize, families: &[&str], loop_ms: u32) {
        let mut queue = [NONE; QUEUE];
        let clips = (families.iter()).flat_map(|family| self.book.family(family).parts());
        for (slot, clip) in queue.iter_mut().zip(clips) {
            *slot = clip.animation;
        }
        let person = self.person(actor);
        person.queue = queue;
        person.loop_ms = loop_ms;
    }

    /// Plays the next clip of the queue, if there is one left.
    pub fn play_next(&mut self, actor: usize) -> bool {
        let person = self.actors[actor].person;
        let [next, rest @ ..] = person.queue;
        let Some(clip) = self.book.played_by(next) else {
            return false;
        };
        let mut queue = [NONE; QUEUE];
        queue[..QUEUE - 1].copy_from_slice(&rest);
        self.person(actor).queue = queue;
        let over = self.play(actor, Some(clip));
        let now = self.now;
        self.person(actor).turn = if clip.loops {
            now + u64::from(person.loop_ms)
        } else {
            over
        };
        true
    }

    /// Whether `actor` has to step round to `yaw` before the next of its
    /// clips begins, because it faces quite another way.
    fn steps_first(&self, actor: usize, yaw: f32) -> bool {
        /// Farther round (degrees) than this, and until it is nearer than
        /// this.
        const ROUND: [f32; 2] = [35.0, 8.0];
        let person = &self.actors[actor].person;
        let steps = self.steps_round(actor);
        self.now >= person.turn
            && (steps || person.queue[0] != NONE)
            && self.body(actor).off(yaw).abs() > ROUND[usize::from(steps)]
    }

    fn act(&mut self, actor: usize) {
        /// For how long (ms) it tries to step out from between things.
        const STEPS_OUT: u64 = 2_500;
        let person = self.actors[actor].person;
        let squeezed = (self.squeezed(actor))
            .filter(|(_, free)| *free && self.rises_now(actor))
            .filter(|_| self.now < person.until + STEPS_OUT);
        if let Some((to, _)) = squeezed.filter(|_| self.now >= person.turn) {
            // It has got up from a seat, and turns where there is room.
            return self.order(actor, step(to, true));
        }
        if self.now >= person.until && squeezed.is_none() {
            // It speaks to the face of whoever it answers, and falls the way
            // it was thrown.
            let (body, falls) = (self.body(actor), self.lies(actor));
            let once = self.plays_once(actor);
            let of = (self.body_with(person.of).filter(|_| once && !falls))
                .map(|of| body.way(of.at))
                .filter(|(away, _)| *away < SPEAKS_TO);
            let yaw = of.map_or(person.yaw, |(_, yaw)| yaw);
            let steps = !falls && self.steps_first(actor, yaw);
            self.person(actor).yaw = yaw;
            self.turn(actor, yaw);
            if steps {
                return;
            }
        }
        // The clip with which it got up from a counter puts down the cup.
        if self.comes(actor, &LEAVES) {
            self.leaves_there(actor);
        }
        // The hands stay up when only the weapon no longer points at it.
        if self.now >= person.turn && self.holds_up(actor) && self.on_guard(actor) {
            return;
        }
        let helped = self.is_down(actor) && self.is_helped(actor) == Some(true);
        if self.now < person.turn && !helped || self.stays_down(actor) {
            return;
        }
        if !self.play_next(actor) {
            if self.lies(actor) {
                return self.gets_away(actor);
            }
            if self.stands_up(actor) {
                return;
            }
            self.after_act(actor);
        }
    }

    /// It goes back to its place, if it has one still, or thinks of
    /// something else to do.
    fn after_act(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        if self.on_guard(actor) {
            return;
        }
        if person.load == Load::Dropped && self.fetches(actor) {
            return self.rest(actor);
        }
        if person.place == NONE {
            return self.stand(actor, [0.1, 0.5]);
        }
        self.rest(actor);
        self.set_out(actor);
    }

    /// One of the game's own characters: it stays where the game has it, and
    /// does what one can do on the spot.
    fn live_native(&mut self, actor: usize) {
        let body = self.body(actor).clone();
        let Who::Native(which) = body.who else {
            return;
        };
        let person = self.actors[actor].person;
        let walks = body.speed != [0.0, 0.0];
        if body.fidgets {
            let clip = self.book.played_by(person.clip);
            let goes_on = clip.map(|clip| Order::play(clip, person.began));
            self.order(actor, goes_on.unwrap_or(Order::Rest));
        }
        if self.is_tense(actor) && self.may_be_held(&body) {
            return match person.doing {
                Doing::Yield => self.yields(actor),
                _ => self.guarded(actor),
            };
        }
        if person.doing == Doing::Act && self.may_be_held(&body) {
            // It has had a fright.
            let yaw = (self.body_with(person.of)).map_or(body.yaw, |of| body.way(of.at).1);
            let steps = self.steps_first(actor, yaw);
            let yaw = self.turns_toward(actor, yaw, false);
            self.order(actor, Order::Hold { at: body.at, yaw });
            if !steps {
                self.act(actor);
            }
            return;
        }
        let native = &self.area.natives[which];
        if native.strolls && body.strolls && self.may_be_held(&body) {
            return self.strolls(actor, native.does.len());
        }
        if body.taken || body.fights || walks || self.others_wait() {
            // A script, a conversation or a fight has it: hands off.
            // One who walks its round stops only for a moment now and then.
            if person.doing != Doing::Stand || person.until < self.now + 1_000 {
                self.stand(actor, [1.1, 3.0]);
            }
            return;
        }
        match person.doing {
            Doing::Stay if self.now >= person.turn => match self.activity(actor).cloned() {
                Some(does) if self.now < person.until => self.go_on(actor, &does),
                _ => self.stand(actor, [1.0, 5.0]),
            },
            Doing::Stay => {}
            _ if self.now < person.until => {}
            _ => {
                let ms = self.some_ms(actor, 51, [30.0, 110.0]);
                self.stays_awhile(actor, native.does.len(), ms);
            }
        }
    }

    /// One of the game's own characters does one of its `does` things for the
    /// next `ms`.
    fn stays_awhile(&mut self, actor: usize, does: usize, ms: u64) {
        let now = self.now;
        let does = (self.roll(actor, 52) * does as f32) as u8;
        let turn = now + self.some_ms(actor, 53, [0.0, 1.2]);
        let yaw = self.body(actor).yaw;
        let person = self.person(actor);
        person.begin(Doing::Stay, now, ms);
        (person.does, person.turn, person.yaw) = (does, turn, yaw);
    }

    /// A script has one of the game's own characters stroll about without an
    /// end. Where it stops, sees somebody and is in nobody's way, it stays
    /// for a while and does something, and then strolls on.
    fn strolls(&mut self, actor: usize, does: usize) {
        const STAYS: [f32; 2] = [14.0, 45.0];
        const STROLLS: [f32; 2] = [12.0, 40.0];
        /// The same where others want to pass.
        const STAYS_IN_THE_WAY: [f32; 2] = [5.0, 9.0];
        /// It does something soon (ms) after its stroll has come to an end,
        /// though it did so lately.
        const STOOD: u64 = 1_000;
        let person = self.actors[actor].person;
        let (at, stops, goes) = {
            let body = self.body(actor);
            (body.at, body.speed == [0.0, 0.0], body.ahead[0].is_some())
        };
        let cuts_in = goes && self.cuts_in(actor);
        if person.doing == Doing::Settle {
            let there = self.body(actor).way(person.to).0 <= THERE;
            if self.now >= person.until || there || goes && !cuts_in {
                return self.stand(actor, [0.2, 0.5]);
            }
            return self.order(actor, step(person.to, false));
        }
        if (cuts_in || stops && !goes)
            && self.looks_now(actor)
            && let Some(to) = self.out_of_talk(actor)
        {
            return self.steps_to(actor, to);
        }
        if person.doing != Doing::Stay {
            if self.turns_first(actor) {
                return;
            }
            // For one who strolls `turn` is when it walked last.
            if !stops || goes {
                self.person(actor).turn = self.now;
            }
            let stood = self.now >= person.turn + STOOD;
            let ends = stops && (self.now >= person.until || stood);
            if self.looks_now(actor) && (ends || cuts_in) {
                let yaw = self.outlook(actor);
                let yaw = yaw.unwrap_or_else(|| self.open_view(actor));
                let free = self.leaves_a_way(self.body(actor).at_floor());
                let stays = if free { STAYS } else { STAYS_IN_THE_WAY };
                let ms = self.some_ms(actor, 54, stays);
                self.stays_awhile(actor, does, ms);
                self.person(actor).yaw = yaw;
            }
            return;
        }
        if self.now >= person.until {
            return self.stand(actor, STROLLS);
        }
        let yaw = self.turns_toward(actor, person.yaw, false);
        self.order(actor, Order::Hold { at, yaw });
        if self.now >= person.turn && !self.steps_round(actor) {
            match self.activity(actor).cloned() {
                Some(does) => self.go_on(actor, &does),
                None => self.stand(actor, STROLLS),
            }
        }
    }

    /// Whether the way of `actor` leads in between two who talk with each
    /// other a few steps ahead.
    fn cuts_in(&self, actor: usize) -> bool {
        const AHEAD: f32 = 2.8;
        let body = self.body(actor);
        let from = body.at_floor();
        let [next, after] = body.ahead;
        let legs = [
            next.map(|to| [from, to]),
            next.zip(after).map(|(a, b)| [a, b]),
        ];
        (self.talk_lines(actor).iter())
            .filter(|&&[a, b]| off_leg(a, b, from) < AHEAD)
            .any(|&line| legs.iter().flatten().any(|&leg| crosses(leg, line)))
    }

    /// Where `actor` goes who has stopped beside others who talk: nobody
    /// stands about in the middle of somebody else's conversation.
    fn out_of_talk(&self, actor: usize) -> Option<math::Vec3> {
        /// Nearer (metres) than this to the line between them is beside them,
        /// and for a talk with the player.
        const BESIDE: [f32; 2] = [2.0, 3.2];
        const STEPS: [f32; 4] = [1.7, 2.4, 3.2, 4.0];
        const ROUND: [f32; 9] = [0.0, 25.0, -25.0, 50.0, -50.0, 75.0, -75.0, 100.0, -100.0];
        /// How much room (metres) there is to the next who stands there.
        const ROOM: f32 = 0.95;
        let beside = BESIDE[usize::from(self.held)];
        let from = self.body(actor).at_floor();
        let lines = self.talk_lines(actor);
        let gap = |point: math::Vec3, &[a, b]: &[math::Vec3; 2]| off_leg(a, b, point);
        let nearest = (lines.iter()).min_by(|a, b| gap(from, a).total_cmp(&gap(from, b)));
        let [a, b] = nearest.filter(|line| gap(from, line) < beside)?;
        let [x, y] = [0, 1].map(|axis| from[axis] - (a[axis] + b[axis]) / 2.0);
        round_from(from, math::atan2_deg(y, x), &STEPS, &ROUND)
            .map(|(point, _)| point)
            .find(|&point| {
                lines.iter().all(|line| gap(point, line) >= beside)
                    && self.on_ways(point)
                    && self.straight(from, point)
                    && self.has_room(actor, point, ROOM)
            })
    }

    /// Whoever sets out on a stroll turns to the way first, with steps as
    /// everybody does. Whether it does so now.
    fn turns_first(&mut self, actor: usize) -> bool {
        /// Farther round (degrees) than this, until it is nearer than this.
        const ROUND: [f32; 2] = [40.0, 12.0];
        /// A walk that began longer ago than this (ms) is under way.
        const JUST: u64 = 40;
        let body = self.body(actor);
        let (at, stands) = (body.at, body.speed == [0.0, 0.0]);
        let Some(next) = body.ahead[0] else {
            self.person(actor).waits = self.now;
            return false;
        };
        let (_, yaw) = body.way(next);
        let off = body.off(yaw).abs();
        let steps = self.steps_round(actor);
        // For one who strolls `waits` is when it last stood.
        let sets_out = stands || self.now <= self.actors[actor].person.waits + JUST;
        if !sets_out || off <= ROUND[usize::from(steps)] {
            if steps {
                self.rest(actor);
            }
            return false;
        }
        self.person(actor).waits = self.now;
        let yaw = self.turns_toward(actor, yaw, false);
        self.order(actor, Order::Hold { at, yaw });
        true
    }

    /// The way one looks who has nothing to look at: the nearest to the way
    /// `actor` faces that is open.
    pub fn open_view(&self, actor: usize) -> f32 {
        /// How far (metres) it is open.
        const OPEN: f32 = 6.0;
        const ROUND: [f32; 8] = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0];
        let body = self.body(actor);
        round_from(body.at_floor(), body.yaw, &[OPEN], &ROUND)
            .find(|&(point, _)| self.sees_point(body, point))
            .map_or(body.yaw, |(_, off)| body.yaw + off)
    }

    /// Which way somebody looks who stops where `actor` is: to the nearest
    /// people. None where there is nobody to look at.
    fn outlook(&self, actor: usize) -> Option<f32> {
        /// How near (metres) those people are.
        const NEAR: std::ops::Range<f32> = 1.5..9.0;
        let body = self.body(actor);
        (self.bodies.iter())
            .filter(|other| other.id != body.id && other.alive && !other.goes)
            .filter(|other| NEAR.contains(&body.way(other.at).0) && self.sees(body, other))
            .map(|other| body.way(other.at))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, yaw)| yaw)
    }
}
