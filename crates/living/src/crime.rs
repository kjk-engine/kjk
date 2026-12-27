//! What comes of a crime. A player who holds a weapon at somebody for a
//! while, or strikes somebody, has done one. Whoever is struck goes down, and
//! dies of another blow. If another of the area's people sees it, they run to
//! one of those the area's law names (`Law::told`), and the law's own people
//! then look for the culprit, stop them and talk. The player pays, talks them
//! round, fights, or gets away.

use crate::aid::DIES;
use crate::area::{Law, Temper};
use crate::plugin::Day;
use crate::react::FLEES;
use crate::state::{Deed, Doing, MOST_FEAR, NONE, Stage};
use crate::view::{Body, Order, Who, flat, floor};

/// How long (ms) a weapon is held at somebody before it is a crime: one that
/// alarms people (`Body::hot`), and one that has been out for a while.
const MENACES: [u64; 2] = [4_000, 7_000];
/// How long (ms) after it one still counts as threatened.
const STILL_MENACED: u64 = 6_000;
/// How near (metres) and how well aimed (degrees) a blow hits somebody who is
/// threatened, and somebody who is not.
const REACH: [f32; 2] = [2.3, 2.1];
const SWINGS: [f32; 2] = [55.0, 45.0];
/// The same for a shot or a held Force power, which also hits whom it passes
/// this near (metres).
const SHOOTS: f32 = 12.0;
const AIMS: [f32; 2] = [12.0, 0.0];
const PASSES: f32 = 0.9;
/// How long (seconds) somebody struck down lies there.
const LIES: [f32; 2] = [25.0, 40.0];
/// How far (metres) off a crime is seen.
const WITNESSES: f32 = 16.0;
/// How near the witness comes to the one it tells.
const TELLS: f32 = 1.35;
const TELLS_WITHIN: u64 = 45_000;
/// How long the law's people look for the culprit, and how far they see.
const SEARCHES: u64 = 90_000;
const SEES: f32 = 20.0;
const LOOKS: f32 = 80.0;
/// From this near they know who it is without looking.
const KNOWS: f32 = 5.0;
/// How near they come to talk, and from how far they run.
const STOPS: f32 = 2.4;
const RUNS: f32 = 7.0;
/// Where the others stand while one of them talks: so far (metres) behind
/// the speaker, and to the speaker's right.
const BEHIND: f32 = 0.7;
const ASIDE: f32 = 1.25;
/// Nearer than this (metres) to it they are there.
const THERE: f32 = 0.35;
/// How far from where the culprit was last seen they look.
const ROUND: f32 = 22.0;
/// How long (ms) the talk may take to begin, and how soon after it what the
/// player chose is known.
const BEGINS: u64 = 5_000;
const CHOSEN: u64 = 400;
/// The area was not played for this long (ms): the culprit has left it.
pub const LEFT: u64 = 3_000;
/// How long (ms) the law's people fight on without a sight of the culprit.
const FIGHTS_ON: u64 = 40_000;

/// The local booleans that the talk sets (`Resident::talk`), as bits.
const PAID: u64 = 1 << 1;
const TALKED: u64 = 1 << 2;
const REFUSED: u64 = 1 << 3;

/// What one of the law's people does while it looks for the culprit
/// (`Person::tries` while it is on duty): it goes where the culprit was last
/// seen, stands and looks about there, or looks elsewhere near by.
const FOLLOWS: u8 = 0;
const STOOD: u8 = 1;
const SEEKS: u8 = 2;
/// The one who speaks goes to somebody who stands near, asks them, and is
/// shown where the culprit went.
const ASKS: u8 = 3;
const HEARS: u8 = 4;
const SHOWN: u8 = 5;

impl Day<'_> {
    /// A step of the area's law, after everybody has done what they do.
    pub fn law(&mut self) {
        let area = self.area;
        let (struck, menaced) = (self.struck(), self.menaced());
        if let Some((_, culprit)) = menaced {
            self.notes_deed(Deed::Menaced, culprit);
        }
        let Some(law) = &area.law else {
            return;
        };
        if self.trouble.stage != Stage::Fight
            && let Some(culprit) = self.attacked(law)
        {
            self.trouble.culprit = culprit;
            return self.fights(law);
        }
        if self.trouble.stage == Stage::Quiet {
            if let Some((victim, culprit)) = struck.or(menaced) {
                self.witnessed(law, victim, culprit);
            }
            return;
        }
        // A player who leaves the game is not looked for either.
        if self.away > LEFT || self.body_with(self.trouble.culprit).is_none() {
            return self.settled(law);
        }
        let due = self.now >= self.trouble.until;
        if self.trouble.stage != Stage::Fight {
            self.sees_off(law);
        }
        match self.trouble.stage {
            Stage::Seen | Stage::Told => {
                let witness = self.with_id(self.trouble.witness);
                let tells = witness.is_some_and(|who| self.doing(who) == Doing::Report);
                if !tells {
                    // Somebody has kept the witness from it.
                    self.trouble.stage = Stage::Quiet;
                } else if due && self.trouble.stage == Stage::Told {
                    self.stays_by(witness.expect("it tells"));
                    self.sends(law);
                }
            }
            Stage::Hunt if due => self.settled(law),
            Stage::Hunt | Stage::Quiet => {}
            Stage::Talk => self.hears(law, due),
            Stage::Fight => {
                if self.officers(law).is_empty() || due {
                    return self.settled(law);
                }
                for officer in self.officers(law) {
                    if self.has_in_sight(officer) {
                        self.trouble.until = self.now + FIGHTS_ON;
                    }
                    if !matches!(self.doing(officer), Doing::Duty | Doing::Down) {
                        self.puts_on_duty(officer);
                    }
                }
            }
        }
    }

    /// Whoever sees the culprit knows where they went.
    fn sees_off(&mut self, law: &Law) {
        let culprit = self.body_with(self.trouble.culprit);
        let Some(culprit) = culprit.filter(|culprit| culprit.alive) else {
            return;
        };
        let seen = (0..self.actors.len()).any(|actor| {
            let body = self.body(actor);
            self.looks_now(actor)
                && self.kind(actor) != law.sends
                && !self.lies(actor)
                && body.way(culprit.at).0 < WITNESSES
                && self.sees(body, culprit)
        });
        if seen {
            self.trouble.went = culprit.at_floor();
        }
    }

    pub fn doing(&self, actor: usize) -> Doing {
        self.actors[actor].person.doing
    }

    /// The law's own people who are still alive.
    fn officers(&self, law: &Law) -> Vec<usize> {
        (0..self.actors.len())
            .filter(|&actor| self.kind(actor) == law.sends && self.body(actor).alive)
            .collect()
    }

    /// The player who strikes `actor` in this step, shoots at it or has it in
    /// a Force power. In a fight with somebody else a blow that goes astray
    /// harms nobody.
    fn struck_by(&self, actor: usize) -> Option<u32> {
        /// How near (metres) that is to one who strikes. For a shot it is as
        /// far as that goes.
        const FIGHT: f32 = 5.0;
        let (body, threatened) = (self.body(actor), self.threatened(actor));
        let how = usize::from(!threatened);
        let astray = |other: &Body, far: f32| {
            !threatened
                && (self.bodies.iter()).any(|foe| {
                    let fights = foe.fights && foe.alive && !foe.party;
                    fights && foe.id != body.id && other.way(foe.at).0 < far
                })
        };
        let hits = |other: &&Body| {
            let (away, yaw) = other.way(body.at);
            let shoots = other.fired != 0 && self.now.saturating_sub(other.fired) <= self.msec;
            let strikes = other.strikes && away < REACH[how] && other.off(yaw).abs() < SWINGS[how];
            let aims = (shoots || other.casts)
                && away < SHOOTS
                && other.aims_at(body, AIMS[how], PASSES)
                && self.sees(other, body);
            other.leads && (strikes && !astray(other, FIGHT) || aims && !astray(other, SHOOTS))
        };
        self.bodies.iter().find(hits).map(|other| other.id)
    }

    /// Whether a weapon was held at `actor` a moment ago.
    fn threatened(&self, actor: usize) -> bool {
        let last = self.actors[actor].person.menaced[1];
        last != 0 && self.now.saturating_sub(last) < STILL_MENACED
    }

    /// Whom a player strikes in this step, and who that is: one at a time,
    /// the nearest whom the blow reaches. One of the residents goes down, and
    /// dies if it lies there already. The story needs the game's own
    /// characters, who only take a fright. The law's own people answer
    /// themselves (`Day::attacked`).
    fn struck(&mut self) -> Option<(usize, u32)> {
        /// How long (ms) one blow is.
        const BLOW: u64 = 900;
        /// Whom something has frightened so much a moment ago, it does not
        /// frighten again.
        const SHOCKED: f32 = 600.0;
        let (area, since) = (self.area, self.now.saturating_sub(BLOW));
        let struck = (0..self.actors.len())
            .any(|actor| self.is_fallen(actor) && self.actors[actor].person.since > since);
        if struck {
            return None;
        }
        let hit = |actor: usize| {
            let body = self.body(actor);
            let can = match body.who {
                Who::Resident(_) => {
                    (area.law.as_ref()).is_none_or(|law| law.sends != self.kind(actor))
                }
                Who::Native(_) => {
                    let calm = self.actors[actor].person.fear(self.now) < SHOCKED;
                    calm && !body.fights && !body.talks
                }
                _ => false,
            };
            let culprit = (can && body.alive).then(|| self.struck_by(actor))??;
            let of = self.body_with(culprit)?;
            Some((actor, culprit, of.way(body.at).0))
        };
        let (victim, culprit, _) = (0..self.actors.len())
            .filter_map(hit)
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        let deed = match self.body(victim).who {
            Who::Native(_) => {
                let now = self.now;
                let person = self.person(victim);
                person.frighten(now, MOST_FEAR, MOST_FEAR, culprit);
                person.alarm = 0;
                Deed::Struck
            }
            _ if self.lies(victim) && !self.gets_up(victim) => self.struck_again(victim, culprit),
            _ => {
                self.goes_down(victim, culprit);
                Deed::Struck
            }
        };
        self.voice(victim, "hurt");
        self.shocks(victim, culprit);
        self.notes_deed(deed, culprit);
        Some((victim, culprit))
    }

    /// `culprit` strikes `victim`, who lies there already: a weapon or a Force
    /// power kills it. With bare hands it only lies there longer.
    fn struck_again(&mut self, victim: usize, culprit: u32) -> Deed {
        let now = self.now;
        let kills = (self.body_with(culprit)).is_some_and(|of| of.armed || of.casts);
        let Some(dies) = self.book.get(DIES).filter(|_| kills) else {
            self.person(victim).since = now;
            return Deed::Struck;
        };
        self.halt(victim);
        let person = self.person(victim);
        person.begin(Doing::Down, now, 0);
        (person.clip, person.began) = (dies.animation, now);
        self.order(
            victim,
            Order::Dies {
                by: culprit,
                animation: dies.animation,
            },
        );
        Deed::Killed
    }

    /// `culprit` has struck `victim`, who falls and lies there.
    fn goes_down(&mut self, victim: usize, culprit: u32) {
        let (yaw, now) = (self.falls(victim), self.now);
        let lies = self.some_ms(victim, 131, LIES) as u32;
        self.person(victim).leaves();
        self.lets_go(victim);
        let shows = ["knocked_down", "lying_hurt", "get_up"];
        self.play_all(victim, &shows, lies, (yaw, now));
        self.play_next(victim);
        self.person(victim).of = culprit;
    }

    /// Whoever sees `victim` go down takes fright of `culprit`.
    fn shocks(&mut self, victim: usize, culprit: u32) {
        /// How much of a fright it is close by, for somebody calm.
        const FRIGHT: f32 = 900.0;
        let down = self.body(victim).clone();
        let now = self.now;
        for actor in (0..self.actors.len()).filter(|&actor| actor != victim) {
            let body = self.body(actor);
            let (away, _) = body.way(down.at);
            if away < WITNESSES && self.sees(body, &down) {
                let more = FRIGHT * (1.0 - away / (4.0 * WITNESSES)) * self.temper(actor).takes();
                let person = self.person(actor);
                person.frighten(now, more, crate::state::MOST_FEAR, culprit);
                // It has not shown yet what it thinks of this.
                person.alarm = 0;
                // Whatever it was about to say or to look at is forgotten.
                if self.is_tense(actor) {
                    self.flinches(actor);
                } else if self.doing(actor) == Doing::Act
                    && !self.lies(actor)
                    && !self.cowers_now(actor)
                {
                    self.stand(actor, [0.0, 0.2]);
                }
            }
        }
    }

    /// Whether `actor`, who was struck down, stays on the ground longer: until
    /// somebody has helped it. Alone it gets up only after a long while, and
    /// not while the culprit stands near.
    pub fn stays_down(&mut self, actor: usize) -> bool {
        /// How near (metres) that is, with a weapon and without, and for how
        /// long (ms) at most.
        const NEAR: [f32; 2] = [7.0, 3.5];
        const ALONE: u64 = 130_000;
        const LONGEST: u64 = 260_000;
        const LOOKS_AGAIN: u64 = 1_500;
        let person = self.actors[actor].person;
        let near = (self.body_with(person.of))
            .filter(|of| of.alive)
            .is_some_and(|of| self.body(actor).way(of.at).0 < NEAR[usize::from(!of.dangerous())]);
        let helped = self.is_helped(actor);
        let alone = near || self.now < person.since + ALONE;
        let waits = helped.map_or(alone, |helped| !helped);
        let stays = self.is_down(actor) && waits && self.now < person.since + LONGEST;
        if stays {
            self.person(actor).turn = self.now + LOOKS_AGAIN;
        }
        stays
    }

    /// Somebody who has had a weapon held at them for too long, and by whom.
    fn menaced(&self) -> Option<(usize, u32)> {
        (self.actors.iter().enumerate()).find_map(|(actor, them)| {
            let [since, last] = them.person.menaced;
            let now = last != 0 && self.now.saturating_sub(last) < 200;
            let culprit = self.body_with(them.person.of)?;
            let long = last - since >= MENACES[usize::from(!culprit.hot)];
            (now && long && culprit.leads).then_some((actor, culprit.id))
        })
    }

    /// Whoever saw it best runs to tell of it: one who gets to one of those
    /// it can tell without coming near the culprit, if there is anybody.
    /// Those of the rough sort keep out of such things.
    fn witnessed(&mut self, law: &Law, victim: usize, culprit: u32) {
        /// How many of the nearest who saw it, and of the nearest whom they
        /// can tell, it chooses from.
        const WITNESSES_ASKED: usize = 5;
        const TOLD_ASKED: usize = 2;
        let Some(done) = self.body_with(culprit).cloned() else {
            return;
        };
        let tells = |actor: &usize| {
            let body = self.body(*actor);
            *actor != victim
                && matches!(body.who, Who::Resident(_))
                && body.alive
                && !body.floored
                && self.kind(*actor) != law.sends
                && self.temper(*actor) != Temper::Rough
                && !self.lies(*actor)
                && !self.threatened(*actor)
                && body.way(done.at).0 < WITNESSES
                && self.sees(body, &done)
        };
        let told = |body: &&Body| match body.who {
            Who::Native(at) => {
                let tag = &self.area.natives[at].tag;
                body.alive && law.told.iter().any(|told| told.eq_ignore_ascii_case(tag))
            }
            _ => false,
        };
        let nearest = |to: &Body, mut all: Vec<Body>, count: usize| {
            all.sort_by(|a, b| to.way(a.at).0.total_cmp(&to.way(b.at).0));
            all.truncate(count);
            all
        };
        let told: Vec<Body> = self.bodies.iter().filter(told).cloned().collect();
        let saw = (0..self.actors.len()).filter(tells);
        let saw = saw.map(|actor| self.body(actor).clone()).collect();
        let pairs = (nearest(&done, saw, WITNESSES_ASKED).into_iter()).flat_map(|body| {
            let told = nearest(&body, told.clone(), TOLD_ASKED);
            told.into_iter().map(move |told| (body.clone(), told))
        });
        let best = pairs
            .filter_map(|(body, told)| {
                let witness = self.with_id(body.id)?;
                let front = self.before(&told, &body);
                let passes = !self.keeps_clear(witness, front, &done);
                let long = self.way_left(witness, front).1;
                Some((passes, long, witness, told.id))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let Some((_, _, witness, told)) = best else {
            return;
        };
        let now = self.now;
        self.trouble.stage = Stage::Seen;
        self.trouble.culprit = culprit;
        self.trouble.witness = self.body(witness).id;
        self.trouble.speaker = told;
        self.trouble.last = done.at_floor();
        self.trouble.went = self.trouble.last;
        self.trouble.victim = self.body(victim).id;
        self.trouble.told = false;
        self.halt(witness);
        self.drops(witness);
        self.lets_go(witness);
        let over = self.play(witness, self.book.get("startled"));
        self.voice(witness, "scared");
        self.driven_off(witness);
        let person = self.person(witness);
        person.begin(Doing::Report, now, TELLS_WITHIN);
        person.turn = over;
        person.of = culprit;
        person.backed = now;
    }

    /// Where somebody at `from` stops to tell `told` something: before them,
    /// not behind them.
    fn before(&self, told: &Body, from: &Body) -> [f32; 3] {
        let (sin, cos) = sim_world::math::sin_cos_deg(told.yaw);
        let [x, y, z] = told.at_floor();
        let front = [x + cos * TELLS, y + sin * TELLS, z];
        match self.on_ways(front) {
            true => front,
            false => told.beside(from, TELLS, 0.0),
        }
    }

    /// The witness runs, or makes itself small until the culprit leaves it a
    /// way.
    fn runs_to(&mut self, actor: usize, front: [f32; 3]) {
        if self.looks_now(actor) {
            match (self.safe_way(actor, front), self.cowers_now(actor)) {
                (false, false) => {
                    self.halt(actor);
                    self.play(actor, self.book.family("cower").goes_on);
                }
                (true, true) => self.rest(actor),
                _ => {}
            }
        }
        if !self.cowers_now(actor) {
            self.runs_as(actor, "flee_look");
            self.heads_for(actor, front);
            self.goes_on_to(actor, true);
        }
    }

    /// The witness runs to the one it tells, and tells them.
    pub fn reports(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        let body = self.body(actor).clone();
        let told = (self.body_with(self.trouble.speaker)).filter(|told| told.alive);
        let Some(told) = told.cloned() else {
            return self.stand(actor, [1.0, 3.0]);
        };
        let (away, yaw) = body.way(told.at);
        let listens = self.with_id(told.id);
        let front = self.before(&told, &body);
        match self.trouble.stage {
            Stage::Told => {
                /// So long (ms) before the end of it the one who is told
                /// turns to where it happened.
                const TURNS: u64 = 250;
                self.turn(actor, yaw);
                if let Some(listens) = listens
                    && self.now + TURNS >= self.trouble.until
                {
                    self.person(listens).of = self.trouble.culprit;
                }
                if self.now >= person.turn && person.queue[0] != NONE {
                    self.voice(actor, "scared");
                    self.play_next(actor);
                }
            }
            Stage::Seen if self.now < person.turn => {}
            Stage::Seen if body.way(front).0 < 0.35 || away < TELLS && body.stuck => {
                // Out of breath, it tells what it saw and where.
                self.halt(actor);
                self.queue(actor, &["tell_back"], 0);
                let over = self.play(actor, self.book.get("out_of_breath"));
                self.person(actor).turn = over;
                let tells = self.book.get("tell_back").map_or(0, |clip| clip.ms);
                self.trouble.stage = Stage::Told;
                self.trouble.until = over + u64::from(tells);
                if let Some(listens) = listens {
                    // It changes how it stands halfway.
                    let half = (self.trouble.until - self.now) as u32 / 2;
                    let shows = ["hear_out", "listen", "point_call"];
                    self.play_all(listens, &shows, half, (yaw, u64::MAX));
                    self.person(listens).of = body.id;
                }
            }
            Stage::Seen if !body.stuck && self.now < person.until => self.runs_to(actor, front),
            // It loses heart, or cannot get there.
            _ => {
                self.halt(actor);
                self.stand(actor, [1.0, 3.0]);
            }
        }
    }

    /// `actor`, who has told it, stays beside whom it told for a while, and
    /// looks whether anybody comes.
    fn stays_by(&mut self, actor: usize) {
        /// How long (seconds).
        const STAYS: [f32; 2] = [5.0, 9.0];
        let yaw = self.body(actor).way(self.trouble.last).1;
        let long = self.some_ms(actor, 192, STAYS) as u32;
        self.play_all(actor, &["look_around"], long, (yaw, self.now));
        // It has run already.
        self.person(actor).alarm = FLEES;
    }

    /// Whom the one who is told of a crime, `id`, looks at: whoever tells it,
    /// and for a moment the culprit, when they point there.
    pub fn hears_of_it(&self, id: u32) -> Option<u32> {
        /// From when to when (ms) after it began to tell it, it points.
        const POINTS: std::ops::Range<u64> = 500..1_900;
        let trouble = &self.trouble;
        if trouble.stage != Stage::Told || trouble.speaker != id {
            return None;
        }
        let person = &self.actors[self.with_id(trouble.witness)?].person;
        let tells = self.book.get("tell_back").map(|clip| clip.animation) == Some(person.clip);
        Some(match tells && POINTS.contains(&(self.now - person.began)) {
            true => trouble.culprit,
            false => trouble.witness,
        })
    }

    /// The law's people set out.
    fn sends(&mut self, law: &Law) {
        let officers = self.officers(law);
        if officers.is_empty() {
            return self.settled(law);
        }
        self.trouble.stage = Stage::Hunt;
        self.trouble.until = self.now + SEARCHES;
        let [x, y, _] = self.trouble.last;
        let far = |officer: &&usize| {
            let [ox, oy, _] = self.body(**officer).at;
            flat(ox - x, oy - y)
        };
        let first = (officers.iter()).min_by(|a, b| far(a).total_cmp(&far(b)));
        self.trouble.speaker = first.map_or(self.trouble.speaker, |&first| self.body(first).id);
        for officer in officers {
            self.puts_on_duty(officer);
        }
    }

    /// Where `officer` stands while the speaker talks with `culprit`: a step
    /// behind the speaker and to the right of them, or else to the left.
    fn stands_by(&self, officer: usize, speaker: &Body, culprit: &Body) -> [f32; 3] {
        let (away, out) = culprit.way(speaker.at);
        let (sin, cos) = sim_world::math::sin_cos_deg(out);
        let [x, y, z] = culprit.at_floor();
        let point = |far: f32, side: f32| {
            let aside = side * ASIDE;
            [x + cos * far - sin * aside, y + sin * far + cos * aside, z]
        };
        let far = away.clamp(STOPS - 0.6, STOPS) + BEHIND;
        let sides = [(far, 1.0), (far, -1.0), (far + 1.0, 0.4), (far + 1.0, -0.4)];
        (sides.into_iter())
            .map(|(far, side)| point(far, side))
            .find(|&at| self.on_ways(at) && !self.occupied(officer, at, THERE))
            .unwrap_or(self.body(officer).at_floor())
    }

    /// `officer`, who does not speak, comes to where it stands by, and then
    /// keeps an eye on the culprit. Whether it is there.
    fn backs_up(&mut self, officer: usize, speaker: &Body, culprit: &Body) -> bool {
        let at = self.stands_by(officer, speaker, culprit);
        let body = self.body(officer).clone();
        let left = body.way(at).0;
        // Once it stands there it does not mind a small step of the others.
        let near = if body.goes { THERE } else { 2.0 * THERE };
        if left > near && !body.stuck {
            self.heads_for(officer, at);
            self.goes_on_to(officer, left > RUNS);
            return false;
        }
        self.halt(officer);
        self.turn(officer, body.way(culprit.at).1)
    }

    fn puts_on_duty(&mut self, officer: usize) {
        self.halt(officer);
        self.rest(officer);
        let now = self.now;
        let person = self.person(officer);
        if person.place != NONE {
            person.back = person.place;
        }
        person.leaves();
        person.begin(Doing::Duty, now, 0);
        person.tries = FOLLOWS;
    }

    /// What one of the law's people does while there is trouble.
    pub fn on_duty(&mut self, officer: usize) {
        let alive = |id: u32| self.body_with(id).filter(|body| body.alive).cloned();
        let culprit = alive(self.trouble.culprit);
        let speaker =
            alive(self.trouble.speaker).filter(|speaker| speaker.id != self.body(officer).id);
        match (self.trouble.stage, culprit) {
            (Stage::Hunt, Some(culprit)) => self.hunts(officer, speaker.as_ref(), &culprit),
            (Stage::Talk, Some(culprit)) => {
                let speaks = speaker.is_none();
                let ready = match speaker {
                    Some(speaker) => self.backs_up(officer, &speaker, &culprit),
                    None => {
                        let (_, yaw) = self.body(officer).way(culprit.at);
                        self.turn(officer, yaw)
                    }
                };
                if ready {
                    self.confronts(officer, speaks);
                }
            }
            (Stage::Fight, _) => {}
            _ => self.stand(officer, [1.0, 4.0]),
        }
    }

    /// `officer` stands before the culprit with a hand on the hip. The one who
    /// `speaks` makes a gesture now and then: asks them to their face, or says
    /// whose place this is.
    fn confronts(&mut self, officer: usize, speaks: bool) {
        /// How long (s) between two of these gestures.
        const BETWEEN: [f32; 2] = [4.0, 9.0];
        const GESTURES: [&str; 2] = ["demand", "claim"];
        let person = self.actors[officer].person;
        let stands = self.book.family("hear_out").goes_on;
        let stood = stands.is_some_and(|clip| clip.animation == person.clip);
        if stood && (!speaks || self.now < person.turn) || !stood && self.is_gesturing(officer) {
            return;
        }
        let turn = match stood {
            true => {
                let second = usize::from(self.roll(officer, 174) < 0.5);
                self.play(officer, self.book.get(GESTURES[second]))
            }
            false => {
                self.play(officer, stands);
                self.now + self.some_ms(officer, 134, BETWEEN)
            }
        };
        self.person(officer).turn = turn;
    }

    /// Whether `actor` is in the middle of a clip that plays once.
    fn is_gesturing(&self, actor: usize) -> bool {
        let person = &self.actors[actor].person;
        self.now < person.turn && self.plays_once(actor)
    }

    /// Whether the others of the law's people are where they stand by, or are
    /// not near, or have had time enough to come there.
    fn is_backed_up(&mut self, officer: usize, culprit: &Body) -> bool {
        /// How long (ms) the speaker waits for them, and for how near (metres)
        /// ones.
        const WAITS: u64 = 5_000;
        const NEAR: f32 = 14.0;
        let (now, speaker) = (self.now, self.body(officer).clone());
        let person = self.person(officer);
        if person.turned == 0 {
            person.turned = now;
        }
        now >= person.turned + WAITS
            || (0..self.actors.len())
                .filter(|&other| other != officer && self.doing(other) == Doing::Duty)
                .all(|other| {
                    let body = self.body(other);
                    let at = self.stands_by(other, &speaker, culprit);
                    let (left, away) = (body.way(at).0, body.way(culprit.at).0);
                    left < 2.0 * THERE && !body.goes || away > NEAR
                })
    }

    fn hunts(&mut self, officer: usize, speaker: Option<&Body>, culprit: &Body) {
        /// So much nearer (metres) than the one who was to speak it is the one
        /// who does.
        const NEARER: f32 = 4.0;
        /// From how near (metres) those who do not speak go to where they
        /// stand by.
        const STANDS_BY: f32 = 9.0;
        let body = self.body(officer).clone();
        let person = self.actors[officer].person;
        let (away, yaw) = body.way(culprit.at);
        let looks = away < KNOWS || away < SEES && body.off(yaw).abs() < LOOKS;
        if looks && self.sees(&body, culprit) {
            self.trouble.last = culprit.at_floor();
            self.person(officer).tries = FOLLOWS;
            if let Some(speaker) = speaker {
                if away + NEARER < speaker.way(culprit.at).0 {
                    self.trouble.speaker = body.id;
                } else if away < STANDS_BY {
                    self.backs_up(officer, speaker, culprit);
                    return;
                }
            }
            if away <= STOPS {
                self.halt(officer);
                let ready = self.turn(officer, yaw) && self.is_backed_up(officer, culprit);
                if ready && !culprit.talks && !self.held {
                    self.order(officer, Order::Hail { whom: culprit.id });
                    self.voice(officer, "angry");
                    self.trouble.stage = Stage::Talk;
                    self.trouble.speaker = body.id;
                    self.trouble.until = self.now + BEGINS;
                }
                return;
            }
            self.person(officer).turned = 0;
            let to = culprit.beside(&body, STOPS - 0.6, 0.0);
            return self.goes_to(officer, to, away > RUNS);
        }
        let speaks = speaker.is_none();
        match person.tries {
            FOLLOWS if !speaks && !self.trouble.told && self.sees_to_victim(officer) => {}
            FOLLOWS => self.follows(officer, speaks),
            STOOD if self.now < person.turn => {
                if self.turn(officer, person.yaw) {
                    let looks = self.book.family("look_around").goes_on;
                    if looks.is_some_and(|clip| clip.animation != person.clip) {
                        self.play(officer, looks);
                    }
                }
            }
            STOOD if speaks && !self.trouble.told => match self.bystander(officer) {
                Some(other) => {
                    self.rest(officer);
                    let id = self.body(other).id;
                    let person = self.person(officer);
                    (person.tries, person.of) = (ASKS, id);
                }
                None => self.sets_after(officer),
            },
            STOOD => {
                self.rest(officer);
                if let Some(to) = self.somewhere_near(officer, self.trouble.last) {
                    self.send(officer, to, false);
                }
                self.person(officer).tries = SEEKS;
            }
            ASKS | HEARS | SHOWN => self.asks_about(officer),
            _ if body.goes && !body.stuck => self.goes_on_to(officer, false),
            _ => {
                self.halt(officer);
                self.looks_about(officer);
            }
        }
    }

    /// `officer` goes on to `to`, round whoever is in its way. That may be a
    /// point beside somebody who moves.
    fn goes_to(&mut self, officer: usize, to: [f32; 3], run: bool) {
        /// So far (metres) from where it goes they have moved away.
        const MOVED: f32 = 0.8;
        let [x, y, _] = self.actors[officer].person.to;
        if !self.body(officer).goes || flat(x - to[0], y - to[1]) > MOVED {
            self.heads_for(officer, to);
        }
        self.goes_on_to(officer, run);
    }

    /// `officer` goes to where the culprit was last seen: the one who speaks
    /// to the very spot, the others to one beside it.
    fn follows(&mut self, officer: usize, speaks: bool) {
        /// How near (metres) is there, and how far beside it the others go.
        const NEAR: [f32; 2] = [0.7, 1.6];
        const BESIDE: f32 = 2.4;
        let (body, last) = (self.body(officer).clone(), self.trouble.last);
        let to = self.actors[officer].person.to;
        if !body.goes || flat(to[0] - last[0], to[1] - last[1]) > BESIDE + 0.5 {
            let to = match speaks {
                true => last,
                false => self.beside_point(officer, last, BESIDE),
            };
            if body.way(to).0 >= NEAR[usize::from(speaks)] && !body.stuck {
                return self.goes_to(officer, to, body.way(to).0 > RUNS);
            }
        } else if body.way(to).0 >= NEAR[usize::from(speaks)] && !body.stuck {
            return self.goes_on_to(officer, body.way(to).0 > RUNS);
        }
        self.halt(officer);
        self.looks_about(officer);
    }

    /// A point `far` metres from `point` where nobody stands, on the side that
    /// `officer` comes from if it can be.
    fn beside_point(&self, officer: usize, point: [f32; 3], far: f32) -> [f32; 3] {
        let (_, back) = self.body(officer).way(point);
        [120.0, -120.0, 180.0, 75.0, -75.0, 0.0]
            .map(|round| {
                let (sin, cos) = sim_world::math::sin_cos_deg(back + round);
                [point[0] + cos * far, point[1] + sin * far, point[2]]
            })
            .into_iter()
            .find(|&at| self.on_ways(at) && !self.occupied(officer, at, 0.8))
            .unwrap_or(point)
    }

    /// Whoever was struck down still lies there: `officer` goes and stands
    /// over them. Whether it does.
    fn sees_to_victim(&mut self, officer: usize) -> bool {
        const OVER: f32 = 1.5;
        /// How long (seconds) it stands there before it goes on.
        const STANDS: [f32; 2] = [5.0, 8.0];
        let person = self.actors[officer].person;
        let stands = self.some_ms(officer, 191, STANDS);
        if person.turned != 0 && self.now >= person.turn {
            return false;
        }
        let victim = self.with_id(self.trouble.victim);
        let Some(victim) = victim.filter(|&victim| self.is_fallen(victim)) else {
            return false;
        };
        let (body, lies) = (self.body(officer).clone(), self.body(victim).clone());
        let (away, yaw) = body.way(lies.at);
        if away > OVER + THERE && !body.stuck {
            let to = lies.beside(&body, OVER, 0.0);
            self.goes_to(officer, to, away > RUNS);
            return true;
        }
        self.halt(officer);
        let looks = self
            .book
            .family("hear_out")
            .goes_on
            .map(|clip| clip.animation);
        if self.turn(officer, yaw) && looks != Some(self.actors[officer].person.clip) {
            self.play(officer, self.book.family("hear_out").goes_on);
        }
        if person.turned == 0 {
            let now = self.now;
            let person = self.person(officer);
            (person.turned, person.turn) = (now, now + stands);
        }
        true
    }

    /// Whoever stands near `officer` and can be asked what they saw: the
    /// nearest one.
    fn bystander(&self, officer: usize) -> Option<usize> {
        /// How long (metres) the way to them is at most.
        const NEAR: f32 = 13.0;
        let body = self.body(officer);
        let can = |actor: &usize| {
            let person = &self.actors[*actor].person;
            let who = self.body(*actor);
            let stands = matches!(person.doing, Doing::Stand | Doing::Stay | Doing::Act);
            let own = match who.who {
                Who::Resident(_) => self.kind(*actor) != self.kind(officer),
                Who::Native(_) => self.may_be_held(who),
                _ => false,
            };
            own && stands
                && who.id != self.trouble.witness
                && self.temper(*actor) != Temper::Rough
                && !self.lies(*actor)
                && !(person.doing == Doing::Stay && self.seated(*actor))
                && body.way(who.at).0 < NEAR
        };
        (0..self.actors.len())
            .filter(can)
            .map(|actor| (actor, self.way_left(officer, self.body(actor).at_floor()).1))
            .filter(|(_, long)| *long < NEAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(actor, _)| actor)
    }

    /// `officer` asks somebody where the culprit went, and they show it.
    fn asks_about(&mut self, officer: usize) {
        /// How near (metres) it comes to them.
        const ASKING: f32 = 1.6;
        let person = self.actors[officer].person;
        let body = self.body(officer).clone();
        let other = self.with_id(person.of).filter(|&other| !self.lies(other));
        let Some(other) = other else {
            return self.sets_after(officer);
        };
        let (them, id) = (self.body(other).clone(), body.id);
        let (away, yaw) = body.way(them.at);
        match person.tries {
            ASKS if away > ASKING + THERE && body.stuck || away > 16.0 => self.sets_after(officer),
            ASKS if away > ASKING + THERE => {
                let to = them.beside(&body, ASKING, 0.0);
                self.goes_to(officer, to, away > RUNS);
            }
            ASKS => {
                self.halt(officer);
                if self.turn(officer, yaw) {
                    let over = self.play(officer, self.book.get("demand"));
                    self.voice(officer, "angry");
                    let long = (over - self.now) as u32;
                    self.answers(other, &["listen"], long, (yaw + 180.0, self.now));
                    self.person(other).of = id;
                    let person = self.person(officer);
                    (person.tries, person.turn) = (HEARS, over);
                }
            }
            _ if self.now < person.turn => {}
            HEARS => {
                // It points where it saw them go.
                let shows = them.way(self.trouble.went).1;
                self.answers(other, &["point_call"], 0, (shows, self.now));
                self.person(other).of = self.trouble.culprit;
                self.voice(other, "scared");
                self.play(officer, self.book.family("hear_out").goes_on);
                let points = self.book.get("point_call").map_or(0, |clip| clip.ms);
                let turn = self.now + u64::from(points);
                let person = self.person(officer);
                (person.tries, person.turn) = (SHOWN, turn);
            }
            _ => self.sets_after(officer),
        }
    }

    /// Everybody of the law goes where the culprit was seen to go.
    fn sets_after(&mut self, officer: usize) {
        self.trouble.last = self.trouble.went;
        self.trouble.told = true;
        self.rest(officer);
        self.person(officer).tries = FOLLOWS;
    }

    /// It stands and looks about for a while, and not at a wall.
    fn looks_about(&mut self, officer: usize) {
        self.rest(officer);
        let long = if self.trouble.told {
            [2.0, 4.5]
        } else {
            [1.2, 2.2]
        };
        let looks = self.now + self.some_ms(officer, 132, long);
        let yaw = self.open_view(officer);
        let person = self.person(officer);
        (person.tries, person.turn, person.yaw) = (STOOD, looks, yaw);
    }

    /// One of the area's places round `point`.
    fn somewhere_near(&self, officer: usize, point: [f32; 3]) -> Option<[f32; 3]> {
        let near = |place: &[f32; 3]| flat(place[0] - point[0], place[1] - point[1]) < ROUND;
        let places: Vec<[f32; 3]> = (self.area.places.iter().map(|place| place.at))
            .filter(near)
            .collect();
        let at = (self.roll(officer, 133) * places.len() as f32) as usize;
        places.get(at).map(|&at| floor(&self.level, at))
    }

    /// What has come of the talk.
    fn hears(&mut self, law: &Law, due: bool) {
        let speaker = self.with_id(self.trouble.speaker);
        let Some(speaker) = speaker.filter(|&who| self.body(who).alive) else {
            return self.sends(law);
        };
        if self.body(speaker).talks {
            self.trouble.until = self.now + CHOSEN;
            return;
        }
        // Right after a save is loaded nobody has asked the scripts yet.
        let known = self.now >= self.trouble.until + CHOSEN;
        match self.answers.get(&self.trouble.speaker) {
            _ if !due => {}
            None if !known => {}
            Some(bits) if bits & (PAID | TALKED) != 0 => self.settled(law),
            Some(bits) if bits & REFUSED != 0 => self.fights(law),
            // It never began, or the player has walked away from it.
            _ => self.sends(law),
        }
    }

    /// Whether `officer` sees the culprit, who is alive.
    fn has_in_sight(&self, officer: usize) -> bool {
        let body = self.body(officer);
        (self.body_with(self.trouble.culprit))
            .filter(|culprit| culprit.alive)
            .is_some_and(|culprit| body.way(culprit.at).0 < SEES && self.sees(body, culprit))
    }

    /// The player who attacks one of the law's people. While these look for
    /// somebody, whatever fight they get into is with them.
    fn attacked(&self, law: &Law) -> Option<u32> {
        let wanted = matches!(self.trouble.stage, Stage::Hunt | Stage::Talk);
        (self.officers(law).into_iter()).find_map(|officer| {
            let body = self.body(officer);
            let fights = wanted && !body.talks && body.fights;
            (self.struck_by(officer)).or_else(|| fights.then_some(self.trouble.culprit))
        })
    }

    fn fights(&mut self, law: &Law) {
        self.notes_deed(Deed::Fought, self.trouble.culprit);
        self.trouble.stage = Stage::Fight;
        self.trouble.until = self.now + FIGHTS_ON;
        for officer in self.officers(law) {
            self.puts_on_duty(officer);
            self.order(officer, Order::Hostile(true));
            self.voice(officer, "angry");
        }
    }

    /// It is over. Nobody forgets it soon (`Day::notes_deed`).
    fn settled(&mut self, law: &Law) {
        self.trouble.stage = Stage::Quiet;
        for officer in self.officers(law) {
            self.order(officer, Order::Hostile(false));
            if self.doing(officer) == Doing::Duty {
                // They go off together, to where they were.
                self.halt(officer);
                self.stand(officer, [0.9, 1.7]);
            }
        }
        // Whoever is threatened from now on is threatened anew.
        for them in &mut self.actors {
            them.person.menaced = [0; 2];
        }
    }
}
