//! What the program that steps the world changes in it between two ticks (`Action::Host`), such as
//! a ship that it had in a database. Recordings have these orders, so a replay needs no such
//! program.

use bevy_ecs::prelude::World;
use sim_core::SimId;
use sim_core::craft::CraftRequest;
use sim_core::events::topics;
use sim_world::craft::CraftState;

use super::mod_campaign::{self, SCRIPTS};
use super::{Id, Static, craft_facts, craft_spawn};
use crate::action::HostOrder;
use crate::components::ModComponentTables;
use crate::events::Told;
use crate::kept::KeepsQueries as _;
use crate::script::mods::{Refusal, refusals};

/// The name of the program among the ids of the mods in the events. No mod can have it, because
/// the id of a mod has no large letters.
const HOST_ID: &str = "Host";

/// Carries out an order. When that is not possible, the event `change.refused` says why.
pub(super) fn carry_out(world: &mut World, order: &HostOrder) {
    let ((change, request), done) = match order {
        HostOrder::Craft { key, state } => (("vehicle", "create"), craft(world, *key, state)),
        HostOrder::Component {
            of,
            mod_id,
            component,
            bytes,
        } => {
            let done = component_of(
                world,
                *of,
                (mod_id.as_str(), component.as_str()),
                bytes.as_deref(),
            );
            (("component", "write"), done)
        }
        HostOrder::Seat { who, craft, seat } => {
            let (who, craft, seat) = (*who, *craft, *seat);
            let request = CraftRequest::Seat { craft, who, seat };
            let done = craft_facts::change(world, (SCRIPTS, HOST_ID), request);
            (("vehicle", "seat"), done)
        }
        // The universe did it before this tick of the cell.
        HostOrder::KeepActive { .. } => return,
    };
    let Err(why) = done else {
        return;
    };
    let mut facts = vec![
        ("mod", HOST_ID),
        ("change", change),
        ("request", request),
        ("reason", why),
    ];
    let key = match order {
        HostOrder::Craft { key, .. } => Some(key.to_string()),
        _ => None,
    };
    facts.extend(key.as_ref().map(|key| ("key", key.as_str())));
    let actors = [order.about().map(|id| id.0), None];
    mod_campaign::tell(world, Told::new(topics::CHANGE_REFUSED, actors, &facts));
}

fn craft(world: &mut World, key: u32, state: &[u8]) -> Result<(), Refusal> {
    let mut input = sim_core::wire::ByteReader::new("craft of the host", state);
    let list = CraftState::decode_list(&mut input).map_err(|_| refusals::VEHICLE)?;
    let [(_, state)] = <[_; 1]>::try_from(list).map_err(|_| refusals::VEHICLE)?;
    let id = craft_spawn::restore(world, state)?;
    let level = world.resource::<Static>().0.clone();
    let class = world
        .kept::<(&Id, &sim_world::craft::CraftBody)>()
        .iter(world)
        .find_map(|(own, craft)| (own.0 == id).then_some(craft.class));
    let vehicle = class.and_then(|class| level.vehicles().vehicle(class));
    let key = key.to_string();
    let facts = [
        ("mod", HOST_ID),
        ("key", key.as_str()),
        ("vehicle", vehicle.map_or("", |vehicle| &vehicle.name)),
    ];
    let told = Told::new(topics::VEHICLE_CREATED, [Some(id.0), None], &facts);
    mod_campaign::tell(world, told);
    Ok(())
}

/// Writes or removes the row that `of` has in the component `component` of the mod `mod_id`.
fn component_of(
    world: &mut World,
    of: SimId,
    (mod_id, component): (&str, &str),
    bytes: Option<&[u8]>,
) -> Result<(), Refusal> {
    if !world.kept::<&Id>().iter(world).any(|id| id.0 == of) {
        return Err(refusals::HOLDER);
    }
    let mut tables = world.resource_mut::<ModComponentTables>();
    let nth = (tables.descriptors().iter())
        .position(|own| own.mod_id == mod_id && own.component_id == component)
        .ok_or(refusals::NAME)?;
    let Some(bytes) = bytes else {
        tables.remove(nth, of);
        return Ok(());
    };
    if !tables.descriptors()[nth].size.matches_len(bytes.len()) {
        return Err(refusals::PARTS);
    }
    if !tables.takes(nth, of) {
        return Err(refusals::HOLDER);
    }
    tables.set_slice(nth, of, bytes);
    Ok(())
}
