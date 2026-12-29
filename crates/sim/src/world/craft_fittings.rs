//! What the parts of each craft can do now.
//!
//! The AI pilots, the gunners, the sensors and the launchers all ask which parts of a craft
//! work and what these can do. That takes most of the time that a look at a craft needs, and
//! the answer changes only when the parts do. [`Fittings`] keeps it from one stage to the
//! next one, and from one tick to the next one. No snapshot has it, because all of it follows
//! from the parts.

use std::sync::Arc;

use bevy_ecs::change_detection::{DetectChanges, Tick};
use bevy_ecs::prelude::Resource;
use sim_core::math::fmin;
use sim_core::{InternId, SimId};
use sim_world::craft::{CraftSystems, triggers};
use vehicle_api::{Effect, GunReach, PartRules, Senses, Supply, VehicleCatalog, VehicleDef};

use super::craft_sky::Crafts;

/// A gun of a seat that works.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Barrel {
    /// The button that fires it, as a bit of `sim_world::craft::triggers`.
    pub fires: u8,
    /// The place of its hardpoint in `VehicleDef::hardpoints`.
    pub hardpoint: usize,
    pub reach: GunReach,
    /// It fires missiles, which need a lock.
    pub is_launcher: bool,
}

/// What the parts of a craft can do.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Fitting {
    /// Which parts work. A craft without parts has none.
    pub supply: Option<Supply>,
    pub is_disabled: bool,
    pub senses: Senses,
    /// Its chaff still hides it from missiles.
    pub has_chaff: bool,
    /// How far its jammer reaches now, in metres.
    pub jam_m: Option<u16>,
    /// How much of its hull is left, from 0 to 1.
    pub hull_share: f32,
    /// What the guns of the pilot's seat can do together.
    pub guns: Option<GunReach>,
    /// The guns of each seat that can have an AI gunner. The seats without one have an empty
    /// list. A vehicle without such seats has no lists.
    pub barrels: Vec<Vec<Barrel>>,
}

impl Fitting {
    fn of(
        catalog: &VehicleCatalog,
        vehicle: &VehicleDef,
        systems: Option<&CraftSystems>,
        rules: &PartRules,
    ) -> Self {
        let supply = systems.map(|systems| catalog.supply(systems, rules));
        let own = systems.zip(supply.as_ref());
        let is_disabled = vehicle.is_disabled(systems);
        let has_gunners = !is_disabled && vehicle.has_gunners();
        Self {
            supply,
            is_disabled,
            senses: catalog.senses(vehicle, own, rules),
            has_chaff: systems.is_some_and(|systems| catalog.has_effect(systems, Effect::Chaff)),
            jam_m: (systems.filter(|_| !is_disabled)).and_then(|systems| catalog.jams(systems)),
            hull_share: match (systems, vehicle.record.hull_points) {
                (Some(systems), points) if points > 0 => systems.hull as f32 / points as f32,
                _ => 1.0,
            },
            guns: own.zip(vehicle.pilot_seat()).and_then(|(own, nth)| {
                let guns = barrels(catalog, vehicle, own, nth);
                shortest(guns.filter(|gun| gun.fires == triggers::FIRST))
            }),
            barrels: (own.filter(|_| has_gunners)).map_or_else(Vec::new, |own| {
                (0..vehicle.seats.len())
                    .map(|nth| match vehicle.has_gunner(nth) {
                        true => barrels(catalog, vehicle, own, nth).collect(),
                        false => Vec::new(),
                    })
                    .collect()
            }),
        }
    }
}

/// The guns of the seat `nth` that work.
fn barrels(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    (systems, supply): (&CraftSystems, &Supply),
    nth: usize,
) -> impl Iterator<Item = Barrel> {
    let seat = &vehicle.seats[nth];
    (systems.parts.iter().enumerate())
        .filter(|(nth, _)| supply.works(*nth))
        .filter_map(move |(_, part)| {
            let gun = catalog.gun(part.part)?;
            let hardpoint = (vehicle.hardpoints.iter()).position(|h| h.id == part.hardpoint)?;
            let mut groups = seat.guns().take(triggers::GROUPS);
            let of_gun = vehicle.hardpoints[hardpoint].record.group;
            let button = groups.position(|group| group == of_gun)?;
            let shot = &gun.shot.record;
            Some(Barrel {
                fires: 1 << button,
                hardpoint,
                reach: GunReach {
                    speed_m_s: shot.speed_m_s,
                    reach_m: shot.speed_m_s * shot.life_ms as f32 / 1_000.0,
                },
                is_launcher: catalog.guidance(gun.shot).is_some(),
            })
        })
}

/// The slowest speed and the shortest reach of `guns`.
fn shortest(guns: impl Iterator<Item = Barrel>) -> Option<GunReach> {
    guns.map(|gun| gun.reach).reduce(|a, b| GunReach {
        speed_m_s: fmin(a.speed_m_s, b.speed_m_s),
        reach_m: fmin(a.reach_m, b.reach_m),
    })
}

/// What a [`Fitting`] was made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    craft: SimId,
    class: InternId,
    /// When the parts changed for the last time. A craft without parts has none.
    changed: Option<Tick>,
}

/// The fittings of all crafts of a cell.
#[derive(Default, Resource)]
pub(super) struct Fittings {
    /// The vehicles and the rules that the fittings were made with.
    catalog: Option<Arc<VehicleCatalog>>,
    rules: PartRules,
    /// In the order in which the world lists its crafts.
    list: Vec<(Made, Fitting)>,
    #[cfg(feature = "probes")]
    watch: probes::Watch,
}

impl Fittings {
    /// Works out the fittings of `crafts` anew where the parts changed since the last time.
    pub fn look(
        &mut self,
        catalog: &Arc<VehicleCatalog>,
        rules: PartRules,
        crafts: &Crafts<'_, '_>,
    ) {
        let is_same = (self.catalog.as_ref()).is_some_and(|own| Arc::ptr_eq(own, catalog));
        if !is_same || self.rules != rules {
            self.list.clear();
            (self.catalog, self.rules) = (Some(Arc::clone(catalog)), rules);
        }
        #[cfg(feature = "probes")]
        if self.watch.keeps_none {
            self.list.clear();
        }
        let mut count = 0;
        for (id, craft, _, systems, ..) in crafts {
            let Some(vehicle) = catalog.vehicle(craft.class) else {
                continue;
            };
            let made = Made {
                craft: id.0,
                class: craft.class,
                changed: systems.as_ref().map(DetectChanges::last_changed),
            };
            #[cfg(feature = "probes")]
            if self
                .list
                .get(count)
                .is_none_or(|(before, _)| *before != made)
            {
                self.watch.made += 1;
            }
            let new = || {
                let systems = systems.as_deref();
                (made, Fitting::of(catalog, vehicle, systems, &rules))
            };
            // The world lists its crafts in the same order as before, unless one came, left or
            // got another component.
            match self.list.get_mut(count) {
                Some((before, _)) if *before == made => {}
                Some(own) => *own = new(),
                None => self.list.push(new()),
            }
            count += 1;
        }
        self.list.truncate(count);
    }

    /// The fittings with the numbers of their crafts, in the order in which the world lists
    /// them. The missiles are not among them.
    pub fn iter(&self) -> impl Iterator<Item = (SimId, &Fitting)> {
        (self.list.iter()).map(|(made, fitting)| (made.craft, fitting))
    }
}

/// What the checks of `large battles` in `vehicle_probes` need.
#[cfg(feature = "probes")]
pub mod probes {
    use super::*;
    use crate::world::SimWorld;
    use crate::world::craft_sky::flight_now;

    /// What a check changes about the fittings of a cell, and what it learns of them.
    #[derive(Default)]
    pub(super) struct Watch {
        /// All fittings are made anew each time that a stage looks at the crafts.
        pub keeps_none: bool,
        /// How many fittings were made.
        pub made: usize,
    }

    /// From now on `sim` makes all fittings anew each time that it needs them.
    pub fn keep_none(sim: &mut SimWorld) {
        sim.world.resource_mut::<Fittings>().watch.keeps_none = true;
    }

    /// How many fittings `sim` made so far.
    pub fn made(sim: &SimWorld) -> usize {
        sim.world.resource::<Fittings>().watch.made
    }

    /// The crafts that missiles follow, by rising number, each with how far away the nearest of
    /// these missiles is for the pilot of the craft.
    pub fn followed(sim: &mut SimWorld) -> Vec<(SimId, f32)> {
        let level = sim.level().clone();
        let mut fittings = Fittings::default();
        let flight = flight_now(&mut sim.world, level.vehicles(), &mut fittings);
        (flight.list.iter())
            .filter_map(|craft| Some((craft.seen.id, craft.missile_m?)))
            .collect()
    }
}
