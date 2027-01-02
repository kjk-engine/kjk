//! What a hit does to a craft in numbers, and what the hooks of mods make of it
//! (`sim_core::craft::CraftDamageHook`).

use std::collections::BTreeMap;

use bevy_ecs::prelude::World;
use sim_core::cold_cx::ColdCx;
use sim_core::craft::{CraftHarm, MOST_DAMAGE_CALLS, MOST_FUEL_OF_HITS};
use sim_core::hooks::PendingModNotice;
use sim_core::{InternId, SimId};
use sim_world::craft::{CraftHit, CraftSystems};
use vehicle_api::{ShotDef, VehicleDef};

use super::craft_news::centimetres;
use super::mod_campaign::Stores;
use super::{SeatsHeld, state};
use crate::components::ModComponentTables;
use crate::hooks::{Hooks, ModNoticeSink};
use crate::kv::WorldColdBackend;

/// The part that a hit struck, by its place among the craft's parts.
fn struck(hit: &CraftHit, vehicle: &VehicleDef, systems: &CraftSystems) -> Option<usize> {
    let hardpoint = vehicle.hardpoints.get(hit.part?)?;
    (systems.parts.iter()).position(|part| part.hardpoint == hardpoint.id)
}

/// What `hit` did to a craft that was `before` and is `after`.
pub(super) fn of(
    hit: &CraftHit,
    (vehicle, kind): (&VehicleDef, &ShotDef),
    before: &CraftSystems,
    after: &CraftSystems,
) -> CraftHarm {
    let side = vehicle.side_of(hit.at);
    let struck = struck(hit, vehicle, before);
    let integrity = |systems: &CraftSystems| {
        struck
            .and_then(|nth| systems.parts.get(nth))
            .map_or(0, |part| part.integrity)
    };
    let part_left = integrity(before);
    CraftHarm {
        craft: hit.craft,
        attacker: hit.shot.shooter,
        gunner: hit.shot.gunner,
        vehicle: vehicle.id,
        weapon: kind.id,
        damage_type: (kind.record.damage_type.as_deref()).map_or(InternId::NONE, InternId::of),
        side: side as u8,
        part: struck.and(hit.part).and_then(|nth| u8::try_from(nth).ok()),
        at_cm: centimetres(hit.at),
        shots: hit.shot.count,
        shield_left: before.shields[side],
        hull_left: before.hull,
        part_left,
        shield: before.shields[side]
            .saturating_sub(after.shields[side])
            .max(0),
        hull: before.hull.saturating_sub(after.hull).max(0),
        integrity: part_left.saturating_sub(integrity(after)),
    }
}

/// Makes the craft what it is when the hit does `harm` and no more.
pub(super) fn put(
    after: &mut CraftSystems,
    before: &CraftSystems,
    (hit, vehicle): (&CraftHit, &VehicleDef),
    harm: &CraftHarm,
) {
    if harm.is_cancelled() {
        after.clone_from(before);
        return;
    }
    let side = usize::from(harm.side);
    after.shields[side] = before.shields[side].saturating_sub(harm.shield);
    after.hull = before.hull.saturating_sub(harm.hull);
    vehicle.spare_hull(before.hull, after);
    if let Some(nth) = struck(hit, vehicle, before) {
        after.parts[nth].integrity = harm.part_left.saturating_sub(harm.integrity);
    }
}

/// How often the hook of each mod was asked in this tick, by the number of the mod, and the fuel
/// that all of them used.
#[derive(Debug, Default)]
pub(super) struct Asked {
    calls: BTreeMap<u32, u32>,
    fuel: u64,
}

/// Whether `craft` has a component of the mod `mod_index`.
fn has_component(components: &ModComponentTables, mod_index: u32, craft: SimId) -> bool {
    let mut tables = components.descriptors().iter().enumerate();
    tables.any(|(nth, table)| table.mod_index == mod_index && components.get(nth, craft).is_some())
}

impl Asked {
    /// Whether the tick still has time to ask the mod `mod_index`.
    fn has_time(&self, mod_index: u32) -> bool {
        let calls = self.calls.get(&mod_index).copied().unwrap_or(0);
        calls < MOST_DAMAGE_CALLS && self.fuel < MOST_FUEL_OF_HITS
    }

    /// Whether a mod has something to say about a hit on `craft`.
    pub fn concern(&self, world: &World, craft: SimId) -> bool {
        let hooks = &world.resource::<Hooks>().craft_damage;
        !hooks.is_empty() && {
            let components = world.resource::<ModComponentTables>();
            (hooks.iter()).any(|of| has_component(components, of.mod_index, craft))
        }
    }

    /// Lets the mods change what a hit does, one after the other.
    pub fn ask(&mut self, world: &mut World, mut harm: CraftHarm) -> CraftHarm {
        let moment = state::moment(world);
        let hooks = world.resource::<Hooks>().craft_damage.clone();
        let mut stores = Stores::taken_from(world);
        let mut faults: Vec<(u32, String)> = Vec::new();
        let mut missed: Vec<u32> = Vec::new();
        let mut notices: Vec<(u16, PendingModNotice)> = Vec::new();
        for of in &hooks {
            if !has_component(&stores.components, of.mod_index, harm.craft) {
                continue;
            }
            if !self.has_time(of.mod_index) {
                missed.push(of.mod_index);
                continue;
            }
            *self.calls.entry(of.mod_index).or_default() += 1;
            let mut sent = Vec::new();
            let mut backend = WorldColdBackend {
                kv: &mut stores.kv,
                components: &mut stores.components,
                events: &mut stores.events,
                notices: &mut sent,
            };
            let mut cx = ColdCx::new(&of.mod_id, of.mod_index, 0, false, &mut backend).at(moment);
            let mut changed = harm;
            let answer = of.hook.on_damage(&mut changed, &mut cx);
            self.fuel = self.fuel.saturating_add(cx.fuel_used());
            match answer {
                Ok(()) => {
                    cx.commit();
                    harm = harm.checked(&changed);
                }
                Err(why) => {
                    cx.rollback();
                    faults.push((of.mod_index, why));
                }
            }
            let index = u16::try_from(of.mod_index).unwrap_or(u16::MAX);
            notices.extend(sent.into_iter().map(|sent| (index, sent)));
        }
        stores.put_back(world);
        let mut tallies = world.resource_mut::<super::craft_hooks::CraftTallies>();
        for (mod_index, why) in faults {
            tallies.0.entry(mod_index).or_default().fault(why);
        }
        for mod_index in missed {
            tallies.0.entry(mod_index).or_default().missed += 1;
        }
        let mut sink = ModNoticeSink::new();
        let seats = world.resource::<SeatsHeld>().0;
        for (index, sent) in notices {
            let seat = sent.seat.map(crate::input::Seat);
            sink.push(seat, index, sent.tag, sent.payload, seats);
        }
        let mut out = world.resource_mut::<crate::notice::Notices>();
        for (seat, notice) in sink.drain() {
            out.0.push((seat, crate::notice::Notice::Mod(notice)));
        }
        harm
    }
}
