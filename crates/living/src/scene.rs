//! Small scenes between the people of an area: they begin by themselves,
//! play beat by beat, and end when somebody disturbs their cast.

use crate::area::{Cue, Scene};
use crate::plugin::Day;
use crate::routine::TAKEN;
use crate::state::{Doing, NONE, PARTS};
use crate::view::ARRIVES;

/// How long (ms) a walk in a scene may take, and how long until one that
/// found no cast tries again.
const WALKS_MS: u64 = 22_000;
const TRIES_AGAIN: u64 = 7_000;
/// How long (ms) after one scene began the next one may.
const SPACED_MS: u64 = 17_000;
/// How long (ms) after one loud scene began the next loud one may.
const QUIET_MS: u64 = 150_000;
/// How far (metres) from the first of the cast the others may be, and how
/// much farther off somebody seems who would have to get up for it.
const GATHERS: f32 = 15.0;
const SEATED: f32 = 8.0;
/// Who has been at a place for less than this (ms) does not get up for a
/// scene.
const SETTLED: u64 = 45_000;

/// How far one of the cast is with its cue (`Person::tries` while it is in
/// a scene).
pub const WAITS: u8 = 0;
const RISES: u8 = 1;
const GOES: u8 = 2;
const TURNS: u8 = 3;
const PLAYS: u8 = 4;
const DONE: u8 = 5;

/// In a cast (`Showing::cast`): nobody, or one who has left the scene.
const GONE: u32 = u32::MAX;

impl Day<'_> {
    pub fn scenes(&mut self) {
        let area = self.area;
        for (at, scene) in area.scenes.iter().enumerate() {
            let showing = self.showings[at];
            if showing.beat > 0 {
                self.show(at, scene);
            } else if self.now >= showing.since && !self.held {
                self.begin_scene(at, scene);
            }
        }
    }

    pub fn with_id(&self, id: u32) -> Option<usize> {
        (0..self.actors.len()).find(|&actor| self.body(actor).id == id)
    }

    fn begin_scene(&mut self, at: usize, scene: &Scene) {
        let mut cast: Vec<usize> = Vec::new();
        for (part, kinds) in scene.cast.iter().take(PARTS) {
            let first = cast.first().map(|&first| self.body(first).at);
            let first = scene.at.map(|[x, y]| [x, y, 0.0]).or(first);
            let salt = 90 + cast.len() as u64;
            let free = (0..self.actors.len())
                .filter(|actor| !cast.contains(actor))
                .filter(|&actor| self.actors[actor].person.free())
                .filter(|&actor| {
                    // Not one who only stands there: it would do nothing at
                    // all until its cue.
                    let person = &self.actors[actor].person;
                    person.doing == Doing::Stay
                        && (scene.seated.contains(part) || self.now >= person.since + SETTLED)
                })
                .filter(|&actor| match self.seated(actor) {
                    true => !scene.standing.contains(part),
                    false => !scene.seated.contains(part),
                })
                .filter(|&actor| kinds.iter().any(|kind| kind == self.kind(actor)))
                .filter(|&actor| {
                    !scene.standing.contains(part) || self.leaves_a_way(self.body(actor).at_floor())
                })
                .map(|actor| (actor, first.map_or(0.0, |to| self.body(actor).way(to).0)))
                .filter(|(_, away)| *away < GATHERS)
                .map(
                    |(actor, away)| match self.seated(actor) && !scene.seated.contains(part) {
                        true => (actor, away + SEATED),
                        false => (actor, away),
                    },
                )
                .min_by(|a, b| {
                    let score = |&(actor, away): &(usize, f32)| away + 6.0 * self.roll(actor, salt);
                    score(a).total_cmp(&score(b))
                });
            match free {
                Some((actor, _)) => cast.push(actor),
                None => {
                    self.showings[at].since = self.now + TRIES_AGAIN;
                    return;
                }
            }
        }
        // Each goes on with what it does until its first cue.
        let now = self.now;
        let mut ids = [GONE; PARTS];
        for (part, &actor) in cast.iter().enumerate() {
            ids[part] = self.body(actor).id;
            self.leaves_there(actor);
            let person = self.person(actor);
            person.begin(Doing::Scene, now, 0);
            person.tries = WAITS;
        }
        let showing = &mut self.showings[at];
        showing.beat = 1;
        showing.since = now;
        showing.cast = ids;
        let others = self.showings.iter_mut().zip(&self.area.scenes);
        for (other, of) in others.filter(|(other, _)| other.beat == 0) {
            let spaced = match scene.loud && of.loud {
                true => QUIET_MS,
                false => SPACED_MS,
            };
            other.since = other.since.max(now + spaced);
        }
    }

    fn show(&mut self, at: usize, scene: &Scene) {
        let showing = self.showings[at];
        let cast: Vec<Option<usize>> = (showing.cast.iter().take(scene.cast.len()))
            .map(|&id| {
                self.with_id(id)
                    .filter(|&actor| self.actors[actor].person.doing == Doing::Scene)
            })
            .collect();
        let beat = scene.beats.get(usize::from(showing.beat) - 1);
        let lost = |(who, &id): (&Option<usize>, &u32)| who.is_none() && id != GONE;
        let (Some(beat), false) = (beat, cast.iter().zip(&showing.cast).any(lost)) else {
            return self.end_scene(at, scene, &cast);
        };
        if self.now < showing.since {
            return;
        }
        let part = |name: &str| scene.cast.keys().position(|part| part == name);
        let member = |name: &str| cast.get(part(name)?).copied().flatten();
        let mut done = true;
        for cue in beat {
            if let Some(actor) = member(&cue.who) {
                let to = cue.to.as_deref().and_then(member);
                let face = cue.face.as_deref().or(cue.to.as_deref());
                let face = face.and_then(member);
                let takes = |later: &&Cue| later.takes.as_ref() == Some(&cue.who);
                let heir = scene.beats.iter().flatten().find(takes);
                let heir = heir.and_then(|later| member(&later.who));
                match self.cue(actor, cue, (to, face, heir), showing.since) {
                    Some(over) => done &= over,
                    None => return self.end_scene(at, scene, &cast),
                }
                if let Some(part) = part(&cue.who).filter(|_| cue.leaves)
                    && self.actors[actor].person.doing != Doing::Scene
                {
                    self.showings[at].cast[part] = GONE;
                }
            }
        }
        if done {
            for &actor in cast.iter().flatten() {
                if self.actors[actor].person.doing == Doing::Scene {
                    self.person(actor).tries = WAITS;
                }
            }
            self.showings[at].beat += 1;
            self.showings[at].since = self.now;
        }
    }

    fn end_scene(&mut self, at: usize, scene: &Scene, cast: &[Option<usize>]) {
        /// So long (s) after the one before it each of them goes its way.
        const APART: f32 = 3.0;
        for (nth, &actor) in cast.iter().flatten().enumerate() {
            self.halt(actor);
            let person = self.person(actor);
            person.tries = 0;
            let next = usize::from(std::mem::replace(&mut person.next, NONE));
            let sits = self.stays(actor);
            if !sits && next < self.area.places.len() && self.free(actor, next) {
                self.take(actor, next);
            }
            if self.actors[actor].person.place == NONE {
                let late = nth as f32 * APART;
                self.stand(actor, [late + 0.2, late + 2.2]);
            } else if sits {
                // It never got up.
                let now = self.now;
                let left = self.some_ms(actor, 96, [20.0, 90.0]);
                self.person(actor).begin(Doing::Stay, now, left);
            } else {
                self.rest(actor);
                self.set_out(actor);
            }
        }
        let [from, to] = scene.gap;
        let rest = from + (to - from) * sim_core::rng::hashed(self.tick, at as u32, 95);
        self.showings[at].beat = 0;
        self.showings[at].since = self.now + (rest * 1000.0) as u64;
    }

    /// One step of `cue`; whether it is done, or `None` when `actor` cannot
    /// get to whom it wants.
    fn cue(
        &mut self,
        actor: usize,
        cue: &Cue,
        (to, face, heir): (Option<usize>, Option<usize>, Option<usize>),
        began: u64,
    ) -> Option<bool> {
        /// Farther off (metres) than it wants to be, it is not with them.
        const APART: f32 = 0.6;
        /// From how far (metres) it sees that somebody stands where it goes:
        /// there it stops, or it finds another point beside whom it goes to.
        const SEES_TAKEN: [f32; 2] = [1.3, 2.5];
        /// Who leaves the scene stands for so long (s) before it goes.
        const SOON: [f32; 2] = [0.1, 0.4];
        let now = self.now;
        match self.actors[actor].person.tries {
            WAITS => {
                if now < began + (cue.after * 1000.0) as u64 {
                    return Some(false);
                }
                let over = if self.stays(actor) {
                    // Nobody else sits down there meanwhile.
                    if let Some(heir) = heir {
                        self.person(heir).next = self.actors[actor].person.place;
                    }
                    self.rises(actor)
                } else {
                    now
                };
                let person = self.person(actor);
                person.tries = RISES;
                person.until = over;
            }
            RISES => {
                if now < self.actors[actor].person.until {
                    return Some(false);
                }
                if cue.leaves {
                    let next = self.actors[actor].person.next;
                    self.person(actor).tries = 0;
                    self.stand(actor, SOON);
                    self.person(actor).next = next;
                    return Some(true);
                }
                let z = self.body(actor).at[2];
                let point = match (cue.go, to) {
                    (Some([x, y]), _) => {
                        let point = [x, y, z];
                        if self.occupied(actor, point, TAKEN) {
                            return None;
                        }
                        Some(point)
                    }
                    (None, Some(to)) => Some(self.next_to(actor, self.body(to), cue.near)?),
                    (None, None) => None,
                };
                if let Some(point) = point {
                    self.heads_for(actor, point);
                    self.goes_on_to(actor, cue.run);
                    if self.steps_round(actor) {
                        return Some(false);
                    }
                    self.rest(actor);
                }
                let person = self.person(actor);
                person.tries = if point.is_some() { GOES } else { TURNS };
                person.until = now + WALKS_MS;
            }
            GOES => {
                let person = self.actors[actor].person;
                let body = self.body(actor);
                let away = to.map_or(0.0, |to| body.way(self.body(to).at).0 - cue.near);
                let left = body.way(person.to).0;
                let near = left <= ARRIVES * 1.6 || to.is_some() && away <= 0.1;
                // Somebody has stopped where it wants to stand.
                let taken = !near
                    && left < SEES_TAKEN[usize::from(to.is_some())]
                    && self.occupied(actor, person.to, TAKEN);
                let late = now >= person.until;
                if let Some(to) = to.filter(|_| taken && !late) {
                    let point = self.next_to(actor, self.body(to), cue.near)?;
                    if self.occupied(actor, point, TAKEN) {
                        return None;
                    }
                    self.heads_for(actor, point);
                    return Some(false);
                }
                let gives_up = body.stuck || taken || late;
                if (near || gives_up) && away > APART {
                    return None;
                }
                if !(near || gives_up) {
                    self.goes_on_to(actor, cue.run);
                }
                if near || gives_up {
                    self.halt(actor);
                    let person = self.person(actor);
                    person.tries = TURNS;
                    person.until = now + 1_500;
                }
            }
            TURNS => {
                let toward = face.map(|to| self.body(actor).way(self.body(to).at).1);
                let faces = match toward.or(cue.yaw) {
                    Some(yaw) => self.turn(actor, yaw),
                    None => true,
                };
                let late = cue.go.is_some() || to.is_some();
                if faces || (late && now >= self.actors[actor].person.until) {
                    if let Some(face) = face {
                        self.person(actor).of = self.body(face).id;
                    }
                    self.begin_cue(actor, cue);
                }
            }
            PLAYS => {
                if now >= self.actors[actor].person.turn && !self.play_next(actor) {
                    self.person(actor).tries = DONE;
                }
            }
            _ => return Some(true),
        }
        Some(false)
    }

    /// It leaves its place, and says when it stands.
    fn rises(&mut self, actor: usize) -> u64 {
        self.get_up(actor);
        let now = self.now;
        let person = self.person(actor);
        let over = person.until;
        person.leaves();
        person.begin(Doing::Scene, now, 0);
        over
    }

    fn begin_cue(&mut self, actor: usize, cue: &Cue) {
        if let Some(says) = &cue.says {
            self.voice(actor, says);
        }
        if let Some(name) = &cue.clip {
            self.queue(actor, &[name], (cue.time * 1000.0) as u32);
        }
        let now = self.now;
        let person = self.person(actor);
        person.tries = PLAYS;
        person.turn = now;
    }
}
