//! Which entities a mod component can belong to (`[components.<id>].on`).
//!
//! The tables refuse a row for an entity of another kind, so they have to know what every entity
//! of the cell is. The list is made again when the cell has new entities. A cell whose mods do not
//! limit a component to some kinds of entities makes no list.

use bevy_ecs::prelude::World;
use sim_core::hooks::EntityKind;
use sim_world::craft::{CraftBody, SpaceObject};
use sim_world::object::{Object, ObjectKind};
use sim_world::{Avatar, Away, Id, NextId};

use super::Wanderer;
use crate::components::ModComponentTables;
use crate::kept::KeepsQueries as _;

/// Learns the kinds of the entities that were made since the last step.
pub(super) fn before_step(world: &mut World) {
    let tables = world.resource::<ModComponentTables>();
    if tables.asks_for_kinds() && !tables.knows_all_before(*world.resource::<NextId>()) {
        learn(world);
    }
}

/// Removes the rows that the mods gave to new entities of a wrong kind in this step.
pub(super) fn after_step(world: &mut World) {
    if world.resource::<ModComponentTables>().has_unknown_rows() {
        learn(world);
    }
}

/// The components of an entity that say which kind it is.
type Marks<'w> = (
    &'w Id,
    Option<&'w Object>,
    Option<&'w CraftBody>,
    Option<&'w SpaceObject>,
    Option<&'w Avatar>,
    Option<&'w Wanderer>,
);

fn learn(world: &mut World) {
    let next = *world.resource::<NextId>();
    let mut entities = world.kept_filtered::<Marks<'_>, bevy_ecs::query::Allow<Away>>();
    let kind_of = |(id, object, craft, in_space, avatar, wanderer): Marks<'_>| {
        let is_creature = object.is_some_and(|object| object.kind == ObjectKind::Creature);
        let kind = if avatar.is_some() || wanderer.is_some() || is_creature {
            EntityKind::Character
        } else if craft.is_some() && in_space.is_none() {
            EntityKind::Craft
        } else {
            EntityKind::Object
        };
        (id.0, kind)
    };
    let mut kinds: Vec<_> = entities.iter(world).map(kind_of).collect();
    kinds.sort_unstable_by_key(|(id, _)| *id);
    let mut tables = world.resource_mut::<ModComponentTables>();
    tables.learn_kinds(next, kinds);
    let mut told = None;
    for (table, entity, kind) in tables.drop_misplaced() {
        // One message for each component is enough.
        if told.replace(table) == Some(table) {
            continue;
        }
        let component = &tables.descriptors()[table];
        eprintln!(
            "The mod {} gave its component {} to the entity {}. The component is not for {}, so the game removed it.",
            component.mod_id,
            component.component_id,
            entity.0,
            kind.plural(),
        );
    }
}
