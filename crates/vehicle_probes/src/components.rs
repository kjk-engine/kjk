//! Checks of which entities a mod component can belong to (`[components.<id>].on`).

use std::sync::Arc;

use collision::BoxWorld;
use sim::hooks::{Hooks, ModHooks};
use sim::probe::Checks;
use sim::{Command, Snapshot};
use sim_core::SimId;
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, EntityKind, EntityKinds};

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::objects;
use crate::orders::Notes;
use crate::{CELL, COURIER, Drive};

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

pub fn probes() -> Checks {
    vec![("a component stays on the entities that it is for", kinds())]
}
