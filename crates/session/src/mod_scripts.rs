//! The parts of a profile's mods that events call: their scripts (`script_host`), the hook
//! `kjk_on_event` of their WASM modules, and the services that the mods offer each other
//! (`wasm_host::RpcHub`).
//!
//! Each world gets a hub of its own with a guest of its own for each service, so two worlds
//! never wait for each other. The compiled script of a mod is shared by the worlds. It keeps
//! nothing between two calls.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim::hooks::ComponentDescriptor;
use sim_core::events::{EventFilter, Subscribed};

use crate::mod_campaign::Campaign;
use crate::mod_space::Space;
use crate::mod_vehicles::Vehicles;

/// Whether this build of kjk can run the scripts of mods (the cargo feature `script-mods`).
pub const SCRIPT_MODS: bool = cfg!(feature = "script-mods");

/// The largest script that a mod may have, in bytes (`script_host::MAX_SCRIPT_SOURCE_BYTES`).
const MOST_SCRIPT_BYTES: u64 = 256 * 1024;

/// Why a build without the feature `script-mods` refuses the mod `id`.
fn unsupported(id: &str) -> String {
    format!(
        "The mod {id} has a script, and this build of kjk cannot run the scripts of mods, because it was built without the cargo feature `script-mods`. Use a release build of kjk, or take the mod out of the profile."
    )
}

/// The script of a mod, as its `[scripts]` section declares it.
#[derive(Clone)]
pub struct ScriptMod {
    pub id: String,
    /// The mod's `sim_mod_index`.
    pub load_index: u32,
    pub section: record::ScriptsSection,
    /// Whether `[capabilities] kv = true` is declared in `mod.toml`.
    pub has_kv: bool,
    /// The `[requires].interfaces` declared in `mod.toml`.
    pub requires_interfaces: Vec<String>,
    /// The script's text, as it was read when the profile was opened.
    pub source: Arc<str>,
    /// The BLAKE3 hash of `source`.
    pub digest: [u8; 32],
}

impl ScriptMod {
    /// The script of the mod in the folder or the packed mod `root`. `None` when the mod has
    /// none. It is refused when this build cannot run scripts.
    pub fn of(
        manifest: &record::ModManifest,
        root: &std::path::Path,
        load_index: u32,
    ) -> Result<Option<Self>, String> {
        let Some(section) = &manifest.scripts else {
            return Ok(None);
        };
        let id = &manifest.id;
        if !SCRIPT_MODS {
            return Err(unsupported(id));
        }
        let source = record::read_script(id, root, section, MOST_SCRIPT_BYTES)?;
        Ok(Some(Self {
            id: id.clone(),
            load_index,
            section: section.clone(),
            has_kv: manifest.capabilities.kv,
            requires_interfaces: manifest.requires_interfaces.clone(),
            digest: *blake3::hash(source.as_bytes()).as_bytes(),
            source: source.into(),
        }))
    }
}

/// What the mods of a profile hear and offer.
#[derive(Clone, Default)]
pub struct Interop {
    pub scripts: Vec<ScriptMod>,
    /// `[events.subscribe]` of each mod, by its `sim_mod_index`.
    pub events: BTreeMap<u32, Arc<Subscribed>>,
    /// The mod that provides each interface, by its `sim_mod_index`.
    pub services: BTreeMap<String, u32>,
    /// The systems, tables, encounters and session rules.
    pub campaign: Campaign,
    /// The handling models and the functions for parts, pilots, gunners and missiles.
    pub vehicles: Vehicles,
    /// The decisions about space that the mods take part in.
    pub space: Space,
    /// The mods with `remove_vehicles` under `[capabilities]`, by their `sim_mod_index`.
    pub vehicle_removers: BTreeSet<u32>,
}

impl Interop {
    /// What `solved`, the mods of a profile in their load order, declare. `components` are
    /// their components (`mod_hooks::resolve_components_with_indices`). A script that cannot
    /// be read is refused, and so is every script when this build cannot run them.
    pub fn of(
        solved: &[record::SolvedMod],
        sim_indices: &[(u32, usize)],
        components: &[ComponentDescriptor],
    ) -> Result<Self, String> {
        let mut interop = Self::default();
        let providers = record::providers(solved);
        for &(load_index, pos) in sim_indices {
            let record::SolvedMod { manifest, root, .. } = &solved[pos];
            let id = &manifest.id;
            let script = ScriptMod::of(manifest, root, load_index)?;
            interop.campaign.add(manifest, load_index)?;
            interop.vehicles.add(manifest, load_index);
            interop.space.add(manifest, load_index);
            if manifest.capabilities.remove_vehicles {
                interop.vehicle_removers.insert(load_index);
            }
            for name in script.iter().flat_map(|script| &script.section.conditions) {
                let other =
                    (interop.scripts.iter()).find(|other| other.section.conditions.contains(name));
                if let Some(other) = other {
                    return Err(format!(
                        "The mods {} and {id} both answer the condition {name} of conversations. Take one of them out of the profile.",
                        other.id
                    ));
                }
            }
            interop.scripts.extend(script);
            let component = |name: &String| {
                (components.iter())
                    .find(|of| of.mod_index == load_index && of.component_id == *name)
                    .map(|of| of.local_index)
            };
            let subscribed: Vec<(String, EventFilter)> = (manifest.events.iter())
                .map(|spec| {
                    let filter = EventFilter {
                        with_player: spec.with_player,
                        with_component: spec.with_component.as_ref().and_then(component),
                        of_mods: false,
                    };
                    (spec.topic.clone(), filter)
                })
                .collect();
            if !subscribed.is_empty() {
                let subscribed = Arc::new(Subscribed(subscribed));
                interop.events.insert(load_index, subscribed);
            }
            let provided = manifest.provides.iter().map(|of| &of.interface);
            for interface in provided.filter(|of| providers.get(*of) == Some(id)) {
                interop.services.insert(interface.clone(), load_index);
            }
        }
        interop.campaign.check()?;
        Ok(interop)
    }

    /// The topics that `on_event` of `script` hears. `[events.subscribe]` and the older
    /// `topics` of `[scripts]` both count. A script without any topic hears every event that a
    /// mod sends, but not those of the engine.
    #[cfg(feature = "script-mods")]
    fn heard_by(&self, script: &ScriptMod) -> Subscribed {
        let mut subscribed = Subscribed::default();
        if let Some(events) = self.events.get(&script.load_index) {
            subscribed.0.extend(events.0.iter().cloned());
        }
        let topics = script.section.topics.iter();
        (subscribed.0).extend(topics.map(|topic| (topic.clone(), EventFilter::default())));
        if subscribed.0.is_empty() {
            let of_mods = EventFilter {
                of_mods: true,
                ..EventFilter::default()
            };
            subscribed.0.push(("*".to_string(), of_mods));
        }
        subscribed
    }

    /// A hash of everything here that decides how the simulation runs, for the digest of the
    /// profile. `None` when there is nothing, so that a profile without scripts, events and
    /// services keeps its digest. `modules` are the mods with a WASM module.
    pub fn digest(&self, modules: &[u32]) -> Option<[u8; 32]> {
        let services: Vec<(&String, u32)> = (self.services.iter())
            .map(|(interface, index)| (interface, *index))
            .filter(|(_, index)| modules.contains(index))
            .collect();
        let has_campaign = !self.campaign.is_empty();
        let has_vehicles = !self.vehicles.is_empty();
        if self.scripts.is_empty()
            && self.events.is_empty()
            && services.is_empty()
            && !has_campaign
            && !has_vehicles
            && self.space.is_empty()
            && self.vehicle_removers.is_empty()
        {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-mod-interop-v1\n");
        let text = |hasher: &mut blake3::Hasher, text: &str| {
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        };
        hasher.update(&(self.scripts.len() as u64).to_le_bytes());
        for script in &self.scripts {
            text(&mut hasher, &script.id);
            hasher.update(&script.load_index.to_le_bytes());
            hasher.update(&script.digest);
            hasher.update(&script.section.priority.to_le_bytes());
            let section = &script.section;
            for list in [
                &section.topics,
                &section.modules,
                &section.triggers,
                &section.items,
                &section.entities,
                &section.quests,
                &section.conditions,
                &script.requires_interfaces,
            ] {
                hasher.update(&(list.len() as u64).to_le_bytes());
                list.iter().for_each(|name| text(&mut hasher, name));
            }
            hasher.update(&[u8::from(script.has_kv)]);
        }
        hasher.update(&(self.events.len() as u64).to_le_bytes());
        for (index, subscribed) in &self.events {
            hasher.update(&index.to_le_bytes());
            hasher.update(&(subscribed.0.len() as u64).to_le_bytes());
            for (topic, filter) in &subscribed.0 {
                text(&mut hasher, topic);
                let component = filter.with_component.map_or(u32::MAX, u32::from);
                hasher.update(&[u8::from(filter.with_player)]);
                hasher.update(&component.to_le_bytes());
            }
        }
        for (interface, index) in services {
            text(&mut hasher, interface);
            hasher.update(&index.to_le_bytes());
        }
        if has_campaign {
            hasher.update(b"campaign\n");
            self.campaign.hash(&mut hasher);
        }
        if has_vehicles {
            hasher.update(b"vehicles\n");
            self.vehicles.hash(&mut hasher);
        }
        if !self.space.is_empty() {
            hasher.update(b"space\n");
            self.space.hash(&mut hasher);
        }
        if !self.vehicle_removers.is_empty() {
            hasher.update(b"vehicle removers\n");
            for index in &self.vehicle_removers {
                hasher.update(&index.to_le_bytes());
            }
        }
        Some(*hasher.finalize().as_bytes())
    }

    /// Compiles the scripts. `mod_hooks::ProfileMods::with_interop` does it once for all
    /// worlds.
    pub(crate) fn compiled(self) -> Result<CompiledInterop, String> {
        #[cfg(feature = "script-mods")]
        let scripts = (self.scripts.iter())
            .map(|script| {
                Ok(CompiledScript {
                    load_index: script.load_index,
                    priority: script.section.priority,
                    handle: compiled(script, &self.heard_by(script))?,
                    subscribed: Arc::new(self.heard_by(script)),
                    conditions: script.section.conditions.clone(),
                })
            })
            .collect::<Result<_, String>>()?;
        #[cfg(not(feature = "script-mods"))]
        if let Some(script) = self.scripts.first() {
            return Err(unsupported(&script.id));
        }
        Ok(CompiledInterop {
            #[cfg(feature = "script-mods")]
            scripts,
            #[cfg(feature = "wasm-mods")]
            events: self.events,
            #[cfg(feature = "wasm-mods")]
            services: self.services,
            campaign: self.campaign,
            vehicle_removers: self.vehicle_removers,
        })
    }
}

/// The functions that the script `source` of the mod `id` has and that the game calls, for
/// `kjk mod check`. A script that does not compile is refused.
pub fn checked_script(script: &ScriptMod) -> Result<Vec<String>, String> {
    #[cfg(feature = "script-mods")]
    {
        let handle = compiled(script, &Subscribed::default())?;
        if !script.section.conditions.is_empty() && !handle.has_function("on_dialog_cond") {
            return Err(format!(
                "The mod {} names conditions of conversations in `[scripts].conditions`, and its script has no function `on_dialog_cond` that answers them.",
                script.id
            ));
        }
        let of_engine = script_host::ENGINE_HOOKS.iter().map(|(name, _)| *name);
        let named = of_engine.chain(["on_event", "on_save_upgrade", "on_dialog_cond"]);
        let has = named.filter(|name| handle.has_function(name));
        Ok(has.map(str::to_string).collect())
    }
    #[cfg(not(feature = "script-mods"))]
    Err(unsupported(&script.id))
}

#[cfg(feature = "script-mods")]
pub fn compiled(
    script: &ScriptMod,
    subscribed: &Subscribed,
) -> Result<script_host::ScriptHandle, String> {
    let section = &script.section;
    let filter = script_host::ScriptFilter {
        topics: (subscribed.0.iter())
            .map(|(topic, _)| topic.clone())
            .collect(),
        modules: section.modules.clone(),
        triggers: section.triggers.clone(),
        items: section.items.clone(),
        entities: section.entities.clone(),
        quests: section.quests.clone(),
    };
    let caps = script_host::ScriptCaps::from_interfaces(&script.requires_interfaces, script.has_kv);
    script_host::ScriptModule::load_with_caps(script.id.as_str(), &script.source, filter, caps)
        .map(script_host::ScriptHandle::new)
        .map_err(|error| format!("The script of the mod {} is refused. {error}", script.id))
}

/// `Interop` with its scripts compiled.
#[derive(Default)]
pub(crate) struct CompiledInterop {
    #[cfg(feature = "script-mods")]
    pub scripts: Vec<CompiledScript>,
    #[cfg(feature = "wasm-mods")]
    pub events: BTreeMap<u32, Arc<Subscribed>>,
    #[cfg(feature = "wasm-mods")]
    pub services: BTreeMap<String, u32>,
    pub campaign: Campaign,
    pub vehicle_removers: BTreeSet<u32>,
}

#[cfg(feature = "script-mods")]
pub(crate) struct CompiledScript {
    pub load_index: u32,
    pub priority: i32,
    pub handle: script_host::ScriptHandle,
    pub subscribed: Arc<Subscribed>,
    pub conditions: Vec<String>,
}

/// Gives a script the services of the world's hub.
#[cfg(all(feature = "script-mods", feature = "wasm-mods"))]
struct Services {
    hub: wasm_host::RpcHub,
    mod_index: u32,
}

#[cfg(all(feature = "script-mods", feature = "wasm-mods"))]
impl script_host::ScriptRpcBridge for Services {
    fn service_has(&self, interface: &str) -> bool {
        self.hub.has_service(interface)
    }

    /// A script always asks with the context of its hook (`service_call_binary`).
    fn service_call(&self, _: &str, _: &str, _: &str, _: u64) -> script_host::ScriptRpcOutcome {
        script_host::ScriptRpcOutcome {
            status: mod_abi::wasm::RPC_ERR_UNKNOWN_SERVICE,
            payload: String::new(),
            fuel_consumed: 0,
        }
    }

    fn service_call_binary(
        &self,
        interface: &str,
        method: &str,
        request: &[u8],
        fuel_budget: u64,
        cx: &mut sim_core::cold_cx::ColdCx<'_>,
    ) -> script_host::BinaryRpcOutcome {
        let method = mod_abi::interop::method(method);
        let mut fuel = fuel_budget;
        let outcome = (self.hub).call_in(self.mod_index, &mut fuel, interface, method, request, cx);
        script_host::BinaryRpcOutcome {
            status: outcome.status,
            payload: outcome.payload,
            fuel_consumed: fuel_budget - fuel + mod_abi::interop::FUEL_SERVICE,
        }
    }
}

/// Puts the scripts into the hooks of a new world. `hub` has the world's services.
#[cfg(feature = "script-mods")]
pub(crate) fn mount(
    interop: &CompiledInterop,
    hooks: &mut sim::hooks::Hooks,
    #[cfg(feature = "wasm-mods")] hub: &wasm_host::RpcHub,
) {
    use sim_core::events::EventSubscription;
    for script in &interop.scripts {
        let mod_index = script.load_index;
        let mod_id = script.handle.mod_id().to_string();
        let meter = Arc::clone(hooks.costs.entry(mod_index).or_default());
        #[cfg(feature = "wasm-mods")]
        let services: Option<Arc<dyn script_host::ScriptRpcBridge + Send + Sync>> =
            Some(Arc::new(Services {
                hub: hub.clone(),
                mod_index,
            }));
        #[cfg(not(feature = "wasm-mods"))]
        let services = None;
        let live = script_host::LiveScript::new(script.handle.clone(), services, meter);
        let mut entry = 0;
        let mut subscribe = |topic: &str, hook: Box<dyn sim_core::events::EventHook>| {
            hooks.event_hooks.push(EventSubscription {
                key: sim::hooks::HookKey {
                    priority: script.priority,
                    mod_index,
                    entry,
                },
                mod_id: mod_id.clone(),
                topic_filter: topic.to_string(),
                hook,
            });
            entry += 1;
        };
        for (function, topic) in script_host::ENGINE_HOOKS {
            if script.handle.has_function(function) {
                subscribe(topic, Box::new(script_host::ScriptTold(live.clone())));
            }
        }
        if script.handle.has_function("on_event") {
            for (nth, (topic, _)) in script.subscribed.0.iter().enumerate() {
                let hook = script_host::ScriptEvents {
                    script: live.clone(),
                    subscribed: Arc::clone(&script.subscribed),
                    nth,
                };
                subscribe(topic, Box::new(hook));
            }
        }
        for name in &script.conditions {
            let condition = sim_core::cold_cx::Condition {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(live.clone()),
            };
            hooks.conditions.insert(name.clone(), condition);
        }
        if script.handle.has_function("on_save_upgrade") {
            (hooks.save_upgrades).insert(mod_index, (mod_id.clone(), Box::new(live)));
        }
    }
}
