//! The hooks of a mod profile's WASM mods (`docs/WASM.md`, `docs/MODS.md`).
//!
//! A mod with a `[wasm]` section in its `mod.toml` has a WebAssembly module
//! that offers some of the five hooks of `sim::hooks`. When the game opens an
//! install with a mod profile, it reads each such module (`wasm_mods`), and
//! the first plan of the install compiles them (`hooks_of`). The result goes
//! on every level the install's `Installer` plans (`sim::Level::with_mods`),
//! so every world built in such a level starts with the mods' hooks: a new
//! game, a loaded save, a level change, a co-op host's and a co-op client's
//! worlds, and a replay.
//!
//! Each world gets guests of its own (`ModHooks::hooks` starts them from the
//! compiled modules). Two worlds that run at once, such as the live world
//! and a co-op client's rebase thread, therefore never wait for each other
//! and never see each other's faults.
//!
//! The game runs WASM mods only when it is built with the cargo feature
//! `wasm-mods` of this crate, which the game's and kjk's features of the
//! same name turn on. A build without it refuses a profile with a WASM mod
//! and says why. The module lives here, outside the game's crate, so that
//! the approved tests can load a profile's mods without building Bevy.

use std::path::PathBuf;

#[cfg(feature = "wasm-mods")]
use sim::hooks::HookKey;
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, Hooks, ModHooks, ModInputRange,
};

/// One mod input resolved in load order at profile mount (`[inputs.<id>]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedModInput {
    /// The mod's ID.
    pub mod_id: String,
    /// The mod's display name (shown as a heading on the controls screen).
    pub mod_name: String,
    /// The mod's position in the profile's load order (`HookKey::mod_index`,
    /// `Action::Mod::mod_index`).
    pub mod_index: u16,
    /// The input's ID from `[inputs.<id>]`.
    pub input_id: String,
    /// The key in `settings.json`: `modkey.<mod_id>.<input_id>`.
    pub setting_key: String,
    /// The player-facing label shown on the controls screen.
    pub name: String,
    /// The default key binding string from `mod.toml`, if any.
    pub default_key: Option<String>,
    /// What pressing or holding this key does.
    pub kind: ResolvedModInputKind,
}

/// What a resolved mod input does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedModInputKind {
    /// Held bit in `Command::extra`, at `bit` (in `16..64`).
    Held { bit: u8 },
    /// Casts the mod's power with this `spells.2da` label.
    Cast { power: String },
    /// Sends `Action::Mod { mod_index, tag, payload: Vec::new() }`.
    Action { tag: u16, during_pause: bool },
}

/// All mod inputs of a profile, resolved in load order and declaration order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModInputs {
    /// Every declared input across the profile's mods, in load then declaration order.
    pub entries: Vec<ResolvedModInput>,
    /// Each mod's assigned held bit range in `Command::extra`.
    pub input_ranges: Vec<ModInputRange>,
    /// `(mod_index, tag)` pairs for mod actions with `during_pause = true`.
    pub pause_actions: Vec<(u16, u16)>,
}

impl ModInputs {
    /// BLAKE3 digest over the sim-relevant input layout (held bit assignments
    /// and pause-passing action tags) so co-op peers agree on `Command::extra`
    /// and `Action::Mod` routing.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-mod-inputs-v1\n");
        for range in &self.input_ranges {
            hasher.update(&range.mod_index.to_le_bytes());
            hasher.update(&[range.start, range.count]);
        }
        for &(mod_index, tag) in &self.pause_actions {
            hasher.update(&mod_index.to_le_bytes());
            hasher.update(&tag.to_le_bytes());
        }
        *hasher.finalize().as_bytes()
    }
}

/// Resolves all `[inputs.<id>]` declarations of `solved` in load order and
/// declaration order. Assigns `held` inputs bits 16..64 of `Command::extra`;
/// refuses a profile whose mods declare more than 48 `held` inputs with an
/// error naming those mods.
pub fn resolve_inputs(solved: &[record::SolvedMod]) -> Result<ModInputs, String> {
    let mut entries = Vec::new();
    let mut input_ranges = Vec::new();
    let mut pause_actions = Vec::new();
    let mut next_bit: usize = usize::from(sim::hooks::MOD_INPUT_BIT_OFFSET);
    let mut total_held: usize = 0;
    let mut held_by_mod: Vec<(String, usize)> = Vec::new();

    for (load_index, solved_mod) in (0u32..).zip(solved) {
        let mod_index = u16::try_from(load_index).map_err(|_| {
            format!(
                "Profile has more than {} mods, cannot assign input mod_index for {}",
                u16::MAX,
                solved_mod.manifest.id
            )
        })?;
        let start_bit = next_bit;
        let mut mod_held = 0usize;
        for spec in &solved_mod.manifest.inputs {
            let kind = match &spec.kind {
                record::ModInputKind::Held => {
                    let bit = u8::try_from(next_bit).unwrap_or(63);
                    next_bit += 1;
                    mod_held += 1;
                    total_held += 1;
                    ResolvedModInputKind::Held { bit }
                }
                record::ModInputKind::Cast { power } => ResolvedModInputKind::Cast {
                    power: power.clone(),
                },
                record::ModInputKind::Action { tag, during_pause } => {
                    if *during_pause && !pause_actions.contains(&(mod_index, *tag)) {
                        pause_actions.push((mod_index, *tag));
                    }
                    ResolvedModInputKind::Action {
                        tag: *tag,
                        during_pause: *during_pause,
                    }
                }
            };
            let default_key = (!spec.default_key.is_empty()).then(|| spec.default_key.clone());
            entries.push(ResolvedModInput {
                mod_id: solved_mod.manifest.id.clone(),
                mod_name: solved_mod.manifest.name.clone(),
                mod_index,
                input_id: spec.id.clone(),
                setting_key: format!("modkey.{}.{}", solved_mod.manifest.id, spec.id),
                name: spec.name.clone(),
                default_key,
                kind,
            });
        }
        if mod_held > 0 {
            held_by_mod.push((solved_mod.manifest.id.clone(), mod_held));
            if total_held <= sim::hooks::MOST_MOD_HELD_INPUTS {
                input_ranges.push(ModInputRange {
                    mod_index: load_index,
                    start: start_bit as u8,
                    count: mod_held as u8,
                });
            }
        }
    }

    if total_held > sim::hooks::MOST_MOD_HELD_INPUTS {
        let mods_list = held_by_mod
            .iter()
            .map(|(id, count)| format!("{id} ({count})"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "The profile's mods declare {total_held} held inputs, which is more than the limit of {}: {mods_list}.",
            sim::hooks::MOST_MOD_HELD_INPUTS
        ));
    }

    Ok(ModInputs {
        entries,
        input_ranges,
        pause_actions,
    })
}

/// Maximum `all_peers` component bytes per character for any single mod (Phase 2B.4).
pub const MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY: usize = 32;
/// Maximum `all_peers` component bytes per character across all mods in a profile (Phase 2B.4).
pub const MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY: usize = 96;
/// Maximum `authority_only` component bytes per character across a profile (Phase 2B.4).
pub const MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY: usize = 512;

/// Resolves all `[components.<id>]` declarations of `solved` in load order and
/// declaration order, enforcing per-mod and total per-character byte limits
/// (Phase 2B.3 / 2B.4).
pub fn resolve_components(
    solved: &[record::SolvedMod],
) -> Result<Vec<ComponentDescriptor>, String> {
    let mut out = Vec::new();
    let mut total_all_peers: usize = 0;
    let mut total_authority: usize = 0;
    let mut all_peers_by_mod: Vec<(String, usize)> = Vec::new();
    let mut authority_by_mod: Vec<(String, usize)> = Vec::new();

    for (load_index, solved_mod) in (0u32..).zip(solved) {
        let mut mod_all_peers: usize = 0;
        let mut mod_authority: usize = 0;
        for (local_index, spec) in (0u16..).zip(&solved_mod.manifest.components) {
            let size = match spec.size {
                record::ModComponentSize::Fixed(n) => ComponentSize::Fixed(n),
                record::ModComponentSize::Variable(n) => ComponentSize::Variable(n),
            };
            let sync = match spec.sync {
                record::ModComponentSync::AllPeers => {
                    mod_all_peers += size.max_bytes();
                    ComponentSync::AllPeers
                }
                record::ModComponentSync::AuthorityOnly => {
                    mod_authority += size.max_bytes();
                    ComponentSync::AuthorityOnly
                }
            };
            out.push(ComponentDescriptor {
                mod_id: solved_mod.manifest.id.clone(),
                component_id: spec.id.clone(),
                size,
                sync,
                mod_index: load_index,
                local_index,
            });
        }
        if mod_all_peers > MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY {
            return Err(format!(
                "The mod {} declares {} bytes per character of `all_peers` components, which exceeds the per-mod limit of {} bytes per character.",
                solved_mod.manifest.id, mod_all_peers, MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY
            ));
        }
        if mod_authority > MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY {
            return Err(format!(
                "The mod {} declares {} bytes per character of `authority_only` components, which exceeds the limit of {} bytes per character.",
                solved_mod.manifest.id, mod_authority, MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY
            ));
        }
        if mod_all_peers > 0 {
            all_peers_by_mod.push((solved_mod.manifest.id.clone(), mod_all_peers));
            total_all_peers += mod_all_peers;
        }
        if mod_authority > 0 {
            authority_by_mod.push((solved_mod.manifest.id.clone(), mod_authority));
            total_authority += mod_authority;
        }
    }

    if total_all_peers > MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY {
        let list = all_peers_by_mod
            .iter()
            .map(|(id, bytes)| format!("{id} ({bytes} B)"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "The profile's mods declare {total_all_peers} bytes per character of `all_peers` components, which exceeds the total limit of {MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY} bytes per character: {list}."
        ));
    }
    if total_authority > MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY {
        let list = authority_by_mod
            .iter()
            .map(|(id, bytes)| format!("{id} ({bytes} B)"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "The profile's mods declare {total_authority} bytes per character of `authority_only` components, which exceeds the total limit of {MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY} bytes per character: {list}."
        ));
    }
    Ok(out)
}

/// BLAKE3 digest over the profile's component schema so co-op peers agree on
/// component names, sizes, sync rules, and indices.
pub fn components_digest(components: &[ComponentDescriptor]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-mod-components-v1\n");
    for d in components {
        hasher.update(d.mod_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(d.component_id.as_bytes());
        hasher.update(b"\0");
        match d.size {
            ComponentSize::Fixed(n) => {
                hasher.update(&[0]);
                hasher.update(&n.to_le_bytes());
            }
            ComponentSize::Variable(n) => {
                hasher.update(&[1]);
                hasher.update(&n.to_le_bytes());
            }
        }
        hasher.update(&[match d.sync {
            ComponentSync::AllPeers => 0,
            ComponentSync::AuthorityOnly => 1,
        }]);
        hasher.update(&d.mod_index.to_le_bytes());
        hasher.update(&d.local_index.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// One WASM mod of a profile, as its `[wasm]` section declares it.
#[derive(Clone)]
pub struct WasmMod {
    /// The mod's ID.
    pub id: String,
    /// The mod's position in the profile's load order. It is the
    /// `HookKey::mod_index` of each of its hooks.
    pub load_index: u32,
    /// The module's file.
    pub module: PathBuf,
    /// The mod's `[wasm]` section.
    pub section: record::WasmSection,
    /// The module's bytes, as they were read when the profile was opened.
    pub bytes: std::sync::Arc<[u8]>,
    /// The BLAKE3 hash of `bytes`.
    pub digest: [u8; 32],
}

/// Whether this build of kjk can run WASM mods (the cargo feature
/// `wasm-mods`).
pub const WASM_MODS: bool = cfg!(feature = "wasm-mods");

/// Why a build without the feature `wasm-mods` refuses the mod `id`.
pub fn unsupported(id: &str) -> String {
    format!(
        "The mod {id} has a WASM module, and this build of kjk cannot run WASM mods, because it was built without the cargo feature `wasm-mods`. Use a release build of kjk, or take the mod out of the profile."
    )
}

/// The WASM mods of `solved`, the mods of a profile in load order, each with
/// its module's digest. A mod whose module file cannot be read is refused
/// (`record::read_wasm_module`), and so is every WASM mod when this build
/// cannot run them.
pub fn wasm_mods(solved: &[record::SolvedMod]) -> Result<Vec<WasmMod>, String> {
    let mut mods = Vec::new();
    for (load_index, solved) in (0u32..).zip(solved) {
        let Some(section) = &solved.manifest.wasm else {
            continue;
        };
        let id = &solved.manifest.id;
        if !WASM_MODS {
            return Err(unsupported(id));
        }
        let module = solved.root.join(&section.module);
        let bytes = record::read_wasm_module(id, &solved.root, section)?;
        mods.push(WasmMod {
            id: id.clone(),
            load_index,
            module,
            section: section.clone(),
            digest: *blake3::hash(&bytes).as_bytes(),
            bytes: bytes.into(),
        });
    }
    Ok(mods)
}

/// The numbers the host passes to `init_post_load` of `wasm`
/// (`mod_abi::wasm::MOST_INIT_NUMBERS`): its rule numbers from `rules`, then
/// the rows of its labels as `rows` finds them. A rule or a row that is not
/// there is NaN.
pub fn init_numbers(
    wasm: &WasmMod,
    rules: &rules::RuleBook,
    rows: &dyn Fn(&str, &str) -> Option<u16>,
) -> Vec<f64> {
    let rule = |key: &String| rules.mod_number(&wasm.id, key).unwrap_or(f64::NAN);
    let row = |(table, label): &(String, String)| rows(table, label).map_or(f64::NAN, f64::from);
    wasm.section
        .rules
        .iter()
        .map(rule)
        .chain(wasm.section.rows.iter().map(row))
        .collect()
}

/// The mods of a loaded profile, as a level carries them: the profile's
/// digest, its resolved mod input metadata, and each WASM mod's compiled
/// module.
pub struct ProfileMods {
    digest: [u8; 32],
    input_ranges: Vec<ModInputRange>,
    pause_actions: Vec<(u16, u16)>,
    components: Vec<ComponentDescriptor>,
    #[cfg(feature = "wasm-mods")]
    modules: Vec<Module>,
}

/// A WASM mod's compiled module and the hooks it offers.
#[cfg(feature = "wasm-mods")]
struct Module {
    load_index: u32,
    hooks: Vec<(String, i32)>,
    compiled: wasm_host::Compiled,
}

impl ProfileMods {
    /// How many WASM mods the profile has.
    pub fn wasm_count(&self) -> usize {
        #[cfg(feature = "wasm-mods")]
        return self.modules.len();
        #[cfg(not(feature = "wasm-mods"))]
        0
    }
}

/// The hooks of a loaded profile: the profile's WASM mods (`mods`, from
/// `wasm_mods`), each module compiled with its init numbers from `rules`,
/// the profile's rule book, and `digest`, the profile's digest that co-op
/// peers compare. `rows` finds a row of a merged table by its label. Each hook's key is the priority its
/// `[wasm.hooks]` entry gives, the mod's position in the profile's load
/// order, and entry 0.
///
/// Each module is started once here, so a module whose `init_post_load`
/// faults is refused when the profile loads. A profile with no WASM mod
/// makes no Wasmtime engine.
pub fn hooks_of(
    rules: &rules::RuleBook,
    mods: &[WasmMod],
    rows: &dyn Fn(&str, &str) -> Option<u16>,
    digest: [u8; 32],
) -> Result<ProfileMods, String> {
    hooks_of_with_inputs(rules, mods, rows, digest, &ModInputs::default())
}

/// Like [`hooks_of`], also carrying resolved mod input ranges and pause action
/// rules onto every world built with the returned [`ProfileMods`].
pub fn hooks_of_with_inputs(
    rules: &rules::RuleBook,
    mods: &[WasmMod],
    rows: &dyn Fn(&str, &str) -> Option<u16>,
    digest: [u8; 32],
    inputs: &ModInputs,
) -> Result<ProfileMods, String> {
    hooks_of_full(rules, mods, rows, digest, inputs, &[])
}

/// Like [`hooks_of`], also carrying resolved mod inputs and mod component
/// descriptors onto every world built with the returned [`ProfileMods`].
pub fn hooks_of_full(
    rules: &rules::RuleBook,
    mods: &[WasmMod],
    rows: &dyn Fn(&str, &str) -> Option<u16>,
    digest: [u8; 32],
    inputs: &ModInputs,
    components: &[ComponentDescriptor],
) -> Result<ProfileMods, String> {
    let input_ranges = inputs.input_ranges.clone();
    let pause_actions = inputs.pause_actions.clone();
    let components = components.to_vec();
    #[cfg(feature = "wasm-mods")]
    {
        let mut modules = Vec::new();
        if mods.is_empty() {
            return Ok(ProfileMods {
                digest,
                input_ranges,
                pause_actions,
                components,
                modules,
            });
        }
        let host = wasm_host::Host::new()?;
        for wasm in mods {
            let validated = validated(&wasm.id, &wasm.bytes, &wasm.section)?;
            let numbers = init_numbers(wasm, rules, rows);
            let compiled = wasm_host::Compiled::new(&host, &validated, &numbers)
                .and_then(|compiled| compiled.guest().map(|_| compiled))
                .map_err(|fault| fault.to_string())?;
            modules.push(Module {
                load_index: wasm.load_index,
                hooks: wasm.section.hooks.clone(),
                compiled,
            });
        }
        Ok(ProfileMods {
            digest,
            input_ranges,
            pause_actions,
            components,
            modules,
        })
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (rules, rows);
        match mods.first() {
            Some(wasm) => Err(unsupported(&wasm.id)),
            None => Ok(ProfileMods {
                digest,
                input_ranges,
                pause_actions,
                components,
            }),
        }
    }
}

impl ModHooks for ProfileMods {
    /// The hooks of new guests of the profile's modules, one guest per
    /// module, for one world. `hooks_of` started each module once already,
    /// so starting it again does not fail unless the machine runs out of
    /// memory. A module that fails then is left out and the reason is
    /// printed to standard error.
    fn hooks(&self) -> Hooks {
        #[cfg_attr(not(feature = "wasm-mods"), allow(unused_mut))]
        let mut hooks = Hooks {
            input_ranges: self.input_ranges.clone(),
            pause_actions: self.pause_actions.iter().copied().collect(),
            components: self.components.clone(),
            ..Default::default()
        };
        #[cfg(feature = "wasm-mods")]
        for module in &self.modules {
            let handle = match module.compiled.guest() {
                Ok(guest) => wasm_host::GuestHandle::new(guest),
                Err(fault) => {
                    eprintln!("{fault}. The mod's hooks are left out of this world.");
                    continue;
                }
            };
            for (export, priority) in &module.hooks {
                let key = HookKey {
                    priority: *priority,
                    mod_index: module.load_index,
                    entry: 0,
                };
                insert(&mut hooks, key, export, &handle);
            }
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }

    fn pause_actions(&self) -> &[(u16, u16)] {
        &self.pause_actions
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.components
    }
}

/// Puts the adapter of `handle`'s hook function `export` into its list of
/// `hooks` at `key`. `hooks_of` checked that the module exports it, and a
/// mod's hooks of one kind have one key, so neither step can fail.
#[cfg(feature = "wasm-mods")]
fn insert(hooks: &mut Hooks, key: HookKey, export: &str, handle: &wasm_host::GuestHandle) {
    use sim::hooks::wasm::{
        EXPORT_ACTION, EXPORT_COMPONENT_TICK, EXPORT_DAMAGE, EXPORT_POWER, EXPORT_SABER_MOVE,
        EXPORT_STATUS, EXPORT_TACTIC,
    };
    let added = match export {
        EXPORT_DAMAGE => wasm_host::WasmDamageHook::new(handle)
            .ok()
            .map(|hook| hooks.damage.insert(key, Box::new(hook))),
        EXPORT_STATUS => wasm_host::WasmStatusEffect::new(handle)
            .ok()
            .map(|hook| hooks.status.insert(key, Box::new(hook))),
        EXPORT_POWER => wasm_host::WasmPowerEffect::new(handle)
            .ok()
            .map(|hook| hooks.power.insert(key, Box::new(hook))),
        EXPORT_TACTIC => wasm_host::WasmAiTactic::new(handle)
            .ok()
            .map(|hook| hooks.tactic.insert(key, Box::new(hook))),
        EXPORT_SABER_MOVE => wasm_host::WasmSaberMove::new(handle)
            .ok()
            .map(|hook| hooks.saber_move.insert(key, Box::new(hook))),
        EXPORT_ACTION => wasm_host::WasmModAction::new(handle)
            .ok()
            .map(|hook| hooks.action.insert(key, Box::new(hook))),
        EXPORT_COMPONENT_TICK => wasm_host::WasmComponentTick::new(handle)
            .ok()
            .map(|hook| hooks.component_tick.insert(key, Box::new(hook))),
        _ => None,
    };
    debug_assert!(matches!(added, Some(Ok(()))), "{export} at {key:?}");
}

/// The module `bytes` of the mod `id`, checked with `wasm_host::validate`,
/// and the hook functions it exports. Each hook function that `section`'s
/// `[wasm.hooks]` lists must be one of them. `kjk mod check` and `hooks_of`
/// both check a module with it.
#[cfg(feature = "wasm-mods")]
pub fn validated(
    id: &str,
    bytes: &[u8],
    section: &record::WasmSection,
) -> Result<wasm_host::Validated, String> {
    let validated = wasm_host::validate(id, bytes).map_err(|fault| fault.to_string())?;
    let exported = validated.hooks();
    if let Some((missing, _)) = section
        .hooks
        .iter()
        .find(|(export, _)| !exported.contains(&export.as_str()))
    {
        return Err(format!(
            "The mod {id} lists the hook function `{missing}` in `[wasm.hooks]`, and its module exports only {}.",
            exported.join(", ")
        ));
    }
    Ok(validated)
}

/// The hook functions that the module `bytes` of the mod `id` exports, for
/// `kjk mod check` (`validated`). A build without the feature `wasm-mods`
/// refuses every module.
pub fn checked_module(
    id: &str,
    bytes: &[u8],
    section: &record::WasmSection,
) -> Result<Vec<String>, String> {
    #[cfg(feature = "wasm-mods")]
    {
        let validated = validated(id, bytes, section)?;
        Ok(validated
            .hooks()
            .iter()
            .map(|hook| hook.to_string())
            .collect())
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (bytes, section);
        Err(unsupported(id))
    }
}
