//! The probes of the module objects story schema 2 keeps (`kjk sim probes`,
//! group "save story"). Two copies of the proving ground stand for the
//! module the party is in and a module it has left. Each copy has a
//! container, a store, an encounter, a creature with a spawn script and a
//! companion's own placement. The script library has a creature and a
//! container that scripts make.
//! - A story says, for both modules, what the container and the store
//!   hold, how the encounter stands, and which creature and container
//!   scripts made, with their places, hit points, factions, states, locals
//!   and items. In the module left, the container is empty and the creature
//!   placement has a local. Restored and written again, the story is
//!   itself.
//! - Restored, the module the party is in has each of those facts, and the
//!   companion placed in it is one creature, the party's.
//! - The party then travels to the module left. On arrival it has each of
//!   those facts. The creature placement and the creature a script made run
//!   no spawn script and hold their templates' items.

use std::sync::Arc;

use sim::combat::Sheet;
use sim::inventory::{Catalog, Held, ItemFacts};
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::check;
use sim::{EntityState, Kind, Snapshot};

use super::{round_trip, saved};
use crate::story::{
    OriginKey, Story, StoryCharacter, StoryEncounter, StoryItem, StoryModule, StorySpawned,
};

/// The module the party is in, and the module it left.
const HERE: &str = "probe_objects";
const LEFT: &str = "probe_objects_left";

/// The placements each module has, by tag: a container, a store, an
/// encounter, a creature, and the companion's placement.
const CHEST: &str = "probe_chest";
const STORE: &str = "probe_store";
const ENCOUNTER: &str = "probe_encounter";
const GRUNT: &str = "probe_grunt";
const COMPANION: (u8, &str) = (4, "p_probe_placed");

/// The templates scripts make: a creature and a container.
const SPAWNLING: &str = "n_probe_spawnling";
const CRATE: &str = "plc_probe_crate";

/// The items: the container's stock and the creatures', the store's stock,
/// and what the story gives.
const GEM: &str = "g_probe_gem";
const WARE: &str = "g_probe_ware";
const LOOT: &str = "g_probe_loot";

/// The checks, in the order the module documentation lists them.
pub(super) fn checks() -> sim::probe::Checks {
    let made = (|| {
        let (here, left) = (level(HERE)?, level(LEFT)?);
        let story = story(&here, &left)?;
        Ok::<_, String>((here, left, story))
    })();
    let (here, left, story) = match made {
        Ok(made) => made,
        Err(why) => return vec![("story_objects_ground", Err(why))],
    };
    vec![
        (
            "story_keeps_module_objects",
            round_trip(&story, &here, &[], &[]),
        ),
        (
            "story_restores_module_objects_here",
            restores_here(&story, &here),
        ),
        (
            "story_restores_module_objects_left",
            restores_left(&story, &here, &left),
        ),
    ]
}

/// The item `template`, `stack` of it, as a story lists one, every flag
/// kept.
fn item(template: &str, stack: u16, infinite: bool) -> StoryItem {
    StoryItem {
        template: template.into(),
        stack,
        plot: Some(false),
        droppable: Some(true),
        identified: Some(true),
        non_equippable: Some(false),
        infinite: Some(infinite),
        ..StoryItem::default()
    }
}

/// `template`, `stack` of it, as a template lists its stock.
fn stock(template: &str, stack: u16, infinite: bool) -> Held {
    Held {
        template: template.into(),
        stack,
        slot: None,
        droppable: true,
        infinite,
    }
}

/// The proving ground as module `name`, with the probes' placements, and
/// the library of the templates scripts make and of the items.
fn level(name: &str) -> Result<sim::Level, String> {
    let ground = sim::determinism::proving_ground_named(name);
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let [x, y, z] = data.entry.position;
    let at = |dx: f32, dy: f32| [x + dx, y + dy, z];
    let of_kind = |kind, tag: &str, position| ObjectData {
        kind,
        tag: tag.into(),
        ..ObjectData::unknown(tag, position, 0.0)
    };
    let creature = |tag: &str, template: &str, position| ObjectData {
        scripts: vec![("ScriptSpawn".into(), format!("{tag}_spawn"))],
        inventory: vec![stock(GEM, 1, false)],
        ..ObjectData::creature(tag, template, position, Sheet::dev_soldier())
    };
    data.placements.extend(
        [
            ObjectData {
                container: true,
                inventory: vec![stock(GEM, 2, false)],
                ..of_kind(ObjectKind::Placeable, CHEST, at(2.0, -2.0))
            },
            ObjectData {
                inventory: vec![stock(WARE, 1, true)],
                ..of_kind(ObjectKind::Store, STORE, at(-2.0, -2.0))
            },
            of_kind(ObjectKind::Encounter, ENCOUNTER, at(0.0, -3.0)),
            creature(GRUNT, GRUNT, at(3.0, 0.0)),
            creature(COMPANION.1, COMPANION.1, at(-3.0, 0.0)),
        ]
        .into_iter()
        .map(Placement::Own),
    );
    let creatures = [SPAWNLING, COMPANION.1].map(|template| {
        let facts = creature(template, template, [0.0; 3]);
        (template.to_string(), Arc::new(facts))
    });
    let container = ObjectData {
        container: true,
        ..of_kind(ObjectKind::Placeable, CRATE, [0.0; 3])
    };
    let library =
        sim::script::Library::new(Default::default(), Default::default(), Default::default())
            .with_creatures(creatures.into())
            .with_placeables([(CRATE.to_string(), Arc::new(container))].into())
            .with_items(Catalog::new([GEM, WARE, LOOT].map(ItemFacts::plain)));
    Ok(ground.with_module(data).with_scripts(library))
}

/// The key of `level`'s placement tagged `tag`.
fn key(level: &sim::Level, tag: &str) -> Result<OriginKey, String> {
    let roster = sim::reconcile::roster(level.placed());
    let (index, origin) = roster
        .iter()
        .enumerate()
        .find(|(_, origin)| origin.tag == tag)
        .ok_or(format!("the ground has no {tag}"))?;
    Ok(OriginKey::of(index as u32, origin))
}

/// The encounter's state in the story.
fn encounter(key: OriginKey) -> StoryEncounter {
    StoryEncounter {
        key,
        active: false,
        respawns: 2,
        current_spawns: 1,
        difficulty: 3,
        list: vec![(SPAWNLING.into(), 1.5)],
        resetting: true,
        ..StoryEncounter::default()
    }
}

/// What scripts made in a module whose entry is at `entry`: the creature
/// and the container, each with its template's tag when the module is the
/// one the party is in (`here`), else with none. Their places are to the
/// millimetre, as a story writes them.
fn spawned(entry: [f32; 3], here: bool) -> Vec<StorySpawned> {
    let [x, y, z] = entry.map(crate::story::to_mm);
    let tag = |template: &str| if here { template.into() } else { String::new() };
    vec![
        StorySpawned {
            kind: ObjectKind::Creature.name().into(),
            template: SPAWNLING.into(),
            tag: tag(SPAWNLING),
            position: [x + 1.0, y + 2.0, z],
            facing: 45.0,
            hp: Some(777),
            faction: Some(2),
            locals: vec![(1, 4, 9)],
            ..StorySpawned::default()
        },
        StorySpawned {
            kind: ObjectKind::Placeable.name().into(),
            template: CRATE.into(),
            tag: tag(CRATE),
            position: [x - 1.0, y + 2.0, z],
            facing: 90.0,
            state: 1,
            lock: sim::lock::LOCKED,
            locals: vec![(0, 3, 1)],
            items: vec![item(LOOT, 2, false)],
            ..StorySpawned::default()
        },
    ]
}

/// The story of a new world of `here` with the companion placed there in
/// the party, restored and written once, so that its characters are as a
/// restore makes them, then with every fact of the module objects in both
/// modules.
fn story(here: &sim::Level, left: &sim::Level) -> Result<Story, String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), here.clone())
        .map_err(|error| error.to_string())?;
    let mut story = Story::of(&saved(&mut world, here), here);
    let sheet = Sheet::dev_soldier();
    story.party.push(StoryCharacter {
        npc: Some(COMPANION.0),
        template: COMPANION.1.into(),
        member: true,
        level: sheet.level,
        abilities: sheet.abilities,
        skills: sheet.skills,
        max_hp: sheet.max_hp,
        hp: i32::from(sheet.max_hp) * 100,
        max_fp: sheet.max_fp,
        ..StoryCharacter::default()
    });
    let (mut world, _) = story.restore(here, 1, &|_| None)?;
    let mut story = Story::of(&saved(&mut world, here), here);
    let kept = story
        .visited
        .get_mut(HERE)
        .ok_or("the story has no module here")?;
    kept.contents = vec![(key(here, CHEST)?, vec![item(LOOT, 1, false)])];
    kept.stores = vec![(
        key(here, STORE)?,
        vec![item(WARE, 1, true), item(LOOT, 4, false)],
    )];
    kept.encounters = vec![encounter(key(here, ENCOUNTER)?)];
    kept.spawned = spawned(entry(here)?, true);
    let roster = sim::reconcile::roster(left.placed());
    story.visited.insert(
        LEFT.into(),
        StoryModule {
            spawns_ran: true,
            roster: roster
                .iter()
                .map(crate::story::StoryPlacement::of)
                .collect(),
            locals: vec![(key(left, GRUNT)?, 1, 6, 42)],
            contents: vec![(key(left, CHEST)?, Vec::new())],
            stores: vec![(key(left, STORE)?, vec![item(LOOT, 1, false)])],
            encounters: vec![encounter(key(left, ENCOUNTER)?)],
            spawned: spawned(entry(left)?, false),
            ..StoryModule::default()
        },
    );
    Ok(story)
}

/// Where `level`'s module puts an arrival.
fn entry(level: &sim::Level) -> Result<[f32; 3], String> {
    Ok(level
        .module()
        .ok_or("the ground has no module")?
        .entry
        .position)
}

/// What a module of a world holds of the probes' facts, by name.
struct Seen<'a> {
    world: &'a sim::SimWorld,
    snapshot: Snapshot,
    level: &'a sim::Level,
}

impl Seen<'_> {
    /// The entity of `level`'s placement tagged `tag`.
    fn placed(&self, tag: &str) -> Option<&EntityState> {
        let number = key(self.level, tag).ok()?.index;
        let placed = &self.level.placed()[number as usize];
        self.snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Object(placed.kind, number))
    }

    /// The objects scripts made of `template`.
    fn made(&self, template: &str) -> Vec<&EntityState> {
        let instances = sim::instance::Instances::in_snapshot(self.level, &self.snapshot);
        let placements = self.level.placed().len() as u32;
        let found = self.snapshot.entities.iter().filter(|entity| {
            let Kind::Object(_, number) = entity.kind else {
                return false;
            };
            number >= placements
                && instances
                    .made_from(number)
                    .is_some_and(|made| made.template == template)
        });
        found.collect()
    }

    /// What `entity` holds: each item's template, stack and whether it
    /// never runs out.
    fn holds(&self, entity: Option<&EntityState>) -> Vec<(String, u16, bool)> {
        let state = self.world.script_state();
        let held = entity
            .into_iter()
            .flat_map(|entity| state.items.held_by(entity.id.0));
        let named = held.map(|(_, item)| {
            let template = sim::inventory::resref_of(&item.template).to_string();
            (template, item.stack, item.infinite)
        });
        named.collect()
    }

    /// The local of `entity` of `kind` and `index`.
    fn local(&self, entity: Option<&EntityState>, kind: u8, index: i32) -> Option<i32> {
        let state = self.world.script_state();
        state
            .locals
            .get(&(sim::LocalOwnerKey::Entity(entity?.id.0), kind, index))
            .copied()
    }

    /// The encounter's state, as the story keeps it.
    fn encounter(&self) -> Option<StoryEncounter> {
        let id = self.placed(ENCOUNTER)?.id.0;
        let spawn = self.world.script_state().encounters.get(&id)?;
        Some(StoryEncounter {
            key: key(self.level, ENCOUNTER).ok()?,
            active: spawn.active,
            started: spawn.started,
            respawns: spawn.respawns,
            current_spawns: spawn.current_spawns,
            difficulty: spawn.difficulty,
            number_spawned: spawn.number_spawned,
            list: spawn.list.clone(),
            resetting: spawn.last_spawn_ms.is_some(),
        })
    }

    /// Whether a spawn script waits for `entity`.
    fn spawns(&self, entity: Option<&EntityState>) -> bool {
        let state = self.world.script_state();
        entity.is_some_and(|entity| {
            state.pending.iter().any(|pending| {
                pending.caller.0 == entity.id.0 && pending.script.ends_with("_spawn")
            })
        })
    }

    /// The facts both modules share, by name, and whether each holds: what
    /// the store holds (`store`), the encounter, and what scripts made.
    fn shared(&self, store: &[(&str, u16, bool)]) -> Vec<(&'static str, bool)> {
        let owned = |held: &[(&str, u16, bool)]| -> Vec<(String, u16, bool)> {
            held.iter()
                .map(|(template, stack, infinite)| (template.to_string(), *stack, *infinite))
                .collect()
        };
        let creature = self.made(SPAWNLING).first().copied();
        let fighter = creature.and_then(|creature| creature.fighter.as_ref());
        let container = self.made(CRATE).first().copied();
        let state = container.and_then(|container| container.object);
        let wanted = key(self.level, ENCOUNTER).ok().map(encounter);
        vec![
            (
                "the store's stock",
                self.holds(self.placed(STORE)) == owned(store),
            ),
            (
                "the encounter",
                wanted.is_some() && self.encounter() == wanted,
            ),
            (
                "the made creature's hit points and faction",
                fighter.is_some_and(|fighter| fighter.hp == 777 && fighter.faction == Some(2)),
            ),
            (
                "the made creature's local",
                self.local(creature, 1, 4) == Some(9),
            ),
            (
                "the made creature's spawn script not run",
                !self.spawns(creature),
            ),
            (
                "the made creature's template items",
                self.holds(creature) == owned(&[(GEM, 1, false)]),
            ),
            (
                "the made container's state and lock",
                state.is_some_and(|state| (state.state, state.lock) == (1, sim::lock::LOCKED)),
            ),
            (
                "the made container's local",
                self.local(container, 0, 3) == Some(1),
            ),
            (
                "the made container's items",
                self.holds(container) == owned(&[(LOOT, 2, false)]),
            ),
        ]
    }
}

/// The names of the facts of `named` that do not hold, as a check.
fn all_hold(named: &[(&str, bool)], seen: impl std::fmt::Debug) -> Result<String, String> {
    let wrong: Vec<&str> = named
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    check(wrong.is_empty(), format!("wrong: {wrong:?}; {seen:?}"))
}

fn restores_here(story: &Story, here: &sim::Level) -> Result<String, String> {
    let (mut world, said) = story.restore(here, 1, &|_| None)?;
    let snapshot = world.snapshot();
    let seen = Seen {
        world: &world,
        snapshot,
        level: here,
    };
    let companion = seen.world.script_state().party.available.get(&COMPANION.0);
    let instances = sim::instance::Instances::in_snapshot(here, &seen.snapshot);
    let bodies: Vec<u32> = seen
        .snapshot
        .entities
        .iter()
        .filter(|entity| {
            instances
                .of_entity(entity)
                .is_some_and(|facts| facts.template == COMPANION.1)
        })
        .map(|entity| entity.id.0)
        .collect();
    let mut named = vec![
        (
            "the container's items in place of its stock",
            seen.holds(seen.placed(CHEST)) == [(LOOT.to_string(), 1, false)],
        ),
        (
            "one creature of the companion, the party's",
            bodies.len() == 1 && companion.and_then(|npc| npc.object) == bodies.first().copied(),
        ),
    ];
    named.extend(seen.shared(&[(WARE, 1, true), (LOOT, 4, false)]));
    all_hold(&named, said)
}

fn restores_left(story: &Story, here: &sim::Level, left: &sim::Level) -> Result<String, String> {
    let (mut world, _) = story.restore(here, 1, &|_| None)?;
    world
        .install(left.clone(), None)
        .map_err(|error| format!("entering the module left: {error}"))?;
    let snapshot = world.snapshot();
    let seen = Seen {
        world: &world,
        snapshot,
        level: left,
    };
    let grunt = seen.placed(GRUNT);
    let mut named = vec![
        (
            "the container emptied",
            seen.holds(seen.placed(CHEST)).is_empty(),
        ),
        (
            "the creature placement's local",
            seen.local(grunt, 1, 6) == Some(42),
        ),
        (
            "the creature placement's spawn script not run",
            !seen.spawns(grunt),
        ),
        (
            "the creature placement's template items",
            seen.holds(grunt) == [(GEM.to_string(), 1, false)],
        ),
    ];
    named.extend(seen.shared(&[(LOOT, 1, false)]));
    all_hold(&named, world.reconciled())
}
