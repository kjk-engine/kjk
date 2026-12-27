//! The living area's system in the tick's schedule.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::*;
use collision::nav::WalkmeshCosts;
use sim_core::rng::hashed;
use sim_world::math::Vec3;
use sim_world::parley::Parley;
use sim_world::stages::{Stage, StagePlugin, StagePluginSet, StageSet};
use sim_world::{Clock, CombatLevel, ModKvStore, ObjectData, RuleBookRes, SceneHeld, StepReason};

use crate::aid::DIES;
use crate::area::{Area, Place, Role, Temper, Thing};
use crate::book::{Book, Entry, LEAVES, TAKES};
use crate::crime::LEFT;
use crate::heed::NEARLY_THERE;
use crate::react::SHOVES;
use crate::state::{
    Doing, Load, Lying, MOST_SHOWN, Memory, NOBODY, NOTHING, Person, Showing, Shown, Trouble, Visit,
};
use crate::view::{self, Bodies, Body, Order, Things, Who};

/// One area's living data, as a mod has it.
pub struct Living {
    pub module: String,
    pub area: Area,
    pub book: Book,
    /// Of both files: two players with the same one see the same people.
    pub digest: [u8; 32],
}

impl Living {
    /// Reads `text`, the area's file, and `clips`, the mod's `book::FILE`,
    /// and checks that the clips the area names are there.
    pub fn read(module: &str, text: &str, clips: &[u8]) -> Result<Living, String> {
        let area = Area::read(module, text)?;
        let book = Book::read(clips)?;
        let missing = (area.clip_names().into_iter())
            .chain(REACTS.map(str::to_string))
            .find(|name| book.family(name).parts().next().is_none());
        if let Some(name) = missing {
            return Err(format!("living/{module}.toml: no clip {name}"));
        }
        let hauls = area
            .activities
            .values()
            .filter_map(|does| does.haul.as_ref());
        let without = hauls
            .flat_map(|haul| [(&*haul.lift, &TAKES[..]), (&*haul.put, &LEAVES[..])])
            .chain([(SHOVES, &[SHOVES][..])])
            .find(|(name, events)| {
                let clip = book.family(name).start;
                clip.is_none_or(|clip| clip.when(events).is_none())
            });
        if let Some((name, events)) = without {
            let events = events.join(", ");
            return Err(format!(
                "living/{module}.toml: {name} has none of the events {events}"
            ));
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(text.as_bytes());
        hasher.update(clips);
        Ok(Living {
            module: module.to_string(),
            area,
            book,
            digest: *hasher.finalize().as_bytes(),
        })
    }

    /// The residents' facts by template, each from `facts`, standing where
    /// it is first put.
    pub fn residents(
        &self,
        facts: impl Fn(&str) -> Option<ObjectData>,
    ) -> Result<BTreeMap<String, Arc<ObjectData>>, String> {
        /// How long (ms) one lies there who has died: others come by and look.
        const LIES_MS: u32 = 60_000;
        let anywhere = self.area.places.first();
        (self.area.residents.iter())
            .map(|resident| {
                let template = &resident.template;
                let mut data = facts(template).ok_or_else(|| {
                    format!("living/{}.toml: no creature {template}", self.module)
                })?;
                let home = (resident.home.as_deref()).and_then(|home| self.area.place(home));
                if let Some(place) = home.map(|at| &self.area.places[at]).or(anywhere) {
                    data.position = place.at;
                    data.yaw = place.yaw;
                }
                if let Some(body) = &mut data.body {
                    body.destroy_ms = LIES_MS;
                }
                data.template.clone_from(template);
                Ok((template.clone(), Arc::new(data)))
            })
            .collect()
    }
}

/// Runs one area's people.
pub struct LivingPlugin {
    living: Arc<Living>,
    name: &'static str,
}

impl LivingPlugin {
    pub fn new(living: Arc<Living>) -> LivingPlugin {
        LivingPlugin {
            name: named(&living),
            living,
        }
    }
}

/// The plugin's name, which no other data's has: two levels whose plugins
/// have the same names share a schedule. There is one for each set of data a
/// process ever plays, so they are kept for good.
fn named(living: &Living) -> &'static str {
    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let digest: String = (living.digest[..8].iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = format!("living {} {digest}", living.module);
    let mut names = NAMES.lock().expect("nothing panics with the names");
    if let Some(name) = names.get(name.as_str()) {
        return name;
    }
    let name: &'static str = Box::leak(name.into_boxed_str());
    names.insert(name);
    name
}

impl StagePlugin for LivingPlugin {
    fn name(&self) -> &'static str {
        self.name
    }

    fn register_systems(&self, schedule: &mut Schedule) {
        let living = Arc::clone(&self.living);
        let system = move |world: &mut World, bodies: &mut Bodies, things: &mut Things| {
            step(world, bodies, things, &living);
        };
        schedule.add_systems(
            system
                .in_set(StageSet(Stage::DecideFaces))
                .in_set(StagePluginSet(Stage::DecideFaces))
                .run_if(|clock: Res<Clock>| clock.reason != StepReason::Predict),
        );
        schedule.add_systems(
            view::step_on
                .in_set(StageSet(Stage::MoveRemoteKit))
                .in_set(StagePluginSet(Stage::MoveRemoteKit)),
        );
    }
}

/// One of the area's people: which body it is, and what is known of it.
pub(crate) struct Actor {
    /// Its name in the store.
    pub name: String,
    pub body: usize,
    pub person: Person,
    pub was: Option<Person>,
}

/// The clip families that people play in every area, whatever its file says:
/// how they walk, take a fright, and see to a crime.
const REACTS: [&str; 47] = [
    "aid",
    "argue_a",
    "back_off",
    "braced",
    "brushed_l",
    "brushed_l_over",
    "brushed_r",
    "brushed_r_over",
    "claim",
    "cower",
    "demand",
    "dust_off",
    "flee",
    "flee_look",
    "frozen",
    "get_up",
    "glare",
    DIES,
    "guard",
    "guard_back",
    "guard_turn_l",
    "guard_turn_r",
    "hands_hips",
    "hands_up",
    "hear_out",
    "knocked_down",
    "listen",
    "look_around",
    "lying_hurt",
    "out_of_breath",
    "point_call",
    SHOVES,
    "square_up",
    "startled",
    "stumble_back",
    "stumble_fwd",
    "stumble_l",
    "stumble_r",
    "talk_b",
    "talk_c",
    "tell_back",
    "turn_l",
    "turn_r",
    "wait_crossed",
    "walk_hurt",
    "walk_look",
    "wave_off",
];

/// The clips of somebody who turns on the spot, to the left and to the right,
/// and what the names of both begin with.
const STEPS_ROUND: [&str; 2] = ["turn_l", "turn_r"];
const TURN: &str = "turn";

/// A step of the area's life, being worked out.
pub(crate) struct Day<'a> {
    pub area: &'a Area,
    pub book: &'a Book,
    pub level: CombatLevel,
    /// The doors that are shut to them (`view::shut`).
    pub shut: BTreeSet<u32>,
    /// What a narrow way costs a walker.
    pub costs: WalkmeshCosts,
    pub now: u64,
    pub tick: u64,
    /// The step's length, in ms and in seconds.
    pub msec: u64,
    pub dt: f32,
    /// A conversation holds the world: nobody sets out on anything new
    /// (`Day::others_wait`).
    pub held: bool,
    /// For how long (ms) nobody was in the area before this step.
    pub away: u64,
    pub bodies: Vec<Body>,
    pub actors: Vec<Actor>,
    pub showings: Vec<Showing>,
    /// The boxes on the ground, and the tools.
    pub boxes: Vec<Lying>,
    pub trouble: Trouble,
    /// What players have answered the residents who spoke to them.
    pub answers: BTreeMap<u32, u64>,
    pub orders: Vec<(usize, Order)>,
    /// The area's refuges, and the ground each is on: the ground that people
    /// find their ways on.
    pub refuges: Vec<(Vec3, u32)>,
}

impl<'a> Day<'a> {
    /// A number in [0, 1) that is this actor's and this step's alone.
    pub fn roll(&self, actor: usize, salt: u64) -> f32 {
        hashed(self.tick, self.body(actor).id, salt)
    }

    /// Between `from` and `to` seconds, in ms.
    pub fn some_ms(&self, actor: usize, salt: u64, [from, to]: [f32; 2]) -> u64 {
        ((from + (to - from) * self.roll(actor, salt)) * 1000.0) as u64
    }

    pub fn body(&self, actor: usize) -> &Body {
        &self.bodies[self.actors[actor].body]
    }

    /// The body with the entity number `id`, if it is still there.
    pub fn body_with(&self, id: u32) -> Option<&Body> {
        self.bodies.iter().find(|body| body.id == id)
    }

    /// Whether `actor` plays a clip that comes to an end by itself.
    pub fn plays_once(&self, actor: usize) -> bool {
        let clip = self.actors[actor].person.clip;
        (self.book.played_by(clip)).is_some_and(|clip| !clip.loops)
    }

    pub fn person(&mut self, actor: usize) -> &mut Person {
        &mut self.actors[actor].person
    }

    pub fn kind(&self, actor: usize) -> &'a str {
        match self.body(actor).who {
            Who::Resident(at) => &self.area.residents[at].kind,
            _ => "",
        }
    }

    /// What `actor` does all day, when that is said for its kind.
    pub fn role(&self, actor: usize) -> Option<&'a Role> {
        self.area.roles.get(self.kind(actor))
    }

    pub fn avoids(&self, actor: usize) -> &'a [String] {
        match self.body(actor).who {
            Who::Resident(at) => &self.area.residents[at].avoids,
            _ => &[],
        }
    }

    pub fn temper(&self, actor: usize) -> Temper {
        match self.body(actor).who {
            Who::Resident(at) => self.area.residents[at].temper,
            Who::Native(at) => self.area.natives[at].temper,
            _ => Temper::Calm,
        }
    }

    pub fn order(&mut self, actor: usize, order: Order) {
        self.orders.push((self.actors[actor].body, order));
    }

    /// Begins `clip`, if there is one, and says when it is over.
    pub fn play(&mut self, actor: usize, clip: Option<&Entry>) -> u64 {
        let Some(clip) = clip else {
            return self.now;
        };
        self.play_from(actor, clip, 0);
        self.now + u64::from(clip.ms)
    }

    /// Plays `clip` from `into` it (ms) on. A loop begins somewhere else in
    /// it when somebody near moves in step otherwise.
    pub fn play_from(&mut self, actor: usize, clip: &Entry, into: u64) {
        let into = if clip.loops {
            self.out_of_step(actor, clip, into)
        } else {
            into
        };
        let began = self.now.saturating_sub(into);
        let person = self.person(actor);
        person.clip = clip.animation;
        person.began = began;
        self.order(actor, Order::play(clip, began));
    }

    /// Where in the loop `clip` it begins, `into` it (ms) if it can, so that
    /// nobody near who plays it too is at about the same moment of it.
    fn out_of_step(&self, actor: usize, clip: &Entry, into: u64) -> u64 {
        const NEAR: f32 = 6.0;
        const APART: u64 = 2_500;
        const TRIES: u64 = 8;
        let long = u64::from(clip.ms).max(1);
        let body = self.body(actor);
        let others: Vec<u64> = (self.actors.iter())
            .filter(|other| other.person.clip == clip.animation)
            .map(|other| {
                (
                    &self.bodies[other.body],
                    self.now.saturating_sub(other.person.began),
                )
            })
            .filter(|(other, _)| other.id != body.id && body.way(other.at).0 < NEAR)
            .map(|(_, played)| played % long)
            .collect();
        let apart = |into: u64| {
            let gaps = others.iter().map(|other| {
                let gap = into.abs_diff(*other);
                gap.min(long - gap)
            });
            gaps.min().unwrap_or(APART).min(APART)
        };
        (0..TRIES)
            .map(|nth| (into + nth * 3 * long / TRIES) % long)
            .rev()
            .max_by_key(|&into| apart(into))
            .unwrap_or(into)
    }

    /// `actor` stands or walks as it does when it does nothing else, with
    /// what it has with it.
    pub fn rest(&mut self, actor: usize) {
        if let Some(clip) = self.carries_as(actor) {
            if self.actors[actor].person.clip != clip.animation {
                self.play(actor, Some(clip));
            }
            return;
        }
        self.person(actor).clip = crate::state::NONE;
        self.order(actor, Order::Rest);
    }

    pub fn halt(&mut self, actor: usize) {
        self.order(actor, Order::Halt);
    }

    /// Whether `actor` turns on the spot with small steps.
    pub fn steps_round(&self, actor: usize) -> bool {
        let clip = self.book.played_by(self.actors[actor].person.clip);
        clip.is_some_and(|clip| STEPS_ROUND.iter().any(|turns| clip.name.ends_with(turns)))
    }

    /// Turns the body toward `yaw` (`turns_toward`), and says whether it
    /// faces it.
    pub fn turn(&mut self, actor: usize, yaw: f32) -> bool {
        self.turns_round(actor, yaw, false)
    }

    /// The same, in a hurry when it is about to run.
    fn turns_round(&mut self, actor: usize, yaw: f32, hurries: bool) -> bool {
        let next = self.turns_toward(actor, yaw, hurries);
        let faces = self.body(actor).yaw == next;
        if !faces {
            self.order(actor, Order::Face(next));
        }
        faces
    }

    /// Which way the body faces after this step when it turns toward `yaw`
    /// as fast as a person turns on the spot. The feet step round with it,
    /// unless it does something else meanwhile.
    pub fn turns_toward(&mut self, actor: usize, yaw: f32, hurries: bool) -> f32 {
        /// Degrees a second: what the feet do in the clips `STEPS_ROUND`,
        /// what a body does that is in the middle of a movement, on feet that
        /// stand, and what one does who is about to run.
        const STEPS: f32 = 110.0;
        const SWINGS: f32 = 70.0;
        const HURRIES: f32 = 320.0;
        /// A turn smaller than this needs no step.
        const SMALL: f32 = 16.0;
        let off = self.body(actor).off(yaw);
        let stepping = self.steps_round(actor);
        if off.abs() < 0.6 {
            if stepping {
                self.rest(actor);
            }
            return self.body(actor).yaw;
        }
        let person = &self.actors[actor].person;
        let now = self.book.played_by(person.clip);
        let steps = self.turns_as(actor, off);
        let busy = now.is_some_and(|clip| !clip.loops) || steps.is_none();
        if !busy && !stepping && off.abs() > SMALL {
            self.play(actor, steps);
        }
        let most = match (hurries, busy) {
            (true, _) => HURRIES,
            (_, true) => SWINGS,
            _ => STEPS,
        } * self.dt;
        self.body(actor).yaw + off.clamp(-most, most)
    }

    /// The clip with which `actor` turns on the spot, to the left when `off`
    /// is more than 0, with what it carries. Without one for that it turns on
    /// feet that stand.
    fn turns_as(&self, actor: usize, off: f32) -> Option<&'a Entry> {
        let turns = STEPS_ROUND[usize::from(off < 0.0)];
        match self.carried(actor) {
            _ if self.is_tense(actor) => self.book.get(&format!("guard_{turns}")),
            Some(Thing {
                turn: Some(with), ..
            }) => self.book.get(&format!("{with}{}", &turns[TURN.len()..])),
            Some(_) if self.actors[actor].person.load == Load::Carries => None,
            _ => self.book.get(turns),
        }
    }

    /// Whether `actor` looks round in this step: everybody does so in a step
    /// of their own.
    pub fn looks_now(&self, actor: usize) -> bool {
        const EVERY: u64 = 8;
        (self.tick + u64::from(self.body(actor).id)).is_multiple_of(EVERY)
    }

    /// `to` is where `actor` walks from now on (`Day::goes_on_to`).
    pub fn heads_for(&mut self, actor: usize, to: Vec3) {
        let to = view::floor(&self.level, to);
        let person = self.person(actor);
        if view::flat(person.to[0] - to[0], person.to[1] - to[1]) > 1.0 {
            person.besides = 0;
        }
        person.to = to;
    }

    /// Sends the body to `to`.
    pub fn send(&mut self, actor: usize, to: Vec3, run: bool) {
        self.heads_for(actor, to);
        let to = self.actors[actor].person.to;
        self.makes_for(actor, to, run);
    }

    fn makes_for(&mut self, actor: usize, to: Vec3, run: bool) {
        let to = self.way_onto(to).map_or(to, |(_, onto)| onto);
        let same = |goal: Vec3| view::flat(goal[0] - to[0], goal[1] - to[1]) < 0.3;
        if !self.body(actor).goal.is_some_and(same) {
            self.order(actor, Order::Go { to, run });
        }
    }

    /// `actor` goes on to where it heads for: round those who stand and talk
    /// and whom it keeps away from. Who walks turns to the way first.
    pub fn goes_on_to(&mut self, actor: usize, run: bool) {
        /// Farther round (degrees) than the first it turns before it sets
        /// out, until it is nearer than the second. One who walks stops to
        /// turn when it is farther round than the third.
        const TURNS: [f32; 3] = [55.0, 32.0, 100.0];
        /// For how long (ms) it waits for somebody who stands right in its way
        /// with no room beside them, and for how long with a box in its hands.
        const WAITS: [u64; 2] = [2500, 9000];
        /// It stands for so long (ms) at least before it goes on.
        const STOPS: u64 = 500;
        let to = self.actors[actor].person.to;
        let goes = self.body(actor).goes;
        let waits = self.actors[actor].person.waits != 0;
        let person = self.actors[actor].person;
        let arrives = self.now < person.besides && self.beside(actor).is_none();
        if (goes || waits) && !arrives && !self.looks_now(actor) {
            // The walk has planned anew, or has only now begun.
            if let Some(beside) = self.beside(actor).filter(|_| goes) {
                self.order(actor, Order::Corner(beside));
            }
            return;
        }
        if !goes && !run && self.lets_in(actor) {
            return;
        }
        let next = match self.goes_round(actor, to) {
            Some(_) if !run && waits && self.now < person.waits + STOPS => return,
            Some(next) => {
                self.person(actor).waits = 0;
                next
            }
            // Nobody waits in a panic.
            None if run => to,
            None if person.waits == 0
                || self.now < person.waits + WAITS[usize::from(person.load == Load::Carries)] =>
            {
                if person.waits == 0 {
                    if person.doing == Doing::Walk && self.goes_beside(actor) {
                        return;
                    }
                    self.person(actor).waits = self.now;
                }
                return self.halt(actor);
            }
            None if person.doing == Doing::Walk => {
                return self.thinks_again(actor);
            }
            None => to,
        };
        let first = self.first_point(actor, next, to);
        if person.doing == Doing::Walk && self.turns_back_again(actor, first) {
            return self.thinks_again(actor);
        }
        let stepping = self.steps_round(actor);
        let (_, yaw) = self.body(actor).way(first);
        let off = self.body(actor).off(yaw).abs();
        let turns = match goes {
            true if run => f32::INFINITY,
            // It steps out from between things first.
            true if self.is_led_out(actor) => f32::INFINITY,
            true => TURNS[2],
            false if self.squeezed(actor).is_some() => f32::INFINITY,
            false => TURNS[usize::from(stepping)],
        };
        if off > turns {
            if goes {
                self.halt(actor);
            }
            self.turns_round(actor, yaw, run);
            return;
        }
        if stepping {
            self.rest(actor);
        }
        if !run && self.is_hurt(actor) {
            self.walks_as(actor, "walk_hurt");
        }
        self.makes_for(actor, to, run);
        // It sets out the way that it has turned to: its own walk may find
        // another one that is as long, or a longer one.
        let strays = self.strays(actor, to).is_some() && !self.is_led_out(actor);
        if !goes || next != to || strays {
            self.order(actor, Order::Corner(if next != to { next } else { first }));
        }
    }

    /// `actor` does `family` over its walk from now on.
    pub fn walks_as(&mut self, actor: usize, family: &str) {
        let clip = self.book.family(family).goes_on;
        if clip.map(|clip| clip.animation) != Some(self.actors[actor].person.clip) {
            self.play(actor, clip);
        }
    }

    /// Whether `actor`, who turned round on its way a moment ago, turns round
    /// again to go to `next`: two ways are as long as each other, and people
    /// stand in both.
    fn turns_back_again(&mut self, actor: usize, next: Vec3) -> bool {
        /// How far round (degrees) that is.
        const ROUND: f32 = 110.0;
        /// How long (ms) one turn takes, and how long it remembers it.
        const TURNS: std::ops::Range<u64> = 700..6_000;
        let (body, now) = (self.body(actor), self.now);
        if !body.goes || body.off(body.way(next).1).abs() < ROUND {
            return false;
        }
        let turned = self.actors[actor].person.turned;
        let since = now - turned.min(now);
        if since >= TURNS.start {
            self.person(actor).turned = now;
        }
        turned != 0 && TURNS.contains(&since)
    }

    /// The point beside somebody that `actor` makes for first.
    fn beside(&self, actor: usize) -> Option<Vec3> {
        let person = &self.actors[actor].person;
        let ([x, y], body) = (person.beside, self.body(actor));
        let point = [x, y, body.at_floor()[2]];
        (self.now < person.besides && body.way(point).0 > NEARLY_THERE).then_some(point)
    }

    /// Where it goes now on its way to `to`. Once it has begun to walk round
    /// somebody it goes on with that. None when somebody is right in its way.
    fn goes_round(&mut self, actor: usize, to: Vec3) -> Option<Vec3> {
        /// Whom it meets sooner (seconds) than this has come into its way.
        const SOON: f32 = 0.6;
        let (now, person) = (self.now, self.actors[actor].person);
        if self.shuns(actor).is_some() {
            return Some(self.round(actor, to));
        }
        let beside = self.beside(actor);
        if let Some(beside) = beside.filter(|&beside| self.way_free(actor, beside, SOON)) {
            return Some(beside);
        }
        if now < person.besides {
            self.person(actor).besides = now;
        }
        let next = self.past_people(actor, to)?;
        let next = (self.strays(actor, to).filter(|_| next == to)).unwrap_or(next);
        if next != to {
            // At a slow walk.
            let ms = self.body(actor).way(next).0 * 1000.0;
            let person = self.person(actor);
            (person.beside, person.besides) = ([next[0], next[1]], now + 500 + ms as u64);
        }
        Some(next)
    }

    /// Somebody says something of their own voices for `when`.
    pub fn voice(&mut self, actor: usize, when: &str) {
        let Who::Resident(at) = self.body(actor).who else {
            return;
        };
        self.sounds(actor, self.area.residents[at].voice.get(when));
    }

    /// One of the area's sounds for `what` is heard from `actor`.
    pub fn sound(&mut self, actor: usize, what: &str) {
        self.sounds(actor, self.area.sounds.get(what));
    }

    /// One of `sounds` is heard from `actor`.
    fn sounds(&mut self, actor: usize, sounds: Option<&Vec<String>>) {
        let sounds = sounds.map_or(&[][..], Vec::as_slice);
        let nth = (self.roll(actor, 71) * sounds.len() as f32) as usize;
        if let Some(sound) = sounds.get(nth) {
            self.order(actor, Order::sound(sound));
        }
    }
}

/// The refuges of `area`, each at the height of the place nearest to it, for
/// the file says only where it is seen from above.
fn refuges(area: &Area, level: &CombatLevel) -> Vec<(Vec3, u32)> {
    let ground = |&[x, y]: &[f32; 2]| {
        let far = |place: &&Place| view::flat(place.at[0] - x, place.at[1] - y);
        let nearest = (area.places.iter()).min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let at = view::floor(level, [x, y, nearest.at[2]]);
        let nav = level.nav.as_ref()?;
        Some((at, nav.island_at(at, view::FLOOR, view::FLOOR)?))
    };
    area.refuges.iter().filter_map(ground).collect()
}

fn step(world: &mut World, query: &mut Bodies, things: &mut Things, living: &Living) {
    /// How often (ms) it is noted that the area is played.
    const NOTES: u64 = 1_000;
    /// After this long (ms) people have begun something else meanwhile.
    const LONG: u64 = 120_000;
    /// The length (ms) of an ordinary step.
    const STEP: u64 = 8;
    let (now, msec) = {
        let clock = world.resource::<Clock>();
        (clock.time_ms, clock.msec)
    };
    // `Clock::tick` starts anew in every session. The time is in the save, so
    // people go on in the same way each time that it is loaded.
    let tick = now / STEP;
    let area = &living.area;
    let bodies = view::bodies(world, query, area, now);
    let mut store = world
        .remove_resource::<ModKvStore>()
        .expect("every world has a store of mod values");
    let mut memory = Memory {
        store: &mut store,
        module: &living.module,
    };
    let visit = memory.visit();
    let away = visit.map_or(u64::MAX, |visit| now.saturating_sub(visit.played));
    // The store may be from a save made with other data (the mod was changed
    // since): then the numbers of the places and clips in it are not these.
    let mut data = [0; 8];
    data.copy_from_slice(&living.digest[..8]);
    let same = visit.is_some_and(|visit| visit.data == data) && away < LONG;
    if !same || away >= NOTES {
        memory.keep_visit(Visit { data, played: now });
    }
    let actors: Vec<Actor> = (bodies.iter().enumerate())
        .filter_map(|(at, body)| {
            let name = match body.who {
                Who::Resident(which) => area.residents[which].template.clone(),
                Who::Native(_) => format!("native {}", body.id),
                Who::Companion => format!("companion {}", body.id),
                Who::Other => return None,
            };
            let was = memory.person(&name);
            let person = was.unwrap_or(Person::default());
            Some(Actor {
                name,
                body: at,
                person: if same { person } else { person.anew() },
                was,
            })
        })
        .collect();
    // Those who came back at once find nothing told, or another area.
    let entered = away > LEFT || !memory.is_told();
    if entered {
        let people = actors.iter().map(|actor| &*actor.name).collect();
        memory.tidies(area, &people);
    }
    let shown: Vec<Option<Showing>> = (area.scenes.iter())
        .map(|scene| memory.showing(&scene.id).filter(|_| same))
        .collect();
    let boxes = memory.boxes().filter(|_| same);
    let trouble = memory.trouble();
    let walkmesh = &world.resource::<RuleBookRes>().0.walking.walkmesh;
    let level = world.resource::<CombatLevel>().clone();
    let mut day = Day {
        area,
        book: &living.book,
        refuges: refuges(area, &level),
        shut: view::shut(world, things),
        level,
        costs: WalkmeshCosts {
            preferred_clear_mm: walkmesh.preferred_clear_mm,
            narrow_max_pct: walkmesh.narrow_max_pct,
        },
        now,
        tick,
        msec: msec.into(),
        dt: msec as f32 / 1000.0,
        held: world.resource::<SceneHeld>().world,
        away,
        bodies,
        actors,
        showings: Vec::new(),
        boxes: boxes.clone().unwrap_or_else(|| Day::stocked(area)),
        trouble: trouble.unwrap_or(Trouble::default()),
        answers: (world.get_resource::<Parley>())
            .map_or(BTreeMap::new(), |parley| parley.answers.clone()),
        orders: Vec::new(),
    };
    day.showings = (shown.iter().zip(&area.scenes))
        .map(|(showing, scene)| {
            showing.unwrap_or(Showing {
                since: now + (scene.gap[0] * 300.0) as u64,
                ..Showing::default()
            })
        })
        .collect();
    day.notes_arms();
    for actor in 0..day.actors.len() {
        day.react(actor);
        day.live(actor);
        day.gets_out(actor);
        if day.looks_now(actor) {
            day.person(actor).looks = day.heeds(actor);
        }
    }
    day.law();
    day.scenes();
    day.tidies();
    day.unpacks();
    day.lands();
    for actor in 0..day.actors.len() {
        day.keeps_still(actor);
    }
    for actor in &day.actors {
        if actor.was != Some(actor.person) {
            memory.keep_person(&actor.name, &actor.person);
        }
    }
    for ((scene, showing), was) in area.scenes.iter().zip(&day.showings).zip(&shown) {
        if *was != Some(*showing) {
            memory.keep_showing(&scene.id, showing);
        }
    }
    let mut shown: Vec<(bool, Shown)> = (day.actors.iter())
        .map(|actor| {
            let body = &day.bodies[actor.body];
            let shown = Shown {
                id: body.id,
                looks: actor.person.looks,
                keeps: match actor.person.boxed {
                    NOTHING => actor.person.keeps,
                    boxed => boxed,
                },
            };
            (matches!(body.who, Who::Native(_)), shown)
        })
        .filter(|(_, shown)| shown.looks != NOBODY || shown.keeps != NOTHING)
        .collect();
    // Without room for all, first a glance of one of the game's own
    // characters is left out.
    shown.sort_by_key(|(native, shown)| (shown.keeps == NOTHING, *native));
    let shown: Vec<Shown> = (shown.into_iter().map(|(_, shown)| shown))
        .take(MOST_SHOWN)
        .collect();
    memory.show(&shown);
    if entered || boxes.as_ref() != Some(&day.boxes) {
        memory.keep_boxes(&day.boxes);
    }
    if trouble.unwrap_or(Trouble::default()) != day.trouble {
        memory.keep_trouble(&day.trouble);
    }
    world.insert_resource(store);
    let Day { bodies, orders, .. } = day;
    view::carry_out(world, area, &bodies, orders);
}

impl Person {
    /// Whether it does something that may be broken off for a scene.
    pub(crate) fn free(&self) -> bool {
        matches!(self.doing, Doing::Stand | Doing::Stay)
            && self.alarm == 0
            && self.load == Load::None
            && self.keeps == NOTHING
    }
}
