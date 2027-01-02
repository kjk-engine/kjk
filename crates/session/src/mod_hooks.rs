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
use std::sync::Arc;

#[cfg(feature = "wasm-mods")]
use sim::hooks::HookKey;
use sim::hooks::{
    ComponentDescriptor, ComponentLifetime, ComponentMirrorRule, ComponentPlaces, ComponentSize,
    ComponentSync, EntityKind, EntityKinds, Hooks, ModHooks, ModInputRange, ModSettingDefault,
    ModeCaps, SimModeSpec, SimSettingValue,
};

use crate::mod_scripts::{CompiledInterop, Interop};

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
    /// The default gamepad binding string from `mod.toml`, if any.
    pub default_gamepad: Option<String>,
    /// What pressing or holding this key does.
    pub kind: ResolvedModInputKind,
    /// The channel of a vehicle's seat that the input belongs to, if any. It works only while
    /// the player's character sits in such a seat.
    pub channel: Option<String>,
}

/// What a resolved mod input does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedModInputKind {
    /// Held bit in `Command::extra`, at `bit` (in `16..64`).
    Held { bit: u8 },
    /// Casts the mod's power with this `spells.2da` label.
    Cast { power: String },
    /// Sends `Action::Mod { mod_index, tag, payload: Vec::new() }`. What
    /// the game does with it while the party is paused is `pause_policy`.
    Action {
        tag: u16,
        pause_policy: record::ActionPausePolicy,
    },
    /// Client-only view input delivered to `[view_wasm]` via `read_view_inputs`.
    View { tag: u16 },
}

/// All mod inputs of a profile, resolved in load order and declaration order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModInputs {
    /// Every declared input across the profile's mods, in load then declaration order.
    pub entries: Vec<ResolvedModInput>,
    /// Each mod's assigned held bit range in `Command::extra`.
    pub input_ranges: Vec<ModInputRange>,
    /// `(mod_index, tag)` pairs for mod actions that run while the party is
    /// paused (`pause_policy = "run_zero_dt"` or `during_pause = true`).
    pub pause_actions: Vec<(u16, u16)>,
    /// The `[sim]` sections of the profile's mods, in `mod_index` order
    /// (PR 5.1). `resolve_sim_modes` checked that no two mods replace the
    /// same stage at once.
    pub sim_modes: Vec<SimModeSpec>,
    /// Declared `[components.<id>].lifetime` values keyed by
    /// `(sim_mod_index, local_index)` (Phase F). Non-default (`Area` / `Game`)
    /// entries are populated here; omitted entries default to `Entity`.
    pub component_lifetimes: std::collections::BTreeMap<(u32, u16), ComponentLifetime>,
    /// Declared `[components.<id>].places` values, by the same keys. A
    /// component without an entry does not say where its rows store places.
    pub component_places: std::collections::BTreeMap<(u32, u16), ComponentPlaces>,
    /// The kinds of entities that a component can belong to, by the same keys. A component
    /// without an entry can belong to every entity.
    pub component_kinds: std::collections::BTreeMap<(u32, u16), EntityKinds>,
}

impl ModInputs {
    /// BLAKE3 digest over the sim-relevant input layout (held bit assignments,
    /// action tags, each action's pause policy, pause-passing action tags,
    /// and the `[sim]` sections) so co-op peers agree on `Command::extra`,
    /// `Action::Mod` routing and the stages the mods replace.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-mod-inputs-v3\n");
        for range in &self.input_ranges {
            hasher.update(&range.mod_index.to_le_bytes());
            hasher.update(&[range.start, range.count]);
        }
        for entry in &self.entries {
            if let ResolvedModInputKind::Action { tag, pause_policy } = entry.kind {
                hasher.update(&entry.mod_index.to_le_bytes());
                hasher.update(&tag.to_le_bytes());
                hasher.update(&[pause_policy.index()]);
            }
        }
        for &(mod_index, tag) in &self.pause_actions {
            hasher.update(&mod_index.to_le_bytes());
            hasher.update(&tag.to_le_bytes());
        }
        // Only the two stages that the sim gates are hashed. The other
        // capabilities change no step of the sim yet, and leaving them out
        // keeps the digest of a profile, which saves, replays and co-op
        // sessions compare, as it was.
        for spec in &self.sim_modes {
            hasher.update(&spec.mod_index.to_le_bytes());
            hasher.update(&[
                u8::from(spec.combat_action()),
                u8::from(spec.combat_ai()),
                u8::from(spec.ground_nav),
                u8::from(spec.switchable),
            ]);
        }
        // Without a channel the digest stays as it was before there were any.
        for ((mod_index, tag), channel) in self.action_channels() {
            hasher.update(b"channel");
            hasher.update(&mod_index.to_le_bytes());
            hasher.update(&tag.to_le_bytes());
            hasher.update(&(channel.len() as u32).to_le_bytes());
            hasher.update(channel.as_bytes());
        }
        *hasher.finalize().as_bytes()
    }

    /// The channels of the actions that work only in a seat, by `(mod_index, tag)`.
    pub fn action_channels(&self) -> std::collections::BTreeMap<(u16, u16), String> {
        let channel = |entry: &ResolvedModInput| match entry.kind {
            ResolvedModInputKind::Action { tag, .. } => {
                Some(((entry.mod_index, tag), entry.channel.clone()?))
            }
            _ => None,
        };
        self.entries.iter().filter_map(channel).collect()
    }

    /// Whether any declared input affects deterministic simulation routing.
    pub fn has_sim_inputs(&self) -> bool {
        !self.input_ranges.is_empty()
            || !self.pause_actions.is_empty()
            || !self.sim_modes.is_empty()
            || self
                .entries
                .iter()
                .any(|e| matches!(e.kind, ResolvedModInputKind::Action { .. }))
    }

    /// Resolves a declared `Action` input (`"<sim_mod_id>:<input_id>"`) into
    /// `(sim_mod_index, tag, pause_policy)`. Returns `None` if undeclared or
    /// not an `Action` input.
    pub fn resolve_action(
        &self,
        mod_id: &str,
        input_id: &str,
    ) -> Option<(u16, u16, record::ActionPausePolicy)> {
        self.entries.iter().find_map(|entry| {
            if entry.mod_id.eq_ignore_ascii_case(mod_id)
                && entry.input_id.eq_ignore_ascii_case(input_id)
                && let ResolvedModInputKind::Action { tag, pause_policy } = entry.kind
            {
                return Some((entry.mod_index, tag, pause_policy));
            }
            None
        })
    }

    /// Merges the `[sim]` mode specs, pause-safe action tags, and declared
    /// inputs of every registered built-in combat mode in `registry` into
    /// `self`.
    ///
    /// If a transitional profile manifest also declared entries under the same
    /// mode id, those entries are superseded so the built-in mode owns its
    /// reserved index and bindings without duplicates.
    pub fn merge_combat_modes(&mut self, registry: &combat_api::CombatModeRegistry, tsl: bool) {
        if registry.is_empty() {
            return;
        }
        let mut modes_changed = false;
        for entry in registry.entries() {
            let Some(mod_index) = entry.mod_index_u16() else {
                continue;
            };
            let desc = entry.description();
            let mut old_indices = Vec::new();
            for input in &self.entries {
                if input.mod_id.eq_ignore_ascii_case(&desc.id)
                    && input.mod_index != u16::MAX
                    && input.mod_index != mod_index
                    && !old_indices.contains(&input.mod_index)
                {
                    old_indices.push(input.mod_index);
                }
            }
            if !desc.inputs.is_empty() {
                self.entries
                    .retain(|input| !input.mod_id.eq_ignore_ascii_case(&desc.id));
            } else {
                for input in &mut self.entries {
                    if input.mod_id.eq_ignore_ascii_case(&desc.id)
                        && input.mod_index != u16::MAX
                        && input.mod_index != mod_index
                    {
                        input.mod_index = mod_index;
                    }
                }
            }
            for old in old_indices {
                self.sim_modes.retain(|spec| spec.mod_index != old);
                self.pause_actions.retain(|&(idx, _)| idx != old);
                modes_changed = true;
            }
            if !self
                .sim_modes
                .iter()
                .any(|spec| spec.mod_index == mod_index)
            {
                self.sim_modes.push(SimModeSpec {
                    mod_index,
                    caps: desc.caps,
                    ground_nav: desc.ground_nav,
                    switchable: desc.switchable,
                });
                modes_changed = true;
            }
            for &tag in &desc.pause_action_tags {
                if !self.pause_actions.contains(&(mod_index, tag)) {
                    self.pause_actions.push((mod_index, tag));
                }
            }
            for spec in &desc.inputs {
                let (entry_index, kind) = match spec.kind {
                    combat_api::ModeInputKind::Action {
                        tag,
                        pause_run_zero_dt,
                    } => {
                        let pause_policy = if pause_run_zero_dt {
                            record::ActionPausePolicy::RunZeroDt
                        } else {
                            record::ActionPausePolicy::ResumeAndStep
                        };
                        if pause_run_zero_dt && !self.pause_actions.contains(&(mod_index, tag)) {
                            self.pause_actions.push((mod_index, tag));
                        }
                        (
                            mod_index,
                            ResolvedModInputKind::Action { tag, pause_policy },
                        )
                    }
                    combat_api::ModeInputKind::View { tag } => (
                        u16::MAX,
                        ResolvedModInputKind::View {
                            tag: u16::from(tag),
                        },
                    ),
                };
                let (default_key, default_gamepad) = if spec.tsl_only_defaults && !tsl {
                    (None, None)
                } else {
                    (spec.default_key.clone(), spec.default_gamepad.clone())
                };
                self.entries.push(ResolvedModInput {
                    mod_id: desc.id.clone(),
                    mod_name: desc.name.clone(),
                    mod_index: entry_index,
                    input_id: spec.input_id.clone(),
                    setting_key: format!("modkey.{}.{}", desc.id, spec.input_id),
                    name: spec.name.clone(),
                    default_key,
                    default_gamepad,
                    kind,
                    channel: None,
                });
            }
        }
        if modes_changed {
            self.sim_modes.sort_by_key(|spec| spec.mod_index);
        }
    }

    /// Locks the active Odyssey-native combat mode as non-switchable for a
    /// JA-free session so the client UI and hotkeys mirror the sim-level lock.
    pub fn lock_odyssey_modes(&mut self) {
        sim::hooks::lock_odyssey_mode_specs(&mut self.sim_modes);
    }
}

/// The actions the game sends for a mod action input `(mod_index, tag)`
/// that the player pressed, with `payload`, while the party is `paused` or
/// not (PR 5.1):
///
/// - While the game runs, the mod action alone.
/// - While it is paused, with `pause_policy = "run_zero_dt"`, the mod action
///   alone. The host runs it at once in a step in which no time passes.
/// - While it is paused, with `pause_policy = "resume"`, a resume and then
///   the mod action. The host ends the pause and runs it in the next step.
///   Only the player who called the pause, or the host's player, may end
///   it, so for another player the mod action waits for the resume.
/// - While it is paused, with `pause_policy = "buffer"`, the mod action
///   alone. The host keeps it and runs it when the game resumes.
pub fn mod_input_actions(
    (mod_index, tag, pause_policy): (u16, u16, record::ActionPausePolicy),
    payload: Vec<u8>,
    paused: bool,
) -> Vec<sim::action::Action> {
    let action = sim::action::Action::Mod {
        mod_index,
        tag,
        payload,
    };
    match pause_policy {
        record::ActionPausePolicy::ResumeAndStep if paused => {
            vec![sim::action::Action::Resume, action]
        }
        _ => vec![action],
    }
}

/// Canonical audio bank key for a `[view_wasm]` mod clip so it never collides
/// with base game sound keys (Phase 3.4a).
pub fn mod_audio_clip_key(mod_id: &str, rel_path: &str) -> String {
    let clean = rel_path.trim_start_matches('/');
    format!("mod/{mod_id}/{clean}")
}

/// Camera pose requested by a `[view_wasm]` mod for the current frame (PR 3.4b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModCameraPose {
    Additive {
        offset: [f32; 3],
        dangles: [f32; 3],
        dfov: f32,
        shake_amp: f32,
        shake_freq: f32,
    },
    Override {
        pos: [f32; 3],
        angles: [f32; 3],
        fov: f32,
        blend: f32,
    },
}

/// Camera shot triple `(location_m, angles_deg, vertical_fov_deg)`.
pub type CameraShot = ([f32; 3], [f32; 3], f32);

/// Applies a mod camera command onto a base camera shot `(location, angles, fov)`
/// and recomputes the player's `Aim` ray from the final placed camera.
///
/// Returns `(base_shot, base_aim, false)` when `photo_active`, `talking`,
/// `fixed_camera`, or `watching` (spectating another player) is true, or when
/// `command` is `None`. Both `Additive` and `Override` positions are limited to
/// `mod_abi::view::MAX_CAMERA_OFFSET_M` (5 m) from the stock camera position
/// and traced against solid walls via `wall_trace`.
pub fn apply_mod_camera(
    base_shot: CameraShot,
    base_aim: Option<sim::target::Look>,
    command: Option<ModCameraPose>,
    (photo_active, talking, fixed_camera, watching): (bool, bool, bool, bool),
    clock_secs: f32,
    wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
) -> (CameraShot, Option<sim::target::Look>, bool) {
    if photo_active || talking || fixed_camera || watching {
        return (base_shot, base_aim, false);
    }
    let Some(pose) = command else {
        return (base_shot, base_aim, false);
    };
    let (base_loc, base_ang, base_fov) = base_shot;
    let max_m = sim::hooks::view::MAX_CAMERA_OFFSET_M;
    let clamp_offset = |mut delta: [f32; 3]| -> [f32; 3] {
        let len_sq = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
        if len_sq > max_m * max_m {
            let scale = max_m / len_sq.sqrt();
            delta = [delta[0] * scale, delta[1] * scale, delta[2] * scale];
        }
        delta
    };
    let final_shot = match pose {
        ModCameraPose::Additive {
            offset,
            dangles,
            dfov,
            shake_amp,
            shake_freq,
        } => {
            let offset = clamp_offset(offset);
            let desired = [
                base_loc[0] + offset[0],
                base_loc[1] + offset[1],
                base_loc[2] + offset[2],
            ];
            let clamped_loc = wall_trace(base_loc, desired);
            let shake = if shake_amp > 0.0 && shake_freq > 0.0 {
                let deg = clock_secs * shake_freq * 360.0;
                let (s, _, _) = sim::math::angle_vectors([0.0, deg, 0.0]);
                let (c, _, _) = sim::math::angle_vectors([0.0, deg * 1.37, 0.0]);
                [s[1] * shake_amp, c[0] * shake_amp]
            } else {
                [0.0; 2]
            };
            let angles = [
                (base_ang[0] + dangles[0] + shake[0]).clamp(-89.0, 89.0),
                base_ang[1] + dangles[1] + shake[1],
                (base_ang[2] + dangles[2]).clamp(-45.0, 45.0),
            ];
            let fov = (base_fov + dfov).clamp(20.0, 120.0);
            (clamped_loc, angles, fov)
        }
        ModCameraPose::Override {
            pos,
            angles,
            fov,
            blend,
        } => {
            let t = blend.clamp(0.0, 1.0);
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            let clamped_delta = clamp_offset([
                pos[0] - base_loc[0],
                pos[1] - base_loc[1],
                pos[2] - base_loc[2],
            ]);
            let desired = [
                base_loc[0] + clamped_delta[0] * t,
                base_loc[1] + clamped_delta[1] * t,
                base_loc[2] + clamped_delta[2] * t,
            ];
            let loc = wall_trace(base_loc, desired);
            let ang = [
                lerp(base_ang[0], angles[0]).clamp(-89.0, 89.0),
                base_ang[1] + sim::combat::mind::turn(angles[1], base_ang[1]) * t,
                lerp(base_ang[2], angles[2]).clamp(-45.0, 45.0),
            ];
            let fov = lerp(base_fov, fov).clamp(20.0, 120.0);
            (loc, ang, fov)
        }
    };
    let final_aim = base_aim.map(|_| sim::target::Look {
        from: final_shot.0,
        forward: sim::math::angle_vectors(final_shot.1).0,
    });
    (final_shot, final_aim, true)
}

/// Resolves all `[inputs.<id>]` declarations of `solved` in load order and
/// declaration order, assigning `sim_mod_index` (`0, 1, 2, ...`) only over
/// sim-affecting mods so inserting a client-only mod never shifts mod indices.
/// Assigns `held` inputs bits 16..64 of `Command::extra`; refuses a profile
/// whose mods declare more than 48 `held` inputs with an error naming those mods.
pub fn resolve_inputs(solved: &[record::SolvedMod]) -> Result<ModInputs, String> {
    let sim_indices = record::sim_mod_indices(solved);
    resolve_inputs_with_indices(solved, &sim_indices)
}

/// Like [`resolve_inputs`], reusing precomputed `sim_indices` (`(sim_mod_index,
/// solved_pos)`) so callers do not rescan mod folders.
pub fn resolve_inputs_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Result<ModInputs, String> {
    let mut entries = Vec::new();
    let mut input_ranges = Vec::new();
    let mut pause_actions = Vec::new();
    let mut next_bit: usize = usize::from(sim::hooks::MOD_INPUT_BIT_OFFSET);
    let mut total_held: usize = 0;
    let mut held_by_mod: Vec<(String, usize)> = Vec::new();

    for &(load_index, pos) in sim_indices {
        let solved_mod = &solved[pos];
        let mod_index = u16::try_from(load_index)
            .ok()
            .filter(|&idx| idx < sim::hooks::BUILTIN_INDEX_BASE)
            .ok_or_else(|| {
                format!(
                    "Profile has more than {} sim mods, cannot assign input mod_index for {}",
                    sim::hooks::BUILTIN_INDEX_BASE,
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
                record::ModInputKind::Action { tag, pause_policy } => {
                    if *pause_policy == record::ActionPausePolicy::RunZeroDt
                        && !pause_actions.contains(&(mod_index, *tag))
                    {
                        pause_actions.push((mod_index, *tag));
                    }
                    ResolvedModInputKind::Action {
                        tag: *tag,
                        pause_policy: *pause_policy,
                    }
                }
                record::ModInputKind::View { .. } => continue,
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
                default_gamepad: spec.default_gamepad.clone(),
                kind,
                channel: spec.channel.clone(),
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

    // Second pass over ALL solved mods (including client-only mods) for
    // `ModInputKind::View`, never touching `sim_mod_index` or `input_ranges`.
    for solved_mod in solved {
        for spec in &solved_mod.manifest.inputs {
            let record::ModInputKind::View { tag } = spec.kind else {
                continue;
            };
            let default_key = (!spec.default_key.is_empty()).then(|| spec.default_key.clone());
            entries.push(ResolvedModInput {
                mod_id: solved_mod.manifest.id.clone(),
                mod_name: solved_mod.manifest.name.clone(),
                mod_index: u16::MAX,
                input_id: spec.id.clone(),
                setting_key: format!("modkey.{}.{}", solved_mod.manifest.id, spec.id),
                name: spec.name.clone(),
                default_key,
                default_gamepad: spec.default_gamepad.clone(),
                kind: ResolvedModInputKind::View { tag },
                channel: spec.channel.clone(),
            });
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

    let sim_modes = resolve_sim_modes(solved, sim_indices)?;
    let component_lifetimes = resolve_component_lifetimes_with_indices(solved, sim_indices);
    Ok(ModInputs {
        entries,
        input_ranges,
        pause_actions,
        sim_modes,
        component_lifetimes,
        component_places: resolve_component_places(solved, sim_indices),
        component_kinds: resolve_component_kinds(solved, sim_indices),
    })
}

/// The `[sim]` sections of `solved`'s sim mods (`sim_indices`, as
/// `resolve_inputs_with_indices` takes them), in `mod_index` order (PR 5.1).
///
/// Each spec's capabilities are the stages of `[sim].replaces` and the
/// client parts of `[client].provides` (`sim::hooks::ModeCaps`).
///
/// At most one active mod may replace a stage or provide a client part. Two
/// mods that are not switchable and share a capability are refused, since
/// both are always active. A mod that is not switchable and a switchable mod
/// that share a capability are refused too, since turning the switchable one
/// on would make two owners. Two switchable mods may share a capability:
/// turning one on turns the other off (`sim::ActiveSimModes`).
pub fn resolve_sim_modes(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Result<Vec<SimModeSpec>, String> {
    let mut specs: Vec<(SimModeSpec, &str)> = Vec::new();
    for &(load_index, pos) in sim_indices {
        let manifest = &solved[pos].manifest;
        let Some(section) = &manifest.sim else {
            continue;
        };
        let mod_index = u16::try_from(load_index)
            .ok()
            .filter(|&idx| idx < sim::hooks::BUILTIN_INDEX_BASE)
            .ok_or_else(|| {
                format!(
                    "Profile has more than {} sim mods, cannot assign a sim mode to {}",
                    sim::hooks::BUILTIN_INDEX_BASE,
                    manifest.id
                )
            })?;
        let named = (section.replaces.iter().map(|stage| stage.as_str()))
            .chain(manifest.client_provides.iter().map(|caps| caps.as_str()));
        let mut caps = ModeCaps::NONE;
        for name in named {
            caps |= ModeCaps::named(name)
                .ok_or_else(|| format!("The sim has no capability named \"{name}\""))?;
        }
        let spec = SimModeSpec {
            mod_index,
            caps,
            ground_nav: section.locomotion_mode == record::LocomotionMode::GroundNav,
            switchable: section.switchable,
        };
        if let Some((other, other_id)) = specs
            .iter()
            .find(|(other, _)| other.overlaps(&spec) && !(other.switchable && spec.switchable))
        {
            let shared = other.caps.common(spec.caps).names().next().unwrap_or("");
            return Err(format!(
                "The mods {other_id} and {} both replace \"{shared}\". Only one active mod may replace a stage or provide a part of the client. Two mods may replace or provide the same one only when both declare `[sim].switchable = true`.",
                manifest.id
            ));
        }
        specs.push((spec, &manifest.id));
    }
    specs.sort_by_key(|(spec, _)| spec.mod_index);
    Ok(specs.into_iter().map(|(spec, _)| spec).collect())
}

/// The most bytes of `all_peers` components that one mod can declare for one kind of entity.
pub const MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY: usize = 32;
/// The most bytes of `all_peers` components that all mods of a profile together can declare for
/// one kind of entity.
pub const MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY: usize = 96;
/// The most bytes of `authority_only` components that all mods of a profile together can declare
/// for one kind of entity.
pub const MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY: usize = 4_096;
/// How many of those bytes each mod can count on. When a profile needs too many bytes, only the
/// mods that declare more than this have to become smaller.
pub const GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD: usize = 512;

/// Resolves all `[components.<id>].mirror` rules of `solved` in load order
/// (PR 4.2 `Stage::ModMirror`), reusing precomputed `sim_indices`.
pub fn resolve_mirrors_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Vec<ComponentMirrorRule> {
    let mut out = Vec::new();
    for &(load_index, pos) in sim_indices {
        let comps = &solved[pos].manifest.components;
        for (to_local, spec) in (0u16..).zip(comps) {
            let Some(mirror) = &spec.mirror else {
                continue;
            };
            if let Some(from_local) = comps
                .iter()
                .position(|c| {
                    c.id == mirror.from && c.sync == record::ModComponentSync::AuthorityOnly
                })
                .and_then(|idx| u16::try_from(idx).ok())
            {
                out.push(ComponentMirrorRule {
                    mod_index: load_index,
                    from_local,
                    to_local,
                    every_ms: mirror.every_ms,
                });
            }
        }
    }
    out
}

/// Resolves all `[components.<id>].mirror` rules of `solved` in load order.
pub fn resolve_mirrors(solved: &[record::SolvedMod]) -> Vec<ComponentMirrorRule> {
    let sim_indices = record::sim_mod_indices(solved);
    resolve_mirrors_with_indices(solved, &sim_indices)
}

/// Resolves `[components.<id>].lifetime` declarations across `solved` keyed by
/// `(sim_mod_index, local_index)` (Phase F).
pub fn resolve_component_lifetimes_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> std::collections::BTreeMap<(u32, u16), ComponentLifetime> {
    let mut out = std::collections::BTreeMap::new();
    for &(load_index, pos) in sim_indices {
        let solved_mod = &solved[pos];
        for (local_index, spec) in (0u16..).zip(&solved_mod.manifest.components) {
            let lifetime = match spec.lifetime {
                record::ModComponentLifetime::Entity => ComponentLifetime::Entity,
                record::ModComponentLifetime::Area => ComponentLifetime::Area,
                record::ModComponentLifetime::Game => ComponentLifetime::Game,
            };
            if lifetime != ComponentLifetime::Entity {
                out.insert((load_index, local_index), lifetime);
            }
        }
    }
    out
}

/// The `[components.<id>].places` declarations across `solved`, by
/// `(sim_mod_index, local_index)`.
fn resolve_component_places(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> std::collections::BTreeMap<(u32, u16), ComponentPlaces> {
    let mut places = std::collections::BTreeMap::new();
    for &(load_index, pos) in sim_indices {
        for (local_index, spec) in (0u16..).zip(&solved[pos].manifest.components) {
            let declared = spec.places.clone().map(ComponentPlaces::At);
            places.extend(declared.map(|at| ((load_index, local_index), at)));
        }
    }
    places
}

/// The `[components.<id>].on` declarations across `solved` that leave out some kind of
/// entity, by `(sim_mod_index, local_index)`.
fn resolve_component_kinds(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> std::collections::BTreeMap<(u32, u16), EntityKinds> {
    let mut all = std::collections::BTreeMap::new();
    for &(load_index, pos) in sim_indices {
        for (local_index, spec) in (0u16..).zip(&solved[pos].manifest.components) {
            let kinds = kinds_of(spec);
            if !kinds.is_all() {
                all.insert((load_index, local_index), kinds);
            }
        }
    }
    all
}

fn kinds_of(spec: &record::ModComponentSpec) -> EntityKinds {
    let kind = |kind: &record::ModComponentKind| match kind {
        record::ModComponentKind::Character => EntityKind::Character,
        record::ModComponentKind::Craft => EntityKind::Craft,
        record::ModComponentKind::Object => EntityKind::Object,
    };
    spec.on.iter().map(kind).collect()
}

/// Resolves all `[components.<id>]` declarations of `solved` in load order and
/// declaration order, enforcing per-mod and total per-character byte limits
/// (Phase 2B.3 / 2B.4).
pub fn resolve_components(
    solved: &[record::SolvedMod],
) -> Result<Vec<ComponentDescriptor>, String> {
    let sim_indices = record::sim_mod_indices(solved);
    resolve_components_with_indices(solved, &sim_indices)
}

/// Like [`resolve_components`], reusing precomputed `sim_indices`
/// (`(sim_mod_index, solved_pos)`) so callers do not rescan mod folders.
pub fn resolve_components_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Result<Vec<ComponentDescriptor>, String> {
    let mut out = Vec::new();
    let mut declared = Vec::new();
    for &(load_index, pos) in sim_indices {
        let manifest = &solved[pos].manifest;
        for (local_index, spec) in (0u16..).zip(&manifest.components) {
            out.push(ComponentDescriptor {
                mod_id: manifest.id.clone(),
                component_id: spec.id.clone(),
                size: match spec.size {
                    record::ModComponentSize::Fixed(n) => ComponentSize::Fixed(n),
                    record::ModComponentSize::Variable(n) => ComponentSize::Variable(n),
                },
                sync: match spec.sync {
                    record::ModComponentSync::AllPeers => ComponentSync::AllPeers,
                    record::ModComponentSync::AuthorityOnly => ComponentSync::AuthorityOnly,
                },
                mod_index: load_index,
                local_index,
            });
        }
        declared.push((manifest.id.as_str(), manifest.components.as_slice()));
    }
    for kind in EntityKind::ALL {
        component_limits(&declared, kind)?;
    }
    Ok(out)
}

/// Checks how many bytes the mods declare for one entity of `kind`. Each mod comes with its
/// components.
fn component_limits(
    mods: &[(&str, &[record::ModComponentSpec])],
    kind: EntityKind,
) -> Result<(), String> {
    let bytes_of = |sync: record::ModComponentSync| -> Vec<(&str, usize)> {
        let of_mod = |specs: &[record::ModComponentSpec]| {
            let counted = specs
                .iter()
                .filter(|spec| spec.sync == sync && kinds_of(spec).has(kind));
            counted.map(record::ModComponentSpec::most_bytes).sum()
        };
        let all = mods.iter().map(|(id, specs)| (*id, of_mod(specs)));
        all.filter(|(_, bytes)| *bytes > 0).collect()
    };
    let total = |of: &[(&str, usize)]| of.iter().map(|(_, bytes)| bytes).sum::<usize>();
    let named = |of: &[(&str, usize)]| {
        let names = of.iter().map(|(id, bytes)| format!("{id} ({bytes} bytes)"));
        names.collect::<Vec<_>>().join(", ")
    };
    let entities = kind.plural();

    let synced = bytes_of(record::ModComponentSync::AllPeers);
    if let Some((id, bytes)) =
        (synced.iter()).find(|(_, bytes)| *bytes > MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY)
    {
        return Err(format!(
            "The mod {id} declares {bytes} bytes of `all_peers` components for {entities}. One mod can have at most {MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY} bytes."
        ));
    }
    if total(&synced) > MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY {
        return Err(format!(
            "The mods declare {} bytes of `all_peers` components for {entities}. All mods together can have at most {MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY} bytes. These mods declare them: {}.",
            total(&synced),
            named(&synced),
        ));
    }

    let kept = bytes_of(record::ModComponentSync::AuthorityOnly);
    if total(&kept) <= MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY {
        return Ok(());
    }
    let mut large = kept.clone();
    large.retain(|(_, bytes)| *bytes > GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD);
    let advice = match large.as_slice() {
        [] => format!(
            "Each of them stays within the {GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD} bytes of a mod, so the profile has too many mods with such components: {}.",
            named(&kept),
        ),
        large => format!(
            "These mods declare more than the {GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD} bytes that every mod can count on, so turn one of them off or make its components smaller: {}.",
            named(large),
        ),
    };
    Err(format!(
        "The mods declare {} bytes of `authority_only` components for {entities}. All mods together can have at most {MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY} bytes. {advice}",
        total(&kept),
    ))
}

/// What `kjk mod check` says about a mod whose components can keep it from loading beside other
/// mods.
pub fn component_warnings(manifest: &record::ModManifest) -> Vec<String> {
    let bytes_for = |kind: EntityKind| {
        let counted = (manifest.components.iter()).filter(|spec| {
            spec.sync == record::ModComponentSync::AuthorityOnly && kinds_of(spec).has(kind)
        });
        counted
            .map(record::ModComponentSpec::most_bytes)
            .sum::<usize>()
    };
    let large = EntityKind::ALL.map(|kind| (kind, bytes_for(kind)));
    let large = large.into_iter();
    large
        .filter(|(_, bytes)| *bytes > GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD)
        .map(|(kind, bytes)| {
            format!(
                "{}: the `authority_only` components for {} have {bytes} bytes. A mod can count on {GUARANTEED_AUTHORITY_ONLY_BYTES_PER_MOD} bytes. A profile with other large mods can refuse this one",
                manifest.id,
                kind.plural(),
            )
        })
        .collect()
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

/// BLAKE3 digest over the `[settings.<key>]` defaults that change the
/// simulation (`sim_relevant`), so that co-op peers whose copies of a mod
/// start with different settings refuse to play together. A setting marked
/// `sim_relevant = false` only changes what a player sees, so it is left
/// out. `None` when no setting changes the simulation, so that a profile
/// without such settings keeps its digest.
pub fn settings_digest(settings: &[ModSettingDefault]) -> Option<[u8; 32]> {
    let mut relevant = settings.iter().filter(|s| s.sim_relevant).peekable();
    relevant.peek()?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-mod-settings-v1\n");
    let text = |hasher: &mut blake3::Hasher, text: &str| {
        hasher.update(&(text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    for s in relevant {
        hasher.update(&s.mod_index.to_le_bytes());
        text(&mut hasher, &s.mod_id);
        text(&mut hasher, &s.key);
        match &s.default {
            SimSettingValue::Bool(b) => hasher.update(&[0, u8::from(*b)]),
            SimSettingValue::Int(i) => hasher.update(&[1]).update(&i.to_le_bytes()),
            SimSettingValue::Float(bits) => hasher.update(&[2]).update(&bits.to_le_bytes()),
            SimSettingValue::String(_) => hasher.update(&[3]),
            SimSettingValue::Choice { index, .. } => {
                hasher.update(&[4]).update(&index.to_le_bytes())
            }
        };
        if let SimSettingValue::String(value) | SimSettingValue::Choice { value, .. } = &s.default {
            text(&mut hasher, value);
        }
        hasher.update(&(s.choices.len() as u64).to_le_bytes());
        for choice in &s.choices {
            text(&mut hasher, choice);
        }
    }
    Some(*hasher.finalize().as_bytes())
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
    /// The mod's `[requires] interfaces`. A module may use only the capabilities named there.
    pub requires: Vec<String>,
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
    let sim_indices = record::sim_mod_indices(solved);
    wasm_mods_with_indices(solved, &sim_indices)
}

/// Like [`wasm_mods`], reusing precomputed `sim_indices` (`(sim_mod_index,
/// solved_pos)`) so callers do not rescan mod folders.
pub fn wasm_mods_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Result<Vec<WasmMod>, String> {
    let mut mods = Vec::new();
    for &(load_index, pos) in sim_indices {
        let solved = &solved[pos];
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
            requires: solved.manifest.requires_interfaces.clone(),
        });
    }
    Ok(mods)
}

/// Deterministic BLAKE3 digest covering every WASM mod's ID, `sim_mod_index`,
/// module bytes digest, `[wasm.hooks]` priorities, `[wasm].rules`, and
/// `[wasm].rows`.
pub fn wasm_meta_digest(mods: &[WasmMod]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-wasm-meta-v1\n");
    for m in mods {
        hasher.update(&(m.id.len() as u64).to_le_bytes());
        hasher.update(m.id.as_bytes());
        hasher.update(&m.load_index.to_le_bytes());
        hasher.update(&m.digest);
        hasher.update(&(m.section.hooks.len() as u64).to_le_bytes());
        for (hook, priority) in &m.section.hooks {
            hasher.update(&(hook.len() as u64).to_le_bytes());
            hasher.update(hook.as_bytes());
            hasher.update(&priority.to_le_bytes());
        }
        hasher.update(&(m.section.rules.len() as u64).to_le_bytes());
        for rule in &m.section.rules {
            hasher.update(&(rule.len() as u64).to_le_bytes());
            hasher.update(rule.as_bytes());
        }
        hasher.update(&(m.section.rows.len() as u64).to_le_bytes());
        for (table, label) in &m.section.rows {
            hasher.update(&(table.len() as u64).to_le_bytes());
            hasher.update(table.as_bytes());
            hasher.update(&(label.len() as u64).to_le_bytes());
            hasher.update(label.as_bytes());
        }
        if let Some(feat) = &m.section.motion_require_feat {
            hasher.update(&[1]);
            hasher.update(&(feat.len() as u64).to_le_bytes());
            hasher.update(feat.as_bytes());
        } else {
            hasher.update(&[0]);
        }
        if let Some(comp) = &m.section.motion_require_component {
            hasher.update(&[1]);
            hasher.update(&(comp.len() as u64).to_le_bytes());
            hasher.update(comp.as_bytes());
        } else {
            hasher.update(&[0]);
        }
    }
    *hasher.finalize().as_bytes()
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
    /// The channels of the actions that work only in a seat (`ModInputs::action_channels`).
    action_channels: std::collections::BTreeMap<(u16, u16), String>,
    sim_modes: Vec<SimModeSpec>,
    components: Vec<ComponentDescriptor>,
    component_lifetimes: std::collections::BTreeMap<(u32, u16), ComponentLifetime>,
    component_places: std::collections::BTreeMap<(u32, u16), ComponentPlaces>,
    component_kinds: std::collections::BTreeMap<(u32, u16), EntityKinds>,
    mirrors: Vec<ComponentMirrorRule>,
    kv_specs: Vec<sim::KvNamespaceSpec>,
    mod_records: Vec<sim::SavedModRecord>,
    mod_ids: std::collections::BTreeMap<u32, String>,
    mod_settings: Vec<ModSettingDefault>,
    mod_feat_rows: std::collections::BTreeMap<u32, Vec<Option<u16>>>,
    motion_require_feat: std::collections::BTreeMap<u32, Option<u16>>,
    motion_require_component: std::collections::BTreeMap<u32, u16>,
    /// The scripts, the events, the services and what works on the campaign.
    interop: CompiledInterop,
    #[cfg(feature = "wasm-mods")]
    modules: Vec<Module>,
}

/// A WASM mod's compiled module and the hooks it offers.
#[cfg(feature = "wasm-mods")]
struct Module {
    load_index: u32,
    hooks: Vec<(String, i32)>,
    compiled: std::sync::Arc<wasm_host::Compiled>,
}

/// The mods in the folders or packed mods `roots`, solved and mounted as a profile with nothing
/// else. The rows of the game's tables are not there. `kjk mod check` tries mods with it.
pub fn opened(
    roots: &[std::path::PathBuf],
    rules: &rules::RuleBook,
) -> Result<ProfileMods, String> {
    let entries = (roots.iter().enumerate())
        .map(|(nth, root)| {
            let manifest = match root.is_file() {
                true => record::ModSource::open(root)?.manifest()?,
                false => record::ModManifest::from_file(&root.join("mod.toml"))?,
            };
            Ok(record::ModEntry {
                manifest,
                root: root.clone(),
                profile_index: Some(nth),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    // Here a mod may need anything that the engine has, also Jedi Academy.
    let game = entries.first().map(|entry| entry.manifest.game);
    let engine = record::EngineInterfaces::new(game, Default::default());
    let solved = record::solve_order(&entries, None, &engine).map_err(|why| why.to_string())?;
    let mods = &solved.mods;
    let indices = record::sim_mod_indices(mods);
    let inputs = resolve_inputs_with_indices(mods, &indices)?;
    let components = resolve_components_with_indices(mods, &indices)?;
    let mirrors = resolve_mirrors_with_indices(mods, &indices);
    let modules = wasm_mods_with_indices(mods, &indices)?;
    let interop = Interop::of(mods, &indices, &components)?;
    hooks_of_full_with_mirrors(
        rules,
        &modules,
        &|_, _| None,
        [7; 32],
        &inputs,
        &components,
        &mirrors,
    )?
    .with_state_metadata(
        resolve_kv_specs(mods, &indices)?,
        saved_mod_records(mods, &indices, &Default::default()),
    )
    .with_interop(interop)
}

impl ProfileMods {
    /// How many WASM mods the profile has.
    pub fn wasm_count(&self) -> usize {
        #[cfg(feature = "wasm-mods")]
        return self.modules.len();
        #[cfg(not(feature = "wasm-mods"))]
        0
    }

    /// Attaches resolved KV namespace specs and sim-affecting save manifest
    /// records to this profile (PR 4.3).
    pub fn with_state_metadata(
        mut self,
        kv_specs: Vec<sim::KvNamespaceSpec>,
        mod_records: Vec<sim::SavedModRecord>,
    ) -> Self {
        self.kv_specs = kv_specs;
        self.mod_records = mod_records;
        self
    }

    /// Compiles the scripts of `interop` and attaches it with its events and services. A mod
    /// whose script and whose module both upgrade its saved values is refused.
    pub fn with_interop(mut self, interop: Interop) -> Result<Self, String> {
        for script in &interop.scripts {
            self.mod_ids
                .entry(script.load_index)
                .or_insert_with(|| script.id.clone());
        }
        self.interop = interop.compiled()?;
        #[cfg(all(feature = "wasm-mods", feature = "script-mods"))]
        for script in &self.interop.scripts {
            let of_module = (self.modules.iter())
                .filter(|module| module.load_index == script.load_index)
                .flat_map(|module| &module.hooks)
                .any(|(hook, _)| hook == sim::hooks::wasm::EXPORT_SAVE_UPGRADE);
            if of_module && script.handle.has_function("on_save_upgrade") {
                return Err(format!(
                    "The mod {} upgrades its saved values both in `on_save_upgrade` of its script and in `kjk_on_save_upgrade` of its module. Only one of them can do it.",
                    script.handle.mod_id()
                ));
            }
        }
        Ok(self)
    }

    /// Attaches resolved `[settings.<key>]` defaults to this profile (PR 5.2).
    pub fn with_mod_settings(mut self, settings: Vec<ModSettingDefault>) -> Self {
        for s in &settings {
            self.mod_ids
                .entry(s.mod_index)
                .or_insert_with(|| s.mod_id.clone());
        }
        self.mod_settings = settings;
        self
    }
}

/// Resolves all `[settings.<key>]` declarations across sim-affecting mods in
/// `solved` using `sim_indices` (PR 5.2).
pub fn resolve_settings_with_indices(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Vec<ModSettingDefault> {
    let mut out = Vec::new();
    for &(load_index, pos) in sim_indices {
        let m = &solved[pos].manifest;
        for spec in &m.settings {
            let default = match &spec.default {
                record::ModSettingValue::Bool(b) => SimSettingValue::Bool(*b),
                record::ModSettingValue::Int(i) => SimSettingValue::Int(*i),
                record::ModSettingValue::Float(bits) => SimSettingValue::Float(*bits),
                record::ModSettingValue::String(s) => SimSettingValue::String(s.clone()),
                record::ModSettingValue::Choice(val) => {
                    let index = spec.choices.iter().position(|c| c == val).unwrap_or(0) as i32;
                    SimSettingValue::Choice {
                        index,
                        value: val.clone(),
                    }
                }
            };
            out.push(ModSettingDefault {
                mod_index: load_index,
                mod_id: m.id.clone(),
                key: spec.key.clone(),
                default,
                choices: spec.choices.clone(),
                sim_relevant: spec.sim_relevant,
            });
        }
    }
    out
}

/// Resolves all `[settings.<key>]` declarations of `solved` in load order (PR 5.2).
pub fn resolve_settings(solved: &[record::SolvedMod]) -> Vec<ModSettingDefault> {
    let sim_indices = record::sim_mod_indices(solved);
    resolve_settings_with_indices(solved, &sim_indices)
}

/// Resolves world-scoped KV namespace specs for every sim-affecting mod in
/// `solved` and validates per-mod and profile-wide byte/key ceilings at mount
/// time (`sim::kv::validate_profile_quotas`, PR 4.3).
pub fn resolve_kv_specs(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
) -> Result<Vec<sim::KvNamespaceSpec>, String> {
    let mut specs = Vec::new();
    for &(_load_index, pos) in sim_indices {
        let solved_mod = &solved[pos];
        let m = &solved_mod.manifest;
        if let Some(kv) = &m.kv {
            specs.push(sim::KvNamespaceSpec {
                mod_id: m.id.clone(),
                max_bytes: kv.max_bytes,
                max_keys: kv.max_keys,
                all_peers_max_bytes: kv.all_peers_max_bytes,
                exported_prefixes: kv.exported_prefixes.clone(),
                schema_version: m.schema_version,
            });
        } else if m.capabilities.kv {
            let mut spec = sim::KvNamespaceSpec::default_for(&m.id);
            spec.schema_version = m.schema_version;
            specs.push(spec);
        }
    }
    sim::kv::validate_profile_quotas(&specs)?;
    Ok(specs)
}

/// Builds the sim-affecting [`sim::SavedModRecord`] list embedded into saves
/// and `meta.json` (client-only mods are excluded, PR 4.3).
pub fn saved_mod_records(
    solved: &[record::SolvedMod],
    sim_indices: &[(u32, usize)],
    mod_digests: &std::collections::BTreeMap<String, [u8; 32]>,
) -> Vec<sim::SavedModRecord> {
    sim_indices
        .iter()
        .map(|&(_load_index, pos)| {
            let m = &solved[pos].manifest;
            let digest = mod_digests.get(&m.id).copied().unwrap_or_else(|| {
                let mut h = blake3::Hasher::new();
                h.update(b"kjk-mod-record-v1\0");
                h.update(m.id.as_bytes());
                h.update(b"\0");
                h.update(m.version.as_bytes());
                h.update(&m.schema_version.to_le_bytes());
                *h.finalize().as_bytes()
            });
            sim::SavedModRecord {
                id: m.id.clone(),
                version: m.version.clone(),
                schema_version: m.schema_version,
                digest,
            }
        })
        .collect()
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

/// Summary statistics produced by [`bench_view_module`] for `kjk mod bench`.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewBenchStats {
    pub frames: usize,
    pub p50_us: f64,
    pub p95_us: f64,
    pub avg_fuel: f64,
    /// The fuel of the most expensive frame.
    pub most_fuel: u64,
}

/// Validates a `[view_wasm]` module's bytes against the client-side view WASM
/// sandbox rules (Phase 3.4a / 3.5). `requires` has the capabilities that the
/// mod's `mod.toml` names.
pub fn checked_view_module(id: &str, bytes: &[u8], requires: &[String]) -> Result<(), String> {
    #[cfg(feature = "wasm-mods")]
    {
        let validated = validated_view(id, bytes, requires)?;
        let host = shared_host()?;
        let compiled =
            wasm_host::CompiledView::compile(host, &validated).map_err(|f| f.to_string())?;
        let config = wasm_host::ViewGuestConfig {
            mod_id: id.to_string(),
            ..Default::default()
        };
        wasm_host::ViewGuest::new(compiled, config).map_err(|f| f.to_string())?;
        Ok(())
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (bytes, requires);
        Err(unsupported(id))
    }
}

/// Benchmarks a `[view_wasm]` module's `kjk_view_frame` execution over `frames`
/// synthetic 40-entity frames after a short warm-up (PR 4.1 `kjk mod bench`).
/// The player sits in a ship that knows of 40 others.
pub fn bench_view_module(id: &str, bytes: &[u8], frames: usize) -> Result<ViewBenchStats, String> {
    #[cfg(feature = "wasm-mods")]
    {
        use std::sync::Arc;
        use std::sync::atomic::AtomicU32;
        use std::time::Instant;

        let validated = wasm_host::validate_view(id, bytes).map_err(|f| f.to_string())?;
        let host = shared_host()?;
        let compiled =
            wasm_host::CompiledView::compile(host, &validated).map_err(|f| f.to_string())?;
        let config = wasm_host::ViewGuestConfig {
            mod_id: id.to_string(),
            allow_look_steer: true,
            ..Default::default()
        };
        let mut guest = wasm_host::ViewGuest::new(compiled, config).map_err(|f| f.to_string())?;

        let mut entities = Vec::with_capacity(40);
        let mut entities_ext = Vec::with_capacity(40);
        for i in 0u32..40 {
            let x = (i % 8) as f32 * 2.0 - 7.0;
            let y = (i / 8) as f32 * 2.0 + 3.0;
            entities.push(sim::hooks::view::ViewEntity {
                id: i + 1,
                flags: if i == 0 {
                    sim::hooks::view::entity_flags::ALIVE
                        | sim::hooks::view::entity_flags::FIGHTER
                        | sim::hooks::view::entity_flags::PARTY
                } else {
                    sim::hooks::view::entity_flags::ALIVE
                        | sim::hooks::view::entity_flags::FIGHTER
                        | sim::hooks::view::entity_flags::HOSTILE
                        | sim::hooks::view::entity_flags::TARGETABLE
                },
                pos: [x, y, 0.0],
                yaw: 0.0,
                hp: 100,
                max_hp: 100,
                fp: 50,
                max_fp: 50,
                anim_id: 0,
                faction: if i == 0 { 1 } else { 2 },
                pad0: 0,
                pad1: 0,
            });
            entities_ext.push(sim::hooks::view::ViewEntityExt {
                id: i + 1,
                aim_pos: [x, y, 1.3],
                velocity: [0.0; 3],
                saber_style: 0,
                saber_lit: 0,
                grounded: 1,
                pad0: 0,
                flags_ext: 0,
                pad1: 0,
            });
        }
        let info = sim::hooks::view::ViewFrameInfo {
            view_ms: 1_000,
            dt_secs: 1.0 / 60.0,
            alpha: 0.5,
            own_entity: 1,
            target_entity: 2,
            entity_count: entities.len() as u32,
            flags: sim::hooks::view::frame_flags::LOOK_STEER_ALLOWED,
        };
        let base_input = wasm_host::ViewFrameInput {
            sim_tick: 100,
            info,
            entities,
            entities_ext,
            view_inputs: sim::hooks::view::ViewInputState {
                camera_pos: [0.0, -4.0, 1.7],
                camera_fov: 75.0,
                viewport_w: 1920.0,
                viewport_h: 1080.0,
                ..Default::default()
            },
            los_checker: Some(Arc::new(|_, _| true)),
            global_los_used: Some(Arc::new(AtomicU32::new(0))),
            vehicles: Some(Arc::new(crate::view_vehicles::Shown::sample(40))),
            ..Default::default()
        };

        let warm = 16usize;
        let measured_frames = frames.max(1);
        for i in 0..warm {
            let mut input = base_input.clone();
            input.sim_tick = 100 + i as u64;
            input.info.view_ms = 1_000 + (i as u64) * 16;
            input.global_los_used = Some(Arc::new(AtomicU32::new(0)));
            match guest.step(Arc::new(input)) {
                wasm_host::ViewStepResult::Ok(_) => {}
                wasm_host::ViewStepResult::Fault(f) => {
                    return Err(format!("view warm-up fault: {f}"));
                }
                wasm_host::ViewStepResult::Disabled => {
                    return Err("view guest disabled during warm-up".to_string());
                }
            }
        }

        let mut times_us = Vec::with_capacity(measured_frames);
        let (mut total_fuel, mut most_fuel) = (0_u64, 0);
        for i in 0..measured_frames {
            let mut input = base_input.clone();
            input.sim_tick = 200 + i as u64;
            input.info.view_ms = 2_000 + (i as u64) * 16;
            input.global_los_used = Some(Arc::new(AtomicU32::new(0)));
            let input = Arc::new(input);
            let t0 = Instant::now();
            match guest.step(input) {
                wasm_host::ViewStepResult::Ok(out) => {
                    times_us.push(t0.elapsed().as_secs_f64() * 1e6);
                    total_fuel = total_fuel.saturating_add(out.fuel_used);
                    most_fuel = out.fuel_used.max(most_fuel);
                }
                wasm_host::ViewStepResult::Fault(f) => {
                    return Err(format!("view bench fault at frame {i}: {f}"));
                }
                wasm_host::ViewStepResult::Disabled => {
                    return Err(format!("view guest disabled at frame {i}"));
                }
            }
        }
        times_us.sort_by(f64::total_cmp);
        let p50_us = times_us[times_us.len() / 2];
        let p95_idx = ((times_us.len() as f64) * 0.95).ceil() as usize;
        let p95_us = times_us[p95_idx.saturating_sub(1).min(times_us.len() - 1)];
        let avg_fuel = total_fuel as f64 / measured_frames as f64;
        Ok(ViewBenchStats {
            frames: measured_frames,
            p50_us,
            p95_us,
            avg_fuel,
            most_fuel,
        })
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (bytes, frames);
        Err(unsupported(id))
    }
}

/// Shared process-wide [`wasm_host::Host`] so sim hooks and client-side view
/// WASM mods reuse a single `wasmtime::Engine` and compiled-module cache.
#[cfg(feature = "wasm-mods")]
pub fn shared_host() -> Result<&'static wasm_host::Host, String> {
    static HOST: std::sync::OnceLock<Result<wasm_host::Host, String>> = std::sync::OnceLock::new();
    match HOST.get_or_init(wasm_host::Host::new) {
        Ok(host) => Ok(host),
        Err(err) => Err(err.clone()),
    }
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
    hooks_of_full_with_mirrors(rules, mods, rows, digest, inputs, components, &[])
}

/// Like [`hooks_of_full`], also carrying resolved `Stage::ModMirror` rules.
pub fn hooks_of_full_with_mirrors(
    rules: &rules::RuleBook,
    mods: &[WasmMod],
    rows: &dyn Fn(&str, &str) -> Option<u16>,
    digest: [u8; 32],
    inputs: &ModInputs,
    components: &[ComponentDescriptor],
    mirrors: &[ComponentMirrorRule],
) -> Result<ProfileMods, String> {
    let input_ranges = inputs.input_ranges.clone();
    let pause_actions = inputs.pause_actions.clone();
    let action_channels = inputs.action_channels();
    let sim_modes = inputs.sim_modes.clone();
    let component_lifetimes = inputs.component_lifetimes.clone();
    let component_places = inputs.component_places.clone();
    let component_kinds = inputs.component_kinds.clone();
    let components = components.to_vec();
    let mirrors = mirrors.to_vec();
    let mut mod_ids = std::collections::BTreeMap::new();
    let mut mod_feat_rows = std::collections::BTreeMap::new();
    let mut motion_require_feat = std::collections::BTreeMap::new();
    let mut motion_require_component = std::collections::BTreeMap::new();
    for wasm in mods {
        mod_ids.insert(wasm.load_index, wasm.id.clone());
        let feat_rows: Vec<Option<u16>> = wasm
            .section
            .rows
            .iter()
            .filter(|(table, _)| table.eq_ignore_ascii_case("feat"))
            .map(|(table, label)| rows(table, label))
            .collect();
        if !feat_rows.is_empty() {
            mod_feat_rows.insert(wasm.load_index, feat_rows);
        }
        if let Some(feat_label) = &wasm.section.motion_require_feat {
            motion_require_feat.insert(wasm.load_index, rows("feat", feat_label));
        }
        if let Some(comp_id) = &wasm.section.motion_require_component
            && let Some(desc) = components.iter().find(|d| {
                d.mod_index == wasm.load_index
                    && d.component_id == *comp_id
                    && d.sync == ComponentSync::AllPeers
            })
        {
            motion_require_component.insert(wasm.load_index, desc.local_index);
        }
    }
    #[cfg(feature = "wasm-mods")]
    {
        let mut modules = Vec::new();
        if mods.is_empty() {
            return Ok(ProfileMods {
                digest,
                input_ranges,
                pause_actions,
                action_channels,
                sim_modes,
                components,
                component_lifetimes,
                component_places,
                component_kinds,
                mirrors,
                kv_specs: Vec::new(),
                mod_records: Vec::new(),
                mod_ids,
                mod_settings: Vec::new(),
                mod_feat_rows,
                motion_require_feat,
                motion_require_component,
                interop: CompiledInterop::default(),
                modules,
            });
        }
        let host = shared_host()?;
        for wasm in mods {
            let validated = validated(&wasm.id, &wasm.bytes, &wasm.section, &wasm.requires)?;
            let numbers = init_numbers(wasm, rules, rows);
            let compiled = wasm_host::Compiled::new(host, &validated, &numbers)
                .and_then(|compiled| compiled.guest().map(|_| compiled))
                .map_err(|fault| fault.to_string())?;
            modules.push(Module {
                load_index: wasm.load_index,
                hooks: wasm.section.hooks.clone(),
                compiled: std::sync::Arc::new(compiled),
            });
        }
        Ok(ProfileMods {
            digest,
            input_ranges,
            pause_actions,
            action_channels,
            sim_modes,
            components,
            component_lifetimes,
            component_places,
            component_kinds,
            mirrors,
            kv_specs: Vec::new(),
            mod_records: Vec::new(),
            mod_ids,
            mod_settings: Vec::new(),
            mod_feat_rows,
            motion_require_feat,
            motion_require_component,
            interop: CompiledInterop::default(),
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
                action_channels,
                sim_modes,
                components,
                component_lifetimes,
                component_places,
                component_kinds,
                mirrors,
                kv_specs: Vec::new(),
                mod_records: Vec::new(),
                mod_ids,
                mod_settings: Vec::new(),
                mod_feat_rows,
                motion_require_feat,
                motion_require_component,
                interop: CompiledInterop::default(),
            }),
        }
    }
}

#[cfg(feature = "wasm-mods")]
impl ProfileMods {
    /// Registers the services of `module` in `hub`. They run in a guest of their own, because
    /// another mod can ask them while the module's hooks run.
    fn provide(
        &self,
        module: &Module,
        meter: &Arc<sim_core::costs::Meter>,
        hub: &wasm_host::RpcHub,
    ) {
        use sim::hooks::wasm::EXPORT_SERVICE_CALL;
        if !(module.hooks.iter()).any(|(export, _)| export == EXPORT_SERVICE_CALL) {
            return;
        }
        let provided = self.interop.services.iter();
        for (interface, _) in provided.filter(|(_, index)| **index == module.load_index) {
            let (meter, own) = (Arc::clone(meter), Some(hub.clone()));
            let mod_index = module.load_index;
            match wasm_host::WasmServiceProvider::metered(mod_index, &module.compiled, meter, own) {
                Ok(provider) => hub.register(interface.as_str(), Box::new(provider)),
                Err(fault) => eprintln!("{fault}. The mod's service {interface} is left out."),
            }
        }
    }

    /// Mounts the system of `module` and its hooks for characters, for prices, for hits on
    /// vehicles, for parts of vehicles and for the plans of AI pilots. The modules come in their load order, and so do
    /// the systems and the hooks.
    fn work(&self, module: &Module, handle: &wasm_host::GuestHandle, hooks: &mut Hooks) {
        let mod_index = module.load_index;
        let mod_id = module.compiled.mod_id().to_string();
        let has = |name: &str| module.hooks.iter().any(|(export, _)| export == name);
        if has(mod_abi::campaign::EXPORT_PRICE_QUOTE) {
            hooks.prices.push(sim_core::prices::PriceSource {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(wasm_host::WasmPrices::new(handle.clone(), mod_index)),
            });
        }
        if has(mod_abi::vehicle::EXPORT_CRAFT_DAMAGE) {
            hooks.craft_damage.push(sim_core::craft::ModHook {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(wasm_host::WasmCraftDamage::new(handle.clone(), mod_index)),
            });
        }
        if has(mod_abi::vehicle::EXPORT_PART_TICK) {
            hooks.craft_parts.push(sim_core::craft::ModHook {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(wasm_host::WasmParts::new(handle.clone(), mod_index)),
            });
        }
        if has(mod_abi::pilots::EXPORT_PILOT_PLAN) {
            hooks.craft_planners.push(sim_core::craft::ModHook {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(wasm_host::WasmPlans::new(handle.clone(), mod_index)),
            });
        }
        let actors = self.interop.campaign.actors.get(&mod_index);
        if let Some(components) = actors.filter(|_| has(mod_abi::interact::EXPORT_ACTOR_TICK)) {
            let hook = wasm_host::WasmActors::new(handle.clone(), mod_index, components.clone());
            hooks.actors.push(sim_core::craft::ModHook {
                mod_index,
                mod_id: mod_id.clone(),
                hook: Arc::new(hook),
            });
        }
        let Some(system) = self.interop.campaign.systems.get(&mod_index) else {
            return;
        };
        let Some(cadence) = sim_core::systems::Cadence::named(&system.cadence) else {
            return;
        };
        hooks.systems.push(sim_core::systems::System {
            mod_index,
            mod_id,
            cadence,
            run_in_dialogue: system.run_in_dialogue,
            on_time_advance: system.on_time_advance,
            hook: Arc::new(wasm_host::WasmSystem::new(handle.clone(), mod_index)),
        });
    }

    /// Subscribes `kjk_on_event` of `module` to the events of the mod, and mounts
    /// `kjk_on_save_upgrade`.
    fn listen(&self, module: &Module, handle: &wasm_host::GuestHandle, hooks: &mut Hooks) {
        use sim::hooks::wasm::{EXPORT_ON_EVENT, EXPORT_SAVE_UPGRADE};
        let mod_index = module.load_index;
        let mod_id = module.compiled.mod_id();
        for (export, priority) in &module.hooks {
            if export == EXPORT_SAVE_UPGRADE {
                let hook = wasm_host::WasmSaveUpgrade::new(handle.clone(), mod_index);
                (hooks.save_upgrades).insert(mod_index, (mod_id.to_string(), Box::new(hook)));
            }
            let Some(subscribed) =
                (self.interop.events.get(&mod_index)).filter(|_| export == EXPORT_ON_EVENT)
            else {
                continue;
            };
            // The entries of a script of the same mod start at 0.
            for (nth, (topic, _)) in subscribed.0.iter().enumerate() {
                let hook = wasm_host::WasmEvents::new(
                    handle.clone(),
                    mod_index,
                    Arc::clone(subscribed),
                    nth,
                );
                hooks.event_hooks.push(sim_core::events::EventSubscription {
                    key: HookKey {
                        priority: *priority,
                        mod_index,
                        entry: MODULE_ENTRY + nth as u32,
                    },
                    mod_id: mod_id.to_string(),
                    topic_filter: topic.clone(),
                    hook: Box::new(hook),
                });
            }
        }
    }
}

/// `HookKey::entry` of the first event subscription of a module.
#[cfg(feature = "wasm-mods")]
const MODULE_ENTRY: u32 = 1 << 16;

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
            action_channels: self.action_channels.clone(),
            sim_modes: self.sim_modes.clone(),
            components: self.components.clone(),
            component_lifetimes: self.component_lifetimes.clone(),
            component_places: self.component_places.clone(),
            component_kinds: self.component_kinds.clone(),
            mirrors: self.mirrors.clone(),
            kv_specs: self.kv_specs.clone(),
            mod_records: self.mod_records.clone(),
            mod_ids: self.mod_ids.clone(),
            mod_settings: self.mod_settings.clone(),
            mod_feat_rows: self.mod_feat_rows.clone(),
            motion_require_feat: self.motion_require_feat.clone(),
            motion_require_component: self.motion_require_component.clone(),
            table_specs: self.interop.campaign.tables.clone(),
            encounters: self.interop.campaign.encounters.clone(),
            vehicle_removers: self.interop.vehicle_removers.clone(),
            session: self.session(),
            ..Default::default()
        };
        #[cfg(feature = "wasm-mods")]
        let hub = hooks.services.clone();
        #[cfg(feature = "wasm-mods")]
        for module in &self.modules {
            if module.hooks.is_empty() {
                continue;
            }
            let meter = Arc::clone(hooks.costs.entry(module.load_index).or_default());
            self.provide(module, &meter, &hub);
            let handle = match module.compiled.guest() {
                Ok(mut guest) => {
                    guest.set_hub(hub.clone());
                    wasm_host::GuestHandle::metered(guest, meter)
                }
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
            self.listen(module, &handle, &mut hooks);
            self.work(module, &handle, &mut hooks);
        }
        #[cfg(feature = "script-mods")]
        crate::mod_scripts::mount(
            &self.interop,
            &mut hooks,
            #[cfg(feature = "wasm-mods")]
            &hub,
        );
        hooks
    }

    fn one_area(&self) -> &[String] {
        &self.interop.campaign.one_area
    }

    fn combat_modes(&self) -> combat_api::CombatModeRegistry {
        #[cfg(feature = "wasm-mods")]
        {
            use sim::hooks::wasm::{EXPORT_COMBAT_TICK, EXPORT_ON_MODE_CHANGE};
            let mut builder = combat_api::CombatModeRegistry::builder();
            for module in &self.modules {
                let tick_priority = module
                    .hooks
                    .iter()
                    .find(|(export, _)| export == EXPORT_COMBAT_TICK)
                    .map(|(_, priority)| *priority);
                let mode_change_priority = module
                    .hooks
                    .iter()
                    .find(|(export, _)| export == EXPORT_ON_MODE_CHANGE)
                    .map(|(_, priority)| *priority);
                if tick_priority.is_none() && mode_change_priority.is_none() {
                    continue;
                }
                let mod_index = module.load_index;
                let id = self
                    .mod_ids
                    .get(&mod_index)
                    .cloned()
                    .unwrap_or_else(|| format!("wasm.mod.{mod_index}"));
                let version = self
                    .mod_records
                    .iter()
                    .find(|record| record.id == id)
                    .map_or_else(String::new, |record| record.version.clone());
                let mut description = combat_api::ModeDescription::new(id, version);
                if let Some(spec) = self
                    .sim_modes
                    .iter()
                    .find(|spec| u32::from(spec.mod_index) == mod_index)
                {
                    description = description
                        .with_caps(spec.caps)
                        .with_ground_nav(spec.ground_nav)
                        .with_switchable(spec.switchable);
                }
                let priority = match (tick_priority, mode_change_priority) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) => a,
                    (None, Some(b)) => b,
                    (None, None) => 0,
                };
                let key = HookKey {
                    priority,
                    mod_index,
                    entry: 0,
                };
                let _ = builder.register(key, description);
            }
            builder.build()
        }
        #[cfg(not(feature = "wasm-mods"))]
        {
            combat_api::CombatModeRegistry::new()
        }
    }

    fn session(&self) -> sim_core::campaign::SessionRules {
        let session = self.interop.campaign.session.as_ref();
        session.map_or_else(Default::default, |(_, rules)| *rules)
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }

    fn pause_actions(&self) -> &[(u16, u16)] {
        &self.pause_actions
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.sim_modes
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.components
    }

    fn mirrors(&self) -> &[ComponentMirrorRule] {
        &self.mirrors
    }

    fn kv_specs(&self) -> &[sim::KvNamespaceSpec] {
        &self.kv_specs
    }

    fn mod_records(&self) -> &[sim::SavedModRecord] {
        &self.mod_records
    }

    fn mod_settings(&self) -> &[ModSettingDefault] {
        &self.mod_settings
    }
}

/// Puts the adapter of `handle`'s hook function `export` into its list of
/// `hooks` at `key`. `hooks_of` checked that the module exports it, and a
/// mod's hooks of one kind have one key, so neither step can fail.
#[cfg(feature = "wasm-mods")]
fn insert(hooks: &mut Hooks, key: HookKey, export: &str, handle: &wasm_host::GuestHandle) {
    use mod_abi::campaign::{EXPORT_PRICE_QUOTE, EXPORT_SYSTEM_TICK, EXPORT_TIME_ADVANCE};
    use sim::hooks::wasm::{
        EXPORT_ACTION, EXPORT_COMBAT_TICK, EXPORT_COMPONENT_TICK, EXPORT_DAMAGE, EXPORT_MOVE_TICK,
        EXPORT_ON_EVENT, EXPORT_ON_MODE_CHANGE, EXPORT_POWER, EXPORT_SABER_MOVE,
        EXPORT_SAVE_UPGRADE, EXPORT_SERVICE_CALL, EXPORT_STATUS, EXPORT_TACTIC,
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
        EXPORT_ACTION => wasm_host::WasmModAction::with_mod_index(handle, key.mod_index)
            .ok()
            .map(|hook| hooks.action.insert(key, Box::new(hook))),
        EXPORT_COMPONENT_TICK => wasm_host::WasmComponentTick::new(handle)
            .ok()
            .map(|hook| hooks.component_tick.insert(key, Box::new(hook))),
        EXPORT_MOVE_TICK => wasm_host::WasmMotionHook::new(handle)
            .ok()
            .map(|hook| hooks.motion.insert(key, Box::new(hook))),
        EXPORT_COMBAT_TICK => wasm_host::WasmCombatTick::new(handle, key.mod_index)
            .ok()
            .map(|hook| hooks.combat_tick.insert(key, Box::new(hook))),
        EXPORT_ON_MODE_CHANGE => wasm_host::WasmModeChange::new(handle, key.mod_index)
            .ok()
            .map(|hook| hooks.mode_change.insert(key, Box::new(hook))),
        // `ProfileMods::provide`, `ProfileMods::listen` and `ProfileMods::work` mount these.
        EXPORT_ON_EVENT | EXPORT_SAVE_UPGRADE | EXPORT_SERVICE_CALL => Some(Ok(())),
        EXPORT_SYSTEM_TICK | EXPORT_TIME_ADVANCE | EXPORT_PRICE_QUOTE => Some(Ok(())),
        mod_abi::interact::EXPORT_ACTOR_TICK => Some(Ok(())),
        mod_abi::vehicle::EXPORT_CRAFT_DAMAGE | mod_abi::vehicle::EXPORT_PART_TICK => Some(Ok(())),
        mod_abi::pilots::EXPORT_PILOT_PLAN => Some(Ok(())),
        // What `mod_plugins::Plugins` adds to the catalogues calls these.
        mod_abi::vehicle::EXPORT_HANDLING
        | mod_abi::pilots::EXPORT_PILOT_DECIDE
        | mod_abi::pilots::EXPORT_TURRET_CHOOSE
        | mod_abi::pilots::EXPORT_MISSILE_GUIDE
        | mod_abi::providers::EXPORT_SPACE_SENSORS
        | mod_abi::providers::EXPORT_SPACE_DETAIL
        | mod_abi::providers::EXPORT_SPACE_TRAVEL
        | mod_abi::providers::EXPORT_SPACE_PRICES
        | mod_abi::providers::EXPORT_SPACE_TRADE
        | mod_abi::providers::EXPORT_SPACE_ENCOUNTER
        | mod_abi::providers::EXPORT_SPACE_GENERATE => Some(Ok(())),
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
    requires: &[String],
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
    all_named(id, validated.capabilities(), requires)?;
    Ok(validated)
}

/// Refuses a module that uses a capability which the mod's `mod.toml` does not name.
#[cfg(feature = "wasm-mods")]
fn all_named(id: &str, used: &[&'static str], requires: &[String]) -> Result<(), String> {
    let is_required = |name: &&&str| requires.iter().any(|of| of == **name);
    let unnamed: Vec<String> = (used.iter().filter(|of| !is_required(of)))
        .map(|name| format!("`{name}`"))
        .collect();
    let word = match unnamed.len() {
        0 => return Ok(()),
        1 => "capability",
        _ => "capabilities",
    };
    Err(format!(
        "The module of the mod {id} uses the {word} {}. Name every capability that it uses in `interfaces` under `[requires]` in the mod's `mod.toml`.",
        unnamed.join(" and ")
    ))
}

/// The view module `bytes` of the mod `id`, checked with `wasm_host::validate_view`. `requires` has
/// the capabilities that the mod's `mod.toml` names, and the module may use no others.
#[cfg(feature = "wasm-mods")]
pub fn validated_view(
    id: &str,
    bytes: &[u8],
    requires: &[String],
) -> Result<wasm_host::ValidatedView, String> {
    let validated = wasm_host::validate_view(id, bytes).map_err(|fault| fault.to_string())?;
    all_named(id, validated.capabilities(), requires)?;
    Ok(validated)
}

/// The hook functions that the module `bytes` of the mod `id` exports, for
/// `kjk mod check` (`validated`). A build without the feature `wasm-mods`
/// refuses every module.
pub fn checked_module(
    id: &str,
    bytes: &[u8],
    section: &record::WasmSection,
    requires: &[String],
) -> Result<Vec<String>, String> {
    #[cfg(feature = "wasm-mods")]
    {
        let validated = validated(id, bytes, section, requires)?;
        Ok(validated
            .hooks()
            .iter()
            .map(|hook| hook.to_string())
            .collect())
    }
    #[cfg(not(feature = "wasm-mods"))]
    {
        let _ = (bytes, section, requires);
        Err(unsupported(id))
    }
}
