//! Checks of which entities a mod component can belong to (`[components.<id>].on`).

use std::sync::Arc;

use collision::BoxWorld;
use sim::action::{Action, HostOrder};
use sim::hooks::{Hooks, ModHooks};
use sim::probe::Checks;
use sim::{Command, Snapshot, TickInput, UniverseRecording};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, EntityKind, EntityKinds};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::RigidState;

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::objects;
use crate::orders::Notes;
use crate::{CELL, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND};

const MOD: &str = "probe.kinds";

/// A mod with one component for each kind of entity, in the order of [`EntityKind::ALL`], and one
/// for all of them.
struct Kinds;

const EVERYTHING: u16 = EntityKind::ALL.len() as u16;

impl ModHooks for Kinds {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, MOD.to_string());
        for local_index in 0..=EVERYTHING {
            hooks.components.push(ComponentDescriptor {
                mod_id: MOD.to_string(),
                component_id: format!("of_{local_index}"),
                size: ComponentSize::Fixed(1),
                sync: ComponentSync::AuthorityOnly,
                mod_index: 0,
                local_index,
            });
        }
        for (local_index, kind) in (0..).zip(EntityKind::ALL) {
            let only: EntityKinds = [kind].into_iter().collect();
            hooks.component_kinds.insert((0, local_index), only);
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x4B; 32]
    }
}

/// Gives every component of the mod to every one of `entities`.
fn give(drive: &mut Drive, entities: &[SimId]) -> Result<(), String> {
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    let tables = cell.sim_mut().mod_components_mut();
    for table in 0..=usize::from(EVERYTHING) {
        for entity in entities {
            tables.set(table, *entity, vec![1]);
        }
    }
    Ok(())
}

/// The components of each of `entities`, by their numbers.
fn components_of(snapshot: &Snapshot, entities: &[SimId]) -> Vec<Vec<String>> {
    let of = |entity: &SimId| {
        let sections = snapshot.authority_components.iter();
        let own = sections.filter(|section| section.rows.iter().any(|(id, _)| id == entity));
        own.map(|section| section.component_id.clone()).collect()
    };
    entities.iter().map(of).collect()
}

/// A character, a ship and a capsule each keep only the components that are for them.
fn kinds() -> Result<String, String> {
    let level = level_of("void", BoxWorld::new(), &Arc::new(objects::catalog()?));
    let level = level.with_mods(Some(Arc::new(Kinds)));
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    let ship = fight.target(COURIER, [200.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let capsule = fight.target(objects::CAPSULE, [300.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let drive = &mut fight.drive;
    let entities = [drive.player, ship, capsule];
    let wanted: Vec<Vec<String>> = (0..EVERYTHING)
        .map(|own| vec![format!("of_{own}"), format!("of_{EVERYTHING}")])
        .collect();
    let mut notes = Notes::default();

    // The cell learns what its entities are when a step begins. A mod that writes before that is
    // corrected when the step ends.
    give(drive, &entities)?;
    drive.run(Command::default(), 0.1);
    let kept = components_of(&drive.snapshot()?, &entities);
    notes.same("the components after a step", kept, wanted.clone());

    // From then on, the tables refuse a wrong entity at once.
    give(drive, &entities)?;
    let kept = components_of(&drive.snapshot()?, &entities);
    notes.same(
        "the components that are written later",
        kept,
        wanted.clone(),
    );

    // A ship that comes later is known too.
    let late = fight.target(COURIER, [400.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let drive = &mut fight.drive;
    give(drive, &[late])?;
    drive.run(Command::default(), 0.1);
    let kept = components_of(&drive.snapshot()?, &[late]);
    notes.same(
        "the components of a new ship",
        kept,
        vec![wanted[1].clone()],
    );
    notes.end("a character, two ships and a capsule have only the components that are for them")
}

/// The program that steps the world puts a damaged ship into it, writes a component of a mod and
/// seats the player. A replay of the recording does the same without that program.
fn host_orders() -> Result<String, String> {
    const KEY: u32 = 7;
    let level = level_of("void", BoxWorld::new(), &Arc::new(objects::catalog()?));
    let level = level.with_mods(Some(Arc::new(Kinds)));
    let mut drive = Drive::in_level(level.clone(), true)?;
    let mut notes = Notes::default();
    let catalog = Arc::clone(level.vehicles());
    let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("there is no courier")?;
    let at = CraftPos::from_metres([200.0, 0.0, 0.0]).ok_or("the place is out of reach")?;
    let body = RigidState {
        vel: [5.0, 0.0, 0.0],
        ..RigidState::at(at, DetQuat::IDENTITY)
    };
    let mut state = catalog.new_craft(def, body, Medium::Vacuum, PartInstanceId::default);
    let systems = state.systems.as_mut().ok_or("the courier has no systems")?;
    systems.hull = 11;
    let parts: Vec<InternId> = systems.parts.iter().map(|part| part.part).collect();

    let mut recording = UniverseRecording::start(&mut drive.universe);
    drive.universe.keep_mod_events(true);
    let mut step = |drive: &mut Drive, order: Option<HostOrder>| {
        let mut input = TickInput::default();
        input.insert(PLAYER, Command::default());
        if let Some(order) = order {
            input.act(PLAYER, Action::Host(Box::new(order)).in_cell(CELL));
        }
        let step = drive.tick(&input);
        recording.push_tick(drive.tick, TICK_MS, input, Vec::new(), &step);
    };
    // A character who sits in a ship is in the list too, but has no body of a craft.
    let crafts = |drive: &mut Drive| {
        let mut all = drive.snapshot()?.crafts.clone();
        all.retain(|(_, craft)| craft.body.is_some());
        Ok::<_, String>(all)
    };

    step(&mut drive, Some(HostOrder::craft(KEY, &state)));
    let there = crafts(&mut drive)?;
    let [(ship, now)] = &there[..] else {
        return Err(format!("there are {} crafts and not one", there.len()));
    };
    let ship = *ship;
    let systems = now.systems.as_ref().ok_or("the ship has no systems")?;
    notes.same("the hull of the ship", systems.hull, 11);
    let fitted: Vec<InternId> = systems.parts.iter().map(|part| part.part).collect();
    notes.same("its parts", fitted, parts);
    let speed = now.body.as_ref().map_or(0.0, |body| body.body.vel[0]);
    notes.same("whether it flies on", speed > 4.0, true);

    let row = |of, component: &str, bytes: Option<Vec<u8>>| HostOrder::Component {
        of,
        mod_id: MOD.to_string(),
        component: component.to_string(),
        bytes,
    };
    let all = format!("of_{EVERYTHING}");
    let nobody = SimId(ship.0 + 100);
    step(&mut drive, Some(row(ship, &all, Some(vec![3]))));
    let own = components_of(&drive.snapshot()?, &[ship]);
    notes.same("a component of the ship", own, vec![vec![all.clone()]]);
    // None of these can be written: too long, an unknown component, and nobody.
    for wrong in [
        row(ship, &all, Some(vec![1, 2])),
        row(ship, "of_nothing", Some(vec![1])),
        row(nobody, &all, Some(vec![1])),
    ] {
        step(&mut drive, Some(wrong));
    }
    let own = components_of(&drive.snapshot()?, &[ship, nobody]);
    notes.same(
        "the rows after wrong orders",
        own,
        vec![vec![all.clone()], vec![]],
    );
    step(&mut drive, Some(row(ship, &all, None)));
    let own = components_of(&drive.snapshot()?, &[ship]);
    notes.same("the rows after the last one went away", own, vec![vec![]]);

    let who = drive.player;
    let seat = InternId::NONE;
    let craft = ship;
    step(&mut drive, Some(HostOrder::Seat { who, craft, seat }));
    let there = crafts(&mut drive)?;
    let seats = there.iter().filter_map(|(_, craft)| craft.seats.as_ref());
    let sits = seats
        .flat_map(|seats| &seats.0)
        .any(|seat| seat.occupant == Some(who));
    notes.same("whether the player sits in the ship", sits, true);
    // A ship with somebody in it cannot come, because nobody knows who that is here.
    let taken = there
        .iter()
        .find(|(id, _)| *id == ship)
        .map(|(_, state)| state.clone());
    let taken = taken.ok_or("the ship is gone")?;
    step(&mut drive, Some(HostOrder::craft(KEY, &taken)));
    notes.same("the ships at the end", crafts(&mut drive)?.len(), 1);
    for _ in 0..TICKS_A_SECOND {
        step(&mut drive, None);
    }
    let told = drive.universe.take_mod_events();
    let refused = told.iter().filter(|event| event.topic == "change.refused");
    let why: Vec<String> = refused
        .filter_map(|event| {
            let facts = String::from_utf8_lossy(&event.payload).into_owned();
            let reason = facts.split("reason=").nth(1)?;
            Some(reason.split_whitespace().next()?.to_string())
        })
        .collect();
    let wanted = ["parts", "name", "holder", "seat"].map(str::to_string);
    notes.same("why orders were refused", why, wanted.to_vec());
    let created = told.iter().filter(|event| event.topic == "vehicle.created");
    let created: Vec<_> = created.map(|event| event.actors[0]).collect();
    notes.same("the ship that was told", created, vec![Some(ship)]);
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|_| level.clone());
    notes.same("the replay", replayed.map(drop), Ok(()));
    notes.end("a damaged ship came, a component was written, and the player sat down")
}

pub fn probes() -> Checks {
    vec![
        ("a component stays on the entities that it is for", kinds()),
        ("the program of a server changes the world", host_orders()),
    ]
}
