//! A save's story: the player's progress keyed only by the games' own
//! identities (global names, quest tags, resrefs, GIT order), never by a
//! `SimId` or anything of kjk's own, so it outlives any change of the
//! engine. It is `story.json` in the save's folder, written with the world
//! in the same atomic write; a load the world cannot make rebuilds the story
//! from it (docs/superpowers/specs/2026-10-28-save-migrations-design.md, 4).
//!
//! Its `schema` only grows: fields are added, never removed or renamed, and
//! a reader takes what it knows and leaves the rest.

mod flags;
mod restore;
pub use flags::{CreatureFlags, Flag, StoryFlags};
pub use restore::ItemLookup;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sim::combat::fighter::{Fighter, Life};
use sim::combat::sheet::{Rows, Sheet};
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::reconcile::Origin;
use sim::script::State;
use sim::{Awaited, EntityState, Kind, ObjectState, Save, Snapshot, Spawned};

/// The version of `story.json` (`meta.json`'s `formats.story`). Schema 2
/// added the party table's settings, the characters' locals and unspent
/// skill points, each module's own locals and its area's, the current
/// module's creatures, and the arrival at a waypoint. It also added, for
/// each module, the objects scripts made there, what its containers and
/// stores hold, and its encounters' state, and whether an item never runs
/// out. Last, it added the flags that scripts set on a creature or a
/// character (`StoryFlags`).
pub const STORY_SCHEMA: u32 = 2;

/// How far the leader may stand from where the story put it after a
/// restore (`Story::restore` snaps to the nearest ground), metres.
pub const PLACE_SLACK_M: f32 = 2.0;

/// How far a creature must stand from its placement, seen from above, for
/// the story to keep where it stands (metres), and how far it must turn
/// from its placement's facing (degrees).
pub const MOVED_M: f32 = 0.05;
pub const TURNED_DEG: f32 = 1.0;

/// An object's local variables as a story keeps them: 0 for a boolean or
/// 1 for a number, the index and the value.
pub type Locals = Vec<(u8, u32, i32)>;

/// What a save's story holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Story {
    pub schema: u32,
    /// The game the save is of (`k1`, `tsl`), and the commit and Unix
    /// second that wrote it.
    pub game: String,
    pub build: String,
    pub saved: u64,
    pub place: StoryPlace,
    pub globals: StoryGlobals,
    /// The party table's companions and the players' characters.
    pub party: Vec<StoryCharacter>,
    /// The party's AI style (`PARTY_AISTYLE_*`).
    pub party_ai: i32,
    /// Who leads, as `items` names holders: `player<seat>` or `npc<number>`.
    pub leader: String,
    /// The items each holder has, by who holds them: `party` (the shared
    /// pool), `player<seat>`, `npc<number>` (a companion's `NPC_*`).
    pub items: BTreeMap<String, Vec<StoryItem>>,
    pub gold: i32,
    pub components: i32,
    pub chemicals: i32,
    /// The entry each quest has reached, the latest updated last.
    pub journal: Vec<(String, i32)>,
    pub galaxy: StoryGalaxy,
    /// What scripts changed of how factions stand, as stories before
    /// `standings` kept it: (faction, faction, adjustment) both ways. Read,
    /// never written.
    pub reputation: Vec<(u8, u8, i16)>,
    /// What scripts changed of how factions stand, by the table's cell
    /// (`sim::module::Adjustments`): (faction, faction it regards, change).
    pub standings: Vec<(u8, u8, i16)>,
    /// The modules `SetAreaUnescapable` marked.
    pub unescapable: Vec<String>,
    /// Whether each area's `DisableTransit` a script set, by module name.
    pub transit: BTreeMap<String, bool>,
    /// What is kept of each module visited, by lowercase name.
    pub visited: BTreeMap<String, StoryModule>,
    pub hints: StoryHints,
    /// The companions the player may not pick (`SetNPCSelectability`), by
    /// `NPC_*` number.
    pub unselectable: Vec<u8>,
    /// The companion the first seat plays in place of its own character
    /// (`SwitchPlayerCharacter`), by `NPC_*` number. None while the first
    /// seat plays its own character.
    pub switched: Option<u8>,
    /// The XP of the first seat's own character, put aside while it plays a
    /// companion (`sim::script::xp::SWITCHED_OUT`). The party's XP comes
    /// back to it when the first seat plays its own character again.
    pub switched_xp: Option<i32>,
    /// Whether the party is in solo mode (`SetSoloMode`).
    pub solo: bool,
    /// Whether TSL's map is disabled (`DisableMap`), and whether the party
    /// heals itself over time no more (`DisableHealthRegen`).
    pub no_map: bool,
    pub no_regen: bool,
    /// The tutorial windows shown, one bit for each `tutorial.2da` row, as
    /// both games keep them (`PT_TUT_WND_SHOWN`). The zero bytes at the end
    /// are left out, so KOTOR 1's 6 bytes and kjk's 33 read alike.
    pub tutorials: Vec<u8>,
    /// TSL's puppets, by `PUP_*` number.
    pub puppets: Vec<StoryPuppet>,
    /// Whether the session is a multi-PC one (`sim::Snapshot::multi_pc`).
    /// A story written before it was kept has none (`Story::multi_pc`).
    pub multi_pc: Option<bool>,
}

/// A puppet of TSL's party table (`AddAvailablePUPByTemplate`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryPuppet {
    /// Its `PUP_*` number and the template it is made from.
    pub number: u8,
    pub template: String,
    /// The companion it is given to (`AssignPUP`), by `NPC_*` number.
    pub owner: Option<u8>,
    /// Whether it is in the party (`AddPartyPuppet`).
    pub joined: bool,
}

/// The next row to show of the gameplay hints, and of the story hints. KOTOR
/// 1 has one story counter and KOTOR 2 has one for each planet. A story
/// from before the counters were kept starts each at its first row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryHints {
    pub gameplay: u8,
    pub story: Vec<u8>,
}

impl StoryHints {
    fn of(hints: sim::script::Hints) -> StoryHints {
        StoryHints {
            gameplay: hints.gameplay,
            story: hints.story.to_vec(),
        }
    }

    pub(crate) fn state(&self) -> sim::script::Hints {
        let mut hints = sim::script::Hints {
            gameplay: self.gameplay,
            ..sim::script::Hints::default()
        };
        for (row, kept) in hints.story.iter_mut().zip(&self.story) {
            *row = *kept;
        }
        hints
    }
}

/// Where the leader stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryPlace {
    pub module: String,
    /// Game space, metres.
    pub position: [f32; 3],
    /// Degrees from +X.
    pub facing: f32,
    /// The tag of the module's waypoint nearest to the leader, a place to
    /// arrive at when the position no longer fits.
    pub waypoint: String,
    /// Whether the party arrives at `waypoint`, standing on it and facing
    /// its way, instead of at `position`. A vanilla autosave is made
    /// between two modules, so its party arrives at the new module's entry
    /// waypoint. A story kjk writes never asks for it.
    pub at_waypoint: bool,
}

/// The scripts' globals, by name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryGlobals {
    pub numbers: BTreeMap<String, i32>,
    pub booleans: BTreeMap<String, bool>,
    pub strings: BTreeMap<String, String>,
    /// A place (metres) and a facing (degrees).
    pub places: BTreeMap<String, ([f32; 3], f32)>,
}

/// A player's character or a companion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryCharacter {
    /// The seat of a player's character.
    pub seat: Option<u8>,
    /// The `NPC_*` number of a companion, and its template.
    pub npc: Option<u8>,
    pub template: String,
    pub member: bool,
    pub leader: bool,
    pub influence: Option<u8>,
    /// TSL's base alignment, where a shift moved it.
    pub base: Option<u8>,
    pub ai_style: Option<i32>,
    /// A player's name, appearance, gender and portrait (`personas`).
    pub name: String,
    pub appearance: u16,
    pub gender: u8,
    pub portrait: u16,
    /// The classes and levels taken in play: (`classes.2da` row, levels).
    pub classes: Vec<(u8, u8)>,
    pub level: u8,
    pub abilities: [u8; 6],
    pub skills: [u8; 8],
    /// `feat.2da` and `spells.2da` rows known.
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
    /// Hit and Force points now (hundredths) and at most.
    pub hp: i32,
    pub fp: i32,
    pub max_hp: u16,
    pub max_fp: u16,
    /// Good and evil, 0 (dark) to 100 (light).
    pub alignment: u8,
    pub xp: i32,
    /// The character's local variables (`SetLocalBoolean`,
    /// `SetLocalNumber`). TSL's T3-M4 keeps his upgrades in them.
    pub locals: Locals,
    /// The skill points the character left unspent at its last level up.
    pub unspent: u8,
    /// The flags scripts set on the character, where they differ from its
    /// template's (a player's character has none). A companion away from
    /// the party keeps only Min1HP and Plot, which its sheet keeps.
    #[serde(flatten)]
    pub flags: StoryFlags,
    /// Whether it is a guest's own character in a multi-PC session
    /// (`sim::PcEntry`). Its `seat` then holds its slot (1 to 3), which is
    /// no seat: it is restored parked, and the host binds its player again.
    pub co_pc: bool,
    /// The player whose character it is (`sim::PlayerId`), and their name.
    pub player: u64,
    pub player_name: String,
    /// The second classes it may still pick (`sim::PcEntry::pending_tier`).
    pub pending_tier: u8,
    /// Its player's name, as a story written before `co_pc` was kept named
    /// a guest's character: such a character is a guest's
    /// (`StoryCharacter::is_co_pc`). Read, never written.
    #[serde(skip_serializing)]
    pub owner: String,
}

impl StoryCharacter {
    /// Whether it is a guest's own character in a multi-PC session: it says
    /// so (`co_pc`), or it is a player's character past the first seat that
    /// a story written before `co_pc` gave an owner.
    pub fn is_co_pc(&self) -> bool {
        self.co_pc || (!self.owner.is_empty() && self.seat.is_some_and(|seat| seat > 0))
    }
}

/// An item held: its template, and where and how.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryItem {
    pub template: String,
    /// The slot it is equipped in; none when carried.
    pub slot: Option<u8>,
    pub stack: u16,
    pub charges: u8,
    /// The upgrades fitted (`upgrade.2da` rows as bits), and TSL's fitted
    /// upgrade items by template.
    pub upgrades: u32,
    pub fitted: Vec<String>,
    /// The flags scripts may have changed (`Item::plot`, `droppable`,
    /// `identified` and `non_equippable`). A story written before they were
    /// kept has none, and the template's value stands.
    pub plot: Option<bool>,
    pub droppable: Option<bool>,
    pub identified: Option<bool>,
    pub non_equippable: Option<bool>,
    /// Whether it never runs out, as a store's stock does
    /// (`Item::infinite`). A story written before it was kept has none,
    /// and the item runs out.
    pub infinite: Option<bool>,
}

impl StoryItem {
    /// What a story keeps of `item`. Every field of `Item` is named, so an
    /// `Item` that gains a field does not compile until the story keeps it
    /// or leaves it out on purpose. The holder is left out on purpose,
    /// because the story's key names it.
    pub fn of(item: &sim::inventory::Item) -> StoryItem {
        let sim::inventory::Item {
            template,
            holder: _,
            slot,
            stack,
            charges,
            droppable,
            plot,
            identified,
            infinite,
            non_equippable,
            upgrades,
            fitted,
        } = item;
        StoryItem {
            template: template.clone(),
            slot: *slot,
            stack: *stack,
            charges: *charges,
            upgrades: *upgrades,
            fitted: fitted.clone(),
            plot: Some(*plot),
            droppable: Some(*droppable),
            identified: Some(*identified),
            non_equippable: Some(*non_equippable),
            infinite: Some(*infinite),
        }
    }

    /// Puts what the story kept onto `item`, which a restore made from the
    /// item's template. The template and the holder stay as they are, and
    /// a flag an old story did not keep stays as the template gave it.
    pub fn apply(&self, item: &mut sim::inventory::Item) {
        item.slot = self.slot;
        item.stack = self.stack.max(1);
        item.charges = self.charges;
        item.upgrades = self.upgrades;
        item.fitted = self.fitted.clone();
        item.plot = self.plot.unwrap_or(item.plot);
        item.droppable = self.droppable.unwrap_or(item.droppable);
        item.identified = self.identified.unwrap_or(item.identified);
        item.non_equippable = self.non_equippable.unwrap_or(item.non_equippable);
        item.infinite = self.infinite.unwrap_or(item.infinite);
    }
}

/// The galaxy map's planets (`planetary.2da` rows).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryGalaxy {
    pub available: Vec<u8>,
    pub selectable: Vec<u8>,
    pub selected: Option<u8>,
}

/// An object of a module as the games name it: its place in the module's
/// placements in GIT order, the template it was placed from, its kind
/// (`ObjectKind::name`) and its tag, which find it again in a module whose
/// placements moved (`sim::reconcile::renumber`).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct OriginKey {
    pub index: u32,
    pub template: String,
    pub kind: String,
    pub tag: String,
}

impl OriginKey {
    /// The key of placement `index`, of `origin`.
    pub fn of(index: u32, origin: &Origin) -> OriginKey {
        OriginKey {
            index,
            template: origin.template.clone(),
            kind: origin.kind.name().to_string(),
            tag: origin.tag.clone(),
        }
    }

    /// The placement it names, as a roster keeps it; none for a kind no
    /// build knows.
    pub fn origin(&self) -> Option<Origin> {
        named(&self.kind, &self.template, &self.tag)
    }
}

/// A placement of a module's roster: its kind (`ObjectKind::name`), the
/// template it was placed from and its tag.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryPlacement {
    pub kind: String,
    pub template: String,
    pub tag: String,
}

impl StoryPlacement {
    /// The placement `origin` stands for, marked `ANEW` or not.
    pub fn of(origin: &Origin) -> StoryPlacement {
        StoryPlacement {
            kind: origin.kind.name().to_string(),
            template: origin.unmarked().0.to_string(),
            tag: origin.tag.clone(),
        }
    }

    /// The placement, as a roster keeps it; none for a kind no build knows.
    pub fn origin(&self) -> Option<Origin> {
        named(&self.kind, &self.template, &self.tag)
    }
}

/// The placement of kind `kind` (`ObjectKind::name`), `template` and `tag`;
/// none for a kind no build knows.
fn named(kind: &str, template: &str, tag: &str) -> Option<Origin> {
    let kind = kind_named(kind)?;
    Some(Origin {
        kind,
        template: template.to_string(),
        tag: tag.to_string(),
    })
}

/// The kind `ObjectKind::name` calls `name`; none for one no build knows.
pub(crate) fn kind_named(name: &str) -> Option<ObjectKind> {
    ObjectKind::ALL
        .into_iter()
        .find(|known| known.name() == name)
}

impl StoryModule {
    /// Every item the module's objects hold: its containers', its stores'
    /// and those of the objects scripts made there.
    pub(crate) fn items(&self) -> impl Iterator<Item = &StoryItem> {
        let held = self.contents.iter().chain(&self.stores);
        let made = self.spawned.iter().flat_map(|made| &made.items);
        held.flat_map(|(_, items)| items).chain(made)
    }
}

/// What a module visited keeps. A save without a placement roster (from
/// before they were kept) gives `spawns_ran` alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryModule {
    /// Whether the module's creatures' spawn scripts have run.
    pub spawns_ran: bool,
    /// Its placements as the save's roster has them, in GIT order: what the
    /// numbers of the keys below count in, so a restore finds each again
    /// among placements that moved (`sim::reconcile::renumber`). Empty in a
    /// story from before it was kept.
    pub roster: Vec<StoryPlacement>,
    /// Placements destroyed, or creatures gone from their place.
    pub destroyed: Vec<OriginKey>,
    /// A door's or placeable's state (0 closed, 1 and 2 open) and lock
    /// (`ObjectState::lock`) where either moved from as placed.
    pub doors: Vec<(OriginKey, u8, u8)>,
    /// The locals of an object not destroyed: its object, 0 for booleans or
    /// 1 for numbers, the index and the value.
    pub locals: Vec<(OriginKey, u8, u32, i32)>,
    /// The module's own locals (`GetModule`) and its area's (`GetArea`).
    /// The original games keep the first in `Module.ifo` and the second in
    /// the area's `.git`.
    pub module_locals: Locals,
    pub area_locals: Locals,
    /// Only for the module the party is in: each living creature placement
    /// that moved from its placement, has other hit points than the module
    /// places it with, was put in another faction by a script, or has a
    /// flag that a script set to other than its template's.
    pub creatures: Vec<StoryCreature>,
    /// The objects scripts made in the module, which no placement stands
    /// for, in the order they were made. The story keeps each living
    /// creature that is not one of the party's, and each placeable, store
    /// and waypoint.
    pub spawned: Vec<StorySpawned>,
    /// What placeable placements hold. The story keeps each placeable that
    /// holds an item, and each one the party or a script took items from
    /// (`GetLastDisturbed`). In the module the party is in, it also keeps
    /// each placeable whose template stocks items. A restore empties each
    /// placeable kept and gives it the items listed. Every other placeable
    /// keeps the items the module stocks it with.
    pub contents: Vec<(OriginKey, Vec<StoryItem>)>,
    /// What store placements hold, kept as `contents` keeps placeables.
    pub stores: Vec<(OriginKey, Vec<StoryItem>)>,
    /// The state of each encounter placement that play has woken.
    pub encounters: Vec<StoryEncounter>,
}

/// An object a script made in a module, which no placement stands for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorySpawned {
    /// Its kind (`ObjectKind::name`): a creature, a placeable, a store or a
    /// waypoint.
    pub kind: String,
    pub template: String,
    /// Its tag, or nothing where the story does not know it (a module the
    /// party has left). kjk gives a made object its template's tag, so a
    /// restore says in a line when the tag is another.
    pub tag: String,
    /// Where it stands, in game space, in metres to the millimetre. A
    /// creature's place is at its feet.
    pub position: [f32; 3],
    /// Which way it faces, in degrees from +X.
    pub facing: f32,
    /// A creature's hit points (hundredths). With none, the creature has
    /// the hit points its template places it with.
    pub hp: Option<i32>,
    /// The faction a script put a creature in.
    pub faction: Option<u8>,
    /// The flags scripts set on a creature, where they differ from its
    /// template's. In a module the party has left, only the flags the
    /// scripts' state keeps under the creature's id (`Flag::on_body`).
    #[serde(flatten)]
    pub flags: StoryFlags,
    /// A placeable's state (0 closed, 1 and 2 open) and its lock
    /// (`ObjectState::lock`).
    pub state: u8,
    pub lock: u8,
    pub locals: Locals,
    /// What a placeable or a store holds. A creature takes its template's
    /// items instead.
    pub items: Vec<StoryItem>,
}

/// An encounter placement's state, as play left it
/// (`sim::spawner::Spawn`). Who last entered and left it is not kept, and
/// neither are its times.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryEncounter {
    pub key: OriginKey,
    pub active: bool,
    /// Whether it built its spawn list since it last ran out.
    pub started: bool,
    /// How many times it may reset, and how many times it has.
    pub respawns: i32,
    pub current_spawns: i32,
    pub difficulty: i32,
    /// How many of the creatures it made are alive.
    pub number_spawned: i32,
    /// The creatures it still has to make, each by template and challenge
    /// rating, the first to make first.
    pub list: Vec<(String, f32)>,
    /// Whether it ran out and waits to reset. A restore starts the wait
    /// again.
    pub resetting: bool,
}

impl StoryEncounter {
    /// The story's account of encounter `key` in state `spawn`.
    fn of(key: &OriginKey, spawn: &sim::spawner::Spawn) -> StoryEncounter {
        StoryEncounter {
            key: key.clone(),
            active: spawn.active,
            started: spawn.started,
            respawns: spawn.respawns,
            current_spawns: spawn.current_spawns,
            difficulty: spawn.difficulty,
            number_spawned: spawn.number_spawned,
            list: spawn.list.clone(),
            resetting: spawn.last_spawn_ms.is_some(),
        }
    }

    /// The encounter's state as the story keeps it, at `now` (sim ms): a
    /// wait to reset starts then.
    pub(crate) fn spawn(&self, now: u64) -> sim::spawner::Spawn {
        sim::spawner::Spawn {
            active: self.active,
            started: self.started,
            respawns: self.respawns,
            current_spawns: self.current_spawns,
            difficulty: self.difficulty,
            number_spawned: self.number_spawned,
            list: self.list.clone(),
            last_entered: None,
            last_left: None,
            last_spawn_ms: self.resetting.then_some(now),
            heartbeat_ms: None,
            pool: 0.0,
            cursor: sim::spawner::Cursor::default(),
        }
    }
}

/// A creature placement of the module the party is in, as it differs from
/// how the module places it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryCreature {
    pub key: OriginKey,
    /// Where it stands and which way it faces, when it stands more than
    /// `MOVED_M` from its placement or faces more than `TURNED_DEG` away
    /// from it. The place is in game space, in metres to the millimetre, at
    /// the creature's feet, the point a placement's position names. The
    /// facing is in degrees from +X.
    pub at: Option<([f32; 3], f32)>,
    /// Its hit points (hundredths) when they differ from those the module
    /// places it with (`placed_hp`). Every other creature placement the
    /// restore keeps has the hit points the module places it with.
    pub hp: Option<i32>,
    /// The faction a script put it in (`ChangeToStandardFaction`).
    pub faction: Option<u8>,
    /// The flags scripts set on it, where they differ from its
    /// template's.
    #[serde(flatten)]
    pub flags: StoryFlags,
}

impl Story {
    /// The story of `save`, which is in `level`. `build` and `saved` are
    /// the write's to stamp.
    pub fn of(save: &Save, level: &sim::Level) -> Story {
        let (snapshot, script) = (&save.snapshot, &save.script);
        let party = &script.party;
        let place = snapshot.place.as_ref();
        let module = place.map_or_else(|| level.id().name, |place| place.module.clone());
        let mut tutorials = party.tutorials.0.to_vec();
        while tutorials.last() == Some(&0) {
            tutorials.pop();
        }
        Story {
            schema: STORY_SCHEMA,
            game: place.map_or_else(String::new, |place| place.game.clone()),
            place: leader_place(snapshot, level, module),
            globals: StoryGlobals {
                numbers: script.numbers.clone(),
                booleans: script.booleans.clone(),
                strings: script.strings.clone(),
                places: script.places.clone(),
            },
            party: characters(snapshot, script, level),
            party_ai: script.party.party_ai,
            leader: leader_label(snapshot, script),
            items: held_items(snapshot, script, level),
            gold: script.gold,
            components: script.components,
            chemicals: script.chemicals,
            journal: script.journal.clone(),
            galaxy: StoryGalaxy {
                available: script.galaxy.available.iter().copied().collect(),
                selectable: script.galaxy.selectable.iter().copied().collect(),
                selected: script.galaxy.selected,
            },
            standings: script
                .reputation
                .iter()
                .map(|(&(a, b), &adjustment)| (a, b, adjustment))
                .collect(),
            unescapable: script.unescapable.iter().cloned().collect(),
            transit: script.transit.clone(),
            visited: visited(snapshot, script, level),
            hints: StoryHints::of(script.hints),
            unselectable: party.unselectable.iter().copied().collect(),
            switched: party.switched,
            switched_xp: script.xp.get(&sim::script::xp::SWITCHED_OUT).copied(),
            solo: party.solo,
            no_map: party.no_map,
            no_regen: party.no_regen,
            tutorials,
            puppets: party
                .puppets
                .iter()
                .map(|(&number, puppet)| StoryPuppet {
                    number,
                    template: puppet.template.clone(),
                    owner: puppet.owner,
                    joined: puppet.joined,
                })
                .collect(),
            multi_pc: Some(snapshot.multi_pc),
            ..Story::default()
        }
    }

    /// The seats the story's players hold: one past the last of theirs, at
    /// least one. A guest's character of a multi-PC session holds no seat.
    pub fn seats(&self) -> u8 {
        self.party
            .iter()
            .filter(|character| !character.is_co_pc())
            .filter_map(|character| character.seat)
            .max()
            .map_or(1, |seat| seat.saturating_add(1))
    }

    /// Whether its guests' characters can be restored: each in a slot of 1
    /// to 3 (`StoryCharacter::seat`), no slot twice, and no player's id on
    /// two of them, as the snapshot's roster allows (`sim::PcEntry`).
    pub fn check_guests(&self) -> Result<(), String> {
        let guests: Vec<&StoryCharacter> = self
            .party
            .iter()
            .filter(|character| character.is_co_pc())
            .collect();
        for (at, character) in guests.iter().enumerate() {
            let slot = character.seat.unwrap_or(0);
            if !(1..=3).contains(&slot) {
                return Err(format!(
                    "the story's guest character {:?} is in slot {slot}, not 1 to 3",
                    character.name
                ));
            }
            let before = &guests[..at];
            if before.iter().any(|other| other.seat == character.seat) {
                return Err(format!("the story has two guest characters in slot {slot}"));
            }
            if character.player != 0 && before.iter().any(|other| other.player == character.player)
            {
                return Err(format!(
                    "the story gives one player two guest characters, in slot {slot} and another"
                ));
            }
        }
        Ok(())
    }

    /// Whether the story is of a multi-PC session: its own flag, or, for a
    /// story written before the flag was kept, whether it has a guest's
    /// character (`StoryCharacter::is_co_pc`). That guess is read once, as
    /// the story is restored, and every story written since says the flag.
    pub fn multi_pc(&self) -> bool {
        self.multi_pc
            .unwrap_or_else(|| self.party.iter().any(StoryCharacter::is_co_pc))
    }

    /// What scripts changed of how factions stand, by cell: `standings`,
    /// and an older story's `reputation` as the same change in each of its
    /// pair's cells.
    pub fn adjustments(&self) -> sim::module::Adjustments {
        let old = self
            .reputation
            .iter()
            .flat_map(|&(a, b, by)| sim::module::adjustment_cells(a, b, by));
        let cells = self.standings.iter().map(|&(a, b, by)| ((a, b), by));
        old.chain(cells).collect()
    }

    /// How `other`, a story written again after a restore of `self`, differs
    /// from it: the top-level fields that differ, and how far apart the
    /// leaders stand (metres). The schema, the build, the time and the
    /// leader's exact position are the write's, not the story's, and the
    /// arrival at a waypoint is a request to the restore, not a fact.
    pub fn compare(&self, other: &Story) -> (Vec<&'static str>, f32) {
        let (before, after, off) = self.normalized(other);
        (before.differing(&after), off)
    }

    /// The same as `compare`, with each entry that differs named on its
    /// own (`Difference`), so that a check can tell one lost item from a
    /// whole inventory changed.
    pub fn differences(&self, other: &Story) -> (Vec<Difference>, f32) {
        let (before, after, off) = self.normalized(other);
        (before.entries_differing(&after), off)
    }

    /// `self` and `other` made ready to compare as `compare` describes, and
    /// how far apart the leaders stand (metres).
    fn normalized(&self, other: &Story) -> (Story, Story, f32) {
        let [a, b] = [self.place.position, other.place.position];
        let off = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let [mut before, mut after] = [self.clone(), other.clone()];
        for story in [&mut before, &mut after] {
            (story.schema, story.build, story.saved) = (0, String::new(), 0);
            (story.place.position, story.place.at_waypoint) = ([0.0; 3], false);
        }
        // A story of schema 1 kept none of schema 2's facts: what the world
        // restored from it has of them is the module's own, not a loss.
        if self.schema < 2 {
            after.without_schema_2();
        }
        // A story that kept nothing of the module the party is in (an
        // original game's autosave made on the way into it) has it restored
        // as the module places it, which loses nothing.
        let place = self.place.module.to_ascii_lowercase();
        if !self.visited.contains_key(&place) {
            after.visited.remove(&place);
        }
        // The destroyed are a set: a story of schema 1 listed the objects a
        // restore made gone before the creatures. The doors, locals,
        // containers, stores, creatures and encounters of a module are sets
        // too, as a translated story lists them in another order than
        // `Story::of`.
        for story in [&mut before, &mut after] {
            let place = story.place.module.clone();
            let party = story.party.clone();
            for (module, kept) in &mut story.visited {
                kept.destroyed.sort();
                // `Story::of` lists no door or placeable at state 0 and lock
                // 0, as the module places it, and a translation may.
                kept.doors
                    .retain(|&(_, state, lock)| (state, lock) != (0, 0));
                kept.doors.sort();
                if *module == place {
                    without_member_locals(&mut kept.locals, &party);
                }
                kept.locals.sort();
                kept.contents.sort_by(|a, b| a.0.cmp(&b.0));
                kept.stores.sort_by(|a, b| a.0.cmp(&b.0));
                kept.creatures.sort_by(|a, b| a.key.cmp(&b.key));
                kept.encounters.sort_by(|a, b| a.key.cmp(&b.key));
            }
        }
        // An item flag kept as none (a story from before the flags were
        // kept, or one a translation did not fill) is compared without it,
        // as the template's value stands.
        for (holder, kept) in &before.items {
            if let Some(again) = after.items.get_mut(holder) {
                blank_unkept(kept, again);
            }
        }
        // `Story::of` writes no tag for an object made in a module the party
        // has left, as it does not know it. A tag is compared only where
        // both stories know it.
        for (module, kept) in &mut before.visited {
            let Some(again) = after.visited.get(module) else {
                continue;
            };
            for (made, again) in kept.spawned.iter_mut().zip(&again.spawned) {
                if again.tag.is_empty() {
                    made.tag.clear();
                }
            }
        }
        for (module, kept) in &before.visited {
            let Some(again) = after.visited.get_mut(module) else {
                continue;
            };
            // A module kept without its roster (a story from before it was)
            // is compared without it.
            if kept.roster.is_empty() {
                again.roster.clear();
            }
            let held = [
                (&kept.contents, &mut again.contents),
                (&kept.stores, &mut again.stores),
            ];
            for (kept, again) in held {
                for (key, items) in kept {
                    if let Some((_, again)) = again.iter_mut().find(|(of, _)| of == key) {
                        blank_unkept(items, again);
                    }
                }
            }
            for (made, again) in kept.spawned.iter().zip(again.spawned.iter_mut()) {
                blank_unkept(&made.items, &mut again.items);
                // A creature kept without its hit points has those its
                // template places it with, which `Story::of` writes out.
                if made.hp.is_none() {
                    again.hp = None;
                }
            }
        }
        (before, after, off)
    }

    /// Each entry in which `self` and `other` differ, field by field as
    /// `differing` names them. A global is named by its kind and name, a
    /// character by its label (`player0`, `npc3`), an inventory by its
    /// holder, and a module visited by its name and its part. A list
    /// inside an entry, such as an inventory, says what one story has that
    /// the other lacks.
    pub fn entries_differing(&self, other: &Story) -> Vec<Difference> {
        // A story always turns into JSON: its maps have text keys.
        let json = |story: &Story| serde_json::to_value(story).unwrap_or(serde_json::Value::Null);
        let (a, b) = (json(self), json(other));
        let mut out = Vec::new();
        for field in self.differing(other) {
            let (before, after) = (&a[field], &b[field]);
            match field {
                "globals" | "visited" => walk(&mut out, field, "", before, after, 2),
                "items" | "place" => walk(&mut out, field, "", before, after, 1),
                "party" => walk(&mut out, field, "", &by_label(before), &by_label(after), 2),
                "journal" | "puppets" | "unescapable" | "unselectable" => {
                    walk(&mut out, field, "", before, after, 0)
                }
                _ => {
                    let values = |story: &Story| match field {
                        "purse" => format!("{:?}", (story.gold, story.components, story.chemicals)),
                        "reputation" => format!("{:?}", story.adjustments()),
                        "hints" => format!("{:?}", story.hints.state()),
                        "switched" => format!("{:?}", (story.switched, story.switched_xp)),
                        "party settings" => {
                            format!("{:?}", (story.solo, story.no_map, story.no_regen))
                        }
                        _ => json(story)[field].to_string(),
                    };
                    out.push(Difference {
                        field,
                        entry: String::new(),
                        before: shortened(values(self)),
                        after: shortened(values(other)),
                    });
                }
            }
        }
        out
    }

    /// The top-level fields in which `self` and `other` differ.
    pub fn differing(&self, other: &Story) -> Vec<&'static str> {
        let (a, b) = (self, other);
        let fields = [
            ("schema", a.schema == b.schema),
            ("game", a.game == b.game),
            ("place", a.place == b.place),
            ("globals", a.globals == b.globals),
            ("party", a.party == b.party),
            ("party_ai", a.party_ai == b.party_ai),
            ("leader", a.leader == b.leader),
            ("items", a.items == b.items),
            (
                "purse",
                (a.gold, a.components, a.chemicals) == (b.gold, b.components, b.chemicals),
            ),
            ("journal", a.journal == b.journal),
            ("galaxy", a.galaxy == b.galaxy),
            ("reputation", a.adjustments() == b.adjustments()),
            ("unescapable", a.unescapable == b.unescapable),
            ("transit", a.transit == b.transit),
            ("visited", a.visited == b.visited),
            ("hints", a.hints.state() == b.hints.state()),
            ("unselectable", a.unselectable == b.unselectable),
            (
                "switched",
                (a.switched, a.switched_xp) == (b.switched, b.switched_xp),
            ),
            (
                "party settings",
                (a.solo, a.no_map, a.no_regen) == (b.solo, b.no_map, b.no_regen),
            ),
            ("tutorials", a.tutorials == b.tutorials),
            ("puppets", a.puppets == b.puppets),
        ];
        fields
            .into_iter()
            .filter(|(_, same)| !same)
            .map(|(name, _)| name)
            .collect()
    }

    /// The story without what schema 2 added: each field as a story of
    /// schema 1 reads it.
    pub(crate) fn without_schema_2(&mut self) {
        (self.unselectable, self.switched, self.switched_xp) = Default::default();
        (self.solo, self.no_map, self.no_regen) = Default::default();
        (self.tutorials, self.puppets) = Default::default();
        self.place.at_waypoint = false;
        for character in &mut self.party {
            (character.locals, character.unspent) = Default::default();
            character.flags = StoryFlags::default();
        }
        for item in self.items.values_mut().flatten() {
            item.infinite = None;
        }
        for kept in self.visited.values_mut() {
            (kept.module_locals, kept.area_locals, kept.creatures) = Default::default();
            (kept.spawned, kept.contents, kept.stores, kept.encounters) = Default::default();
        }
    }
}

/// One entry in which two stories differ (`Story::entries_differing`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// The top-level field, as `Story::differing` names it.
    pub field: &'static str,
    /// The entry's name inside the field, its parts joined by dots, such
    /// as `numbers.k_swg_helena` in `globals`, `npc3.hp` in `party` or
    /// `end_m01aa.destroyed` in `visited`. Empty for a field compared
    /// whole.
    pub entry: String,
    /// What each story has there. For a list, what each story has that
    /// the other lacks.
    pub before: String,
    pub after: String,
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (field, entry) = (self.field, &self.entry);
        let name = if entry.is_empty() {
            field.to_string()
        } else {
            format!("{field} {entry}")
        };
        write!(f, "{name}: {} became {}", self.before, self.after)
    }
}

/// The longest text a `Difference` keeps of a value, in characters.
const DIFFERENCE_TEXT: usize = 300;

fn shortened(text: String) -> String {
    match text.char_indices().nth(DIFFERENCE_TEXT) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}

/// The differences between `a` and `b` (the JSON of one field of two
/// stories) at `path`, an object's keys followed `depth` levels down. A
/// value missing on one side counts as empty.
fn walk(
    out: &mut Vec<Difference>,
    field: &'static str,
    path: &str,
    a: &serde_json::Value,
    b: &serde_json::Value,
    depth: u8,
) {
    use serde_json::Value;
    if a == b {
        return;
    }
    let empty = Value::Null;
    let object = |value: &Value| match value {
        Value::Null => Some(serde_json::Map::new()),
        _ => value.as_object().cloned(),
    };
    if depth > 0
        && let (Some(left), Some(right)) = (object(a), object(b))
    {
        let mut keys: Vec<&String> = left.keys().chain(right.keys()).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let inner = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let (a, b) = (
                left.get(key).unwrap_or(&empty),
                right.get(key).unwrap_or(&empty),
            );
            walk(out, field, &inner, a, b, depth - 1);
        }
        return;
    }
    let list = |value: &Value| match value {
        Value::Null => Some(Vec::new()),
        _ => value.as_array().cloned(),
    };
    let (before, after) = match (list(a), list(b)) {
        (Some(left), Some(right)) => match (only_in(&left, &right), only_in(&right, &left)) {
            (none, again) if none == "[]" && again == "[]" => (
                format!("a list of {}", left.len()),
                "the same list in another order".to_string(),
            ),
            lacking => lacking,
        },
        _ => (a.to_string(), b.to_string()),
    };
    out.push(Difference {
        field,
        entry: path.to_string(),
        before: shortened(before),
        after: shortened(after),
    });
}

/// The elements of `a` that `b` lacks, counting copies, as JSON text.
fn only_in(a: &[serde_json::Value], b: &[serde_json::Value]) -> String {
    let mut left: Vec<&serde_json::Value> = b.iter().collect();
    let mut lacking = Vec::new();
    for value in a {
        match left.iter().position(|other| *other == value) {
            Some(at) => {
                left.swap_remove(at);
            }
            None => lacking.push(value.to_string()),
        }
    }
    format!("[{}]", lacking.join(", "))
}

/// A story's party (its JSON) as an object keyed by each character's label:
/// `player<seat>`, `npc<number>`, or its template for neither.
fn by_label(party: &serde_json::Value) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for character in party.as_array().into_iter().flatten() {
        let label = match (character["seat"].as_u64(), character["npc"].as_u64()) {
            (Some(seat), _) => format!("player{seat}"),
            (None, Some(npc)) => format!("npc{npc}"),
            _ => character["template"].as_str().unwrap_or("").to_string(),
        };
        out.insert(label, character.clone());
    }
    serde_json::Value::Object(out)
}

/// `locals` of the module the party is in, without those of a companion's
/// own placement that its character in `party` lists too. A companion that
/// the module places itself (Trask on the Endar Spire) is that placement's
/// creature, so `Story::of` lists its locals twice, and a translation lists
/// them once.
fn without_member_locals(locals: &mut Vec<(OriginKey, u8, u32, i32)>, party: &[StoryCharacter]) {
    locals.retain(|(key, kind, index, value)| {
        !party.iter().any(|character| {
            character.npc.is_some()
                && key.kind == ObjectKind::Creature.name()
                && character.template.eq_ignore_ascii_case(&key.template)
                && character.locals.contains(&(*kind, *index, *value))
        })
    });
}

/// The flags of `again`'s items blanked where those of `kept`'s items, in
/// the same order, are none.
fn blank_unkept(kept: &[StoryItem], again: &mut [StoryItem]) {
    for (kept, again) in kept.iter().zip(again.iter_mut()) {
        for (kept, again) in [
            (kept.plot, &mut again.plot),
            (kept.droppable, &mut again.droppable),
            (kept.identified, &mut again.identified),
            (kept.non_equippable, &mut again.non_equippable),
            (kept.infinite, &mut again.infinite),
        ] {
            if kept.is_none() {
                *again = None;
            }
        }
    }
}

/// Where the leader stands in `module`, and the waypoint nearest to it.
fn leader_place(snapshot: &Snapshot, level: &sim::Level, module: String) -> StoryPlace {
    let leader = snapshot
        .leading
        .and_then(|id| snapshot.get(id))
        .or_else(|| snapshot.body(sim::Seat(0)));
    let position = leader.map_or([0.0; 3], |leader| leader.position);
    let facing = leader
        .and_then(|leader| leader.player.as_ref())
        .map_or(0.0, |motion| motion.view[1]);
    let distance = |at: [f32; 3]| (at[0] - position[0]).powi(2) + (at[1] - position[1]).powi(2);
    let waypoint = level
        .module()
        .into_iter()
        .flat_map(|module| &module.placements)
        .filter_map(|placement| match placement {
            Placement::Own(facts) if facts.kind == ObjectKind::Waypoint => Some(facts),
            _ => None,
        })
        .min_by(|a, b| distance(a.position).total_cmp(&distance(b.position)))
        .map_or_else(String::new, |facts| facts.tag.clone());
    StoryPlace {
        module,
        position,
        facing,
        waypoint,
        at_waypoint: false,
    }
}

/// The rows in `set`.
fn rows<const WORDS: usize>(set: &Rows<WORDS>) -> Vec<u16> {
    (0..Rows::<WORDS>::ROWS)
        .filter(|row| set.has(*row))
        .collect()
}

/// A character's sheet, fight, career, locals and unspent skill points as
/// the story keeps them. The last three are under its creature's id `id`.
fn character(
    mut out: StoryCharacter,
    sheet: Option<&Sheet>,
    hp_fp: Option<(i32, i32)>,
    script: &State,
    id: Option<u32>,
) -> StoryCharacter {
    if let Some(sheet) = sheet {
        out.level = sheet.level;
        out.abilities = sheet.abilities;
        out.skills = sheet.skills;
        out.feats = rows(&sheet.feats);
        out.powers = rows(&sheet.powers);
        out.max_hp = sheet.max_hp;
        out.max_fp = sheet.max_fp;
        out.alignment = sheet.good_evil;
    }
    if let Some((hp, fp)) = hp_fp {
        (out.hp, out.fp) = (hp, fp);
    }
    if let Some(id) = id {
        if let Some(career) = script.careers.get(&id) {
            out.classes = career.clone();
        }
        out.locals = locals_of(script, &sim::LocalOwnerKey::Entity(id));
        out.unspent = script.unspent.get(&id).copied().unwrap_or(0);
    }
    out
}

/// The locals `state` keeps under `owner` (an object's id, or a module's or
/// an area's key from `sim::script::local_owner`).
///
/// Falls back to `LocalOwnerKey::LegacyHash` for `Module`/`Area` owners so
/// pre-M4 saves export all module and area locals cleanly (`H5`).
fn locals_of(state: &State, owner: &sim::LocalOwnerKey) -> Locals {
    let mut out: BTreeMap<(u8, u32), i32> = BTreeMap::new();
    let legacy = match owner {
        sim::LocalOwnerKey::Module(name) => Some(sim::LocalOwnerKey::LegacyHash(
            sim::script::legacy_local_owner_hash(name, sim::script::MODULE),
        )),
        sim::LocalOwnerKey::Area(name) => Some(sim::LocalOwnerKey::LegacyHash(
            sim::script::legacy_local_owner_hash(name, sim::script::AREA),
        )),
        _ => None,
    };
    if let Some(legacy_key) = legacy {
        for ((_, kind, index), &value) in state
            .locals
            .range((legacy_key.clone(), 0, i32::MIN)..=(legacy_key, u8::MAX, i32::MAX))
        {
            if let Ok(idx) = u32::try_from(*index) {
                out.insert((*kind, idx), value);
            }
        }
    }
    for ((_, kind, index), &value) in state
        .locals
        .range((owner.clone(), 0, i32::MIN)..=(owner.clone(), u8::MAX, i32::MAX))
    {
        if let Ok(idx) = u32::try_from(*index) {
            out.insert((*kind, idx), value);
        }
    }
    out.into_iter().map(|((k, i), v)| (k, i, v)).collect()
}

/// The players' characters (by slot) and the party table's companions, of
/// `level`'s templates.
fn characters(snapshot: &Snapshot, script: &State, level: &sim::Level) -> Vec<StoryCharacter> {
    let party = &script.party;
    let mut out = Vec::new();
    for entity in &snapshot.entities {
        let Kind::Avatar(slot) = entity.kind else {
            continue;
        };
        let persona = snapshot
            .personas
            .iter()
            .find(|persona| persona.slot == slot);
        let entry = snapshot.pc_entry(slot.0);
        let base = StoryCharacter {
            seat: Some(slot.0),
            member: entry.is_none_or(|e| e.in_world()),
            leader: slot.0 == 0 && party.leader.is_none(),
            name: persona.map_or_else(String::new, |persona| persona.name.clone()),
            appearance: persona.map_or(0, |persona| persona.appearance),
            gender: persona.map_or(0, |persona| persona.gender),
            portrait: persona.map_or(0, |persona| persona.portrait),
            xp: script.xp.get(&sim::inventory::PARTY).copied().unwrap_or(0),
            // No template places a player's character.
            flags: made_flags(entity, None, script),
            co_pc: entry.is_some(),
            player: entry.map_or(0, |e| e.player.0),
            player_name: entry.map_or_else(String::new, |e| e.name.clone()),
            pending_tier: entry.map_or(0, |e| e.pending_tier),
            ..StoryCharacter::default()
        };
        out.push(character(
            base,
            entity.sheet.as_ref(),
            entity
                .fighter
                .as_ref()
                .map(|fighter| (fighter.hp, fighter.fp)),
            script,
            Some(entity.id.0),
        ));
    }
    for (&number, npc) in &party.available {
        let entity = npc.object.and_then(|id| snapshot.get(sim::SimId(id)));
        let kept = npc.kept.as_ref();
        let id = holder(npc);
        let template = level
            .scripts()
            .and_then(|library| library.creature(&npc.template));
        let base = StoryCharacter {
            npc: Some(number),
            template: npc.template.clone(),
            member: party.members.contains(&number),
            leader: party.leader == Some(number),
            influence: party.influence.get(&number).copied(),
            base: party.bases.get(&number).copied(),
            ai_style: id.and_then(|id| party.ai_styles.get(&id).copied()),
            xp: id.and_then(|id| script.xp.get(&id).copied()).unwrap_or(0),
            flags: companion_flags(entity, kept, template.map(|facts| &**facts), script),
            ..StoryCharacter::default()
        };
        let sheet = entity
            .and_then(|entity| entity.sheet.as_ref())
            .or(kept.map(|kept| &kept.sheet));
        let hp_fp = entity
            .and_then(|entity| entity.fighter.as_ref())
            .map(|fighter| (fighter.hp, fighter.fp))
            .or(kept.map(|kept| (kept.hp, kept.fp)));
        out.push(character(base, sheet, hp_fp, script, id));
    }
    out
}

/// The flags of a companion of `template` (none when the level has no such
/// template), as the story keeps them. A companion with a creature in play
/// (`entity`) keeps every flag. One away from the party keeps only the
/// flags of the sheet the party table keeps for it (`kept`), because the
/// creature made for it when it joins again starts with no other flag a
/// script set.
fn companion_flags(
    entity: Option<&EntityState>,
    kept: Option<&sim::script::party::Kept>,
    template: Option<&ObjectData>,
    script: &State,
) -> StoryFlags {
    if let Some(entity) = entity {
        return made_flags(entity, template, script);
    }
    let Some(kept) = kept else {
        return StoryFlags::default();
    };
    let placed = template.map_or_else(CreatureFlags::default, CreatureFlags::of_template);
    let now = CreatureFlags::of(kept.from, Some(&kept.sheet), None, script, placed);
    StoryFlags::between(placed, now).only(Flag::on_sheet)
}

/// The creature id a companion's items, career and XP are under: its
/// creature, or the one that last had it when it is away from the party
/// (`Kept::from`).
fn holder(npc: &sim::script::party::Npc) -> Option<u32> {
    npc.object.or(npc.kept.as_ref().map(|kept| kept.from))
}

/// Who leads, as `items` names holders: `npc<number>` or `player<seat>`.
fn leader_label(snapshot: &Snapshot, script: &State) -> String {
    if let Some(number) = script.party.leader {
        return format!("npc{number}");
    }
    let seat = snapshot
        .leading
        .and_then(|id| snapshot.get(id))
        .and_then(|entity| match entity.kind {
            Kind::Avatar(seat) => Some(seat.0),
            _ => None,
        });
    format!("player{}", seat.unwrap_or(0))
}

/// What the party pool, each player and each companion has.
fn held_items(
    snapshot: &Snapshot,
    script: &State,
    level: &sim::Level,
) -> BTreeMap<String, Vec<StoryItem>> {
    let holders = std::iter::once((sim::inventory::PARTY, "party".to_string()))
        .chain(
            snapshot
                .entities
                .iter()
                .filter_map(|entity| match entity.kind {
                    Kind::Avatar(slot) => Some((entity.id.0, format!("player{}", slot.0))),
                    _ => None,
                }),
        )
        .chain(
            script
                .party
                .available
                .iter()
                .filter(|(number, npc)| {
                    // One neither in the party nor kept away has her
                    // creature in play (joined and left, or never joined):
                    // her items are listed when it holds more than her
                    // template's own, which come back with the template.
                    let carrying = || {
                        let party = sim::reconcile::Party {
                            members: &[],
                            items: &script.items,
                        };
                        npc.object
                            .and_then(|id| snapshot.get(sim::SimId(id)))
                            .is_some_and(|entity| {
                                party.stored_in(
                                    entity,
                                    sim::module::ObjectKind::Creature,
                                    &npc.template,
                                    level,
                                )
                            })
                    };
                    npc.kept.is_some() || script.party.members.contains(number) || carrying()
                })
                .filter_map(|(number, npc)| Some((holder(npc)?, format!("npc{number}")))),
        );
    holders
        .filter_map(|(holder, label)| {
            let items: Vec<StoryItem> = script
                .items
                .held_by(holder)
                .map(|(_, item)| StoryItem::of(item))
                .collect();
            (!items.is_empty()).then_some((label, items))
        })
        .collect()
}

/// The modules visited: the one the party is in (whose placements are
/// `level`'s) and each left behind.
fn visited(
    snapshot: &Snapshot,
    script: &State,
    level: &sim::Level,
) -> BTreeMap<String, StoryModule> {
    // Each object of any module by its id, where the module's roster names it.
    let mut named: BTreeMap<u32, (String, OriginKey)> = BTreeMap::new();
    let mut out = BTreeMap::new();
    let party = party_bodies(&script.party);
    let here = snapshot.place.as_ref().map(|place| Held {
        module: place.module.as_str(),
        entities: snapshot.entities.as_slice(),
        roster: snapshot.roster.as_deref().map(Vec::as_slice),
        spawned: snapshot.spawned.as_slice(),
        awaited: &[],
        here: Some(level),
    });
    let left = snapshot.stash.iter().map(|stashed| Held {
        module: stashed.place.module.as_str(),
        entities: stashed.entities.as_slice(),
        roster: stashed.roster.as_deref(),
        spawned: stashed.spawned.as_slice(),
        awaited: stashed.awaited.as_slice(),
        here: None,
    });
    for held in here.into_iter().chain(left) {
        let key = held.module.to_ascii_lowercase();
        let mut kept = StoryModule {
            spawns_ran: script.spawned.contains(&key),
            ..StoryModule::default()
        };
        if let Some(roster) = held.roster {
            kept.roster = roster.iter().map(StoryPlacement::of).collect();
            fill_module(&mut kept, &held, roster, &key, &mut named);
            if held.here.is_some() {
                kept.creatures = creatures(held.entities, roster, level.placed(), &party, script);
            }
            kept.contents = holdings(&held, roster, ObjectKind::Placeable, script);
            kept.stores = holdings(&held, roster, ObjectKind::Store, script);
            kept.spawned = made_objects(&held, roster.len(), script, &party);
        }
        out.insert(key, kept);
    }
    // Modules whose spawns ran and that nothing else is kept of.
    for module in &script.spawned {
        out.entry(module.clone()).or_insert(StoryModule {
            spawns_ran: true,
            ..StoryModule::default()
        });
    }
    for (module, kept) in &mut out {
        let [of_module, of_area] = module_owners(module);
        kept.module_locals = locals_of(script, &of_module);
        kept.area_locals = locals_of(script, &of_area);
    }
    for ((owner, kind, index), &value) in &script.locals {
        let sim::LocalOwnerKey::Entity(object) = owner else {
            continue;
        };
        let (Some((module, origin)), Ok(index)) = (named.get(object), u32::try_from(*index)) else {
            continue;
        };
        // A destroyed object is gone with its locals: nothing is there to
        // hold them when the story is restored.
        if let Some(kept) = out
            .get_mut(module)
            .filter(|kept| !kept.destroyed.contains(origin))
        {
            kept.locals.push((origin.clone(), *kind, index, value));
        }
    }
    // The encounters of the module the party is in, then those each module
    // left keeps, each under its own id.
    let left_encounters = script.left.values().flat_map(|left| &left.encounters);
    for (id, spawn) in script.encounters.iter().chain(left_encounters) {
        let Some((module, key)) = named.get(id) else {
            continue;
        };
        if let Some(kept) = out.get_mut(module) {
            kept.encounters.push(StoryEncounter::of(key, spawn));
        }
    }
    for kept in out.values_mut() {
        kept.encounters.sort_by(|a, b| a.key.cmp(&b.key));
    }
    out
}

/// A module's objects as a save holds them: the module the party is in
/// (with `here`, its level) or one left behind.
struct Held<'a> {
    module: &'a str,
    entities: &'a [EntityState],
    roster: Option<&'a [Origin]>,
    /// The objects made in it in play, numbered after its placements.
    spawned: &'a [Spawned],
    /// The creatures a story restore kept in a module left, still to be
    /// made (`Stashed::awaited`).
    awaited: &'a [Awaited],
    here: Option<&'a sim::Level>,
}

/// What each placement of `kind` (placeables or stores) of `held` holds,
/// by key, as `StoryModule::contents` keeps it: each that holds an item or
/// that the party or a script took items from, and in the module the party
/// is in each one whose template stocks items.
fn holdings(
    held: &Held,
    roster: &[Origin],
    kind: ObjectKind,
    script: &State,
) -> Vec<(OriginKey, Vec<StoryItem>)> {
    let placed = held.here.map(|level| level.placed());
    let mut out = Vec::new();
    for entity in held.entities {
        let Kind::Object(of, number) = entity.kind else {
            continue;
        };
        let Some(origin) = roster
            .get(number as usize)
            .filter(|origin| origin.kind == kind)
        else {
            continue;
        };
        if of != kind
            || entity
                .object
                .is_some_and(|state| state == ObjectState::GONE)
        {
            continue;
        }
        let id = entity.id.0;
        let items: Vec<StoryItem> = script
            .items
            .held_by(id)
            .map(|(_, item)| StoryItem::of(item))
            .collect();
        let taken = script
            .last
            .contains_key(&(id, sim::script::last::DISTURBED));
        let stocked = placed
            .and_then(|placed| placed.get(number as usize))
            .is_some_and(|facts| !facts.inventory.is_empty());
        if !items.is_empty() || taken || stocked {
            out.push((OriginKey::of(number, origin), items));
        }
    }
    out.sort_by(|(a, _), (b, _)| a.cmp(b));
    out
}

/// The objects scripts made in `held`, numbered from `placements` on, as
/// `StoryModule::spawned` keeps them: each living creature not of the
/// `party`, each creature a story restore kept there still to be made, and
/// each placeable, store and waypoint not destroyed.
fn made_objects(
    held: &Held,
    placements: usize,
    script: &State,
    party: &[u32],
) -> Vec<StorySpawned> {
    let instances = held
        .here
        .map(|level| sim::instance::Instances::of(level, held.spawned));
    let made_from = |number: u32| held.spawned.get((number as usize).checked_sub(placements)?);
    let mut out: Vec<(u32, StorySpawned)> = Vec::new();
    for entity in held.entities {
        let Kind::Object(kind, number) = entity.kind else {
            continue;
        };
        let Some(made) = made_from(number).filter(|made| made.kind == kind) else {
            continue;
        };
        let state = entity.object.unwrap_or(ObjectState::default());
        let kept = match kind {
            ObjectKind::Creature => {
                let (Some(fighter), Some(motion)) =
                    (entity.fighter.as_ref(), entity.player.as_ref())
                else {
                    continue;
                };
                if !fighter.alive() || party.contains(&entity.id.0) {
                    continue;
                }
                let template = instances
                    .as_ref()
                    .and_then(|instances| instances.of_entity(entity));
                StorySpawned {
                    position: feet_of(motion.origin).map(to_mm),
                    facing: short_facing(motion.view[1]),
                    hp: Some(fighter.hp),
                    faction: fighter.faction,
                    flags: match template {
                        Some(facts) => made_flags(entity, Some(facts), script),
                        None => left_flags(entity.id.0, script),
                    },
                    ..StorySpawned::default()
                }
            }
            ObjectKind::Placeable | ObjectKind::Store | ObjectKind::Waypoint => {
                if state == ObjectState::GONE {
                    continue;
                }
                StorySpawned {
                    position: entity.position.map(to_mm),
                    facing: made.yaw,
                    state: state.state,
                    lock: state.lock,
                    items: script
                        .items
                        .held_by(entity.id.0)
                        .map(|(_, item)| StoryItem::of(item))
                        .collect(),
                    ..StorySpawned::default()
                }
            }
            _ => continue,
        };
        let tag = instances
            .as_ref()
            .and_then(|instances| instances.tag(number))
            .unwrap_or("");
        out.push((
            number,
            StorySpawned {
                kind: kind.name().to_string(),
                template: made.template.clone(),
                tag: tag.to_string(),
                locals: locals_of(script, &sim::LocalOwnerKey::Entity(entity.id.0)),
                ..kept
            },
        ));
    }
    for creature in held.awaited {
        let Some(made) = made_from(creature.number) else {
            continue;
        };
        let (position, facing) = creature.at.map_or(([0.0; 3], made.yaw), |(origin, yaw)| {
            (feet_of(origin).map(to_mm), yaw)
        });
        out.push((
            creature.number,
            StorySpawned {
                kind: made.kind.name().to_string(),
                template: made.template.clone(),
                position,
                facing,
                hp: creature.hp,
                faction: creature.faction,
                flags: left_flags(creature.id.0, script),
                locals: locals_of(script, &sim::LocalOwnerKey::Entity(creature.id.0)),
                ..StorySpawned::default()
            },
        ));
    }
    out.sort_by_key(|(number, _)| *number);
    out.into_iter().map(|(_, made)| made).collect()
}

/// `degrees` as a short angle keeps them, so a facing written again after
/// a restore reads the same.
fn short_facing(degrees: f32) -> f32 {
    sim::math::short_to_degrees(sim::math::degrees_to_short(degrees))
}

/// The keys of `module`'s own locals and of its area's
/// (`sim::script::local_owner`).
pub(crate) fn module_owners(module: &str) -> [sim::LocalOwnerKey; 2] {
    [sim::script::MODULE, sim::script::AREA].map(|id| sim::script::local_owner(module, id))
}

/// `kept` given the destroyed objects and the doors and placeables moved
/// from as placed among `held`'s objects, of a module whose placements were
/// `roster`; `named` gets each object's key. Every placement is an entity
/// from the module's first install on (`sim::install`), so one without an
/// entity was destroyed, of whatever kind: a creature killed and taken
/// away, a door bashed, a trigger a script destroyed. So is a creature
/// lying dead (`Life::Dead`), and an object a story restore made gone
/// (`ObjectState::GONE`, as restores before schema 2 left one).
fn fill_module(
    kept: &mut StoryModule,
    held: &Held,
    roster: &[Origin],
    module: &str,
    named: &mut BTreeMap<u32, (String, OriginKey)>,
) {
    let key = |index: u32| OriginKey::of(index, &roster[index as usize]);
    let mut present = vec![false; roster.len()];
    let mut gone = vec![false; roster.len()];
    // A creature placement a story restore kept, still to be made, is there.
    for creature in held.awaited {
        if let Some(slot) = present.get_mut(creature.number as usize) {
            *slot = true;
            named.insert(creature.id.0, (module.to_string(), key(creature.number)));
        }
    }
    for entity in held.entities {
        let Kind::Object(object_kind, number) = entity.kind else {
            continue;
        };
        let Some(origin) = roster.get(number as usize) else {
            continue;
        };
        present[number as usize] = true;
        let dead = entity
            .fighter
            .as_ref()
            .is_some_and(|fighter| fighter.life == Life::Dead);
        let state = entity.object.unwrap_or(ObjectState::default());
        gone[number as usize] = dead || state.state == ObjectState::GONE.state;
        named.insert(entity.id.0, (module.to_string(), key(number)));
        if !gone[number as usize]
            && matches!(origin.kind, ObjectKind::Door | ObjectKind::Placeable)
            && object_kind == origin.kind
            && (state.state != 0 || state.lock != 0)
        {
            kept.doors.push((key(number), state.state, state.lock));
        }
    }
    // A placement marked to be placed anew (a story restore's) is not gone.
    for (number, origin) in roster.iter().enumerate() {
        if !origin.unmarked().1 && (!present[number] || gone[number]) {
            kept.destroyed.push(key(number as u32));
        }
    }
}

/// The creatures of the party table (its companions' and its puppets'),
/// which the story keeps as characters rather than as placements.
fn party_bodies(party: &sim::script::party::Party) -> Vec<u32> {
    let companions = party.available.values().filter_map(|npc| npc.object);
    let puppets = party.puppets.values().filter_map(|puppet| puppet.object);
    companions.chain(puppets).collect()
}

/// The living creature placements among `entities` (of a module whose
/// placements were `roster` and are now `placed`) that differ from how the
/// module places them, but for the party's `party`, with the flags `script`
/// keeps of them. A placement whose data no longer matches the roster is
/// not compared.
fn creatures(
    entities: &[EntityState],
    roster: &[Origin],
    placed: &[std::sync::Arc<ObjectData>],
    party: &[u32],
    script: &State,
) -> Vec<StoryCreature> {
    let mut out = Vec::new();
    for entity in entities {
        let Kind::Object(ObjectKind::Creature, number) = entity.kind else {
            continue;
        };
        let (Some(origin), Some(facts), Some(fighter), Some(motion)) = (
            roster.get(number as usize),
            placed.get(number as usize),
            entity.fighter.as_ref(),
            entity.player.as_ref(),
        ) else {
            continue;
        };
        let same = facts.kind == origin.kind
            && facts.template.eq_ignore_ascii_case(&origin.template)
            && facts.tag.eq_ignore_ascii_case(&origin.tag);
        if !same || !fighter.alive() || party.contains(&entity.id.0) {
            continue;
        }
        let feet = feet_of(motion.origin);
        let moved = (feet[0] - facts.position[0]).hypot(feet[1] - facts.position[1]) > MOVED_M;
        let facing = short_facing(motion.view[1]);
        let turned = ((facing - facts.yaw + 180.0).rem_euclid(360.0) - 180.0).abs() > TURNED_DEG;
        let creature = StoryCreature {
            key: OriginKey::of(number, origin),
            at: (moved || turned).then(|| (feet.map(to_mm), facing)),
            hp: (fighter.hp != placed_hp(entity, facts)).then_some(fighter.hp),
            faction: fighter.faction,
            flags: made_flags(entity, Some(facts), script),
        };
        if creature.at.is_some()
            || creature.hp.is_some()
            || creature.faction.is_some()
            || !creature.flags.is_empty()
        {
            out.push(creature);
        }
    }
    out
}

/// The flags of creature `entity`, made from `template` (none for a
/// player's character), as a story keeps them (`StoryFlags::between`).
fn made_flags(entity: &EntityState, template: Option<&ObjectData>, script: &State) -> StoryFlags {
    let placed = template.map_or_else(CreatureFlags::default, CreatureFlags::of_template);
    let template_sheet = template.and_then(|facts| facts.sheet.as_ref());
    let sheet = entity.sheet.as_ref().or(template_sheet);
    let now = CreatureFlags::of(entity.id.0, sheet, entity.fighter.as_ref(), script, placed);
    StoryFlags::between(placed, now)
}

/// The flags of creature `id` of a module the party has left, as a story
/// keeps them: only those the scripts' state keeps under its id
/// (`Flag::on_body`). Its template is not known there, so a script's
/// `SetOrientOnClick` is kept whatever the template says.
fn left_flags(id: u32, script: &State) -> StoryFlags {
    let placed = CreatureFlags::default();
    let now = CreatureFlags::of(id, None, None, script, placed);
    StoryFlags {
        not_reorienting: script.orient_on_click.get(&id).map(|turns| !turns),
        ..StoryFlags::between(placed, now)
    }
}

/// The hit points a creature placement has when the module places it
/// (`sim::install`). A creature with a sheet of its own in the snapshot
/// (TSL scales an enemy's sheet to the player's level) starts with that
/// sheet's full hit points. Any other starts with its placement's sheet
/// (a commoner's without one), hurt as much as its placement says. So does
/// one whose own sheet is its placement's with other flags, as a script's
/// `SetMinOneHP` or `SetPlotFlag` leaves it.
pub(crate) fn placed_hp(entity: &EntityState, facts: &ObjectData) -> i32 {
    let sheet = facts.sheet.unwrap_or_else(Sheet::commoner);
    if let Some(own) = entity.sheet {
        let flagged = own != sheet
            && Sheet {
                flags: sheet.flags,
                ..own
            } == sheet;
        if !flagged {
            return Fighter::of(&own).hp;
        }
    }
    Fighter::of(&sheet)
        .hurt_as(facts.hit_points, sheet.flags)
        .hp
}

/// How far above where a creature stands (its placement's height) the
/// origin of its collision box is, in units (`sim::install`).
const BOX_ABOVE: f32 = 0.125 - sim::motion::SOLE_Z;

/// Where a creature whose collision box's origin is `origin` (units)
/// stands, in metres, at its feet as a placement's position names it.
pub(crate) fn feet_of(origin: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = origin;
    sim::math::scale([x, y, z - BOX_ABOVE], sim::motion::UNIT)
}

/// The origin of the collision box (units) of a creature that stands at
/// `feet` (metres), as `sim::install` places one.
pub(crate) fn box_of(feet: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = sim::math::scale(feet, 1.0 / sim::motion::UNIT);
    [x, y, z + BOX_ABOVE]
}

/// `metres` to the millimetre, so a place written again after a restore
/// reads the same.
pub(crate) fn to_mm(metres: f32) -> f32 {
    (metres * 1000.0).round() / 1000.0
}
