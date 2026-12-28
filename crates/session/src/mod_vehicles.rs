//! What a profile's mods declare for vehicles: the handling models that their modules work out,
//! the functions that the records of parts and pilots can name, and those that think for AI
//! pilots, gunners and missiles (`mod_abi::vehicle` and `mod_abi::pilots`).

use std::collections::BTreeMap;
#[cfg(feature = "wasm-mods")]
use std::sync::Arc;

use record::VehicleSections;
use vehicle_api::{HookDef, VehicleModels};

/// What the mods of a profile declare for vehicles, by their `sim_mod_index`.
#[derive(Clone, Debug, Default)]
pub struct Vehicles(pub BTreeMap<u32, VehicleSections>);

impl Vehicles {
    pub(crate) fn add(&mut self, manifest: &record::ModManifest, load_index: u32) {
        if !manifest.vehicle.is_empty() {
            self.0.insert(load_index, manifest.vehicle.clone());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds everything here that decides how the simulation runs to the profile's digest.
    pub(crate) fn hash(&self, hasher: &mut blake3::Hasher) {
        let mut line = |parts: &[&str]| {
            for part in parts {
                hasher.update(&(part.len() as u64).to_le_bytes());
                hasher.update(part.as_bytes());
            }
        };
        for (index, sections) in &self.0 {
            let index = &index.to_string();
            for model in &sections.handling {
                let flags = [model.side_keys_turn, model.flies].map(u8::from);
                line(&["handling", index, &format!("{flags:?}"), &model.name]);
                for key in &model.keys {
                    let default = key.default.map(f32::to_bits);
                    let range = [key.least, key.most].map(f32::to_bits);
                    line(&["key", &key.name, &format!("{range:?} {default:?}")]);
                }
            }
            for (kind, own) in [("part", &sections.parts), ("planner", &sections.planners)] {
                for section in own {
                    line(&[kind, index, &section.every_ms.to_string(), &section.name]);
                }
            }
            let lists = [
                ("choices", &sections.choices),
                ("gunners", &sections.gunners),
                ("guides", &sections.guides),
            ];
            for (kind, names) in lists {
                for name in names {
                    line(&[kind, index, name]);
                }
            }
        }
    }
}

/// Adds the functions of the mod `mod_id` that the records of parts and pilots can name.
pub(crate) fn add_hooks(
    models: &mut VehicleModels,
    mod_id: &str,
    sections: &VehicleSections,
) -> Result<(), String> {
    for section in &sections.parts {
        let hook = HookDef::new(mod_id, &section.name, section.every_ms);
        (models.add_part_hook(hook)).map_err(|error| error.to_string())?;
    }
    for section in &sections.planners {
        let planner = HookDef::new(mod_id, &section.name, section.every_ms);
        (models.add_planner(planner)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Whether the module of a mod works something out itself of `sections`, for which it needs
/// guests of its own.
pub(crate) fn has_models(sections: &VehicleSections) -> bool {
    let lists = [&sections.choices, &sections.gunners, &sections.guides];
    !sections.handling.is_empty() || lists.iter().any(|own| !own.is_empty())
}

/// Adds what the module of the mod `mod_id` works out itself of `sections`. Its guests are
/// `guests`.
#[cfg(feature = "wasm-mods")]
pub(crate) fn add_models(
    models: &mut VehicleModels,
    mod_id: &str,
    sections: &VehicleSections,
    guests: &Arc<wasm_host::GuestPool>,
) -> Result<(), String> {
    use crate::mod_pilots::{ModChoices, ModGuide, ModPolicy};

    for section in &sections.handling {
        let model = handling::ModHandling::new(mod_id, section, Arc::clone(guests));
        (models.handling.add(Arc::new(model))).map_err(|error| error.to_string())?;
    }
    for name in &sections.choices {
        let own = ModChoices::new(mod_id, name, Arc::clone(guests));
        (models.add_choices(Arc::new(own))).map_err(|error| error.to_string())?;
    }
    let usual = models.policies.get(vehicle_api::OWN_POLICY).cloned();
    for name in &sections.gunners {
        let own = ModPolicy::new(mod_id, name, Arc::clone(guests), usual.clone());
        (models.add_policy(Arc::new(own))).map_err(|error| error.to_string())?;
    }
    for name in &sections.guides {
        let own = ModGuide::new(mod_id, name, Arc::clone(guests));
        (models.add_guide(Arc::new(own))).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(feature = "wasm-mods")]
mod handling {
    use std::sync::{Arc, Mutex, PoisonError};

    use mod_abi::vehicle::{Cast, HandlingCtx, medium, stat_keys, vehicle_buttons as abi};
    use record::HandlingSection;
    use sim_core::Medium;
    use sim_core::math::{Vec3, add as plus};
    use sim_world::craft::{CraftBody, CraftStats, Load, RigidState, vehicle_buttons};
    use vehicle_api::{HandlingModel, HandlingStep, ModelKey, Surroundings, VehicleDef};
    use vehicle_handling::outside::{Push, push};
    use wasm_host::GuestPool;

    use crate::mod_plugins::kept;

    const RADIANS: f32 = std::f32::consts::PI / 180.0;

    // A module reads the keys of the pilot by the numbers in `mod_abi`.
    const _: () = {
        assert!(abi::BOOST == vehicle_buttons::BOOST as u32);
        assert!(abi::BRAKE == vehicle_buttons::BRAKE as u32);
        assert!(abi::ASSIST_OFF == vehicle_buttons::ASSIST_OFF as u32);
        assert!(abi::LANDING_GEAR == vehicle_buttons::LANDING_GEAR as u32);
        assert!(abi::SPECIAL == vehicle_buttons::SPECIAL as u32);
        assert!(abi::JUMP == vehicle_buttons::JUMP as u32);
        assert!(mod_abi::vehicle::HANDLING_STATE_BYTES == sim_world::craft::MODEL_BYTES);
    };

    /// A handling model that the module of a mod works out.
    pub(super) struct ModHandling {
        id: &'static str,
        keys: &'static [ModelKey],
        /// The number of the model's name, as the module knows it.
        number: u32,
        side_keys_turn: bool,
        flies: bool,
        /// Where the numbers of `CraftStats` are among the keys.
        stats: StatPlaces,
        guests: Arc<GuestPool>,
    }

    #[derive(Default)]
    struct StatPlaces {
        thrust: [Option<usize>; 6],
        turn: [Option<usize>; 3],
        top_speed: Option<usize>,
        boost_speed: Option<usize>,
        rest_height: Option<usize>,
    }

    impl ModHandling {
        pub(super) fn new(mod_id: &str, section: &HandlingSection, guests: Arc<GuestPool>) -> Self {
            let keys: Vec<ModelKey> = (section.keys.iter())
                .map(|key| ModelKey {
                    name: kept(&key.name),
                    summary: kept(&key.summary),
                    least: key.least,
                    most: key.most,
                    default: key.default,
                    words: &[],
                })
                .collect();
            let place = |name: &str| keys.iter().position(|key| key.name == name);
            Self {
                id: kept(&format!("{mod_id}:{}", section.name)),
                number: mod_abi::interop::method(&section.name),
                side_keys_turn: section.side_keys_turn,
                flies: section.flies,
                stats: StatPlaces {
                    thrust: stat_keys::THRUST.map(place),
                    turn: stat_keys::TURN.map(place),
                    top_speed: place(stat_keys::TOP_SPEED),
                    boost_speed: place(stat_keys::BOOST_SPEED),
                    rest_height: place(stat_keys::REST_HEIGHT),
                },
                keys: kept_keys(keys),
                guests,
            }
        }
    }

    impl HandlingModel for ModHandling {
        fn id(&self) -> &'static str {
            self.id
        }

        fn keys(&self) -> &'static [ModelKey] {
            self.keys
        }

        fn stats(&self, numbers: &[f32], vehicle: &VehicleDef) -> CraftStats {
            let number =
                |at: Option<usize>| at.and_then(|at| numbers.get(at).copied()).unwrap_or(0.0);
            CraftStats {
                mass_kg: vehicle.record.mass_kg,
                thrust: self.stats.thrust.map(number),
                turn: self.stats.turn.map(|at| number(at) * RADIANS),
                pull: [0.0; 2],
                top_speed: number(self.stats.top_speed),
                boost_speed: number(self.stats.boost_speed),
                load: Load::default(),
            }
        }

        fn side_keys_turn(&self) -> bool {
            self.side_keys_turn
        }

        fn flies(&self) -> bool {
            self.flies
        }

        fn rest_height(&self, numbers: &[f32], _: &VehicleDef) -> Option<f32> {
            numbers.get(self.stats.rest_height?).copied()
        }

        fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
            let (control, body, stats) = (craft.control, craft.body, step.stats);
            let own = body.rot.inverse();
            let ctx = HandlingCtx {
                model: self.number,
                msec: step.msec,
                medium: match step.medium {
                    Medium::Air => medium::AIR,
                    Medium::Vacuum => medium::VACUUM,
                    Medium::Water => medium::WATER,
                },
                buttons: u32::from(control.buttons),
                translate: control.translate.map(|v| f32::from(v) / f32::from(i8::MAX)),
                throttle: f32::from(control.throttle) / f32::from(u8::MAX),
                rotate: control.rotate.map(|v| f32::from(v) / f32::from(i16::MAX)),
                mass_kg: stats.mass_kg,
                vel: own.turn_f32(body.vel),
                top_speed: stats.top_speed,
                spin: body.spin,
                boost_speed: stats.boost_speed,
                gravity: own.turn_f32(step.gravity),
                numbers: step.numbers.len() as u32,
                thrust: stats.thrust,
                turn: stats.turn,
                reserved: [0; 3],
                state: craft.model,
            };
            let around = Beside {
                body: &body,
                around: step.around,
            };
            // A call that failed was reported, and then only the gravity moves the craft.
            let out = self.guests.handling(&ctx, step.numbers, &around);
            let wanted = out.map_or_else(Push::default, |out| {
                craft.model = out.state;
                Push {
                    accel: out.accel,
                    spin_accel: out.spin_accel,
                    is_grounded: out.is_grounded != 0,
                }
            });
            push(craft, step, &wanted, self.flies);
        }
    }

    /// What is around a craft, along its own axes and from its middle.
    struct Beside<'a> {
        body: &'a RigidState,
        around: &'a dyn Surroundings,
    }

    impl wasm_host::Around for Beside<'_> {
        fn cast(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Cast> {
            let middle = self.body.pos.metres_f32();
            let [from, to] = [from, to].map(|at| plus(middle, self.body.rot.turn_f32(at)));
            let touch = match radius > 0.0 {
                true => self.around.sweep(from, to, radius),
                false => self.around.ray(from, to),
            }?;
            Some(Cast {
                fraction: if touch.inside { 0.0 } else { touch.fraction },
                normal: self.body.rot.inverse().turn_f32(touch.normal),
            })
        }
    }

    /// `keys` for as long as the program runs, like the names of `kept`.
    fn kept_keys(keys: Vec<ModelKey>) -> &'static [ModelKey] {
        static KEPT: Mutex<Vec<&'static [ModelKey]>> = Mutex::new(Vec::new());
        let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = all.iter().find(|kept| ***kept == *keys) {
            return kept;
        }
        let new: &'static [ModelKey] = Box::leak(keys.into());
        all.push(new);
        new
    }
}
