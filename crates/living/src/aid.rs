//! What people do about somebody who was struck down. Whoever comes by stops
//! and looks. One of them kneels down beside the one who lies there, and helps
//! them up. Meanwhile nobody near by eats, drinks or plays cards.

use sim_world::math::{self, Vec3};

use crate::area::Temper;
use crate::plugin::Day;
use crate::routine::step;
use crate::state::{Doing, Load, NOTHING};
use crate::view::{ARRIVES, Body, Who, flat};

/// How far (metres) off it concerns people that somebody lies there.
const CONCERNS: f32 = 9.0;
/// The clips of somebody who was struck down.
const LYING: [&str; 3] = ["knocked_down", "lying_hurt", "get_up"];
/// The clip with which somebody dies who lies there.
pub const DIES: &str = "goes_limp";
/// The clips of somebody who kneels beside them.
const TENDS: &str = "aid";
/// How far (metres) the chest and the head of one who lies on the back are
/// behind the point the body is at.
const CHEST: f32 = 0.6;
const HEAD: f32 = 1.2;
/// How long (ms) one kneels there before the other gets up, and at most.
const TENDS_MS: u64 = 12_000;
const TENDS_AT_MOST: u64 = 40_000;

/// How far one is with it (`Person::tries` while it helps).
const GOES: u8 = 0;
const STEPS_IN: u8 = 1;
const TURNS: u8 = 2;
const KNEELS: u8 = 3;
const RISES: u8 = 4;

/// Where one kneels down beside somebody who lies there, and the point on the
/// ways of the area from which one steps there.
struct Beside {
    kneels: Vec3,
    from: Vec3,
}

impl Day<'_> {
    /// Whether `actor` lies on the ground, struck down.
    pub fn lies(&self, actor: usize) -> bool {
        let clip = self.book.played_by(self.actors[actor].person.clip);
        self.doing(actor) == Doing::Act && clip.is_some_and(|clip| LYING.contains(&&*clip.name))
    }

    /// Whether `actor` is on the ground, struck down or dead.
    pub fn is_fallen(&self, actor: usize) -> bool {
        let body = self.body(actor);
        self.lies(actor) || !body.alive && matches!(body.who, Who::Resident(_))
    }

    /// Whether `actor`, who was struck down, gets up now.
    pub fn gets_up(&self, actor: usize) -> bool {
        let clip = self.book.played_by(self.actors[actor].person.clip);
        clip.is_some_and(|clip| clip.name == LYING[2])
    }

    /// Whether `actor` lies still, struck down, and does not get up yet.
    pub fn is_down(&self, actor: usize) -> bool {
        let down = self.book.get("lying_hurt").map(|clip| clip.animation);
        down == Some(self.actors[actor].person.clip)
    }

    /// Whether somebody lies near `point`, struck down or dead.
    pub fn somebody_lies_near(&self, point: Vec3) -> bool {
        (0..self.actors.len())
            .any(|other| self.body(other).way(point).0 < CONCERNS && self.is_fallen(other))
    }

    /// Whether `actor` sees somebody lie there, however far off.
    pub fn sees_fallen(&self, actor: usize) -> bool {
        let sees = |other: usize| self.sees(self.body(actor), self.body(other));
        (0..self.actors.len()).any(|other| other != actor && self.is_fallen(other) && sees(other))
    }

    /// Who lies there, struck down or dead, that `actor` sees: the nearest
    /// one, and how far off they are.
    pub fn fallen(&self, actor: usize) -> Option<(usize, f32)> {
        let body = self.body(actor);
        (0..self.actors.len())
            .filter(|&other| other != actor && self.is_fallen(other))
            .map(|other| (other, body.way(self.body(other).at).0))
            .filter(|&(other, away)| away < CONCERNS && self.sees(body, self.body(other)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// A friend of `actor` who lies there, struck down. Whoever ran away from
    /// that knows of it without seeing them, and comes back.
    fn friend_down(&self, actor: usize) -> Option<usize> {
        /// From so far off (metres) at most.
        const COMES_BACK: f32 = 26.0;
        let knows = self.actors[actor].person.fear(self.now) > 0.0;
        let away = |other: usize| self.body(actor).way(self.body(other).at).0;
        (0..self.actors.len())
            .filter(|&other| knows && other != actor && self.lies(other))
            .find(|&other| self.kind(actor) == self.kind(other) && away(other) < COMES_BACK)
    }

    /// The floor so far (metres) behind `actor` when it faces `yaw`.
    fn behind(&self, actor: usize, yaw: f32, far: f32) -> Vec3 {
        let (sin, cos) = math::sin_cos_deg(yaw);
        let [x, y, z] = self.body(actor).at_floor();
        [x - cos * far, y - sin * far, z]
    }

    /// Which way `actor` faces when it falls on its back: as it stands now,
    /// or as little round as it takes to have room behind it, and room for
    /// somebody to kneel down beside it if there is any.
    pub fn falls(&self, actor: usize) -> f32 {
        const ROUND: [f32; 9] = [0.0, 25.0, -25.0, 50.0, -50.0, 75.0, -75.0, 100.0, -100.0];
        /// The head comes to lie so far (metres) from a wall at least, and so
        /// far from anybody else.
        const SPARE: f32 = 0.25;
        const ALONE: f32 = 0.6;
        /// The room begins so far (metres) behind it: one who has got up from
        /// a table still stands against it.
        const HIPS: f32 = 0.4;
        /// How far to its sides (metres) one who falls likes to have room,
        /// and how far it needs it, as between a table and its stools.
        const SIDES: [f32; 3] = [0.3, 0.2, 0.1];
        /// From how high up to how high up that is.
        const LOW: f32 = 0.1;
        const HIGH: f32 = 0.7;
        let body = self.body(actor);
        let room = |yaw: f32, side: f32| {
            let [begins, ends] = [HIPS, HEAD + SPARE].map(|far| self.behind(actor, yaw, far));
            self.free_between(begins, ends, [side, LOW, HIGH])
                && ![CHEST, HEAD]
                    .iter()
                    .any(|&far| self.occupied(actor, self.behind(actor, yaw, far), ALONE))
        };
        let falls = || {
            SIDES.into_iter().flat_map(|side| {
                let ways = ROUND.map(|round| body.yaw + round);
                ways.into_iter().filter(move |&yaw| room(yaw, side))
            })
        };
        falls()
            .find(|&yaw| self.beside_fallen(actor, actor, yaw).is_some())
            .or_else(|| falls().next())
            .unwrap_or(body.yaw)
    }

    /// Those who lie there, once more where the chest and where the head of
    /// each of them is: nobody walks over them.
    pub fn stretched(&self, actor: usize) -> Vec<Body> {
        (0..self.actors.len())
            .filter(|&other| other != actor && self.is_fallen(other))
            .flat_map(|other| {
                let lies = self.body(other);
                [CHEST, HEAD].map(|far| {
                    let [x, y, _] = self.behind(other, lies.yaw, far);
                    let at = [x, y, lies.at[2]];
                    Body { at, ..lies.clone() }
                })
            })
            .collect()
    }

    /// `actor` finds that somebody lies there: it helps, or stops and looks.
    /// Whether it does either.
    pub fn minds(&mut self, actor: usize) -> bool {
        let person = self.actors[actor].person;
        let can = matches!(
            person.doing,
            Doing::Stand | Doing::Stay | Doing::Walk | Doing::Settle
        ) && person.load != Load::Carries;
        // Who is on the way from somebody dangerous has other worries.
        let worried = self.feared(actor).is_some_and(|of| of.dangerous());
        if !can || worried {
            return false;
        }
        let friend = self.friend_down(actor);
        if let Some(friend) = friend.filter(|&friend| self.may_help(actor, friend)) {
            if person.doing == Doing::Stay && self.seated(actor) {
                self.get_up(actor);
            } else {
                self.goes_to_help(actor, friend);
            }
            return true;
        }
        let Some((other, away)) = self.fallen(actor) else {
            return false;
        };
        let id = self.body(other).id;
        if person.doing == Doing::Stay && self.seated(actor) && person.minded != id {
            self.get_up(actor);
            return true;
        }
        if self.may_help(actor, other) {
            self.goes_to_help(actor, other);
            return true;
        }
        if person.minded == id {
            return false;
        }
        self.person(actor).minded = id;
        // Whoever has seen how it came to that is past being startled.
        let shows: &[&str] = match self.temper(actor) {
            _ if person.fear(self.now) > 0.0 => &["look_around"],
            Temper::Rough => &["hands_hips"],
            Temper::Timid => &["startled", "back_off", "listen"],
            _ if away < 4.0 => &["startled", "listen"],
            _ => &["listen", "look_around"],
        };
        self.looks_on(actor, other, shows);
        true
    }

    /// `actor` stands and looks at `other`, who lies there.
    fn looks_on(&mut self, actor: usize, other: usize, shows: &[&str]) {
        let (id, at) = (self.body(other).id, self.body(other).at);
        let yaw = self.body(actor).way(at).1;
        let loops = self.some_ms(actor, 171, [3.0, 7.0]) as u32;
        self.lets_go(actor);
        // It does not go on to a table that is right beside them.
        let place = self
            .area
            .places
            .get(usize::from(self.actors[actor].person.place));
        if place.is_some_and(|place| self.somebody_lies_near(place.at)) {
            self.person(actor).leaves();
        }
        self.person(actor).of = id;
        self.play_all(actor, shows, loops, (yaw, self.now));
    }

    /// Whether `actor`, who has nothing to do, goes on looking at somebody who
    /// lies there.
    pub fn stays_to_look(&mut self, actor: usize) -> bool {
        /// So many people look on at most.
        const CROWD: usize = 4;
        let Some((other, _)) = self.fallen(actor) else {
            return false;
        };
        let id = self.body(other).id;
        let looks =
            |them: &&crate::plugin::Actor| them.person.doing == Doing::Act && them.person.of == id;
        let friend = self.kind(actor) == self.kind(other);
        let stays = friend || self.roll(actor, 172) <= 0.6;
        if self.actors.iter().filter(looks).count() >= CROWD || !stays {
            return false;
        }
        let shows = ["listen", "wait_crossed", "hands_hips", "look_around"];
        let nth = (self.roll(actor, 173) * shows.len() as f32) as usize;
        self.looks_on(actor, other, &shows[nth.min(shows.len() - 1)..][..1]);
        true
    }

    /// Whoever helps `other`, or is on the way to them.
    fn helper(&self, other: usize) -> Option<usize> {
        let id = self.body(other).id;
        (0..self.actors.len()).find(|&actor| {
            self.doing(actor) == Doing::Help && self.actors[actor].person.minded == id
        })
    }

    /// Whether `actor` is one to help `other`: it is not afraid, nobody else
    /// does it, and nobody dangerous stands beside them.
    fn may_help(&self, actor: usize, other: usize) -> bool {
        /// With more fear than this one keeps away, unless one dares to look
        /// up and is a friend, or is as near (metres) as this.
        const AFRAID: f32 = 160.0;
        const NEAR: f32 = 4.0;
        /// How near (metres) somebody dangerous is to them.
        const BESIDE: f32 = 6.0;
        let person = &self.actors[actor].person;
        let lies = self.body(other);
        let near = self.body(actor).way(lies.at).0 < NEAR || self.kind(actor) == self.kind(other);
        matches!(self.body(actor).who, Who::Resident(_))
            && self.temper(actor) != Temper::Rough
            && !self.is_hurt(actor)
            && person.keeps == NOTHING
            && person.load == Load::None
            && (person.fear(self.now) < AFRAID || near && self.dares(actor))
            && self.helper(other).is_none()
            && self.can_be_helped(other)
            && !(self.bodies.iter())
                .any(|body| body.dangerous() && body.party && body.way(lies.at).0 < BESIDE)
            && self.beside_fallen(actor, other, lies.yaw).is_some()
    }

    /// Whether `other` lies still, and not since a moment ago.
    fn can_be_helped(&self, other: usize) -> bool {
        const SINCE: u64 = 4_000;
        self.is_down(other) && self.now >= self.actors[other].person.since + SINCE
    }

    /// Where `actor` kneels down beside `other`, who lies on the back with the
    /// head away from `yaw`: at the chest, or lower where a table or a wall is
    /// in the way.
    fn beside_fallen(&self, actor: usize, other: usize, yaw: f32) -> Option<Beside> {
        /// How far (metres) behind the point the body is at that is, from the
        /// chest down to the hip, and how far from it one kneels.
        const ALONG: [f32; 5] = [CHEST, 0.45, 0.3, 0.15, 0.0];
        const ASIDE: f32 = 0.66;
        /// How far (metres) to the sides, and from how high up to how high up
        /// the arms reach over to them.
        const ARMS: [f32; 3] = [0.15, 0.25, 0.7];
        let (sin, cos) = math::sin_cos_deg(yaw);
        // The side from which the head lies to the left, as in `aid_loop`.
        let points = ALONG.into_iter().flat_map(|along| {
            let [x, y, z] = self.behind(other, yaw, along);
            [-ASIDE, ASIDE].map(|aside| [x - sin * aside, y + cos * aside, z])
        });
        let places = points.filter_map(|kneels| {
            let from = match self.on_ways(kneels) {
                true => kneels,
                false => self.way_onto(kneels)?.1,
            };
            let free = from == kneels || self.steps_over(actor, from, kneels);
            free.then_some(Beside { kneels, from })
        });
        // The hands get past nothing that stands between the two.
        let shut = |kneels: Vec3| !self.free_between(kneels, self.body(other).at, ARMS);
        (places.filter(|beside| !self.occupied(actor, beside.kneels, 0.45)))
            .min_by_key(|beside| (shut(beside.kneels), beside.from != beside.kneels))
    }

    /// Whether one steps straight from `from` to `kneels`, where nobody may
    /// find a way, as between a table and its stools.
    fn steps_over(&self, actor: usize, from: Vec3, kneels: Vec3) -> bool {
        /// So far (metres) at most.
        const FAR: f32 = 1.6;
        flat(from[0] - kneels[0], from[1] - kneels[1]) < FAR
            && self.free_to_step(actor, from, kneels)
    }

    fn goes_to_help(&mut self, actor: usize, other: usize) {
        /// How long (ms) the way there may take.
        const COMES: u64 = 15_000;
        let Some(beside) = self.beside_fallen(actor, other, self.body(other).yaw) else {
            return;
        };
        let (now, id) = (self.now, self.body(other).id);
        self.halt(actor);
        self.rest(actor);
        self.voice(actor, "talk");
        let person = self.person(actor);
        person.leaves();
        person.begin(Doing::Help, now, COMES);
        person.minded = id;
        person.tries = GOES;
        self.heads_for(actor, beside.from);
    }

    /// A step of `actor`, who helps somebody.
    pub fn helps(&mut self, actor: usize) {
        /// From how far (metres) one runs to them.
        const RUNS: f32 = 4.0;
        /// Nearer (metres) than this one is there.
        const THERE: f32 = 0.04;
        /// So long (ms) after the start the last walk of the helper, which may
        /// have found no way, is over.
        const SETS_OUT: u64 = 300;
        /// So long (ms) before the helper the other one begins to get up.
        const RISES_FIRST: u64 = 1_800;
        let person = self.actors[actor].person;
        let body = self.body(actor).clone();
        // Not `of`, which is whoever frightened it last.
        let other = (self.with_id(person.minded)).filter(|&other| self.lies(other));
        match (person.tries, other) {
            (GOES | STEPS_IN | TURNS, None) => {
                self.halt(actor);
                self.stand(actor, [0.5, 1.5]);
            }
            (STEPS_IN, Some(_)) => {
                if body.way(person.to).0 <= THERE || self.now >= person.until {
                    self.person(actor).tries = TURNS;
                } else {
                    let to = person.to;
                    self.order(actor, step(to, false));
                }
            }
            (GOES, Some(other)) => {
                let left = body.way(person.to).0;
                let beside = self.beside_fallen(actor, other, self.body(other).yaw);
                let over = beside.filter(|beside| {
                    left <= ARRIVES * 1.6 || self.steps_over(actor, body.at_floor(), beside.kneels)
                });
                if let Some(Beside { kneels, .. }) = over {
                    self.halt(actor);
                    let person = self.person(actor);
                    (person.tries, person.to) = (STEPS_IN, kneels);
                } else if body.stuck && self.now >= person.since + SETS_OUT
                    || self.now >= person.until
                {
                    // No way there. It looks on, and may try again after that.
                    self.halt(actor);
                    self.looks_on(actor, other, &["listen"]);
                } else {
                    self.goes_on_to(actor, left > RUNS);
                }
            }
            (TURNS, Some(other)) => {
                // To the chest, which is straight across from it.
                let lies = self.body(other).yaw;
                let square = [lies + 90.0, lies - 90.0];
                let toward = body.way(self.body(other).at).1;
                let off = |yaw: &f32| crate::view::turn(toward, *yaw).abs();
                let yaw = square.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)));
                if self.turn(actor, yaw.unwrap_or(toward)) {
                    self.queue(actor, &[TENDS], TENDS_AT_MOST as u32);
                    self.play_next(actor);
                    let now = self.now;
                    let person = self.person(actor);
                    (person.tries, person.since) = (KNEELS, now);
                }
            }
            (KNEELS, _) => {
                // It gets up after them.
                let done = other.is_none_or(|other| {
                    let them = &self.actors[other].person;
                    let long = (self.book.played_by(them.clip)).map_or(0, |clip| clip.ms.into());
                    self.gets_up(other) && self.now + long >= them.turn + RISES_FIRST
                });
                let looped = (self.book.played_by(person.clip)).is_some_and(|clip| clip.loops);
                if self.now >= person.turn && !self.play_next(actor) {
                    self.stand(actor, [0.4, 1.2]);
                } else if self.now < person.turn && looped && done {
                    let over = self.play(actor, self.book.family(TENDS).end);
                    let person = self.person(actor);
                    (person.tries, person.turn) = (RISES, over);
                }
            }
            _ if self.now < person.turn => {}
            _ => self.stand(actor, [0.4, 1.2]),
        }
    }

    /// Whether `actor`, who lies there, waits for somebody who comes to help
    /// it, or gets up now because somebody has helped it.
    pub fn is_helped(&self, actor: usize) -> Option<bool> {
        let helper = &self.actors[self.helper(actor)?].person;
        Some(helper.tries == KNEELS && self.now >= helper.since + TENDS_MS)
    }
}
