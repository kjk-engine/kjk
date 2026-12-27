//! `living/<module>.toml`: who lives in an area and what there is to do.

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::cold_cx::MAX_KV_BYTES_PER_MOD;

/// The file's folder in a mod.
pub const FOLDER: &str = "living/";

/// One area's living data. Places and points are in metres, bearings in
/// degrees (0 along +X, counting to the left).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    /// What one can do, by name.
    #[serde(default, rename = "activity")]
    pub activities: BTreeMap<String, Activity>,
    #[serde(default, rename = "place")]
    pub places: Vec<Place>,
    #[serde(default, rename = "resident")]
    pub residents: Vec<Resident>,
    /// What people of a kind do all day, by that kind. Those of a kind that
    /// has no role use every place that is for them.
    #[serde(default, rename = "role")]
    pub roles: BTreeMap<String, Role>,
    /// Characters of the game's own who stay where the game has them.
    #[serde(default, rename = "native")]
    pub natives: Vec<Native>,
    /// What the player's companions do on the spot while the player stands
    /// still. They use the places near the player as well.
    #[serde(default)]
    pub companions: Vec<String>,
    #[serde(default, rename = "scene")]
    pub scenes: Vec<Scene>,
    /// What comes of a crime, if anything does.
    #[serde(default)]
    pub law: Option<Law>,
    /// Where those who run away run to.
    #[serde(default)]
    pub refuges: Vec<[f32; 2]>,
    /// Gestures, by the numbers that scripts have for them, which the game's
    /// scripts have its characters make every few seconds. While nobody holds
    /// a conversation they do not make them, for they do something already.
    #[serde(default)]
    pub ignores: Vec<u16>,
    /// The things in people's hands, by the name the clips use.
    #[serde(default, rename = "thing")]
    pub things: BTreeMap<String, Thing>,
    /// The sounds of the clips' events, by event: sounds of the game, one of
    /// which is played.
    #[serde(default, rename = "sound")]
    pub sounds: BTreeMap<String, Vec<String>>,
    /// What one hears of the place itself: a fire, a radio, a generator.
    #[serde(default, rename = "noise")]
    pub noises: Vec<Noise>,
    /// The conversation (a DLG) that has the residents' remarks as its
    /// entries (`Resident::remarks`).
    #[serde(default)]
    pub remarks: String,
}

/// Who looks after the peace in an area: a witness of a crime tells one of
/// `told`, and the residents of the kind `sends` come and stop the culprit.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Law {
    /// The tags of characters of the game's own.
    pub told: Vec<String>,
    pub sends: String,
}

/// Something that sounds at one point of the area, again and again.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Noise {
    pub at: [f32; 3],
    /// Sounds of the game, one of which is played each time.
    pub sounds: Vec<String>,
    /// How long after one began the next does (seconds), at least and at
    /// most. As long as the sound is, it goes on without a break.
    pub every: [f32; 2],
    /// How far off (metres) it is as loud as it is at all, and how far off one
    /// hears nothing of it any more.
    pub heard: [f32; 2],
    /// How loud it is at most, from 0 to 1.
    #[serde(default = "one")]
    pub loud: f32,
}

/// Something to do at a place. Each clip is named by its family: `lean_back`
/// stands for `lean_back_start`, `lean_back_loop` and `lean_back_end`, those
/// of them there are, or for the one clip `lean_back` played once.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    /// The first is what it begins and ends with, the rest it changes to
    /// now and then while it stays.
    #[serde(default)]
    pub clips: Vec<String>,
    /// What it plays in company: while it has the word, and while another
    /// has it.
    #[serde(default)]
    pub speak: Vec<String>,
    #[serde(default)]
    pub listen: Vec<String>,
    /// How long it stays (seconds), at least and at most.
    #[serde(default = "stay")]
    pub stay: [f32; 2],
    /// It sits or lies: a brush does not turn it, and it gets up first.
    #[serde(default)]
    pub seated: bool,
    /// The clip with which one who sits or leans here is on its feet in a
    /// fright. It ends where the loop of `guard` begins.
    #[serde(default)]
    pub jumps: Option<String>,
    /// The same for the proud and the rough, who take their time.
    #[serde(default)]
    pub rises: Option<String>,
    /// It carries something from here to a place with the tag `to`: `lift`
    /// here, `carry` over its walk, `put` there.
    #[serde(default)]
    pub haul: Option<Haul>,
    /// What stands at the place and is taken for it, such as a broom.
    #[serde(default)]
    pub tool: Option<Tool>,
    /// Somebody else at the same things has to hand it over first.
    #[serde(default)]
    pub served: Option<Served>,
    /// The clip with which one greets whoever comes to a place of the same
    /// group.
    #[serde(default)]
    pub greets: Option<String>,
    /// They turn to whoever has the word.
    #[serde(default)]
    pub faces: bool,
    /// Who was struck down does this, and nothing that does not ease them.
    #[serde(default)]
    pub eases: bool,
    /// The tool is not used here, but taken along.
    #[serde(default)]
    pub takes: Option<Takes>,
    /// Only who has brought this thing does it (`Takes`).
    #[serde(default)]
    pub brought: Option<String>,
}

/// What one does with a thing that one takes along, such as food from a
/// counter: one goes to the nearest place where one does one of `to` with it,
/// and brings it back afterwards with the clip `back`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Takes {
    pub to: Vec<String>,
    pub back: String,
}

/// Who serves a guest: somebody of the same group of places who does `by`
/// there. The guest asks with the clip `asks`, and the other answers with
/// the clip `with` while the guest begins.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Served {
    pub by: String,
    pub asks: String,
    pub with: String,
    /// The clip with which the other puts a new one before the guests when
    /// theirs was dropped.
    #[serde(default)]
    pub anew: Option<String>,
}

/// A thing that stands at a place until somebody does there what it is for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// One of the area's things.
    pub thing: String,
    /// Where its middle is (metres ahead of who stands at the place, to the
    /// left, and up), and how it is turned from the way they face.
    pub at: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    /// It stands on something, and stays there when its user lets go of it.
    #[serde(default)]
    pub stays: bool,
}

/// What people of one kind do all day: their work, and what they do between
/// two shifts of it. Beside each activity stands how often it is chosen,
/// measured by the others.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    #[serde(default)]
    pub works: BTreeMap<String, f32>,
    #[serde(default)]
    pub rests: BTreeMap<String, f32>,
    /// How often it works before it rests again, at least and at most.
    #[serde(default = "once")]
    pub shifts: [u8; 2],
    /// How long it rests (seconds), at least and at most, when that is not
    /// as long as the activity says.
    #[serde(default)]
    pub breaks: Option<[f32; 2]>,
    /// How far (metres) from its home the places are that it goes to, when
    /// not everywhere.
    #[serde(default)]
    pub roams: Option<f32>,
}

fn once() -> [u8; 2] {
    [1, 1]
}

fn stay() -> [f32; 2] {
    [60.0, 200.0]
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haul {
    pub lift: String,
    pub carry: String,
    pub put: String,
    pub to: String,
    /// Which boxes it is for (`BOX` when not said).
    #[serde(default)]
    pub thing: Option<String>,
    /// How long (seconds) a box stays where it was brought before somebody
    /// carries it on from there.
    #[serde(default)]
    pub stays: f32,
}

/// A place for one person. A seat for two is two places.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub id: String,
    /// Where its user's feet are, and the way its user faces.
    pub at: [f32; 3],
    pub yaw: f32,
    /// The points its user steps along to get in and out, when things stand
    /// close around it: from the one where there is a way inward.
    #[serde(default)]
    pub steps: Vec<[f32; 3]>,
    /// Other ways out from there, each like `steps`: one leaves on the side
    /// where one goes, or away from what one fears.
    #[serde(default)]
    pub out: Vec<Vec<[f32; 3]>>,
    /// What one can do here (`Area::activities`).
    pub does: Vec<String>,
    /// The kinds of people who use it; empty for everybody.
    #[serde(default)]
    pub who: Vec<String>,
    /// People at places of one group talk with each other.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// How much it is liked, 1 when not said.
    #[serde(default = "one")]
    pub liked: f32,
    /// The box that lies before it when the area is first entered.
    #[serde(default)]
    pub stock: Option<String>,
    /// What a box that lies here becomes while no player looks: a full one is
    /// unpacked, or an empty one is filled.
    #[serde(default)]
    pub makes: Option<String>,
    /// Only a scene sends people here.
    #[serde(default)]
    pub scene_only: bool,
}

impl Place {
    /// Where the way to it ends.
    pub fn begins(&self) -> [f32; 3] {
        self.steps.first().copied().unwrap_or(self.at)
    }

    /// The ways between it and where people walk: the one its user comes in by
    /// and the others that lead out.
    pub fn ways(&self) -> impl Iterator<Item = &[[f32; 3]]> {
        (std::iter::once(&self.steps).chain(&self.out))
            .filter(|way| !way.is_empty())
            .map(Vec::as_slice)
    }

    /// Where its user steps next who has come to `point`, one of `steps`.
    pub fn next(&self, point: [f32; 3]) -> [f32; 3] {
        let same = |step: &[f32; 3]| step[0] == point[0] && step[1] == point[1];
        let on = self.steps.iter().position(same).map(|at| at + 1);
        (on.and_then(|on| self.steps.get(on)).copied()).unwrap_or(self.at)
    }
}

fn one() -> f32 {
    1.0
}

/// How somebody takes a fright or a shove.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Temper {
    Timid,
    #[default]
    Calm,
    Proud,
    Rough,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resident {
    /// Its creature template (`<template>.utc`), its own alone. The name
    /// begins with `sim_world::object::RESIDENT`.
    pub template: String,
    pub kind: String,
    #[serde(default)]
    pub temper: Temper,
    /// The place it is at when the area is first entered.
    #[serde(default)]
    pub home: Option<String>,
    /// What it never does (`Area::activities`), for its body is of another
    /// shape than the clips are made for.
    #[serde(default)]
    pub avoids: Vec<String>,
    /// Its voice, by situation (`hurt`, `scared`, `annoyed`, `talk`, and what
    /// scenes have it say): sounds of the game. One that is called like an
    /// event of a clip (`laugh`) is heard with it.
    #[serde(default)]
    pub voice: BTreeMap<String, Vec<String>>,
    /// What it says to a player in passing (`recall`), by what it is about:
    /// `menaced`, `struck`, `fought` or `killed` for what the player has done,
    /// `armed` for the weapon in their hand, and `bumped` when they have run
    /// into it once too often. The numbers are of entries of `Area::remarks`.
    #[serde(default)]
    pub remarks: BTreeMap<String, Vec<u32>>,
    /// The conversation it begins when it speaks for the law (a DLG). Its
    /// scripts set one of the speaker's local booleans: 1 when the player
    /// has paid, 2 when the player has talked it round, and 3 when the player
    /// refuses, and then it attacks. When they set none, the player has only
    /// gone, and is looked for again.
    #[serde(default)]
    pub talk: String,
}

/// One of the area's own characters. It never leaves its spot, and stops at
/// once when a script or a conversation wants it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Native {
    pub tag: String,
    pub does: Vec<String>,
    /// Its script has it stroll about without an end or an aim. It stays for
    /// a while where it stops, and does one of these things there.
    #[serde(default)]
    pub strolls: bool,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub temper: Temper,
}

/// The thing that lies on the ground when nobody carries it, by the name the
/// clips use.
pub const BOX: &str = "crate";

/// A thing in a hand (`shared/<model>.glb` of the mod), drawn there while a
/// clip has it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thing {
    pub model: String,
    /// Where its middle is from the wrist (metres): along the fingers, out
    /// of the palm, and toward the thumb. It is turned the same way.
    pub at: [f32; 3],
    /// How high its middle is when it lies on the ground.
    #[serde(default)]
    pub lies: f32,
    /// From how high (metres) it falls out of the hands, and how far round
    /// (degrees) it has turned when it lies there. A thing without this
    /// stands as high as its model, and topples.
    #[serde(default)]
    pub falls: Option<[f32; 2]>,
    /// What one plays over one's walk who goes about with it in one hand, and
    /// the clips with which one turns on the spot (`<turn>_l`, `<turn>_r`)
    /// who has it there or carries it with both.
    #[serde(default)]
    pub walk: Option<String>,
    #[serde(default)]
    pub turn: Option<String>,
    /// The thing whose place in people's hands it can take: every clip that
    /// has that one has this one too.
    #[serde(default)]
    pub like: Option<String>,
}

/// How fast (metres a second squared) things fall.
pub const GRAVITY: f32 = 9.81;

/// How long (seconds) something falls that was so high (metres).
pub fn falls_for(high: f32) -> f32 {
    (2.0 * high / GRAVITY).sqrt()
}

impl Thing {
    /// How long (seconds) it falls before it meets the ground.
    pub fn falls_for(&self) -> Option<f32> {
        self.falls.map(|[from, _]| falls_for(from))
    }
}

/// A small scene that starts by itself when nobody disturbs its cast.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub id: String,
    /// The rest between two showings (seconds), at least and at most.
    pub gap: [f32; 2],
    /// Where it is played: its cast are those nearest to this point.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// Who plays each part, by the kinds of people who can.
    pub cast: BTreeMap<String, Vec<String>>,
    /// The parts whose players have to stand when the scene begins, and those
    /// who have to sit.
    #[serde(default)]
    pub standing: Vec<String>,
    #[serde(default)]
    pub seated: Vec<String>,
    /// Those near it look up from its second beat on.
    #[serde(default)]
    pub loud: bool,
    /// Beat by beat: the next begins when everybody is done with the last.
    pub beats: Vec<Vec<Cue>>,
}

/// What one member of a scene's cast does in a beat.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub who: String,
    /// Waits this long (seconds) first.
    #[serde(default)]
    pub after: f32,
    /// Walks to a point.
    #[serde(default)]
    pub go: Option<[f32; 2]>,
    /// Walks up to another of the cast, to this far from it.
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default = "near")]
    pub near: f32,
    #[serde(default)]
    pub run: bool,
    /// Has no part in the scene any more, and goes its own way.
    #[serde(default)]
    pub leaves: bool,
    /// Takes the place that another of the cast had when the scene began,
    /// and goes there once the scene is over.
    #[serde(default)]
    pub takes: Option<String>,
    /// Turns this way, or to another of the cast.
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default)]
    pub face: Option<String>,
    /// Plays a clip family, a loop for `time` seconds.
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default = "loop_time")]
    pub time: f32,
    /// Says something of its own voices.
    #[serde(default)]
    pub says: Option<String>,
}

fn near() -> f32 {
    0.95
}

fn loop_time() -> f32 {
    4.0
}

impl Area {
    /// Reads `text`, the file of `module`, and checks that every name in it
    /// means something.
    pub fn read(module: &str, text: &str) -> Result<Area, String> {
        let area: Area =
            toml::from_str(text).map_err(|why| format!("{FOLDER}{module}.toml: {why}"))?;
        area.wrong().map_or(Ok(area.clone()), |why| {
            Err(format!("{FOLDER}{module}.toml: {why}"))
        })
    }

    pub fn place(&self, id: &str) -> Option<usize> {
        self.places.iter().position(|place| place.id == id)
    }

    /// The number that the thing `name` has in what the simulation keeps.
    pub fn thing_number(&self, name: &str) -> Option<u8> {
        u8::try_from(self.things.keys().position(|thing| thing == name)?).ok()
    }

    /// The thing with that number, and its name.
    pub fn thing(&self, number: u8) -> Option<(&String, &Thing)> {
        self.things.iter().nth(number.into())
    }

    /// Whether the thing `name` stands at a place until somebody takes it.
    pub fn is_tool(&self, name: &str) -> bool {
        (self.places.iter().flat_map(|place| &place.does))
            .filter_map(|does| self.activities.get(does)?.tool.as_ref())
            .any(|tool| tool.thing == name)
    }

    /// Whether the thing with that number is a box to carry.
    pub fn is_box(&self, number: u8) -> bool {
        (self.thing(number))
            .is_some_and(|(name, thing)| name == BOX || thing.like.as_deref() == Some(BOX))
    }

    /// Whether a range is one, from the least to the most.
    fn range([least, most]: [f32; 2]) -> bool {
        least >= 0.0 && least <= most
    }

    /// What the simulation has no room for, or would not end.
    fn beyond(&self) -> Option<String> {
        let (people, most) = (self.residents.len(), crate::state::MOST_SHOWN);
        if people > most {
            return Some(format!("{people} residents, and there can be {most}"));
        }
        let takes = crate::state::takes(self, people + self.natives.len());
        if takes > MAX_KV_BYTES_PER_MOD {
            return Some(format!(
                "its people and scenes take {takes} bytes, and there are {MAX_KV_BYTES_PER_MOD}"
            ));
        }
        let lie = crate::plugin::Day::stocked(self).len();
        if lie > crate::haul::MOST {
            let most = crate::haul::MOST;
            return Some(format!("{lie} boxes and tools, and there can be {most}"));
        }
        if !self.residents.is_empty() && self.refuges.is_empty() {
            return Some("there are residents, and no refuges".to_string());
        }
        let silent = "a noise without a sound".to_string();
        let ranges = (self.activities.iter().map(|(name, does)| (name, does.stay)))
            .chain((self.roles.iter()).filter_map(|(kind, role)| Some((kind, role.breaks?))))
            .chain(self.scenes.iter().map(|scene| (&scene.id, scene.gap)))
            .chain(
                (self.noises.iter())
                    .map(|noise| (noise.sounds.first().unwrap_or(&silent), noise.every)),
            );
        if let Some((name, [least, most])) = { ranges }.find(|(_, range)| !Area::range(*range)) {
            return Some(format!("{name}: {least} to {most} seconds is no time"));
        }
        if let Some(noise) = (self.noises.iter()).find(|noise| !Area::range(noise.heard)) {
            let [near, far] = noise.heard;
            return Some(format!("noise at {:?}: {near} to {far} metres", noise.at));
        }
        for (kind, role) in &self.roles {
            let [least, most] = role.shifts;
            if least > most || most == u8::MAX {
                return Some(format!("role {kind}: {least} to {most} shifts"));
            }
        }
        let crowded = (self.scenes.iter()).find(|scene| scene.cast.len() > crate::state::PARTS);
        crowded.map(|scene| {
            format!(
                "scene {}: more than {} parts",
                scene.id,
                crate::state::PARTS
            )
        })
    }

    fn wrong(&self) -> Option<String> {
        if let Some(why) = self.beyond() {
            return Some(why);
        }
        let unknown = |name: &String| !self.activities.contains_key(name);
        for place in &self.places {
            if let Some(name) = place.does.iter().find(|name| unknown(name)) {
                return Some(format!("place {}: no activity {name}", place.id));
            }
            if self
                .places
                .iter()
                .filter(|other| other.id == place.id)
                .count()
                > 1
            {
                return Some(format!("two places are called {}", place.id));
            }
        }
        let on_the_spot = (self.natives.iter())
            .map(|native| (native.tag.as_str(), &native.does))
            .chain((self.residents.iter()).map(|one| (one.template.as_str(), &one.avoids)))
            .chain([("companions", &self.companions)]);
        for (who, does) in on_the_spot {
            if let Some(name) = does.iter().find(|name| unknown(name)) {
                return Some(format!("{who}: no activity {name}"));
            }
        }
        for (kind, role) in &self.roles {
            if let Some(name) = role
                .works
                .keys()
                .chain(role.rests.keys())
                .find(|name| unknown(name))
            {
                return Some(format!("role {kind}: no activity {name}"));
            }
        }
        let no_thing = |thing: &&String| self.thing_number(thing).is_none();
        let no_box = |thing: &&String| {
            let number = self.thing_number(thing);
            !number.is_some_and(|number| self.is_box(number))
        };
        if let Some((name, like)) = (self.things.iter())
            .filter_map(|(name, thing)| Some((name, thing.like.as_ref()?)))
            .find(|(_, like)| no_thing(like))
        {
            return Some(format!("thing {name}: no thing {like}"));
        }
        for (name, does) in &self.activities {
            if let Some(served) = does.served.as_ref().filter(|served| unknown(&served.by)) {
                return Some(format!("activity {name}: no activity {}", served.by));
            }
            let things = (does.tool.iter().map(|tool| &tool.thing)).chain(&does.brought);
            if let Some(thing) = { things }.find(no_thing) {
                return Some(format!("activity {name}: no thing {thing}"));
            }
            let hauled = does.haul.iter().filter_map(|haul| haul.thing.as_ref());
            if let Some(thing) = { hauled }.find(no_box) {
                return Some(format!("activity {name}: {thing} is no box"));
            }
            for to in does.takes.iter().flat_map(|takes| &takes.to) {
                let brought = (self.activities.get(to)).and_then(|to| to.brought.as_ref());
                if brought.is_none() || brought != does.tool.as_ref().map(|tool| &tool.thing) {
                    return Some(format!(
                        "activity {name}: one does not do {to} with what one takes there"
                    ));
                }
            }
        }
        for place in &self.places {
            if let Some(thing) = (place.stock.iter().chain(&place.makes)).find(no_box) {
                return Some(format!("place {}: {thing} is no box", place.id));
            }
        }
        if let Some(law) = &self.law {
            let mut sent = (self.residents.iter())
                .filter(|resident| resident.kind == law.sends)
                .peekable();
            if sent.peek().is_none() {
                return Some(format!("law: no resident is of the kind {}", law.sends));
            }
            if let Some(mute) = sent.find(|resident| resident.talk.is_empty()) {
                return Some(format!("resident {}: the law's people talk", mute.template));
            }
            let known = |tag: &&String| {
                (self.natives.iter()).any(|native| native.tag.eq_ignore_ascii_case(tag))
            };
            if let Some(tag) = law.told.iter().find(|tag| !known(tag)) {
                return Some(format!("law: {tag} is no [[native]], so nobody tells them"));
            }
        }
        for (at, resident) in self.residents.iter().enumerate() {
            let name = &resident.template;
            if !name.starts_with(sim_world::object::RESIDENT) || name.len() > 16 {
                return Some(format!(
                    "resident {name}: a template begins with {} and has at most 16 letters",
                    sim_world::object::RESIDENT
                ));
            }
            if self.residents[..at]
                .iter()
                .any(|other| other.template == *name)
            {
                return Some(format!("two residents have the template {name}"));
            }
            if self.remarks.is_empty() && !resident.remarks.is_empty() {
                return Some(format!("resident {name}: remarks of no conversation"));
            }
            if let Some(home) = &resident.home
                && self.place(home).is_none()
            {
                return Some(format!("resident {name}: no place {home}"));
            }
        }
        for scene in &self.scenes {
            let told = scene.standing.iter().chain(&scene.seated);
            if let Some(who) = told.into_iter().find(|who| !scene.cast.contains_key(*who)) {
                return Some(format!("scene {}: nobody plays {who}", scene.id));
            }
            for cue in scene.beats.iter().flatten() {
                let named = [
                    Some(&cue.who),
                    cue.to.as_ref(),
                    cue.face.as_ref(),
                    cue.takes.as_ref(),
                ];
                if let Some(who) =
                    (named.into_iter().flatten()).find(|who| !scene.cast.contains_key(*who))
                {
                    return Some(format!("scene {}: nobody plays {who}", scene.id));
                }
            }
        }
        None
    }

    /// Every clip family it names, for a check against the clips there are.
    pub fn clip_names(&self) -> Vec<String> {
        let of_activities = self.activities.values().flat_map(|activity| {
            let haul = activity.haul.iter();
            (activity.clips.iter())
                .chain(&activity.speak)
                .chain(&activity.listen)
                .chain(haul.flat_map(|haul| [&haul.lift, &haul.carry, &haul.put]))
                .chain(activity.takes.iter().map(|takes| &takes.back))
                .chain(&activity.jumps)
                .chain(&activity.rises)
                .chain(&activity.greets)
                .chain((activity.served.iter()).flat_map(|served| {
                    [&served.asks, &served.with].into_iter().chain(&served.anew)
                }))
        });
        let of_things = (self.things.values()).flat_map(|thing| &thing.walk);
        let turns = (self.things.values())
            .filter_map(|thing| thing.turn.as_ref())
            .flat_map(|turn| ["l", "r"].map(|side| format!("{turn}_{side}")));
        let of_scenes = (self.scenes.iter())
            .flat_map(|scene| scene.beats.iter().flatten())
            .filter_map(|cue| cue.clip.as_ref());
        (of_activities.chain(of_scenes).chain(of_things).cloned())
            .chain(turns)
            .collect()
    }
}
