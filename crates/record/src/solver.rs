//! Deterministic Kahn topological load-order solver for `ModManifest` entries.
//!
//! Uses the player's declared profile layer order (`profile_index`) as the
//! primary tie-breaker so independent mods honor player load order, falling
//! back to `manifest.id` only when `profile_index` is absent.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fmt;
use std::path::PathBuf;

use vfs::Game;
use vfs::profile::JediAcademy;

use crate::engine::{EngineInterfaces, is_engine_interface, needs_jedi_academy};
use crate::manifest::ModManifest;

/// The mod that provides each interface of `mods`, the mods of a profile in their load order.
/// `solve_order` has checked that a second provider overrides the first one, and it is loaded
/// after it.
pub fn providers(mods: &[SolvedMod]) -> BTreeMap<String, String> {
    let provided = mods.iter().flat_map(|solved| {
        let id = &solved.manifest.id;
        (solved.manifest.provides.iter()).map(move |of| (of.interface.clone(), id.clone()))
    });
    provided.collect()
}

/// Unsolved mod input to [`solve_order`].
#[derive(Clone, Debug)]
pub struct ModEntry {
    pub manifest: ModManifest,
    pub root: PathBuf,
    /// Position of this mod in the player's active profile (`None` outside a profile).
    pub profile_index: Option<usize>,
}

/// One resolved mod in final deterministic load order (lowest to highest precedence).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolvedMod {
    pub manifest: ModManifest,
    pub root: PathBuf,
    pub profile_index: Option<usize>,
}

/// Result of [`solve_order`]: mods ordered from lowest to highest precedence,
/// plus the resolved interface provider map (`<ns>.<name>@<major>` -> `mod_id`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SolvedOrder {
    pub mods: Vec<SolvedMod>,
    /// Resolved service interface providers (`interface -> provider mod_id`, PR 4.5).
    pub services: BTreeMap<String, String>,
}

impl SolvedOrder {
    /// Deterministic BLAKE3 digest of all resolved service providers for
    /// multiplayer handshake agreement (`services_digest`, PR 4.5).
    pub fn services_digest(&self) -> [u8; 32] {
        let version_by_id: BTreeMap<&str, &str> = self
            .mods
            .iter()
            .map(|m| (m.manifest.id.as_str(), m.manifest.version.as_str()))
            .collect();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-services-v1\0");
        hasher.update(&(self.services.len() as u32).to_le_bytes());
        for (iface, provider_id) in &self.services {
            hasher.update(&(iface.len() as u32).to_le_bytes());
            hasher.update(iface.as_bytes());
            hasher.update(&(provider_id.len() as u32).to_le_bytes());
            hasher.update(provider_id.as_bytes());
            let ver = version_by_id
                .get(provider_id.as_str())
                .copied()
                .unwrap_or("");
            hasher.update(&(ver.len() as u32).to_le_bytes());
            hasher.update(ver.as_bytes());
        }
        *hasher.finalize().as_bytes()
    }
}

/// Errors produced while solving mod dependencies and ordering constraints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolveError {
    DuplicateMod(String),
    WrongGame {
        mod_id: String,
        found: Game,
        expected: Game,
    },
    MissingDependency {
        mod_id: String,
        requires: String,
    },
    MissingInterface {
        mod_id: String,
        interface: String,
    },
    DuplicateProvider {
        interface: String,
        mod_a: String,
        mod_b: String,
    },
    NonOverridableInterface {
        interface: String,
        provider: String,
        overrider: String,
    },
    /// The mod provides or replaces an interface that only the engine
    /// provides.
    EngineInterface {
        mod_id: String,
        interface: String,
    },
    /// The mod needs Jedi Academy, or it requires a mod that does, and
    /// Jedi Academy is off or missing.
    NeedsJediAcademy {
        mod_id: String,
        jedi_academy: JediAcademy,
    },
    Conflict {
        mod_a: String,
        mod_b: String,
    },
    /// Two mods replace the same stage of the simulation or provide the same
    /// part of the client, and at least one of them cannot be switched off
    /// in the game. `later` loads after `earlier`.
    SameStage {
        stage: &'static str,
        earlier: String,
        later: String,
    },
    Cycle(Vec<String>),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SolveError::DuplicateMod(id) => write!(f, "duplicate mod id {id:?} in active layers"),
            SolveError::WrongGame {
                mod_id,
                found,
                expected,
            } => write!(
                f,
                "mod {mod_id:?} targets game {}, expected {}",
                found.key(),
                expected.key()
            ),
            SolveError::MissingDependency { mod_id, requires } => {
                write!(f, "mod {mod_id:?} requires missing mod {requires:?}")
            }
            SolveError::MissingInterface { mod_id, interface } => {
                write!(f, "mod {mod_id:?} requires missing interface {interface:?}")
            }
            SolveError::DuplicateProvider {
                interface,
                mod_a,
                mod_b,
            } => write!(
                f,
                "interface {interface:?} is provided by both {mod_a:?} and {mod_b:?} without an explicit override"
            ),
            SolveError::NonOverridableInterface {
                interface,
                provider,
                overrider,
            } => write!(
                f,
                "mod {overrider:?} tries to override interface {interface:?}, but provider {provider:?} did not declare `overridable = true`"
            ),
            SolveError::EngineInterface { mod_id, interface } => write!(
                f,
                "mod {mod_id:?} provides or overrides interface {interface:?}, which only kjk itself provides"
            ),
            SolveError::NeedsJediAcademy {
                mod_id,
                jedi_academy,
            } => f.write_str(&jedi_academy.pause_reason(mod_id)),
            SolveError::Conflict { mod_a, mod_b } => {
                write!(f, "mod {mod_a:?} conflicts with active mod {mod_b:?}")
            }
            SolveError::SameStage {
                stage,
                earlier,
                later,
            } => write!(
                f,
                "mods {earlier:?} and {later:?} both replace {stage:?}, and only one active mod may"
            ),
            SolveError::Cycle(cycle) => {
                write!(
                    f,
                    "cyclic mod load-order constraints: {}",
                    cycle.join(" -> ")
                )
            }
        }
    }
}

impl std::error::Error for SolveError {}

impl SolveError {
    /// The mod manager's stable issue code for this error (plan section
    /// 8.2). Two mods with the same ID count as a declared conflict.
    pub fn code(&self) -> &'static str {
        match self {
            SolveError::WrongGame { .. } => "M101",
            SolveError::MissingDependency { .. } => "M102",
            SolveError::MissingInterface { .. } | SolveError::NeedsJediAcademy { .. } => "M103",
            SolveError::Conflict { .. } | SolveError::DuplicateMod(_) => "M104",
            SolveError::Cycle(_) => "M105",
            SolveError::DuplicateProvider { .. }
            | SolveError::NonOverridableInterface { .. }
            | SolveError::EngineInterface { .. } => "M106",
            SolveError::SameStage { .. } => "M108",
        }
    }

    /// The position in `entries` of the mod that the error pauses, or
    /// `None` for a cycle, which pauses no mod. Of two mods, the error
    /// pauses the one that comes later in `entries`.
    fn culprit(&self, entries: &[ModEntry]) -> Option<usize> {
        let last = |id: &str| entries.iter().rposition(|entry| entry.manifest.id == id);
        match self {
            // A mod for this game can have the same ID, and it stays.
            SolveError::WrongGame { mod_id, found, .. } => (entries.iter())
                .rposition(|entry| entry.manifest.id == *mod_id && entry.manifest.game == *found),
            SolveError::MissingDependency { mod_id, .. }
            | SolveError::MissingInterface { mod_id, .. }
            | SolveError::EngineInterface { mod_id, .. }
            | SolveError::NeedsJediAcademy { mod_id, .. } => last(mod_id),
            SolveError::DuplicateMod(id) => last(id),
            // A mod that loads later is never one that the earlier mod
            // requires.
            SolveError::SameStage { later, .. } => last(later),
            SolveError::Conflict { mod_a, mod_b }
            | SolveError::DuplicateProvider { mod_a, mod_b, .. }
            | SolveError::NonOverridableInterface {
                provider: mod_a,
                overrider: mod_b,
                ..
            } => last(mod_a).max(last(mod_b)),
            SolveError::Cycle(_) => None,
        }
    }
}

/// A problem that [`solve_order_pausing`] worked around.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolvePause {
    /// The position in `entries` of the mod that the solve left out. It is
    /// `None` for a cycle of load-order rules, where the solve left out the
    /// rules between the mods of the cycle instead and kept every mod.
    pub entry: Option<usize>,
    pub error: SolveError,
}

/// Like [`solve_order`], but a problem pauses one mod instead of failing
/// the whole solve, and the solve then runs again without it. A mod that
/// targets the other game, misses a dependency or an interface, or clashes
/// with an earlier mod is paused. Load-order rules that form a cycle are
/// left out, and every mod of the cycle stays. A cycle that comes from
/// requirements, which cannot be left out, pauses the last mod of the cycle
/// in `entries`. Of two mods that replace the same stage, the one that loads
/// later is paused.
///
/// While Jedi Academy is off or missing, each mod that needs it is paused
/// first, and so is each mod that requires one of those. A mod that waits for
/// Jedi Academy therefore never pauses another mod that conflicts with it.
/// The answer lists each pause in the order the solve found them.
pub fn solve_order_pausing(
    entries: &[ModEntry],
    expected_game: Option<Game>,
    engine: &EngineInterfaces,
) -> (SolvedOrder, Vec<SolvePause>) {
    let mut kept: Vec<Option<ModEntry>> = entries.iter().cloned().map(Some).collect();
    let mut pauses = Vec::new();
    for index in waiting_for_jedi_academy(entries, expected_game, engine) {
        kept[index] = None;
        pauses.push(SolvePause {
            entry: Some(index),
            error: SolveError::NeedsJediAcademy {
                mod_id: entries[index].manifest.id.clone(),
                jedi_academy: engine.jedi_academy(),
            },
        });
    }
    loop {
        let (positions, active): (Vec<usize>, Vec<ModEntry>) = (kept.iter().enumerate())
            .filter_map(|(index, entry)| Some((index, entry.clone()?)))
            .unzip();
        let solved = solve_order(&active, expected_game, engine)
            .and_then(|solved| same_stage(&solved.mods).map_or(Ok(solved), Err));
        let error = match solved {
            Ok(solved) => return (solved, pauses),
            Err(error) => error,
        };
        let culprit = error.culprit(&active).map(|index| positions[index]);
        match (&error, culprit) {
            (SolveError::Cycle(cycle), _) => {
                let members: BTreeSet<&str> = cycle.iter().map(String::as_str).collect();
                let mut cleared = false;
                for entry in kept.iter_mut().flatten() {
                    if members.contains(entry.manifest.id.as_str()) {
                        let manifest = &mut entry.manifest;
                        for rules in [
                            &mut manifest.after,
                            &mut manifest.before,
                            &mut manifest.optional_after,
                        ] {
                            let before = rules.len();
                            rules.retain(|id| !members.contains(id.as_str()));
                            cleared |= rules.len() != before;
                        }
                    }
                }
                // A requirement cannot be left out, so the last mod of
                // the cycle is paused instead.
                let paused = (!cleared)
                    .then(|| {
                        kept.iter().rposition(|entry| {
                            entry
                                .as_ref()
                                .is_some_and(|entry| members.contains(entry.manifest.id.as_str()))
                        })
                    })
                    .flatten();
                if let Some(index) = paused {
                    kept[index] = None;
                }
                let stuck = !cleared && paused.is_none();
                pauses.push(SolvePause {
                    entry: paused,
                    error,
                });
                if stuck {
                    return (SolvedOrder::default(), pauses);
                }
            }
            (_, Some(index)) => {
                kept[index] = None;
                pauses.push(SolvePause {
                    entry: Some(index),
                    error,
                });
            }
            (_, None) => {
                pauses.push(SolvePause { entry: None, error });
                return (SolvedOrder::default(), pauses);
            }
        }
    }
}

/// The positions in `entries` of the mods that cannot load because Jedi
/// Academy is off or missing: first each mod that needs it, then each mod
/// that requires one of those. A mod for another game than `expected_game`
/// is left out, because turning Jedi Academy on would not help it.
fn waiting_for_jedi_academy(
    entries: &[ModEntry],
    expected_game: Option<Game>,
    engine: &EngineInterfaces,
) -> Vec<usize> {
    let mut waiting = Vec::new();
    if engine.jedi_academy().is_on() {
        return waiting;
    }
    let fits = |entry: &ModEntry| {
        let manifest = &entry.manifest;
        expected_game.is_none_or(|game| manifest.game == game || manifest.other_game == Some(game))
    };
    loop {
        // Only the engine answers a requirement of one of its own
        // interfaces. A mod that says it provides one pauses with `M106`.
        let provides = |index: usize, interface: &str| {
            let provided = &entries[index].manifest.provides;
            !is_engine_interface(interface)
                && provided.iter().any(|known| known.interface == interface)
        };
        // Whether only a mod that waits already answers a requirement. A mod
        // for the other game answers nothing.
        let only_waiting = |answers: &dyn Fn(usize) -> bool| {
            let others = |index: usize| !waiting.contains(&index) && fits(&entries[index]);
            waiting.iter().any(|&index| answers(index))
                && !(0..entries.len()).any(|index| others(index) && answers(index))
        };
        let next: Vec<usize> = (entries.iter().enumerate())
            .filter(|(index, entry)| !waiting.contains(index) && fits(entry))
            .filter(|(_, entry)| {
                let manifest = &entry.manifest;
                (manifest.requires_interfaces.iter()).any(|interface| {
                    needs_jedi_academy(interface)
                        || only_waiting(&|index| provides(index, interface))
                }) || (manifest.requires_mods.iter().chain(&manifest.after))
                    .any(|id| only_waiting(&|index| entries[index].manifest.id == *id))
            })
            .map(|(index, _)| index)
            .collect();
        if next.is_empty() {
            return waiting;
        }
        waiting.extend(next);
    }
}

/// The first two mods of `solved`, in load order, that replace the same
/// stage of the simulation or provide the same part of the client. Two mods
/// that both have `[sim].switchable = true` may, because the game turns one
/// off when it turns the other on.
fn same_stage(solved: &[SolvedMod]) -> Option<SolveError> {
    let parts = |manifest: &ModManifest| -> Vec<&'static str> {
        let stages = (manifest.sim.iter())
            .flat_map(|sim| &sim.replaces)
            .map(|stage| stage.as_str());
        stages
            .chain(manifest.client_provides.iter().map(|part| part.as_str()))
            .collect()
    };
    let modes: Vec<(&ModManifest, bool, Vec<&'static str>)> = (solved.iter())
        .filter_map(|solved| {
            let manifest = &solved.manifest;
            let sim = manifest.sim.as_ref()?;
            Some((manifest, sim.switchable, parts(manifest)))
        })
        .collect();
    modes
        .iter()
        .enumerate()
        .find_map(|(at, (later, switchable, has))| {
            modes[..at].iter().find_map(|(earlier, other, had)| {
                let stage = had.iter().find(|stage| has.contains(stage))?;
                (!(*switchable && *other)).then(|| SolveError::SameStage {
                    stage,
                    earlier: earlier.id.clone(),
                    later: later.id.clone(),
                })
            })
        })
}

/// Solves deterministic mod load order across `entries`. `engine` lists the
/// interfaces that the engine itself provides. They answer a mod's
/// requirement, and they never change the order.
///
/// Edge direction `u -> v` means `u` loads before `v` (so `v` overrides `u` on conflict).
pub fn solve_order(
    entries: &[ModEntry],
    expected_game: Option<Game>,
    engine: &EngineInterfaces,
) -> Result<SolvedOrder, SolveError> {
    if entries.is_empty() {
        return Ok(SolvedOrder::default());
    }

    let mut by_id: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        if let Some(expected) = expected_game
            && entry.manifest.game != expected
            && entry.manifest.other_game != Some(expected)
        {
            return Err(SolveError::WrongGame {
                mod_id: entry.manifest.id.clone(),
                found: entry.manifest.game,
                expected,
            });
        }
        if by_id.insert(entry.manifest.id.as_str(), idx).is_some() {
            return Err(SolveError::DuplicateMod(entry.manifest.id.clone()));
        }
    }

    let n = entries.len();
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();

    // Pass 1 (Interface DAG): resolve service interface providers & overrides.
    // Every interface has either a single base provider or one base provider with
    // `overridable = true` superseded by an explicit `[mod].overrides` provider
    // (which loads AFTER the base provider).
    let mut base_provider: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    let mut override_provider: BTreeMap<String, usize> = BTreeMap::new();
    let mut provider_order: Vec<usize> = (0..n).collect();
    provider_order.sort_by_key(|&idx| {
        (
            entries[idx].profile_index.unwrap_or(usize::MAX),
            entries[idx].manifest.id.as_str(),
            idx,
        )
    });
    for &idx in &provider_order {
        let m = &entries[idx].manifest;
        let named = m.provides.iter().map(|prov| &prov.interface);
        if let Some(interface) = named
            .chain(&m.overrides)
            .find(|name| is_engine_interface(name))
        {
            return Err(SolveError::EngineInterface {
                mod_id: m.id.clone(),
                interface: interface.clone(),
            });
        }
        for prov in &m.provides {
            let is_override = m.overrides.iter().any(|ov| ov == &prov.interface);
            if is_override {
                if let Some(&prev_ov) = override_provider.get(&prov.interface) {
                    return Err(SolveError::DuplicateProvider {
                        interface: prov.interface.clone(),
                        mod_a: entries[prev_ov].manifest.id.clone(),
                        mod_b: m.id.clone(),
                    });
                }
                override_provider.insert(prov.interface.clone(), idx);
            } else {
                if let Some(&(prev_idx, _)) = base_provider.get(&prov.interface) {
                    return Err(SolveError::DuplicateProvider {
                        interface: prov.interface.clone(),
                        mod_a: entries[prev_idx].manifest.id.clone(),
                        mod_b: m.id.clone(),
                    });
                }
                base_provider.insert(prov.interface.clone(), (idx, prov.overridable));
            }
        }
    }
    let mut resolved_provider_idx: BTreeMap<String, usize> = BTreeMap::new();
    for (iface, &(b_idx, _)) in &base_provider {
        resolved_provider_idx.insert(iface.clone(), b_idx);
    }
    for (iface, &ov_idx) in &override_provider {
        if let Some(&(b_idx, overridable)) = base_provider.get(iface) {
            if !overridable {
                return Err(SolveError::NonOverridableInterface {
                    interface: iface.clone(),
                    provider: entries[b_idx].manifest.id.clone(),
                    overrider: entries[ov_idx].manifest.id.clone(),
                });
            }
            if b_idx != ov_idx {
                edges.insert((b_idx, ov_idx));
            }
        }
        resolved_provider_idx.insert(iface.clone(), ov_idx);
    }

    // Pass 2: mod & interface dependency edges (providers ALWAYS load before consumers).
    for (idx, entry) in entries.iter().enumerate() {
        let m = &entry.manifest;
        for req_iface in &m.requires_interfaces {
            if engine.provides(req_iface) {
                continue;
            }
            if needs_jedi_academy(req_iface) {
                return Err(SolveError::NeedsJediAcademy {
                    mod_id: m.id.clone(),
                    jedi_academy: engine.jedi_academy(),
                });
            }
            let Some(&prov_idx) = resolved_provider_idx.get(req_iface.as_str()) else {
                return Err(SolveError::MissingInterface {
                    mod_id: m.id.clone(),
                    interface: req_iface.clone(),
                });
            };
            if prov_idx != idx {
                edges.insert((prov_idx, idx));
            }
        }
        for req in &m.requires_mods {
            let Some(&dep_idx) = by_id.get(req.as_str()) else {
                return Err(SolveError::MissingDependency {
                    mod_id: m.id.clone(),
                    requires: req.clone(),
                });
            };
            if dep_idx != idx {
                edges.insert((dep_idx, idx));
            }
        }
        for conf in &m.conflicts {
            if let Some(&other_idx) = by_id.get(conf.as_str())
                && other_idx != idx
            {
                return Err(SolveError::Conflict {
                    mod_a: m.id.clone(),
                    mod_b: entries[other_idx].manifest.id.clone(),
                });
            }
        }
        for after_id in &m.after {
            let Some(&before_idx) = by_id.get(after_id.as_str()) else {
                return Err(SolveError::MissingDependency {
                    mod_id: m.id.clone(),
                    requires: after_id.clone(),
                });
            };
            if before_idx != idx {
                edges.insert((before_idx, idx));
            }
        }
        for before_id in &m.before {
            if let Some(&after_idx) = by_id.get(before_id.as_str())
                && after_idx != idx
            {
                edges.insert((idx, after_idx));
            }
        }
    }

    // Apply `optional_after` constraints softly: ignore missing targets and skip
    // any edge that would introduce a cycle with hard constraints or earlier
    // soft constraints (ordered deterministically by profile_index, then mod id).
    let mut opt_order: Vec<usize> = (0..n).collect();
    opt_order.sort_by_key(|&idx| {
        (
            entries[idx].profile_index.unwrap_or(usize::MAX),
            entries[idx].manifest.id.as_str(),
            idx,
        )
    });
    for idx in opt_order {
        for opt_iface in &entries[idx].manifest.optional_requires_interfaces {
            if let Some(&prov_idx) = resolved_provider_idx.get(opt_iface.as_str())
                && prov_idx != idx
                && !edges.contains(&(prov_idx, idx))
                && !has_path(&edges, n, idx, prov_idx)
            {
                edges.insert((prov_idx, idx));
            }
        }
        for opt_id in &entries[idx].manifest.optional_after {
            if let Some(&before_idx) = by_id.get(opt_id.as_str())
                && before_idx != idx
                && !edges.contains(&(before_idx, idx))
                && !has_path(&edges, n, idx, before_idx)
            {
                edges.insert((before_idx, idx));
            }
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree: Vec<usize> = vec![0; n];
    for (u, v) in edges {
        adj[u].push(v);
        in_degree[v] += 1;
    }

    let priority_key = |idx: usize| -> (usize, &str, usize) {
        (
            entries[idx].profile_index.unwrap_or(usize::MAX),
            entries[idx].manifest.id.as_str(),
            idx,
        )
    };

    let mut ready: BinaryHeap<Reverse<(usize, &str, usize)>> = BinaryHeap::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            ready.push(Reverse(priority_key(idx)));
        }
    }

    let mut ordered_indices = Vec::with_capacity(n);
    while let Some(Reverse((_, _, u))) = ready.pop() {
        ordered_indices.push(u);
        for &v in &adj[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                ready.push(Reverse(priority_key(v)));
            }
        }
    }

    if ordered_indices.len() != n {
        return Err(SolveError::Cycle(extract_cycle(entries, &adj, &in_degree)));
    }

    let mods = ordered_indices
        .into_iter()
        .map(|idx| {
            let mut manifest = entries[idx].manifest.clone();
            manifest.game = expected_game.unwrap_or(manifest.game);
            SolvedMod {
                manifest,
                root: entries[idx].root.clone(),
                profile_index: entries[idx].profile_index,
            }
        })
        .collect();

    let services: BTreeMap<String, String> = resolved_provider_idx
        .into_iter()
        .map(|(iface, idx)| (iface, entries[idx].manifest.id.clone()))
        .collect();

    Ok(SolvedOrder { mods, services })
}

fn has_path(edges: &BTreeSet<(usize, usize)>, n: usize, start: usize, target: usize) -> bool {
    if start == target {
        return true;
    }
    let mut visited = vec![false; n];
    let mut stack = vec![start];
    visited[start] = true;
    while let Some(u) = stack.pop() {
        for &(_, v) in edges.range((u, 0)..=(u, usize::MAX)) {
            if v == target {
                return true;
            }
            if !visited[v] {
                visited[v] = true;
                stack.push(v);
            }
        }
    }
    false
}

fn extract_cycle(entries: &[ModEntry], adj: &[Vec<usize>], in_degree: &[usize]) -> Vec<String> {
    let remaining: Vec<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(idx, &deg)| (deg > 0).then_some(idx))
        .collect();
    if remaining.is_empty() {
        return Vec::new();
    }

    let mut state = vec![0u8; entries.len()]; // 0 unvisited, 1 visiting, 2 done
    let mut stack: Vec<usize> = Vec::new();
    for start in remaining {
        if state[start] == 0
            && let Some(cycle) = dfs_cycle(start, adj, in_degree, &mut state, &mut stack)
        {
            return cycle
                .into_iter()
                .map(|i| entries[i].manifest.id.clone())
                .collect();
        }
    }
    Vec::new()
}

fn dfs_cycle(
    u: usize,
    adj: &[Vec<usize>],
    in_degree: &[usize],
    state: &mut [u8],
    stack: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    state[u] = 1;
    stack.push(u);
    for &v in &adj[u] {
        if in_degree[v] == 0 {
            continue;
        }
        if state[v] == 1 {
            if let Some(pos) = stack.iter().position(|&x| x == v) {
                let mut cycle = stack[pos..].to_vec();
                cycle.push(v);
                return Some(cycle);
            }
        } else if state[v] == 0
            && let Some(cycle) = dfs_cycle(v, adj, in_degree, state, stack)
        {
            return Some(cycle);
        }
    }
    stack.pop();
    state[u] = 2;
    None
}
