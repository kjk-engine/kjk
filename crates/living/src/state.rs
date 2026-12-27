//! What a living area remembers from step to step: what each of its people
//! is doing, and how far each scene is. It is kept in the simulation's store
//! of mod values, so saves, recordings and a module left behind have it.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::cold_cx::{
    KvSync, KvValue, MAX_ALL_PEERS_KV_BYTES_PER_MOD, MAX_KV_BYTES_PER_MOD, MAX_KV_VALUE_BYTES,
};
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_world::ModKvStore;
use sim_world::kv::KvSection;
use sim_world::object::LIVING_STORE;

use crate::haul;
use crate::stance::STANCES;
use crate::{Area, Living};

/// No place, clip or person.
pub const NONE: u16 = u16::MAX;
/// How many clips in a row a person can have waiting.
pub const QUEUE: usize = 4;
/// The most fear there is, and how much of it goes each second.
pub const MOST_FEAR: f32 = 1000.0;
const CALMS_PER_S: f32 = 20.0;
/// No thing (`Person::keeps`), and nobody (`Person::looks`).
pub const NOTHING: u8 = u8::MAX;
pub const NOBODY: u32 = u32::MAX;

/// What a person is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Doing {
    /// It has just been put into the area.
    #[default]
    New,
    /// It stands and thinks what to do next.
    Stand,
    /// It walks to its place.
    Walk,
    /// It steps into its place and turns the way the place faces.
    Settle,
    /// It is at its place and does what one does there.
    Stay,
    /// It gets up from its place.
    Leave,
    /// It lifts a box.
    Lift,
    /// It plays the clips in its queue, and then goes on.
    Act,
    /// It runs away.
    Flee,
    /// It is in a scene, which tells it what to do.
    Scene,
    /// It runs to tell somebody of a crime it saw (`crime`).
    Report,
    /// It looks for one who has done a crime, and stops them.
    Duty,
    /// It helps somebody up who was struck down (`aid`).
    Help,
    /// It is out of it: dead or knocked down.
    Down,
    /// It stands tense before somebody dangerous (`stance`).
    Guard,
    /// It steps back from them, and faces them.
    Yield,
}

impl Doing {
    const ALL: [Doing; 16] = [
        Doing::New,
        Doing::Stand,
        Doing::Walk,
        Doing::Settle,
        Doing::Stay,
        Doing::Leave,
        Doing::Lift,
        Doing::Act,
        Doing::Flee,
        Doing::Scene,
        Doing::Report,
        Doing::Duty,
        Doing::Help,
        Doing::Down,
        Doing::Guard,
        Doing::Yield,
    ];
}

/// What a person has to do with a box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Load {
    #[default]
    None,
    /// It lifts one that is on the ground still.
    Lifts,
    Carries,
    /// It puts it down and has it in its hands still.
    Puts,
    /// It has dropped it, and will come back for it.
    Dropped,
}

impl Load {
    const ALL: [Load; 5] = [
        Load::None,
        Load::Lifts,
        Load::Carries,
        Load::Puts,
        Load::Dropped,
    ];
}

/// How something came to where it lies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lies {
    /// Somebody put it there, or it always was there: a box.
    #[default]
    Put,
    /// Hands let go of it.
    Fallen,
    /// It stands where it belongs: a tool.
    Stands,
}

impl Lies {
    const ALL: [Lies; 3] = [Lies::Put, Lies::Fallen, Lies::Stands];
}

/// A box on the ground, or a tool that stands at its place or was dropped
/// (metres and degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lying {
    /// Which of the area's things it is (`Area::thing`).
    pub thing: u8,
    pub at: [f32; 3],
    pub yaw: f32,
    pub lies: Lies,
    /// When (sim ms) it was put there.
    pub since: u64,
}

/// Of how many people at most the views get what they look at and what they
/// have in their hands: a mod may send each player only so much
/// (`MAX_ALL_PEERS_KV_BYTES_PER_MOD`).
pub const MOST_SHOWN: usize = 36;

/// What the views draw of a person beside its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub id: u32,
    pub looks: u32,
    /// What it has in the hand, or the box it has in both.
    pub keeps: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Person {
    pub doing: Doing,
    /// When (sim ms) it began that, and when it is due to end.
    pub since: u64,
    pub until: u64,
    /// The place it has taken, and which of the place's activities it does.
    pub place: u16,
    pub does: u8,
    /// The places it was at last, and the one it did not get to since.
    pub last: [u16; 2],
    pub missed: u16,
    /// The place it goes to next: it chose that before it got up.
    pub next: u16,
    /// The place that a fright drove it from, until it goes back there or
    /// has found another.
    pub back: u16,
    /// Until when it feels that it was struck down, and spares itself.
    pub hurt: u64,
    /// The clip it plays (`Entry::animation`), when that began, and when it
    /// plays another.
    pub clip: u16,
    pub began: u64,
    pub turn: u64,
    /// The clips it plays next, a loop for `loop_ms`.
    pub queue: [u16; QUEUE],
    pub loop_ms: u32,
    /// Where it walks (metres) and the way it then faces.
    pub to: [f32; 3],
    pub yaw: f32,
    /// How often in a row it did not get where it wanted.
    pub tries: u8,
    /// How it stands before somebody dangerous (`stance`).
    pub stance: u8,
    pub load: Load,
    /// Its fear when it last changed, when that was, and of whom.
    fear: f32,
    feared: u64,
    pub of: u32,
    /// How alarmed it has shown itself to be (`react`).
    pub alarm: u8,
    /// How often it was run into lately, and when last.
    pub bumps: u8,
    pub bumped: u64,
    /// Since when a weapon was pointed at it, and when it last was.
    pub menaced: [u64; 2],
    /// Whom it looks at (`heed`).
    pub looks: u32,
    /// Whom it has last seen lie there, struck down (`aid`).
    pub minded: u32,
    /// The tool it has in its right hand, also while a clip plays that has
    /// nothing there.
    pub keeps: u8,
    /// The box it has in both hands.
    pub boxed: u8,
    /// When it last made room for somebody it keeps away from.
    pub backed: u64,
    /// The point beside some who talk that it walks to first, and until when
    /// (`Day::goes_on_to`).
    pub beside: [f32; 2],
    pub besides: u64,
    /// Since when it waits for somebody who stands in its way, 0 while it
    /// does not.
    pub waits: u64,
    /// When it last turned round on this walk, 0 when it did not. For one of
    /// the law's people: since when it stands where it has gone.
    pub turned: u64,
    /// How often it works before it rests again (`Role::shifts`).
    pub shifts: u8,
    /// The place it keeps free for the box it is about to lift, and then
    /// carries there.
    pub brings: u16,
    /// When it last remarked on a player (`recall`).
    pub said: u64,
}

impl Default for Person {
    fn default() -> Person {
        Person {
            doing: Doing::New,
            since: 0,
            until: 0,
            place: NONE,
            does: 0,
            last: [NONE; 2],
            missed: NONE,
            next: NONE,
            back: NONE,
            hurt: 0,
            clip: NONE,
            began: 0,
            turn: 0,
            queue: [NONE; QUEUE],
            loop_ms: 0,
            to: [0.0; 3],
            yaw: 0.0,
            tries: 0,
            stance: 0,
            load: Load::None,
            fear: 0.0,
            feared: 0,
            of: u32::MAX,
            alarm: 0,
            bumps: 0,
            bumped: 0,
            menaced: [0; 2],
            looks: NOBODY,
            minded: NOBODY,
            keeps: NOTHING,
            boxed: NOTHING,
            backed: 0,
            beside: [0.0; 2],
            besides: 0,
            waits: 0,
            turned: 0,
            shifts: 0,
            brings: NONE,
            said: 0,
        }
    }
}

impl Person {
    /// The same person in an area whose places and clips are others now: it
    /// is at home again, and as afraid as it was.
    pub fn anew(self) -> Person {
        Person {
            fear: self.fear,
            feared: self.feared,
            of: self.of,
            hurt: self.hurt,
            said: self.said,
            ..Person::default()
        }
    }

    /// Begins `doing` now, for `ms`.
    pub fn begin(&mut self, doing: Doing, now: u64, ms: u64) {
        if self.doing == Doing::Scene && doing != Doing::Scene {
            // The scene had it take that place.
            self.next = NONE;
        }
        self.doing = doing;
        self.since = now;
        self.until = now.saturating_add(ms);
        self.waits = 0;
        self.turned = 0;
        self.queue = [NONE; QUEUE];
    }

    pub fn fear(&self, now: u64) -> f32 {
        let gone = now.saturating_sub(self.feared) as f32 / 1000.0 * CALMS_PER_S;
        (self.fear - gone).max(0.0)
    }

    /// `more` fear of `whom`, up to `most`.
    pub fn frighten(&mut self, now: u64, more: f32, most: f32, whom: u32) {
        let had = self.fear(now);
        self.fear = (had + more).min(most.min(MOST_FEAR)).max(had);
        self.feared = now;
        self.of = whom;
    }

    /// The places that are kept free for it.
    pub fn keeps_free(&self) -> [u16; 3] {
        [self.place, self.brings, self.next]
    }

    pub fn leaves(&mut self) {
        match self.doing {
            _ if self.place == NONE => (),
            Doing::Walk | Doing::Settle => self.missed = self.place,
            _ => {
                self.last = [self.place, self.last[0]];
                self.missed = NONE;
            }
        }
        self.place = NONE;
        // It goes on with a box that it only had to put down.
        if self.load != Load::Dropped {
            self.brings = NONE;
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.u8(self.doing as u8);
        out.u64(self.since);
        out.u64(self.until);
        out.u16(self.place);
        out.u8(self.does);
        for id in (self.last.into_iter())
            .chain([self.missed, self.next, self.back, self.clip])
            .chain(self.queue)
        {
            out.u16(id);
        }
        out.u64(self.turn);
        out.u32(self.loop_ms);
        for number in self.to.into_iter().chain([self.yaw, self.fear]) {
            out.f32(number);
        }
        out.u8(self.tries);
        out.u8(self.load as u8);
        out.u64(self.feared);
        out.u32(self.of);
        out.u8(self.alarm);
        out.u8(self.bumps);
        out.u64(self.bumped);
        for when in self.menaced.into_iter().chain([self.began]) {
            out.u64(when);
        }
        out.u32(self.looks);
        out.u32(self.minded);
        out.u8(self.keeps);
        out.u8(self.boxed);
        out.u64(self.backed);
        self.beside.into_iter().for_each(|at| out.f32(at));
        out.u64(self.besides);
        out.u64(self.waits);
        out.u64(self.turned);
        out.u8(self.shifts);
        out.u16(self.brings);
        out.u64(self.hurt);
        out.u8(self.stance);
        out.u64(self.said);
        out.0
    }

    fn decode(bytes: &[u8]) -> Result<Person, DecodeError> {
        let mut input = ByteReader::new("resident", bytes);
        let at = input.at();
        let doing = usize::from(input.u8()?);
        let doing = *(Doing::ALL.get(doing)).ok_or_else(|| input.invalid("doing", at))?;
        let (since, until, place, does) = (input.u64()?, input.u64()?, input.u16()?, input.u8()?);
        let last = [input.u16()?, input.u16()?];
        let [missed, next, back] = [input.u16()?, input.u16()?, input.u16()?];
        let clip = input.u16()?;
        let mut queue = [NONE; QUEUE];
        for id in &mut queue {
            *id = input.u16()?;
        }
        let (turn, loop_ms) = (input.u64()?, input.u32()?);
        let to = [input.f32()?, input.f32()?, input.f32()?];
        let person = Person {
            doing,
            since,
            until,
            place,
            does,
            last,
            missed,
            next,
            back,
            clip,
            turn,
            queue,
            loop_ms,
            to,
            yaw: input.f32()?,
            fear: input.f32()?,
            tries: input.u8()?,
            load: {
                let at = input.at();
                let load = usize::from(input.u8()?);
                *(Load::ALL.get(load)).ok_or_else(|| input.invalid("load", at))?
            },
            feared: input.u64()?,
            of: input.u32()?,
            alarm: input.u8()?,
            bumps: input.u8()?,
            bumped: input.u64()?,
            menaced: [input.u64()?, input.u64()?],
            began: input.u64()?,
            looks: input.u32()?,
            minded: input.u32()?,
            keeps: input.u8()?,
            boxed: input.u8()?,
            backed: input.u64()?,
            beside: [input.f32()?, input.f32()?],
            besides: input.u64()?,
            waits: input.u64()?,
            turned: input.u64()?,
            shifts: input.u8()?,
            brings: input.u16()?,
            hurt: input.u64()?,
            stance: {
                let at = input.at();
                let stance = input.u8()?;
                (usize::from(stance) < STANCES.len())
                    .then_some(stance)
                    .ok_or_else(|| input.invalid("stance", at))?
            },
            said: input.u64()?,
        };
        input.finish()?;
        Ok(person)
    }
}

/// How far a scene is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Showing {
    /// Which beat plays, from 1; 0 while the scene rests.
    pub beat: u8,
    /// When the beat began, or when the scene may play again.
    pub since: u64,
    /// Who plays each part (sim ids), in the order of the parts' names.
    pub cast: [u32; PARTS],
}

/// The most parts a scene has.
pub const PARTS: usize = 4;

impl Showing {
    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.u8(self.beat);
        out.u64(self.since);
        for id in self.cast {
            out.u32(id);
        }
        out.0
    }

    fn decode(bytes: &[u8]) -> Result<Showing, DecodeError> {
        let mut input = ByteReader::new("scene", bytes);
        let mut showing = Showing {
            beat: input.u8()?,
            since: input.u64()?,
            cast: [0; PARTS],
        };
        for id in &mut showing.cast {
            *id = input.u32()?;
        }
        input.finish()?;
        Ok(showing)
    }
}

/// How far the trouble is that a crime has brought (`crime`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Quiet,
    /// A witness is on the way to tell somebody of it.
    Seen,
    /// It tells them.
    Told,
    /// The law's people look for the culprit.
    Hunt,
    /// They have stopped them, and talk.
    Talk,
    Fight,
}

impl Stage {
    const ALL: [Stage; 6] = [
        Stage::Quiet,
        Stage::Seen,
        Stage::Told,
        Stage::Hunt,
        Stage::Talk,
        Stage::Fight,
    ];
}

/// The worst that a player has done lately, as people remember it (`recall`):
/// each is worse than the one before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Deed {
    #[default]
    None,
    /// Held a weapon at somebody.
    Menaced,
    /// Struck somebody down.
    Struck,
    /// Fought with the law's own people.
    Fought,
    Killed,
}

impl Deed {
    pub const ALL: [Deed; 5] = [
        Deed::None,
        Deed::Menaced,
        Deed::Struck,
        Deed::Fought,
        Deed::Killed,
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Trouble {
    pub stage: Stage,
    /// When the stage is over, if nothing else ends it.
    pub until: u64,
    /// Who did it, who saw it, and who is told or speaks to the culprit.
    pub culprit: u32,
    pub witness: u32,
    pub speaker: u32,
    /// Where the culprit was last seen (metres).
    pub last: [f32; 3],
    /// What people remember, who did it, and until when they do.
    pub deed: Deed,
    pub doer: u32,
    pub recalls: u64,
    /// To whom it was done, where people last saw the culprit go, and whether
    /// one of them has told that yet.
    pub victim: u32,
    pub went: [f32; 3],
    pub told: bool,
    /// How many of the players and their companions have a weapon out, and
    /// who took one out last, and when.
    pub arms: u8,
    pub drew: u32,
    pub drawn: u64,
    /// When one of them last struck, fired or fought.
    pub raged: u64,
    /// When somebody last remarked on a player, and with which line.
    pub said: u64,
    pub line: u32,
}

impl Trouble {
    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.u8(self.stage as u8);
        out.u8(self.deed as u8);
        for when in [self.until, self.recalls, self.drawn, self.raged, self.said] {
            out.u64(when);
        }
        for id in [
            self.culprit,
            self.witness,
            self.speaker,
            self.victim,
            self.drew,
            self.doer,
            self.line,
        ] {
            out.u32(id);
        }
        for number in self.last.into_iter().chain(self.went) {
            out.f32(number);
        }
        out.u8(u8::from(self.told));
        out.u8(self.arms);
        out.0
    }

    fn decode(bytes: &[u8]) -> Result<Trouble, DecodeError> {
        let mut input = ByteReader::new("trouble", bytes);
        let at = input.at();
        let stage = usize::from(input.u8()?);
        let stage = *(Stage::ALL.get(stage)).ok_or_else(|| input.invalid("stage", at))?;
        let at = input.at();
        let deed = usize::from(input.u8()?);
        let deed = *(Deed::ALL.get(deed)).ok_or_else(|| input.invalid("deed", at))?;
        let mut whens = [0; 5];
        for when in &mut whens {
            *when = input.u64()?;
        }
        let mut ids = [0; 7];
        for id in &mut ids {
            *id = input.u32()?;
        }
        let mut points = [[0.0; 3]; 2];
        for number in points.as_flattened_mut() {
            *number = input.f32()?;
        }
        let [until, recalls, drawn, raged, said] = whens;
        let [culprit, witness, speaker, victim, drew, doer, line] = ids;
        let [last, went] = points;
        let trouble = Trouble {
            stage,
            until,
            culprit,
            witness,
            speaker,
            last,
            deed,
            doer,
            recalls,
            victim,
            went,
            told: input.u8()? != 0,
            arms: input.u8()?,
            drew,
            drawn,
            raged,
            said,
            line,
        };
        input.finish()?;
        Ok(trouble)
    }
}

/// Reads and writes `module`'s values in the store.
pub struct Memory<'a> {
    pub store: &'a mut ModKvStore,
    pub module: &'a str,
}

/// What everybody in `living`'s area does, by name, for a test's log. Only
/// the authority knows.
pub fn doings(sections: &[KvSection], living: &Living) -> Vec<(String, String)> {
    let own = sections
        .iter()
        .find(|section| section.mod_id == LIVING_STORE);
    let of_module = own
        .into_iter()
        .flat_map(|own| &own.entries)
        .filter_map(|(key, value)| {
            let name = key.strip_prefix(&living.module)?.strip_prefix('/')?;
            let KvValue::Bytes(bytes) = value else {
                return None;
            };
            if name == VISIT || name.starts_with(BOXES) {
                return None;
            }
            if name == TROUBLE {
                let stage = Trouble::decode(bytes).ok()?.stage;
                return Some((name.to_string(), format!("{stage:?}")));
            }
            if let Some(scene) = name.strip_prefix(SCENE) {
                let beat = Showing::decode(bytes).ok()?.beat;
                return Some((format!("scene {scene}"), format!("beat {beat}")));
            }
            let person = Person::decode(bytes).ok()?;
            let place = living.area.places.get(usize::from(person.place));
            let place = place.map_or("-", |place| &*place.id);
            let clip = living.book.played_by(person.clip);
            let clip = clip.map_or("-", |clip| &*clip.name);
            let line = format!(
                "{:?} at {place}, clip {clip}, load {:?}, began {}",
                person.doing, person.load, person.began
            );
            Some((name.to_string(), line))
        });
    of_module.collect()
}

/// The boxes and tools that lie in `module`, as the views of every player
/// see them.
pub fn boxes_in(sections: &[KvSection], module: &str) -> Vec<Lying> {
    seen_by_all(sections, module, BOXES)
}

/// Whom `module`'s people look at and what they keep in their hands, as the
/// views of every player see it.
pub fn shown_in(sections: &[KvSection], module: &str) -> Vec<Shown> {
    seen_by_all(sections, module, SHOWN)
}

fn seen_by_all<T: Listed>(sections: &[KvSection], module: &str, name: &str) -> Vec<T> {
    let own = sections
        .iter()
        .find(|section| section.mod_id == LIVING_STORE);
    let value = |nth: usize| {
        let key = list_key(module, name, nth);
        let (_, value) = own?.entries.iter().find(|(name, _)| *name == key)?;
        Some(value)
    };
    read_list(value).unwrap_or(Vec::new())
}

/// Names of the area's own values. The others are of its people.
const VISIT: &str = "visit";
const TROUBLE: &str = "trouble";
const SCENE: &str = "scene ";
const BOXES: &str = "boxes ";
const SHOWN: &str = "shown ";

/// What is kept in lists, so many to a value: a value of the store has a
/// most size (`MAX_KV_VALUE_BYTES`).
trait Listed: Sized {
    const BYTES: usize;
    fn write(&self, out: &mut Writer);
    fn read(input: &mut ByteReader) -> Result<Self, DecodeError>;
}

impl Listed for Shown {
    const BYTES: usize = 9;

    fn write(&self, out: &mut Writer) {
        out.u32(self.id);
        out.u32(self.looks);
        out.u8(self.keeps);
    }

    fn read(input: &mut ByteReader) -> Result<Shown, DecodeError> {
        Ok(Shown {
            id: input.u32()?,
            looks: input.u32()?,
            keeps: input.u8()?,
        })
    }
}

impl Listed for Lying {
    const BYTES: usize = 26;

    fn write(&self, out: &mut Writer) {
        out.u8(self.thing);
        out.u8(self.lies as u8);
        for number in self.at.into_iter().chain([self.yaw]) {
            out.f32(number);
        }
        out.u64(self.since);
    }

    fn read(input: &mut ByteReader) -> Result<Lying, DecodeError> {
        let thing = input.u8()?;
        let at = input.at();
        let lies = usize::from(input.u8()?);
        Ok(Lying {
            thing,
            lies: *(Lies::ALL.get(lies)).ok_or_else(|| input.invalid("lies", at))?,
            at: [input.f32()?, input.f32()?, input.f32()?],
            yaw: input.f32()?,
            since: input.u64()?,
        })
    }
}

fn list_key(module: &str, name: &str, nth: usize) -> String {
    format!("{module}/{name}{nth}")
}

/// How many bytes the store counts for a value of `bytes` whose key has so
/// many letters (`KvValue::encoded_len`).
const fn entry(key: usize, bytes: usize) -> usize {
    2 + key + 3 + bytes
}

/// How many bytes a list of `count` takes there.
const fn list_bytes<T: Listed>(count: usize) -> usize {
    const KEY: usize = MODULE + "/boxes 0".len();
    count * T::BYTES + count.div_ceil(per_value::<T>()) * entry(KEY, 1)
}

/// How many of a list one value has.
const fn per_value<T: Listed>() -> usize {
    (MAX_KV_VALUE_BYTES - 1) / T::BYTES
}

/// The most letters a module's name has, and a template's.
const MODULE: usize = 16;

const _: () = assert!(
    list_bytes::<Lying>(haul::MOST) + list_bytes::<Shown>(MOST_SHOWN)
        <= MAX_ALL_PEERS_KV_BYTES_PER_MOD,
    "the views get everything that they draw"
);

/// How many bytes of the store `area` takes at most with so many `people`,
/// companions who come later among them.
pub fn takes(area: &Area, people: usize) -> usize {
    /// So many more may come.
    const COME: usize = 4;
    /// The most letters a person's name has (`plugin::step`).
    const NAME: usize = 20;
    let person = entry(MODULE + 1 + NAME, Person::default().encode().len());
    let showing = Showing::default().encode().len();
    let scenes: usize = (area.scenes.iter())
        .map(|scene| entry(MODULE + 1 + SCENE.len() + scene.id.len(), showing))
        .sum();
    // What the views get, the same boxes as the authority has them, and the
    // crimes and the visit.
    (people + COME) * person + scenes + 3 * MAX_ALL_PEERS_KV_BYTES_PER_MOD
}

/// The list that `value` has the values of, by their numbers. An empty list
/// has a value too.
fn read_list<'a, T: Listed>(value: impl Fn(usize) -> Option<&'a KvValue>) -> Option<Vec<T>> {
    let mut all = Vec::new();
    let mut nth = 0;
    while let Some(KvValue::Bytes(bytes)) = value(nth) {
        let mut input = ByteReader::new("living list", bytes);
        for _ in 0..input.u8().ok()? {
            all.push(T::read(&mut input).ok()?);
        }
        input.finish().ok()?;
        nth += 1;
    }
    (nth > 0).then_some(all)
}

/// When the area was played last, and with which data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visit {
    /// The beginning of the digest of the data (`Living::digest`): of
    /// another's the numbers of the places and clips are not these.
    pub data: [u8; 8],
    pub played: u64,
}

impl Memory<'_> {
    fn get(&self, sync: KvSync, name: &str) -> Option<&KvValue> {
        (self.store).get(LIVING_STORE, sync, &format!("{}/{name}", self.module))
    }

    /// Everything fits, by the numbers that `Area::read` lets a file have and
    /// because `tidies` makes room. What does not is said once, and is as it
    /// was when it is read.
    fn set(&mut self, sync: KvSync, name: &str, value: KvValue) {
        static SAID: std::sync::Once = std::sync::Once::new();
        let key = format!("{}/{name}", self.module);
        if let Err(why) = self.store.set(LIVING_STORE, sync, &key, value) {
            SAID.call_once(|| eprintln!("living: {key} is not kept: {why}"));
        }
    }

    /// The boxes that lie about, once there are any.
    pub fn boxes(&self) -> Option<Vec<Lying>> {
        read_list(|nth| self.get(KvSync::AuthorityOnly, &format!("{BOXES}{nth}")))
    }

    /// Keeps the boxes, and tells the views of every player.
    pub fn keep_boxes(&mut self, boxes: &[Lying]) {
        for sync in [KvSync::AuthorityOnly, KvSync::AllPeers] {
            self.keep_list(sync, BOXES, boxes);
        }
    }

    /// Tells the views of every player what they draw of the people.
    pub fn show(&mut self, shown: &[Shown]) {
        self.keep_list(KvSync::AllPeers, SHOWN, shown);
    }

    fn keep_list<T: Listed>(&mut self, sync: KvSync, name: &str, list: &[T]) {
        let most = per_value::<T>();
        let count = list.len().div_ceil(most).max(1);
        for nth in 0..count {
            let part = list.chunks(most).nth(nth).unwrap_or(&[]);
            let mut out = Writer::default();
            out.u8(part.len() as u8);
            part.iter().for_each(|one| one.write(&mut out));
            let (name, value) = (format!("{name}{nth}"), KvValue::Bytes(out.0));
            if self.get(sync, &name) != Some(&value) {
                self.set(sync, &name, value);
            }
        }
        let mut nth = count;
        while (self.store)
            .remove(LIVING_STORE, sync, &list_key(self.module, name, nth))
            .is_some()
        {
            nth += 1;
        }
    }

    /// Whether the views are told of this area, and of no other.
    pub fn is_told(&self) -> bool {
        let first = list_key(self.module, BOXES, 0);
        let own = self.store.namespaces().get(LIVING_STORE);
        own.is_some_and(|own| {
            own.all_peers.contains_key(&first)
                && (own.all_peers.keys())
                    .all(|key| split(key).is_some_and(|(module, _)| module == self.module))
        })
    }

    /// Forgets what nobody asks for any more when `area` is entered: what
    /// the views saw of other areas, those of `people` who are gone, and all
    /// but the crimes of the areas that were left longest ago, for which
    /// there is no room beside this one.
    pub fn tidies(&mut self, area: &Area, people: &BTreeSet<&str>) {
        /// An area that was left: when, and how many bytes it takes.
        #[derive(Default)]
        struct Left {
            played: u64,
            bytes: usize,
        }
        let Some(own) = self.store.namespaces().get(LIVING_STORE) else {
            return;
        };
        let mut room = MAX_KV_BYTES_PER_MOD.saturating_sub(takes(area, people.len()));
        let mut left: BTreeMap<&str, Left> = BTreeMap::new();
        for (key, value) in &own.authority_only {
            let Some((module, name)) = split(key).filter(|(module, _)| *module != self.module)
            else {
                continue;
            };
            let bytes = 2 + key.len() + value.encoded_len();
            if name == TROUBLE {
                room = room.saturating_sub(bytes);
                continue;
            }
            let left = left.entry(module).or_default();
            left.bytes += bytes;
            if name == VISIT {
                left.played = read_visit(value).map_or(0, |visit| visit.played);
            }
        }
        let mut kept: Vec<(&str, Left)> = left.into_iter().collect();
        kept.sort_by_key(|(_, left)| std::cmp::Reverse(left.played));
        kept.retain(|(_, left)| {
            let fits = left.bytes <= room;
            room -= if fits { left.bytes } else { 0 };
            fits
        });
        let of_area = |name: &str| {
            [VISIT, TROUBLE].contains(&name)
                || [SCENE, BOXES].iter().any(|list| name.starts_with(list))
        };
        let goes = |key: &&String| {
            split(key).is_none_or(|(module, name)| match module == self.module {
                true => !of_area(name) && !people.contains(name),
                false => name != TROUBLE && !kept.iter().any(|(kept, _)| *kept == module),
            })
        };
        let gone: Vec<String> = own.authority_only.keys().filter(goes).cloned().collect();
        let own_key = |key: &&String| split(key).is_some_and(|(module, _)| module == self.module);
        let unseen: Vec<String> = (own.all_peers.keys())
            .filter(|key| !own_key(key))
            .cloned()
            .collect();
        for (sync, keys) in [(KvSync::AuthorityOnly, gone), (KvSync::AllPeers, unseen)] {
            for key in keys {
                self.store.remove(LIVING_STORE, sync, &key);
            }
        }
    }

    fn read<T>(&self, name: &str, decode: impl Fn(&[u8]) -> Result<T, DecodeError>) -> Option<T> {
        match self.get(KvSync::AuthorityOnly, name)? {
            KvValue::Bytes(bytes) => decode(bytes).ok(),
            _ => None,
        }
    }

    fn write(&mut self, name: &str, bytes: Vec<u8>) {
        self.set(KvSync::AuthorityOnly, name, KvValue::Bytes(bytes));
    }

    pub fn visit(&self) -> Option<Visit> {
        read_visit(self.get(KvSync::AuthorityOnly, VISIT)?)
    }

    pub fn keep_visit(&mut self, visit: Visit) {
        let mut out = Writer::default();
        visit.data.into_iter().for_each(|byte| out.u8(byte));
        out.u64(visit.played);
        self.write(VISIT, out.0);
    }

    pub fn person(&self, name: &str) -> Option<Person> {
        self.read(name, Person::decode)
    }

    pub fn keep_person(&mut self, name: &str, person: &Person) {
        self.write(name, person.encode());
    }

    pub fn trouble(&self) -> Option<Trouble> {
        self.read(TROUBLE, Trouble::decode)
    }

    pub fn keep_trouble(&mut self, trouble: &Trouble) {
        self.write(TROUBLE, trouble.encode());
    }

    pub fn showing(&self, scene: &str) -> Option<Showing> {
        self.read(&format!("{SCENE}{scene}"), Showing::decode)
    }

    pub fn keep_showing(&mut self, scene: &str, showing: &Showing) {
        self.write(&format!("{SCENE}{scene}"), showing.encode());
    }
}

/// The module and the name in it that `key` is of.
fn split(key: &str) -> Option<(&str, &str)> {
    key.split_once('/')
}

fn read_visit(value: &KvValue) -> Option<Visit> {
    let KvValue::Bytes(bytes) = value else {
        return None;
    };
    let mut input = ByteReader::new("visit", bytes);
    let mut data = [0; 8];
    for byte in &mut data {
        *byte = input.u8().ok()?;
    }
    let played = input.u64().ok()?;
    input.finish().ok()?;
    Some(Visit { data, played })
}
