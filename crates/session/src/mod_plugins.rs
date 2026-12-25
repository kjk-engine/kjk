//! What the crates of a program and the mods of a profile add to the catalogues of the vehicles
//! and of the star systems.
//!
//! Both catalogues are made before the tables of the game are open, and all worlds of a game share
//! them. The functions of the mods that they call only calculate. A module has the same guests
//! for all of these functions.

use std::collections::BTreeSet;

use space_api::SpacePlugins;
use vehicle_api::VehicleModels;

use crate::mod_hooks::WasmMod;
use crate::mod_space::Space;
use crate::mod_vehicles::{self, Vehicles};

/// What decides how vehicles and star systems work.
#[derive(Clone, Default)]
pub struct Plugins {
    pub vehicles: VehicleModels,
    pub space: SpacePlugins,
}

impl Plugins {
    /// What the crates of `engine` bring.
    pub fn of(engine: &sim_world::engine::Engine) -> Self {
        Self {
            vehicles: engine
                .registry()
                .cloned()
                .unwrap_or_else(VehicleModels::default),
            space: SpacePlugins::of(engine),
        }
    }

    /// These with everything that `vehicles` and `space` declare. The functions are in the
    /// modules `mods`, which get the numbers of `rules` and no rows of the game's tables.
    pub fn with(
        &self,
        (vehicles, space): (&Vehicles, &Space),
        mods: &[WasmMod],
        rules: &rules::RuleBook,
    ) -> Result<Self, String> {
        let mut all = self.clone();
        let indices: BTreeSet<u32> = (vehicles.0.keys()).chain(space.0.keys()).copied().collect();
        for index in indices {
            let Some(wasm) = mods.iter().find(|wasm| wasm.load_index == index) else {
                continue;
            };
            let sections = vehicles.0.get(&index);
            if let Some(sections) = sections {
                mod_vehicles::add_hooks(&mut all.vehicles, &wasm.id, sections)?;
            }
            let models = sections.filter(|own| mod_vehicles::has_models(own));
            let decides = space.0.get(&index);
            if models.is_none() && decides.is_none() {
                continue;
            }
            #[cfg(feature = "wasm-mods")]
            {
                let guests = guests(wasm, rules)?;
                if let Some(models) = models {
                    mod_vehicles::add_models(&mut all.vehicles, &wasm.id, models, &guests)?;
                }
                if let Some(decides) = decides {
                    crate::mod_space::add(&mut all, wasm, decides, &guests)?;
                }
                all.vehicles.costs.push(vehicle_api::ModelCost {
                    mod_index: wasm.load_index,
                    meter: std::sync::Arc::clone(guests.meter()),
                });
            }
            #[cfg(not(feature = "wasm-mods"))]
            {
                let _ = rules;
                return Err(crate::mod_hooks::unsupported(&wasm.id));
            }
        }
        Ok(all)
    }

    /// These with everything that `mods` declare, for a program that opens mods without a game,
    /// such as an editor. `mods` are in load order.
    pub fn with_mods(
        &self,
        mods: &[record::SolvedMod],
        rules: &rules::RuleBook,
    ) -> Result<Self, String> {
        let (mut vehicles, mut space) = (Vehicles::default(), Space::default());
        let indices = record::sim_mod_indices(mods);
        for &(load_index, place) in &indices {
            vehicles.add(&mods[place].manifest, load_index);
            space.add(&mods[place].manifest, load_index);
        }
        if vehicles.is_empty() && space.is_empty() {
            return Ok(self.clone());
        }
        let wasm = crate::mod_hooks::wasm_mods_with_indices(mods, &indices)?;
        self.with((&vehicles, &space), &wasm, rules)
    }
}

/// The guests of a module for the functions that only calculate.
#[cfg(feature = "wasm-mods")]
fn guests(
    wasm: &WasmMod,
    rules: &rules::RuleBook,
) -> Result<std::sync::Arc<wasm_host::GuestPool>, String> {
    use std::sync::Arc;

    use crate::mod_hooks::{init_numbers, shared_host, validated};

    let valid = validated(&wasm.id, &wasm.bytes, &wasm.section, &wasm.requires)?;
    let numbers = init_numbers(wasm, rules, &|_, _| None);
    let meter = Arc::new(sim_core::costs::Meter::default());
    wasm_host::Compiled::new(shared_host()?, &valid, &numbers)
        .and_then(|compiled| wasm_host::GuestPool::new(Arc::new(compiled), meter))
        .map(Arc::new)
        .map_err(|fault| fault.to_string())
}

/// `text` for as long as the program runs. A model has names that never go away, like those of
/// the models that are a part of kjk. The same text is kept only once, so a profile that is
/// opened again needs no more memory.
#[cfg(feature = "wasm-mods")]
pub(crate) fn kept(text: &str) -> &'static str {
    use std::sync::{Mutex, PoisonError};

    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    match all.get(text) {
        Some(kept) => kept,
        None => {
            let new: &'static str = Box::leak(text.into());
            all.insert(new);
            new
        }
    }
}
