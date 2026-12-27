//! How people take what happens to them and near them: somebody brushes past
//! or runs into them, draws a weapon, points it at them, or fights.

use crate::area::Temper;
use crate::book::LEAVES;
use crate::heed::SEES_ARMS;
use crate::plugin::Day;
use crate::stance::RAISED;
use crate::state::{Doing, Load, MOST_FEAR, NONE, NOTHING};
use crate::view::{ARRIVES, Body, Order, Who, flat};

/// Two bodies whose boxes are this near (metres, `Body::apart`) touch: a
/// shoulder brushes past, when they come nearer to each other faster than
/// this (metres a second).
const TOUCH: f32 = 0.8;
const NEARS: f32 = 0.3;
/// How near two of the area's own people are then, who make room for each
/// other.
const TOUCH_OWN: f32 = 0.74;
/// Faster than this toward the other (metres a second), one runs into the
/// other, where at least this part of the speed goes straight at them.
const HARD: f32 = 2.2;
const STRAIGHT: f32 = 0.8;
/// Slower than this nobody is said to move at all.
const MOVES: f32 = 0.6;
/// How long (ms) after one bump the next is noticed.
const NOTICES_AGAIN: u64 = 1_400;
/// Bumps within this time (ms) of each other add up, and from the third on
/// they are too many.
const REMEMBERS: u64 = 20_000;
const TOO_MANY: u8 = 3;
/// How long (ms) after the last of them one still stands up to whoever it
/// was, while they stand this near (metres).
const STANDS_UP: u64 = 8_000;
const STANDS_BY: f32 = 1.8;
/// How often (steps) one looks round for something to be afraid of.
const LOOKS_EVERY: u64 = 8;
/// How far (metres) a fight and a shot worry people.
const SEES_FIGHT: f32 = 16.0;
pub const HEARS: f32 = 22.0;
/// A weapon this near (metres), held at one to this many degrees, is a
/// threat.
const THREATENS: f32 = 3.0;
const AIMED: f32 = 14.0;
/// The same for one held past them, less than this (metres) from the middle.
const PAST: f32 = 0.5;
/// How long (ms) one is threatened before one understands it, by a weapon
/// that has only just come out and by one that has been out for a while, and
/// how long after it is over the next time counts anew.
const TAKES_IN: [u64; 2] = [700, 1_600];
const LETS_GO: u64 = 900;
/// For how long (ms) a weapon that somebody takes out alarms people, and one
/// that they have used.
const NEW: u64 = 12_000;
const USED: u64 = 25_000;
/// How near (metres) somebody comes before one starts, and before one is
/// thrown back.
const STARTLES: f32 = 2.6;
const CLOSE: f32 = 3.6;
/// How long (ms) after one has made room one does so again, when they come
/// quite near, and otherwise.
const BACKS: [u64; 2] = [5_000, 16_000];
/// How long (ms) after that the next time surprises one again.
const STARTLES_AGAIN: u64 = 30_000;
/// How long (ms) after that one is held up again by a weapon that points at
/// one who goes away.
const LETS_WALK: u64 = 8_000;
/// For how long (ms) after a fright somebody goes on watching who gave it.
const WATCHES_ON: u64 = 40_000;
/// How likely one sees somebody with a weapon at each look round.
const SEES_AT_ONCE: f32 = 0.12;
/// Fear from which one keeps away, and from which one runs.
const WARY: f32 = 220.0;
const RUNS: f32 = 560.0;
pub const CALM: f32 = 60.0;
/// How far (metres) a weapon is heard that somebody takes out, how much of a
/// fright that is close by, and how soon (ms) after it people turn to it, who
/// stand beside it and farther off.
const HEARS_DRAWN: f32 = 10.0;
const DRAWN: f32 = 330.0;
const TURNS_TO_IT: [[f32; 2]; 2] = [[60.0, 450.0], [180.0, 1_050.0]];
/// How often one stands frozen for a moment before one runs.
const FREEZES: f32 = 0.5;
/// The clip that pushes somebody, which has an event of that name when the
/// hands meet the other's chest, and how hard (metres a second) they push.
pub const SHOVES: &str = "shove";
const SHOVE: f32 = 3.4;
/// What is heard when they do (`Area::sounds`).
const SHOVED: &str = "shoved";
/// How near (metres) and how well before one (degrees) somebody is whom one
/// can push, and how much farther off they may be once one has begun to.
const PUSHES: [f32; 2] = [1.15, 45.0];
const GETS_OFF: f32 = 0.25;
/// The clip of one who has had enough of somebody: it steps up to them, chest
/// out, and tells them to go.
const THREATENS_BACK: &str = "square_up";

/// How people get away, by `Person::tries`: what the upper body does, and
/// whether they run.
const FLIGHTS: [(&str, bool); 3] = [("flee", true), ("flee_look", true), ("walk_look", false)];
const LOOKS_BACK: u8 = 1;
const WALKS_OFF: u8 = 2;

/// How somebody has shown to be alarmed.
pub const WATCHES: u8 = 1;
pub const FLEES: u8 = 2;

/// The clips one plays, one after the other.
type Shows = &'static [&'static str];

impl Temper {
    /// What one of this temper may show somebody without a weapon whom it
    /// keeps away from and who has come too near.
    fn keeps_off(self) -> &'static [Shows] {
        match self {
            Temper::Timid | Temper::Calm => &[
                &["startled", "back_off"],
                &["back_off"],
                &["startled", "look_around"],
                &["back_off", "wait_crossed"],
            ],
            Temper::Proud | Temper::Rough => &[
                &["glare"],
                &["back_off", "glare"],
                &["startled", "hands_hips"],
                &["wave_off"],
            ],
        }
    }

    /// The fear from which one of this temper stops what it does. The rough
    /// ones look up from it soon, though they hardly fear anything.
    fn looks_up(self) -> f32 {
        WARY * self.takes().min(1.0)
    }

    /// How much of a fright one of this temper takes.
    pub fn takes(self) -> f32 {
        match self {
            Temper::Timid => 1.5,
            Temper::Calm => 1.0,
            Temper::Proud => 0.8,
            Temper::Rough => 0.35,
        }
    }
}

/// Somebody who touches another.
struct Contact {
    id: u32,
    party: bool,
    /// The way to them, from the way the body faces and in the world.
    off: f32,
    yaw: f32,
    hard: bool,
}

impl Day<'_> {
    pub fn react(&mut self, actor: usize) {
        let body = self.body(actor).clone();
        let doing = self.actors[actor].person.doing;
        let companion = body.who == Who::Companion;
        let out_of_it = matches!(doing, Doing::New | Doing::Down | Doing::Duty) || self.lies(actor);
        if !body.alive || body.floored || companion || out_of_it {
            return;
        }
        if let Who::Native(_) = body.who {
            if doing == Doing::Stay && self.may_be_held(&body) {
                self.bumped(actor, &body, true);
            }
            if self.looks_now(actor) && self.may_be_held(&body) {
                self.frights(actor, &body);
                self.native_takes_fright(actor, &body);
            }
            return;
        }
        self.shoves(actor);
        self.utters(actor);
        // Who runs does not stop for somebody in the way.
        if !matches!(doing, Doing::Flee | Doing::Report) {
            self.bumped(actor, &body, false);
        }
        if self.looks_now(actor) {
            self.look_round(actor, &body);
            self.remarks(actor);
        }
    }

    /// Whether one of the game's own characters has nothing to do now but to
    /// stand or to stroll, so that it may stop for a fright.
    pub fn may_be_held(&self, body: &Body) -> bool {
        body.alive && !self.others_wait() && !body.fights && (!body.taken || body.strolls)
    }

    /// One of the game's own characters stays about where it is, whatever
    /// comes.
    fn native_takes_fright(&mut self, actor: usize, body: &Body) {
        let now = self.now;
        let person = self.actors[actor].person;
        let fear = person.fear(now);
        if fear < CALM {
            self.person(actor).alarm = 0;
        }
        if person.doing == Doing::Act || self.is_tense(actor) {
            return;
        }
        let near = (self.shuns(actor))
            .filter(|(of, berth)| {
                let (away, _) = body.way(of.at);
                away < *berth && self.shows_again(actor, away)
            })
            .map(|(of, _)| of.id);
        let bold = self.temper(actor) == Temper::Rough;
        let wary = fear >= self.temper(actor).looks_up();
        let danger = self.feared(actor).is_some_and(Body::dangerous);
        if (wary || near.is_some() || danger) && self.on_guard(actor) {
            return;
        }
        let (families, alarm): (&[&str], u8) = match near {
            _ if wary && bold && person.alarm < WATCHES => (&["glare"], WATCHES),
            _ if fear >= RUNS && !bold && person.alarm < FLEES => (&["startled", "cower"], FLEES),
            _ if wary && person.alarm < WATCHES => (&["startled", "look_around"], WATCHES),
            Some(_) => (&["back_off", "hands_hips"], person.alarm),
            // Nobody strolls on past a drawn weapon.
            None if danger && now < person.backed + WATCHES_ON => (&["wait_crossed"], person.alarm),
            None => {
                if !self.minds(actor) {
                    self.stays_to_look(actor);
                }
                return;
            }
        };
        let backed = if near.is_some() || alarm != person.alarm {
            now
        } else {
            person.backed
        };
        let of = near.unwrap_or(person.of);
        let of = self.body_with(of);
        let (of, yaw) = of.map_or((person.of, body.yaw), |of| (of.id, body.way(of.at).1));
        let long = if backed == now {
            [3.0, 6.0]
        } else {
            [8.0, 14.0]
        };
        let loops = self.some_ms(actor, 66, long) as u32;
        self.play_all(actor, families, loops, (yaw, u64::MAX));
        let person = self.person(actor);
        person.alarm = alarm;
        person.of = of;
        person.backed = backed;
    }

    /// The body `actor` shoves is pushed when the hands reach it. Nobody
    /// shoves the air: once they have stepped back, it does what comes next.
    fn shoves(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        let shoves = (self.book.get(SHOVES)).filter(|clip| clip.animation == person.clip);
        let Some(meets) = shoves.and_then(|clip| clip.when(&[SHOVES])) else {
            return;
        };
        if self.now >= person.began + u64::from(meets) + self.msec {
            return;
        }
        let from = self.body(actor);
        let whom = (self.bodies.iter()).position(|other| other.id == person.of);
        let whom = whom.filter(|&whom| self.can_push(from, self.bodies[whom].at, GETS_OFF));
        let Some(whom) = whom else {
            if !self.play_next(actor) {
                self.rest(actor);
            }
            return;
        };
        if self.passes(actor, meets) {
            let (_, yaw) = from.way(self.bodies[whom].at);
            let (sin, cos) = sim_world::math::sin_cos_deg(yaw);
            self.orders
                .push((whom, Order::Push([cos * SHOVE, sin * SHOVE])));
            self.sound(actor, SHOVED);
        }
    }

    /// Whether `body` reaches somebody at `point` with its hands to push them,
    /// who may be so much `farther` (metres) off.
    fn can_push(&self, body: &Body, point: [f32; 3], farther: f32) -> bool {
        let (away, yaw) = body.way(point);
        let [near, round] = PUSHES;
        away < near + farther && body.off(yaw).abs() < round
    }

    /// Whether the clip that `actor` plays once passes `ms` in this step.
    fn passes(&self, actor: usize, ms: u32) -> bool {
        let person = &self.actors[actor].person;
        if !self.plays_once(actor) {
            return false;
        }
        let at = person.began + u64::from(ms);
        (at..at + self.msec).contains(&self.now)
    }

    /// It is heard when it laughs or sighs, in its own voice.
    fn utters(&mut self, actor: usize) {
        let person = &self.actors[actor].person;
        let Some(clip) = self.book.played_by(person.clip) else {
            return;
        };
        let now = (clip.events.iter()).find(|(ms, _)| self.passes(actor, *ms));
        if let Some((_, event)) = now {
            self.voice(actor, event);
        }
    }

    fn contact(&self, body: &Body) -> Option<Contact> {
        let near = (self.bodies.iter())
            .filter(|other| other.id != body.id && other.alive)
            // Who only turns or makes room at their own place brushes nobody.
            .filter(|other| other.party || other.goes)
            .map(|other| (other, body.way(other.at)))
            .filter(|(other, (away, _))| match other.party {
                true => body.apart(other) < TOUCH,
                false => *away < TOUCH_OWN,
            })
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let (other, (_, yaw)) = near?;
        let (sin, cos) = sim_world::math::sin_cos_deg(yaw);
        let toward = |speed: [f32; 2]| speed[0] * cos + speed[1] * sin;
        let closing = toward(body.speed) - toward(other.speed);
        let [x, y] = other.speed;
        let speed = flat(x, y);
        // Whoever goes past brushes the shoulder. Whoever comes straight on
        // runs into it.
        let hard = other.party && closing > HARD && toward(other.speed) < -STRAIGHT * speed;
        let nears = !other.party || closing > NEARS;
        (hard || speed > MOVES && nears).then(|| Contact {
            id: other.id,
            party: other.party,
            off: body.off(yaw),
            yaw,
            hard,
        })
    }

    fn bumped(&mut self, actor: usize, body: &Body, native: bool) {
        let now = self.now;
        let person = self.actors[actor].person;
        let since = now.saturating_sub(person.bumped);
        if person.bumped != 0 && since < NOTICES_AGAIN {
            return;
        }
        let seated = person.doing == Doing::Stay && self.seated(actor);
        // Whoever sits or leans there is not in anybody's way.
        let contact = (self.contact(body)).filter(|contact| contact.hard || !seated);
        let Some(contact) = contact else {
            return;
        };
        let bumps = match contact.party {
            true if since < REMEMBERS => person.bumps.saturating_add(1),
            true => 1,
            false => person.bumps,
        };
        let person = self.person(actor);
        person.bumped = now;
        person.bumps = bumps;
        if contact.party {
            person.of = contact.id;
        }
        if !contact.party && self.roll(actor, 61) > 0.35 {
            return;
        }
        // To run into somebody twice is as bad as three brushes.
        let counts = bumps + u8::from(contact.hard && bumps > 1);
        match () {
            () if native => self.brushed(actor, &contact),
            () if counts >= TOO_MANY => {
                self.has_enough(actor, &contact, bumps > TOO_MANY);
                let person = self.person(actor);
                person.bumps = person.bumps.max(TOO_MANY);
            }
            () if contact.hard => self.stumbles(actor, &contact, seated),
            () => self.brushed(actor, &contact),
        }
        if contact.party && !native && (contact.hard || bumps > 1) {
            self.side_with_it(actor, contact.id, bumps);
        }
    }

    /// Whether it has made itself small in a fright.
    pub fn cowers_now(&self, actor: usize) -> bool {
        let clip = self.actors[actor].person.clip;
        (self.book.family("cower").goes_on).is_some_and(|cower| cower.animation == clip)
    }

    /// Whether it sits, lies or leans.
    pub fn seated(&self, actor: usize) -> bool {
        self.activity(actor).is_some_and(|does| does.seated)
    }

    /// Plays `families` to whoever stands toward `yaw` (`Day::play_all`).
    /// Whoever sits, lies, leans or cowers gets up first, and food that one
    /// has in the hand falls.
    pub fn answers(&mut self, actor: usize, families: &[&str], loop_ms: u32, toward: (f32, u64)) {
        let sits = (self.doing(actor) == Doing::Stay && self.seated(actor))
            .then(|| self.activity(actor)?.clips.first().cloned())
            .flatten();
        let low = sits.or_else(|| self.cowers_now(actor).then(|| "cower".to_owned()));
        let up = low.and_then(|name| self.book.family(&name).end.cloned());
        if self.has_food(actor) {
            self.lets_go(actor);
        }
        // What stands on the counter is put there by the clip.
        let puts = up.as_ref().is_some_and(|up| up.when(&LEAVES).is_some());
        let puts = puts && self.stays_here(actor).is_some();
        let keeps = self.actors[actor].person.keeps;
        if puts {
            self.person(actor).keeps = NOTHING;
        }
        self.play_all(actor, families, loop_ms, toward);
        if puts {
            self.person(actor).keeps = keeps;
        }
        if let Some(up) = up {
            let person = self.person(actor);
            person.queue.rotate_right(1);
            person.queue[0] = up.animation;
            person.until += u64::from(up.ms);
        }
    }

    /// The shoulder gives way and the eyes follow, without leaving what it
    /// does.
    fn brushed(&mut self, actor: usize, contact: &Contact) {
        let side = if contact.off > 0.0 { "l" } else { "r" };
        let doing = self.actors[actor].person.doing;
        let over = matches!(doing, Doing::Walk);
        let name = format!("brushed_{side}{}", if over { "_over" } else { "" });
        if over && self.carries_as(actor).is_some() {
            return;
        }
        let clip = self.book.get(&name).cloned();
        if matches!(doing, Doing::Walk | Doing::Stand | Doing::Stay) {
            let over = self.play(actor, clip.as_ref());
            if doing == Doing::Stay {
                self.person(actor).turn = over;
            }
        }
    }

    /// It is thrown a step to the other side, and says what it thinks of
    /// that. Whoever sits or leans is not thrown, but gets up to say it.
    fn stumbles(&mut self, actor: usize, contact: &Contact, seated: bool) {
        let stumble = match contact.off {
            off if off.abs() < 50.0 => "stumble_back",
            off if off.abs() > 130.0 => "stumble_fwd",
            off if off > 0.0 => "stumble_r",
            _ => "stumble_l",
        };
        // One does not wave what one has in the hand.
        let keeps = self.actors[actor].person.keeps != NOTHING;
        let full = keeps && !self.has_food(actor) && self.stays_here(actor).is_none();
        /// How long it looks at them, or round, when that is what it does.
        const LOOKS_MS: u32 = 1_800;
        let shows = match self.temper(actor) {
            _ if full => ["glare"; 3],
            Temper::Timid => ["back_off", "look_around", "back_off"],
            Temper::Rough => ["glare", "hands_hips", "glare"],
            Temper::Proud => ["wave_off", "glare", "hands_hips"],
            Temper::Calm => ["dust_off", "look_around", "dust_off"],
        };
        // Another time it shows something else.
        let nth = self.body(actor).id as usize + usize::from(self.actors[actor].person.bumps);
        let after = shows[nth % shows.len()];
        let turns = self.now + 700;
        let families = [stumble, after];
        let families = if seated {
            &families[1..]
        } else {
            &families[..]
        };
        self.answers(actor, families, LOOKS_MS, (contact.yaw, turns));
        self.voice(actor, if seated { "annoyed" } else { "hurt" });
    }

    /// Once too often: what it does now depends on who it is, and on whether
    /// it has done that before (`again`).
    fn has_enough(&mut self, actor: usize, contact: &Contact, again: bool) {
        /// How long (ms) it keeps its eyes on them after that.
        const STARES: u32 = 2_500;
        let toward = (contact.yaw, self.now);
        let temper = self.temper(actor);
        let body = self.body(actor);
        let whom = self.body_with(contact.id).map(|whom| whom.at);
        let sits = self.doing(actor) == Doing::Stay && self.seated(actor);
        let pushes = !sits && whom.is_some_and(|whom| self.can_push(body, whom, 0.0));
        match temper {
            Temper::Rough | Temper::Proud if again => {
                self.answers(actor, &[THREATENS_BACK, "wait_crossed"], STARES, toward);
            }
            Temper::Rough if pushes => self.answers(actor, &[SHOVES, "glare"], 0, toward),
            Temper::Rough => self.answers(actor, &["wave_off", "glare"], 0, toward),
            Temper::Proud => self.answers(actor, &["argue_a"], 4_200, toward),
            Temper::Calm => self.answers(actor, &["wave_off", "back_off"], 0, toward),
            Temper::Timid => {
                self.answers(actor, &["startled", "back_off"], 0, toward);
                self.lets_go(actor);
            }
        }
        if !self.says(actor, "bumped") {
            self.voice(actor, "annoyed");
        }
        if matches!(temper, Temper::Calm | Temper::Timid) {
            let now = self.now;
            let person = self.person(actor);
            person.bumps = 1;
            person.leaves();
            person.frighten(now, CALM * 2.0, WARY - 1.0, contact.id);
        }
    }

    /// Whoever has had enough of somebody stays turned to them for as long as
    /// they stand there. Whether it does.
    pub fn stands_up(&mut self, actor: usize) -> bool {
        const SHOWS: &[Shows] = &[&["hands_hips"], &["glare"], &["wait_crossed"]];
        let (person, body) = (self.actors[actor].person, self.body(actor));
        let of = (self.body_with(person.of))
            .filter(|of| of.party && of.alive && !of.dangerous())
            .map(|of| body.way(of.at))
            .filter(|(away, _)| *away < STANDS_BY);
        let bold = matches!(self.temper(actor), Temper::Rough | Temper::Proud)
            && matches!(body.who, Who::Resident(_));
        let Some((_, yaw)) = of.filter(|_| bold && person.bumps >= TOO_MANY) else {
            return false;
        };
        if self.now >= person.bumped + STANDS_UP {
            return false;
        }
        let loops = self.some_ms(actor, 190, [2.5, 5.0]) as u32;
        self.play_all(actor, self.unlike(actor, SHOWS), loops, (yaw, self.now));
        true
    }

    /// Whether `actor` gets up with the clip that it plays, or has just done
    /// so.
    pub fn rises_now(&self, actor: usize) -> bool {
        let clip = self.book.played_by(self.actors[actor].person.clip);
        self.plays_once(actor) && clip.is_some_and(|clip| clip.name.ends_with("_end"))
    }

    /// Those who stand beside `actor` turn to `whom`, who has run into it so
    /// many times: the friends of a rough one at once, and from the second
    /// time on whoever has nothing else to do.
    fn side_with_it(&mut self, actor: usize, whom: u32, bumps: u8) {
        const SHOWS: [Shows; 3] = [&["glare"], &["hands_hips"], &["glare", "hands_hips"]];
        /// How near (metres) the friends are, and the others, and how soon
        /// (seconds) they do it.
        const BESIDE: [f32; 2] = [4.0, 2.6];
        const SOON: [f32; 2] = [0.4, 1.3];
        /// How long (ms) they watch them after each time.
        const WATCH: u32 = 2_300;
        let nth = usize::from(bumps.max(1)).min(SHOWS.len());
        let (body, kind) = (self.body(actor).clone(), self.kind(actor));
        let rough = |who: usize| self.temper(who) == Temper::Rough;
        let shows = |other: usize| -> Option<Shows> {
            let away = body.way(self.body(other).at).0;
            let resident = matches!(self.body(other).who, Who::Resident(_));
            if !resident || !matches!(self.doing(other), Doing::Stay | Doing::Stand) {
                return None;
            }
            if rough(actor) && rough(other) && self.kind(other) == kind && away < BESIDE[0] {
                return Some(SHOWS[nth - 1]);
            }
            let idle = !self.seated(other) && !self.works(other) && !self.has_food(other);
            (bumps > 1 && idle && away < BESIDE[1]).then_some(match self.temper(other) {
                Temper::Timid | Temper::Calm => &["back_off"],
                Temper::Proud | Temper::Rough => &["glare"],
            })
        };
        let beside: Vec<(usize, Shows)> = (self.others(actor))
            .filter_map(|other| Some((other, shows(other)?)))
            .collect();
        let Some(whom) = self.body_with(whom).map(|whom| whom.at) else {
            return;
        };
        for (other, shows) in beside {
            let yaw = self.body(other).way(whom).1;
            let soon = self.now + self.some_ms(other, 189, SOON);
            self.answers(other, shows, WATCH * nth as u32, (yaw, self.now));
            self.person(other).turn = soon;
        }
    }

    /// What there is to be afraid of, and what it does about it.
    fn look_round(&mut self, actor: usize, body: &Body) {
        let threat = self.frights(actor, body);
        if threat.is_none() && self.makes_room(actor, body) {
            return;
        }
        let fear = self.actors[actor].person.fear(self.now);
        if fear < CALM {
            self.person(actor).alarm = 0;
        } else {
            self.takes_fright(actor, fear, threat);
        }
        self.minds(actor);
    }

    /// Whether it is long enough ago that `actor` showed that it does not
    /// like how near somebody is, who is `away` metres off now.
    fn shows_again(&self, actor: usize, away: f32) -> bool {
        let backed = self.actors[actor].person.backed;
        backed == 0 || self.now >= backed + BACKS[usize::from(away > STARTLES)]
    }

    /// `actor` leaves what it does in a fright, and shows it to whoever
    /// stands toward `yaw`.
    fn shows_fright(
        &mut self,
        actor: usize,
        shows: &[&str],
        loops: [f32; 2],
        (of, yaw): (u32, f32),
    ) {
        self.driven_off(actor);
        self.lets_go(actor);
        let (now, loops) = (self.now, self.some_ms(actor, 67, loops) as u32);
        let person = self.person(actor);
        person.backed = now;
        person.alarm = person.alarm.max(WATCHES);
        person.of = of;
        self.play_all(actor, shows, loops, (yaw, now));
    }

    /// Somebody it keeps away from has come too near: it stops what it does,
    /// steps back from them, and goes elsewhere.
    fn makes_room(&mut self, actor: usize, body: &Body) -> bool {
        let person = self.actors[actor].person;
        let idle = matches!(
            person.doing,
            Doing::Stand | Doing::Stay | Doing::Settle | Doing::Walk
        );
        let near = self.shuns(actor).and_then(|(of, berth)| {
            let (away, yaw) = body.way(of.at);
            (idle && away < berth).then_some((of.id, of.dangerous(), away, yaw))
        });
        let Some((of, armed, away, yaw)) = near else {
            return false;
        };
        let sits = person.doing == Doing::Stay && self.seated(actor);
        // Nobody gets up for one who only comes by.
        if sits && !armed || !self.shows_again(actor, away) {
            return false;
        }
        let (sin, cos) = sim_world::math::sin_cos_deg(yaw);
        let toward = body.speed[0] * cos + body.speed[1] * sin;
        if person.doing == Doing::Walk && toward < -0.3 {
            // It is on its way from them.
            return false;
        }
        // Not everybody sees it at once.
        if away > STARTLES && self.roll(actor, 161) > SEES_AT_ONCE {
            return false;
        }
        if armed && self.on_guard(actor) {
            return true;
        }
        if sits {
            self.get_up(actor);
            return true;
        }
        // It is startled only the first time, and after that it only goes out
        // of the way.
        if person.backed != 0 && self.now < person.backed + STARTLES_AGAIN {
            self.driven_off(actor);
            self.lets_go(actor);
            let now = self.now;
            let person = self.person(actor);
            (person.backed, person.of) = (now, of);
            self.slips_away(actor);
            return true;
        }
        let shows = self.unlike(actor, self.temper(actor).keeps_off());
        self.shows_fright(actor, shows, [0.8, 2.2], (of, yaw));
        true
    }

    /// One of `choices` that `actor` has not shown last and that nobody near
    /// it shows just now.
    fn unlike(&self, actor: usize, choices: &[Shows]) -> Shows {
        /// How far (metres) one sees that others do the same.
        const NEAR: f32 = 12.0;
        let body = self.body(actor);
        let shown = |shows: &Shows| {
            let clips: Vec<u16> = (shows.iter())
                .flat_map(|family| self.book.family(family).parts())
                .map(|clip| clip.animation)
                .collect();
            self.actors.iter().enumerate().any(|(other, them)| {
                (other == actor || them.person.doing == Doing::Act)
                    && body.way(self.body(other).at).0 < NEAR
                    && (them.person.queue.iter().chain([&them.person.clip]))
                        .any(|clip| *clip != NONE && clips.contains(clip))
            })
        };
        let first = (self.roll(actor, 162) * choices.len() as f32) as usize;
        let mut turned = (choices.iter().cycle())
            .skip(first.min(choices.len() - 1))
            .take(choices.len());
        let any = turned.clone().next().copied().unwrap_or(&[]);
        turned.find(|shows| !shown(shows)).copied().unwrap_or(any)
    }

    /// It stands and keeps an eye on whom it is afraid of, says something
    /// about it to whoever stands beside it, or goes farther away.
    pub fn watches(&mut self, actor: usize) -> bool {
        /// How often one speaks to the next one.
        const SPEAKS: f32 = 0.5;
        const SAYS: &[Shows] = &[&["talk_c"], &["listen"], &["talk_b"]];
        let of = (self.shuns(actor).map(|(of, _)| of)).or_else(|| self.feared(actor));
        let Some(of) = of else {
            return false;
        };
        let (of, yaw) = (of.id, self.body(actor).way(of.at).1);
        if self.on_guard(actor) || self.draws_back(actor) {
            return true;
        }
        let beside = (self.stands_beside(actor)).filter(|_| self.roll(actor, 168) < SPEAKS);
        let choices: &[Shows] = match self.temper(actor) {
            _ if beside.is_some() => SAYS,
            Temper::Timid => &[&["back_off"], &["look_around"], &["cower"]],
            Temper::Calm => &[
                &["wait_crossed"],
                &["look_around"],
                &["back_off"],
                &["listen"],
            ],
            Temper::Proud | Temper::Rough => {
                &[&["hands_hips"], &["glare", "wait_crossed"], &["point_call"]]
            }
        };
        let shows = self.unlike(actor, choices);
        let loops = self.some_ms(actor, 163, [4.0, 9.0]) as u32;
        self.person(actor).of = of;
        self.play_all(actor, shows, loops, (beside.unwrap_or(yaw), self.now));
        true
    }

    /// The way to somebody who stands right beside `actor` with nothing to
    /// do.
    fn stands_beside(&self, actor: usize) -> Option<f32> {
        /// How near (metres).
        const NEAR: f32 = 3.0;
        let body = self.body(actor);
        (0..self.actors.len())
            .filter(|&other| {
                other != actor && matches!(self.doing(other), Doing::Act | Doing::Stand)
            })
            .filter(|&other| !self.lies(other) && !self.cowers_now(other))
            .map(|other| body.way(self.body(other).at))
            .filter(|(away, _)| *away < NEAR)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, yaw)| yaw)
    }

    /// Notes when one of the players or of their companions takes a weapon
    /// out, which is heard, and when they last used one. For a while after
    /// that their weapons alarm people (`Body::hot`).
    pub fn notes_arms(&mut self) {
        /// How long (ms) after the last note of it the next one is made.
        const NOTES: u64 = 500;
        let now = self.now;
        let party = (self.bodies.iter()).filter(|body| body.party && body.alive);
        let armed = party.clone().filter(|body| body.armed);
        let count = armed.clone().count() as u8;
        let who = armed.max_by_key(|body| body.leads).map(|body| body.id);
        let fired = |body: &Body| body.fired != 0 && now.saturating_sub(body.fired) <= self.msec;
        let rages = { party }.any(|body| body.strikes || body.casts || body.fights || fired(body));
        let trouble = &mut self.trouble;
        if let Some(who) = who.filter(|_| count > trouble.arms) {
            (trouble.drew, trouble.drawn) = (who, now);
        }
        trouble.arms = count;
        if rages && now >= trouble.raged + NOTES {
            trouble.raged = now;
        }
        let lately = |when: u64, long: u64| when != 0 && now < when + long;
        let hot = lately(trouble.drawn, NEW) || lately(trouble.raged, USED);
        for body in self.bodies.iter_mut().filter(|body| body.party) {
            body.hot = hot;
        }
    }

    /// Takes in what there is to be afraid of, and says who threatens it,
    /// which way they are, and how far.
    fn frights(&mut self, actor: usize, body: &Body) -> Option<(u32, f32, f32)> {
        let now = self.now;
        let takes = self.temper(actor).takes();
        let every = LOOKS_EVERY as f32 * self.dt;
        let (mut threat, mut noise) = (None, false);
        let menaced = self.actors[actor].person.menaced;
        let mut frights: Vec<(f32, f32, u32)> = Vec::new();
        let looked = now.saturating_sub((every * 1000.0) as u64);
        let drew = self.body_with(self.trouble.drew);
        let far = drew.is_some_and(|drew| body.way(drew.at).0 > CLOSE);
        let [soon, late] = TURNS_TO_IT[usize::from(far)];
        let slow = sim_core::rng::hashed(self.trouble.drawn, body.id, 164);
        let turns = self.trouble.drawn + (soon + (late - soon) * slow) as u64;
        let hears = self.trouble.drawn != 0 && turns > looked && turns <= now;
        for other in self.bodies.iter().filter(|other| other.id != body.id) {
            let (away, yaw) = body.way(other.at);
            if away > HEARS || !other.alive {
                continue;
            }
            if hears && other.id == self.trouble.drew && away < HEARS_DRAWN {
                let near = 1.0 - away / (HEARS_DRAWN * 1.25);
                frights.push((DRAWN * near, RUNS - 60.0, other.id));
            }
            if other.loud > looked {
                noise = true;
                let near = 1.0 - away / (HEARS * 1.25);
                frights.push((520.0 * near, MOST_FEAR, other.id));
            }
            let aims = other.leads
                && other.armed
                && !other.talks
                && away < THREATENS
                && other.aims_at(body, AIMED, PAST);
            // One that has been out for a while alarms only those at whom it
            // is held on and on.
            let slow = TAKES_IN[usize::from(!other.hot)];
            let held = now.saturating_sub(menaced[1]) <= LETS_GO && now >= menaced[0] + slow;
            let alarms = other.party && other.armed && away < SEES_ARMS;
            let arms = alarms && (other.hot || aims);
            let fight = other.fights && away < SEES_FIGHT;
            if !(arms || fight) || !self.sees(body, other) {
                continue;
            }
            if aims && threat.is_none_or(|((_, _, nearest), _)| away < nearest) {
                threat = Some(((other.id, yaw, away), held));
            }
            if arms && (other.hot || held) {
                let near = 1.0 - away / SEES_ARMS;
                let most = if aims { RUNS - 20.0 } else { RUNS - 120.0 };
                frights.push((340.0 * every * near.max(0.25), most, other.id));
            }
            if fight {
                let near = 1.0 - away / SEES_FIGHT;
                frights.push((420.0 * every * near, MOST_FEAR, other.id));
            }
        }
        // Those who run make others run.
        let of = self.actors[actor].person.of;
        for other in &self.actors {
            let runs = other.person.doing == Doing::Flee;
            if runs && body.way(self.bodies[other.body].at).0 < 6.0 {
                frights.push((260.0 * every, RUNS + 60.0, other.person.of));
            }
        }
        let person = self.person(actor);
        for (more, most, whom) in frights {
            person.frighten(now, more * takes, most, whom);
        }
        // Another blow is something new, though it has been on its guard.
        if noise && person.alarm == WATCHES && now >= person.backed + BACKS[0] {
            person.alarm = 0;
        }
        if let Some(((whom, ..), _)) = threat {
            if now.saturating_sub(person.menaced[1]) > LETS_GO {
                person.menaced[0] = now;
            }
            person.menaced[1] = now;
            person.of = whom;
        }
        if person.fear(now) < CALM {
            person.of = of;
        }
        threat.filter(|(_, held)| *held).map(|(threat, _)| threat)
    }

    pub fn sees(&self, body: &Body, other: &Body) -> bool {
        self.sees_point(body, other.at_floor())
    }

    /// Whether `body` sees somebody who stands at `point` of the floor.
    pub fn sees_point(&self, body: &Body, point: [f32; 3]) -> bool {
        const EYES: f32 = 1.55;
        let eyes =
            |[x, y, z]: [f32; 3]| sim_world::math::scale([x, y, z + EYES], 1.0 / collision::UNIT);
        self.level.sees(None, eyes(body.at_floor()), eyes(point))
    }

    fn takes_fright(&mut self, actor: usize, fear: f32, threat: Option<(u32, f32, f32)>) {
        /// With so little more fear than one looks up with, one stays seated:
        /// it would be gone by the time one stands.
        const FADES: f32 = 70.0;
        let now = self.now;
        let person = self.actors[actor].person;
        let temper = self.temper(actor);
        let on = |name: &str| {
            (self.book.family(name).goes_on).is_some_and(|clip| clip.animation == person.clip)
        };
        // Who has the hands up keeps them there while the weapon is out.
        let cowers = on("cower") && fear > WARY * 0.7 && !self.dares(actor);
        if cowers || (self.holds_up(actor) && threat.is_some()) {
            self.person(actor).turn = now + 900;
            return;
        }
        let bent = person.doing == Doing::Report && threat.is_none();
        let runs = matches!(person.doing, Doing::Flee | Doing::Leave);
        let small = person.doing == Doing::Act && on("cower");
        if bent || runs || small || self.takes_it_in(actor) {
            return;
        }
        // Who sits, lies or leans gets up first.
        let wary = fear >= temper.looks_up() && person.alarm < WATCHES;
        let moved = threat.is_some() || wary || fear >= RUNS && person.alarm < FLEES;
        if moved && person.doing == Doing::Stay && self.seated(actor) {
            if self.on_guard(actor) {
                return self.voice(actor, "scared");
            }
            if threat.is_some() || fear >= temper.looks_up() + FADES {
                self.jumps_up(actor);
            }
            return;
        }
        let bold = temper == Temper::Rough;
        let tense = self.is_tense(actor);
        if fear >= RUNS && !(bold && fear < 900.0) {
            let of = self.body_with(person.of);
            let way = of.map(|of| self.body(actor).way(of.at));
            let first = person.alarm < WATCHES && person.doing != Doing::Act && !tense;
            if let Some((away, yaw)) = way
                && first
                && away < CLOSE
            {
                // It is thrown back first.
                self.driven_off(actor);
                self.person(actor).alarm = WATCHES;
                self.play_all(actor, &["stumble_back"], 0, (yaw, now));
                return self.voice(actor, "scared");
            }
            // Some cannot move for a moment.
            if first && self.roll(actor, 60) < FREEZES && self.on_guard(actor) {
                return self.voice(actor, "scared");
            }
            if person.alarm < FLEES {
                self.person(actor).alarm = FLEES;
                self.run_away(actor);
            }
            return;
        }
        let busy = person.doing == Doing::Act && (person.alarm >= WATCHES || self.rises_now(actor));
        let goes = person.doing == Doing::Walk && now < person.backed + LETS_WALK;
        // Nobody stares at one who has just struck somebody down.
        let struck = bold && self.sees_fallen(actor);
        if let Some((of, yaw, _)) = threat
            && !(busy || goes)
        {
            if bold && self.on_guard(actor) {
                return;
            }
            let shows = match bold {
                true if struck => "back_off",
                true => "glare",
                false => RAISED,
            };
            self.shows_fright(actor, &[shows], [1.4, 1.4], (of, yaw));
            if tense {
                // Its hands are nearly there already.
                self.person(actor).queue.rotate_left(1);
            }
            return self.voice(actor, "scared");
        }
        if wary && !busy {
            if self.on_guard(actor) {
                return;
            }
            let of = self.body_with(person.of);
            let yaw = of.map_or(person.yaw, |of| self.body(actor).way(of.at).1);
            let near = of.is_some_and(|of| self.body(actor).way(of.at).0 < CLOSE);
            let choices: &[Shows] = match (bold, near) {
                (true, _) if struck => &[&["startled", "back_off"], &["back_off"]],
                (true, true) => &[&["startled", "back_off"], &["back_off", "glare"]],
                (true, false) => &[
                    &["startled", "back_off"],
                    &["back_off", "hands_hips"],
                    &["glare"],
                ],
                _ => &[
                    &["startled", "back_off"],
                    &["startled", "look_around"],
                    &["back_off"],
                ],
            };
            let shows = self.unlike(actor, choices);
            self.shows_fright(actor, shows, [1.0, 2.5], (person.of, yaw));
        }
    }

    /// Whether `actor` dares to look up again: the worst is over for a while.
    pub fn dares(&self, actor: usize) -> bool {
        const LESS: f32 = 200.0;
        let worst = MOST_FEAR - LESS * self.temper(actor).takes();
        self.actors[actor].person.fear(self.now) < worst
    }

    /// Whoever was struck down goes off slowly once they are on their feet,
    /// and rests for the next minutes.
    pub fn gets_away(&mut self, actor: usize) {
        /// How long (seconds) they feel it.
        const FEELS: [f32; 2] = [420.0, 700.0];
        /// So many per cent slower they are.
        const SLOWER: i16 = 35;
        let (now, feels) = (self.now, self.some_ms(actor, 165, FEELS));
        let person = self.person(actor);
        let of = person.of;
        person.frighten(now, MOST_FEAR, RUNS + 60.0, of);
        person.alarm = FLEES;
        person.hurt = now + feels;
        let until = person.hurt;
        self.order(actor, Order::Slowed { by: SLOWER, until });
        self.stand(actor, [0.2, 0.6]);
    }

    /// It runs to where it feels safe, or freezes where it is.
    fn run_away(&mut self, actor: usize) {
        self.voice(actor, "scared");
        self.drops(actor);
        self.lets_go(actor);
        let now = self.now;
        self.driven_off(actor);
        self.person(actor).backed = now;
        let freezes = self.temper(actor) == Temper::Timid && self.roll(actor, 63) < 0.3;
        let to = (!freezes).then(|| self.way_from_it(actor)).flatten();
        let Some(to) = to else {
            return self.cowers(actor);
        };
        self.goes_off(actor, to, self.flight(actor));
    }

    /// `actor`, who keeps away from somebody with a weapon, goes to `to`: the
    /// timid at a run, and others at a brisk walk. Whether it is one who does.
    pub fn hurries_off(&mut self, actor: usize, to: [f32; 3]) -> bool {
        let armed = self.shuns(actor).is_some_and(|(of, _)| of.dangerous());
        let free = self.actors[actor].person.load == Load::None && !self.has_food(actor);
        let flight = match self.temper(actor) {
            Temper::Timid if armed && free => LOOKS_BACK,
            Temper::Calm if armed && free => WALKS_OFF,
            _ => return false,
        };
        self.goes_off(actor, to, flight);
        true
    }

    /// `actor` gets away to `to` in the way `flight` of `FLIGHTS`.
    fn goes_off(&mut self, actor: usize, to: [f32; 3], flight: u8) {
        let now = self.now;
        let person = self.person(actor);
        person.begin(Doing::Flee, now, 22_000);
        person.tries = flight;
        self.heads_for(actor, to);
        self.rest(actor);
        self.runs_as(actor, FLIGHTS[usize::from(flight)].0);
    }

    /// `actor` does `family` over its run or its walk away from here, but not
    /// while its feet turn it round first.
    pub fn runs_as(&mut self, actor: usize, family: &str) {
        if !self.steps_round(actor) && !(self.is_hurt(actor) && !self.runs(actor)) {
            self.walks_as(actor, family);
        }
    }

    /// It makes itself small where it is.
    fn cowers(&mut self, actor: usize) {
        let loops = self.some_ms(actor, 166, [5.0, 9.0]) as u32;
        let yaw = self.body(actor).yaw;
        self.play_all(actor, &["cower"], loops, (yaw, u64::MAX));
    }

    /// How it gets away (`FLIGHTS`): as its temper is, and only a brisk walk
    /// from somebody who is far off, when it has not seen the worst.
    fn flight(&self, actor: usize) -> u8 {
        /// Farther than this (metres) one need not run.
        const FAR: f32 = 8.0;
        const WORST: f32 = RUNS + 40.0;
        let person = &self.actors[actor].person;
        let (of, fear) = (person.of, person.fear(self.now));
        let of = self.body_with(of);
        let far = of.is_some_and(|of| self.body(actor).way(of.at).0 > FAR);
        let roll = self.roll(actor, 68);
        if far && fear < WORST && roll < 0.55 {
            return WALKS_OFF;
        }
        // The timid hold an arm over the head more often than not.
        let ducks = match self.temper(actor) {
            Temper::Timid => 0.6,
            Temper::Calm => 0.25,
            Temper::Proud | Temper::Rough => 0.0,
        };
        u8::from(roll >= ducks) * LOOKS_BACK
    }

    /// Whether whom it runs from has come between it and where it runs.
    fn is_cut_off(&self, actor: usize) -> bool {
        /// How long (ms) it keeps to a way it has just chosen.
        const KEEPS_TO: u64 = 1_500;
        let person = &self.actors[actor].person;
        self.looks_now(actor)
            && self.now >= person.since + KEEPS_TO
            && !self.safe_way(actor, person.to)
    }

    /// Whether `actor` runs from something, or to somebody to tell them.
    pub fn runs(&self, actor: usize) -> bool {
        let person = &self.actors[actor].person;
        match person.doing {
            Doing::Flee => FLIGHTS[usize::from(person.tries) % FLIGHTS.len()].1,
            doing => doing == Doing::Report,
        }
    }

    pub fn flee(&mut self, actor: usize) {
        let body = self.body(actor).clone();
        let person = self.actors[actor].person;
        let (left, _) = body.way(person.to);
        let there = left <= ARRIVES * 2.0;
        if !there && !body.stuck && self.now < person.until {
            if self.is_cut_off(actor) {
                let Some(to) = self.way_from_it(actor) else {
                    return self.cowers(actor);
                };
                self.person(actor).since = self.now;
                self.heads_for(actor, to);
            }
            self.runs_as(actor, FLIGHTS[usize::from(person.tries) % FLIGHTS.len()].0);
            return self.goes_on_to(actor, self.runs(actor));
        }
        self.halt(actor);
        if self.on_guard(actor) {
            return;
        }
        let of = self.body_with(person.of);
        let yaw = of.map_or(body.yaw, |of| body.way(of.at).1);
        let now = self.now;
        let loops = self.some_ms(actor, 65, [4.0, 11.0]) as u32;
        let ends = match self.temper(actor) {
            Temper::Timid => "cower",
            Temper::Calm if self.roll(actor, 69) < 0.5 => "cower",
            _ => "look_around",
        };
        self.person(actor).tries = 0;
        self.play_all(actor, &[ends], loops, (yaw, now));
    }
}
