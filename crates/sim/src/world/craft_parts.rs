//! The functions of mods that work for the parts of crafts (`sim_core::craft::PartHook`).
//!
//! A part has a turn every few ticks, as its mod says, and one more in the tick in which its
//! effect begins or ends. All parts of a mod come in one call, or in a few when there are many.

use crate::kept::KeepsQueries as _;
use bevy_ecs::prelude::World;
use sim_core::SimId;
use sim_core::craft::{MOST_PARTS_OF_CALL, ModHook, PartHook, PartRow};
use sim_core::{InternId, hooks::NO_ID};
use sim_world::Id;
use sim_world::craft::{CraftBody, CraftSystems, Seats};
use vehicle_api::{PartRules, VehicleCatalog};

use super::Clock;
use super::mod_calls::Calls;

/// A part whose turn it is.
pub(super) struct Turn {
    /// The id of the mod that works for it.
    of: InternId,
    /// Whether its effect began or ended. These turns come first.
    is_extra: bool,
    row: PartRow,
}

/// The parts of the crafts that have a turn in this tick, in the order in which they have it.
pub(super) fn due(
    world: &mut World,
    catalog: &VehicleCatalog,
    rules: &PartRules,
    clock: Clock,
) -> Vec<Turn> {
    let mut turns = Vec::new();
    let mut crafts = world.kept::<(&Id, &CraftBody, &CraftSystems, Option<&Seats>)>();
    for (id, craft, systems, seats) in crafts.iter(world) {
        // Most parts have no function, and most of the others wait, so the power of the craft is
        // worked out only when it is needed.
        let mut supply = None;
        for (nth, fitted) in systems.parts.iter().enumerate() {
            let Some((part, hook)) =
                (catalog.part(fitted.part)).and_then(|part| Some((part, part.hook.as_ref()?)))
            else {
                continue;
            };
            let turned = (part.active).map_or(0, |active| active.turned(fitted, clock.msec));
            let period = u64::from((hook.every_ms / clock.msec).max(1));
            // Not all parts have their turn in the same tick.
            let place = u64::from(id.0.0) + nth as u64;
            let is_regular = (clock.tick + place).is_multiple_of(period);
            if turned == 0 && !is_regular {
                continue;
            }
            let supply = supply.get_or_insert_with(|| catalog.supply(systems, rules));
            let pilot = seats.and_then(|seats| {
                let nth = catalog.vehicle(craft.class)?.steering(seats)?;
                seats.0.get(nth)?.occupant
            });
            turns.push(Turn {
                of: hook.of,
                is_extra: turned != 0,
                row: PartRow {
                    instance: fitted.instance.0,
                    part: fitted.part.0,
                    craft: id.0.0,
                    hook: hook.number,
                    pilot: pilot.map_or(NO_ID, |who| who.0),
                    since_ms: if is_regular {
                        period as u32 * clock.msec
                    } else {
                        0
                    },
                    wait_ms: u32::from(fitted.wait_ms),
                    state: catalog.part_state(fitted, (supply, nth)) | turned,
                    integrity: u32::from(fitted.integrity),
                    heat: u32::from(fitted.heat),
                },
            });
        }
    }
    // The order of the parts of a craft stays.
    turns.sort_by_key(|turn| (!turn.is_extra, SimId(turn.row.craft)));
    turns
}

/// Lets the mods work for the parts that have a turn.
pub(super) fn work(calls: &mut Calls<'_>, hooks: &[ModHook<dyn PartHook>], turns: &[Turn]) {
    for of in hooks {
        let id = InternId::of(&of.mod_id);
        let own = turns.iter().filter(|turn| turn.of == id);
        let rows: Vec<PartRow> = own.map(|turn| turn.row).collect();
        calls.each(of, (&rows, MOST_PARTS_OF_CALL), |hook, rows, cx| {
            hook.on_parts(rows, cx)
        });
    }
}
