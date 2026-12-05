//! The hooks of a mod profile's WASM mods (`docs/WASM.md`, `docs/MODS.md`).
//!
//! A mod with a `[wasm]` section in its `mod.toml` has a WebAssembly module
//! that offers some of the five hooks of `sim::hooks`. When the game opens an
//! install with a mod profile, it reads each such module (`wasm_mods`), and
//! the first plan of the install loads them (`hooks_of`). The result goes on
//! every level the install's `Installer` plans (`sim::Level::with_mods`),
//! so every world built in such a level starts with the mods' hooks: a new
//! game, a loaded save, a level change, a co-op host's and a co-op client's
//! worlds, and a replay.
//!
//! The game runs WASM mods only when it is built with the cargo feature
//! `wasm-mods`. A build without it refuses a profile with a WASM mod and says
//! why.

use std::path::PathBuf;

#[cfg(feature = "wasm-mods")]
use sim::hooks::HookKey;
use sim::hooks::{Hooks, ModHooks};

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
/// its module's digest. A mod whose module file cannot be read is refused,
/// and so is every WASM mod when this build cannot run them.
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
        let bytes = std::fs::read(&module).map_err(|error| {
            format!(
                "The mod {id} names the WASM module {}, which cannot be read ({error}). Build it with `kjk mod build`.",
                module.display()
            )
        })?;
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
/// digest and each WASM mod's loaded module.
pub struct ProfileMods {
    digest: [u8; 32],
    #[cfg(feature = "wasm-mods")]
    guests: Vec<Guest>,
}

/// A WASM mod's loaded module and the hooks it offers.
#[cfg(feature = "wasm-mods")]
struct Guest {
    load_index: u32,
    hooks: Vec<(String, i32)>,
    handle: wasm_host::GuestHandle,
}

impl ProfileMods {
    /// How many WASM mods the profile has.
    pub fn wasm_count(&self) -> usize {
        #[cfg(feature = "wasm-mods")]
        return self.guests.len();
        #[cfg(not(feature = "wasm-mods"))]
        0
    }

    /// The loaded module of the WASM mod `id`, for a check that runs one of
    /// its hooks outside a world.
    #[cfg(feature = "wasm-mods")]
    pub fn guest(&self, id: &str) -> Option<&wasm_host::GuestHandle> {
        self.guests
            .iter()
            .find(|guest| guest.handle.with(|loaded| loaded.mod_id() == id))
            .map(|guest| &guest.handle)
    }
}

/// The hooks of a loaded profile: `profile`'s WASM mods (`mods`, from
/// `wasm_mods`), each module loaded with its init numbers, and `digest`, the
/// profile's digest that co-op peers compare. `rows` finds a row of a merged
/// table by its label. Each hook's key is the priority its `[wasm.hooks]`
/// entry gives, the mod's position in the profile's load order, and entry 0.
pub fn hooks_of(
    profile: &crate::profile::LoadedProfile,
    mods: &[WasmMod],
    rows: &dyn Fn(&str, &str) -> Option<u16>,
    digest: [u8; 32],
) -> Result<ProfileMods, String> {
    #[cfg(feature = "wasm-mods")]
    {
        let host = wasm_host::Host::new()?;
        let mut guests = Vec::new();
        for wasm in mods {
            let validated = validated(&wasm.id, &wasm.bytes, &wasm.section)?;
            let numbers = init_numbers(wasm, &profile.rules, rows);
            let guest = wasm_host::Guest::load_with(&host, &validated, &numbers)
                .map_err(|fault| fault.to_string())?;
            let handle = wasm_host::GuestHandle::new(guest);
            guests.push(Guest {
                load_index: wasm.load_index,
                hooks: wasm.section.hooks.clone(),
                handle,
            });
        }
        Ok(ProfileMods { digest, guests })
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (profile, rows);
        match mods.first() {
            Some(wasm) => Err(unsupported(&wasm.id)),
            None => Ok(ProfileMods { digest }),
        }
    }
}

impl ModHooks for ProfileMods {
    fn hooks(&self) -> Hooks {
        #[allow(unused_mut)]
        let mut hooks = Hooks::default();
        #[cfg(feature = "wasm-mods")]
        for guest in &self.guests {
            for (export, priority) in &guest.hooks {
                let key = HookKey {
                    priority: *priority,
                    mod_index: guest.load_index,
                    entry: 0,
                };
                insert(&mut hooks, key, export, &guest.handle);
            }
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// Checks each WASM mod's time in the step against
    /// `wasm_host::STEP_ALLOWANCE`, and warns in the log when it took longer.
    fn stepped(&self) {
        #[cfg(feature = "wasm-mods")]
        for guest in &self.guests {
            guest.handle.end_step();
        }
    }
}

/// Puts the adapter of `handle`'s hook function `export` into its list of
/// `hooks` at `key`. `hooks_of` checked that the module exports it, and a
/// mod's hooks of one kind have one key, so neither step can fail.
#[cfg(feature = "wasm-mods")]
fn insert(hooks: &mut Hooks, key: HookKey, export: &str, handle: &wasm_host::GuestHandle) {
    use sim::hooks::wasm::{
        EXPORT_DAMAGE, EXPORT_POWER, EXPORT_SABER_MOVE, EXPORT_STATUS, EXPORT_TACTIC,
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
