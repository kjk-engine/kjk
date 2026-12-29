//! Loaded mod staging profiles and runtime rulebook overlay resolution.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::Resource;
use rules::RuleBook;
use vfs::DirIndex;
use vfs::profile::{JediAcademy, LayerKind, Profile};
use vfs::resolver::StockTxiLookup;

/// The active session's frozen runtime [`RuleBook`] as a Bevy resource.
#[derive(Resource, Clone, Debug)]
pub struct ActiveRules(pub Arc<RuleBook>);

/// Validated [`Profile`] paired with its resolved base directory, solved
/// Tier-1 mods (`mod.toml`), precomputed sim/client-only mod labels, and
/// frozen runtime [`RuleBook`] built from enabled mod-folder `rules/*.toml`
/// overlays plus any profile-level `rules_override`.
#[derive(Clone, Debug)]
pub struct LoadedProfile {
    pub profile: Profile,
    /// The profile as its file has it, before kjk paused a layer. A session
    /// with another state of Jedi Academy solves it again
    /// ([`Self::with_jedi_academy`]).
    pub asked: Arc<Profile>,
    /// The state of Jedi Academy that kjk solved the mods for.
    pub jedi_academy: JediAcademy,
    /// Whether a mod of [`Self::asked`] that is on needs Jedi Academy.
    pub needs_jedi_academy: bool,
    pub base_dir: PathBuf,
    pub solved_mods: Vec<record::SolvedMod>,
    /// Compact `(sim_mod_index, solved_mods_pos)` list for sim-affecting mods.
    pub sim_mod_indices: Vec<(u32, usize)>,
    /// Map from sim-affecting mod ID to its `sim_mod_index`.
    pub sim_mod_index_map: BTreeMap<String, u32>,
    /// Client-only mod IDs in solved load order.
    pub client_only_mods: Vec<String>,
    pub inputs: session::mod_hooks::ModInputs,
    pub components: Vec<sim::hooks::ComponentDescriptor>,
    pub mirrors: Vec<sim::hooks::ComponentMirrorRule>,
    pub kv_specs: Vec<sim::KvNamespaceSpec>,
    pub mod_records: Vec<sim::SavedModRecord>,
    pub mod_settings: Vec<sim::hooks::ModSettingDefault>,
    pub rules: Arc<RuleBook>,
    pub applied_rule_files: Vec<PathBuf>,
    pub applied_rule_count: usize,
    /// How many rule values the rule files of the profile's mod folders and
    /// packed mods set. The profile's own `rules_override` is not counted.
    /// When it is above 0, the rule book is part of `sim_profile_digest`.
    pub mod_rule_count: usize,
    /// The opened source of each mod folder and packed mod of the profile.
    /// Each packed mod is read from disk once, when the profile loads, and
    /// every reader of an install open reads it from here.
    pub sources: record::ModSources,
    /// The problems that paused a layer while the profile loaded. A paused
    /// layer is off in [`Self::profile`], so the game starts without it.
    pub paused: Vec<PausedLayer>,
    /// Every layer that is on, with the fingerprint of its files that can
    /// break a save. Each save records the list (`saves::Meta::profile_layers`).
    pub saved_layers: Vec<saves::ProfileLayerMeta>,
}

/// The layers of the profile that the running session loaded, which each
/// save records (`saves::Meta::profile_layers`).
#[derive(Resource, Clone, Debug, Default)]
pub struct SavedLayers(pub Vec<saves::ProfileLayerMeta>);

/// A problem with a layer that kjk worked around while it loaded a profile
/// (plan section 8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PausedLayer {
    /// The mod manager's issue code, such as `M102`.
    pub code: &'static str,
    /// The name of the layer that kjk turned off for this run. It is `None`
    /// when kjk left out load-order rules that form a cycle (`M105`) and
    /// kept every layer.
    pub layer: Option<String>,
    pub message: String,
}

impl PausedLayer {
    /// The mod `name`, whose folder or packed file is not there.
    pub fn missing(name: &str) -> PausedLayer {
        PausedLayer::m109(name, format!("The files of {name} are missing."))
    }

    /// The mod `name`, whose `mod.toml` or packed file kjk cannot read.
    pub fn unreadable(name: &str, error: &str) -> PausedLayer {
        let message = format!("kjk cannot read the mod {name}. The error is: {error}");
        PausedLayer::m109(name, message)
    }

    fn m109(name: &str, message: String) -> PausedLayer {
        PausedLayer {
            code: "M109",
            layer: Some(name.to_string()),
            message,
        }
    }
}

impl LoadedProfile {
    /// Returns the IDs of all client-only mods in this profile in load order.
    pub fn client_only_mods(&self) -> Vec<String> {
        self.client_only_mods.clone()
    }

    /// Refines this profile's mod labels and `sim_mod_indices` against an open
    /// install's stock texture layers (reusing `built_indices` and the per-file
    /// additive cache). Returns a clone immediately when the indices match.
    pub fn with_install_classification(
        &self,
        built_indices: &BTreeMap<PathBuf, Arc<DirIndex>>,
        stock: &StockTxiLookup,
    ) -> Result<Self, String> {
        let sim_mod_indices = record::sim_mod_indices_with_stock(
            &self.solved_mods,
            Some(built_indices),
            Some(stock),
            &self.sources,
        );
        if sim_mod_indices == self.sim_mod_indices {
            return Ok(self.clone());
        }
        let (sim_mod_index_map, client_only_mods) =
            split_mod_labels(&self.solved_mods, &sim_mod_indices);
        let inputs =
            session::mod_hooks::resolve_inputs_with_indices(&self.solved_mods, &sim_mod_indices)?;
        let components = session::mod_hooks::resolve_components_with_indices(
            &self.solved_mods,
            &sim_mod_indices,
        )?;
        let mirrors =
            session::mod_hooks::resolve_mirrors_with_indices(&self.solved_mods, &sim_mod_indices);
        let kv_specs = session::mod_hooks::resolve_kv_specs(&self.solved_mods, &sim_mod_indices)?;
        let mod_records = session::mod_hooks::saved_mod_records(
            &self.solved_mods,
            &sim_mod_indices,
            &BTreeMap::new(),
        );
        let mod_settings =
            session::mod_hooks::resolve_settings_with_indices(&self.solved_mods, &sim_mod_indices);
        Ok(Self {
            sim_mod_indices,
            sim_mod_index_map,
            client_only_mods,
            inputs,
            components,
            mirrors,
            kv_specs,
            mod_records,
            mod_settings,
            ..self.clone()
        })
    }

    /// Reads, validates, and resolves a profile TOML file from disk without
    /// modifying any install directory. It solves the mods as if Jedi Academy
    /// is on, for a caller that checks the mods' files or that itself needs
    /// Jedi Academy, such as kjk Studio. A caller that plays the profile uses
    /// [`Self::from_file_here`].
    pub fn from_file(path: &Path) -> Result<Self, String> {
        Self::from_file_here(path, JediAcademy::On)
    }

    /// The profile that `--profile` names, and its file ([`named_file`]).
    /// The session keeps the file, because the game reads the profile again
    /// and stores the player's combat mode in it.
    pub fn from_flag(
        named: &Path,
        manager: Option<&mod_manager::Paths>,
        here: JediAcademy,
    ) -> Result<(PathBuf, Arc<Self>), String> {
        let file = named_file(named, manager);
        let loaded = Self::from_file_here(&file, here)?;
        Ok((file, Arc::new(loaded)))
    }

    /// Like [`Self::from_file`], on a computer where Jedi Academy's state is
    /// `here` ([`crate::jedi_academy_here`]). While Jedi Academy is off or
    /// missing, each mod that needs it pauses.
    pub fn from_file_here(path: &Path, here: JediAcademy) -> Result<Self, String> {
        let profile = Profile::from_file(path)?;
        let base_dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
        Self::from_profile_here(profile, base_dir, here)
    }

    /// Resolves mod load order and rule overlays for an already-parsed [`Profile`],
    /// using `base_dir` (defaulting to `.`) for relative layer and override paths.
    /// Verifies every `LayerKind::KjkMod` archive against the bundled `data/trust_ring.toml`
    /// and local TOFU pins (`KJK_HOME/trusted_keys.toml`).
    /// It solves the mods as if Jedi Academy is on, as [`Self::from_file`]
    /// does.
    pub fn from_profile(profile: Profile, base_dir: Option<&Path>) -> Result<Self, String> {
        let trust_ring = record::trust::TrustRing::bundled();
        let tofu = default_tofu_store()?;
        Self::from_profile_with_trust(profile, base_dir, &trust_ring, &tofu)
    }

    /// Like [`Self::from_profile`], on a computer where Jedi Academy's state
    /// is `here`. The profile's own `jedi_academy = false` turns it off too.
    pub fn from_profile_here(
        profile: Profile,
        base_dir: Option<&Path>,
        here: JediAcademy,
    ) -> Result<Self, String> {
        let state = profile.jedi_academy(here);
        Self::solved_for(profile, base_dir, state)
    }

    /// Prints each problem that paused a layer. `profile` names the profile
    /// at the start of each line.
    pub fn say_paused(&self, profile: &dyn std::fmt::Display) {
        for pause in &self.paused {
            eprintln!(
                "{profile}: {} ({}). The game starts without it.",
                pause.message.trim_end_matches('.'),
                pause.code
            );
        }
    }

    /// Whether the profile itself turns Jedi Academy off
    /// (`jedi_academy = false`).
    pub fn turns_off_jedi_academy(&self) -> bool {
        self.asked.jedi_academy(JediAcademy::On) == JediAcademy::Off
    }

    fn solved_for(
        profile: Profile,
        base_dir: Option<&Path>,
        state: JediAcademy,
    ) -> Result<Self, String> {
        let trust_ring = record::trust::TrustRing::bundled();
        let tofu = default_tofu_store()?;
        Self::solved_for_with_trust(profile, base_dir, &trust_ring, &tofu, state)
    }

    /// Whether these mods are the profile's mods in a session with Jedi
    /// Academy (`ja_assets`) or without it. A mod that needs Jedi Academy
    /// plays only in a session with it.
    pub fn fits_session(&self, ja_assets: bool) -> bool {
        !self.needs_jedi_academy || self.jedi_academy.is_on() == ja_assets
    }

    /// This profile for a session where Jedi Academy's state is `state`. The
    /// lobby can start a session without Jedi Academy although the profile
    /// uses it, and a guest follows its host. Only a profile with a mod that
    /// needs Jedi Academy is solved again.
    pub fn with_jedi_academy(self: &Arc<Self>, state: JediAcademy) -> Result<Arc<Self>, String> {
        if state == self.jedi_academy {
            return Ok(Arc::clone(self));
        }
        if !self.needs_jedi_academy {
            return Ok(Arc::new(Self {
                jedi_academy: state,
                ..(**self).clone()
            }));
        }
        Self::solved_for((*self.asked).clone(), Some(&self.base_dir), state).map(Arc::new)
    }

    /// Resolves mod load order and rule overlays for an already-parsed [`Profile`],
    /// verifying every `LayerKind::KjkMod` archive against `trust_ring` and `tofu`
    /// and hard-aborting on `InvalidSignature`, `RevokedKey`, `KeyMismatch`, or
    /// `PinnedButUnsigned`.
    pub fn from_profile_with_trust(
        profile: Profile,
        base_dir: Option<&Path>,
        trust_ring: &record::trust::TrustRing,
        tofu: &record::trust::TofuStore,
    ) -> Result<Self, String> {
        let state = JediAcademy::On;
        Self::solved_for_with_trust(profile, base_dir, trust_ring, tofu, state)
    }

    fn solved_for_with_trust(
        profile: Profile,
        base_dir: Option<&Path>,
        trust_ring: &record::trust::TrustRing,
        tofu: &record::trust::TofuStore,
        jedi_academy: JediAcademy,
    ) -> Result<Self, String> {
        let base_dir = base_dir
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let mut mod_entries = Vec::new();
        let mut plain_folders = Vec::new();
        let mut sources = record::ModSources::default();
        let asked = Arc::new(profile.clone());
        let mut profile = profile;
        let mut paused = Vec::new();
        // A layer whose folder or packed mod is missing pauses (`M109`).
        for layer in profile.layers.iter_mut().filter(|layer| layer.enabled) {
            let missing = layer.path.as_ref().is_some_and(|rel| match layer.kind {
                LayerKind::ModFolder | LayerKind::TslPatch => {
                    !resolve_path(&base_dir, rel).is_dir()
                }
                LayerKind::KjkMod => !resolve_path(&base_dir, rel).is_file(),
                _ => false,
            });
            if missing {
                layer.enabled = false;
                paused.push(PausedLayer::missing(&layer.name));
            }
        }

        // A mod whose `mod.toml` or packed file kjk cannot read pauses too
        // (`M109`). A packed mod that fails its signature check still stops
        // the load, because a bad signature can mean that someone changed
        // the file.
        let mut unreadable = Vec::new();
        for (idx, layer) in profile.layers.iter().enumerate() {
            if !layer.enabled {
                continue;
            }
            match layer.kind {
                LayerKind::ModFolder => {
                    let Some(rel) = &layer.path else {
                        continue;
                    };
                    let folder = resolve_path(&base_dir, rel);
                    let manifest_path = folder.join("mod.toml");
                    if !manifest_path.is_file() {
                        sources.insert(folder.clone(), record::ModSource::Dir(folder.clone()));
                        plain_folders.push((idx, folder));
                        continue;
                    }
                    match record::ModManifest::from_file(&manifest_path) {
                        Ok(manifest) => {
                            sources.insert(folder.clone(), record::ModSource::Dir(folder.clone()));
                            mod_entries.push(record::ModEntry {
                                manifest,
                                root: folder,
                                profile_index: Some(idx),
                            });
                        }
                        Err(error) => unreadable.push((idx, error)),
                    }
                }
                LayerKind::KjkMod => {
                    let Some(rel) = &layer.path else {
                        continue;
                    };
                    let archive_path = resolve_path(&base_dir, rel);
                    let opened = record::ModSource::open(&archive_path)
                        .and_then(|source| Ok((source.manifest()?, source)));
                    let (manifest, source) = match opened {
                        Ok(opened) => opened,
                        Err(error) => {
                            unreadable.push((idx, error));
                            continue;
                        }
                    };
                    if let record::ModSource::Archive(ref archive) = source {
                        let verdict =
                            record::trust::verify_kjkm(archive, &manifest.id, trust_ring, tofu);
                        if verdict.is_hard_error() {
                            return Err(format!(
                                "virtual kjkmod layer {:?} ({}) failed Ed25519 trust verification: {verdict}",
                                layer.name,
                                archive_path.display()
                            ));
                        }
                    }
                    sources.insert(archive_path.clone(), source);
                    mod_entries.push(record::ModEntry {
                        manifest,
                        root: archive_path,
                        profile_index: Some(idx),
                    });
                }
                _ => {}
            }
        }
        for (idx, error) in unreadable {
            let layer = &mut profile.layers[idx];
            layer.enabled = false;
            paused.push(PausedLayer::unreadable(&layer.name, &error));
        }

        // A problem in the solve pauses the mod with the problem, and the
        // game starts without it (plan section 8.2).
        let needs_jedi_academy = (mod_entries.iter()).any(|e| e.manifest.needs_jedi_academy());
        let (solved, pauses) = record::solve_order_pausing(
            &mod_entries,
            Some(profile.game),
            &record::EngineInterfaces::new(profile.game, jedi_academy),
        );
        for pause in pauses {
            let layer = (pause.entry)
                .and_then(|entry| mod_entries[entry].profile_index)
                .map(|index| {
                    let layer = &mut profile.layers[index];
                    layer.enabled = false;
                    layer.name.clone()
                });
            let message = match (&pause.error, &layer) {
                (record::SolveError::NeedsJediAcademy { jedi_academy, .. }, Some(layer)) => {
                    jedi_academy.pause_reason(layer)
                }
                (error, _) => error.to_string(),
            };
            paused.push(PausedLayer {
                code: pause.error.code(),
                layer,
                message,
            });
        }
        let solved_mods = solved.mods;
        for m in &solved_mods {
            record::check_level_files(&m.manifest, &sources.get(&m.root)?)?;
        }
        let sim_mod_indices =
            record::sim_mod_indices_with_stock(&solved_mods, None, None, &sources);
        let (sim_mod_index_map, client_only_mods) =
            split_mod_labels(&solved_mods, &sim_mod_indices);
        let inputs =
            session::mod_hooks::resolve_inputs_with_indices(&solved_mods, &sim_mod_indices)?;
        let components =
            session::mod_hooks::resolve_components_with_indices(&solved_mods, &sim_mod_indices)?;
        let mirrors =
            session::mod_hooks::resolve_mirrors_with_indices(&solved_mods, &sim_mod_indices);
        let kv_specs = session::mod_hooks::resolve_kv_specs(&solved_mods, &sim_mod_indices)?;
        let mod_records =
            session::mod_hooks::saved_mod_records(&solved_mods, &sim_mod_indices, &BTreeMap::new());
        let mod_settings =
            session::mod_hooks::resolve_settings_with_indices(&solved_mods, &sim_mod_indices);

        // Interleave plain folders (without mod.toml) back into solved mod order
        // at their original profile_index so `rules/*.toml` precedence honors the
        // player's profile layer order. A mod's folder keeps its ID, under
        // which its rule files may define numbers of their own (`mods.<id>.*`).
        let mut ordered_rule_folders: Vec<(PathBuf, Option<&str>)> =
            Vec::with_capacity(plain_folders.len() + solved_mods.len());
        let mut plain_iter = plain_folders.into_iter().peekable();
        for m in &solved_mods {
            let mod_idx = m.profile_index.unwrap_or(usize::MAX);
            while let Some(&(plain_idx, _)) = plain_iter.peek() {
                if plain_idx < mod_idx {
                    ordered_rule_folders.push((plain_iter.next().expect("peeked").1, None));
                } else {
                    break;
                }
            }
            ordered_rule_folders.push((m.root.clone(), Some(m.manifest.id.as_str())));
        }
        ordered_rule_folders.extend(plain_iter.map(|(_, path)| (path, None)));

        let mut book = RuleBook::defaults();
        let mut applied_rule_files = Vec::new();
        let mut applied_rule_count = 0usize;

        for (folder, owner) in ordered_rule_folders {
            if !folder.is_file() && !folder.join("rules").is_dir() {
                continue;
            }
            let source = sources.get(&folder)?;
            let (files, changed) = apply_rule_files(&source, &folder, owner, &mut book)?;
            applied_rule_files.extend(files.iter().map(|rel| folder.join(rel)));
            applied_rule_count += changed;
        }

        let mod_rule_count = applied_rule_count;

        if let Some(rel) = &profile.rules_override {
            let override_path = resolve_path(&base_dir, rel);
            let text = fs::read_to_string(&override_path).map_err(|err| {
                format!(
                    "reading profile rules_override {}: {err}",
                    override_path.display()
                )
            })?;
            let changed = book
                .apply_toml(&text)
                .map_err(|err| format!("{}: {err}", override_path.display()))?;
            applied_rule_files.push(override_path);
            applied_rule_count += changed;
        }

        let saved_layers = saved_layers(&profile, &base_dir, &solved_mods, &sources);
        Ok(Self {
            profile,
            asked,
            jedi_academy,
            needs_jedi_academy,
            base_dir,
            solved_mods,
            sim_mod_indices,
            sim_mod_index_map,
            client_only_mods,
            inputs,
            components,
            mirrors,
            kv_specs,
            mod_records,
            mod_settings,
            rules: Arc::new(book),
            applied_rule_files,
            applied_rule_count,
            mod_rule_count,
            sources,
            paused,
            saved_layers,
        })
    }
}

/// Applies the rule files of the mod or of the plain folder at `root`, which
/// `source` reads, to `book`. A mod folder and a packed mod both have the
/// `.toml` files at the top of `rules/`, in path order. Files in folders below
/// `rules/` are not rule files (`docs/modding-sdk/tier1-spec.md`, section 3).
/// `owner` is the mod's ID. Returns the paths of the files inside the mod and
/// how many rules they set. The error names every file that kjk cannot use.
pub fn apply_rule_files(
    source: &record::ModSource,
    root: &Path,
    owner: Option<&str>,
    book: &mut RuleBook,
) -> Result<(Vec<String>, usize), String> {
    let mut changed = 0;
    let files = source.parsed("rules", ".toml", false, |rel, text| {
        let applied = match owner {
            Some(id) => book.apply_mod_toml(text, id),
            None => book.apply_toml(text),
        };
        changed += applied.map_err(|err| match source {
            record::ModSource::Dir(_) => format!("{}: {err}", root.join(rel).display()),
            record::ModSource::Archive(_) => format!("{}::{rel}: {err}", root.display()),
        })?;
        Ok(rel.to_string())
    })?;
    Ok((files, changed))
}

/// `profile` for a session on a computer where Jedi Academy's state is
/// `here`. The session runs without Jedi Academy when `off` is true, and the
/// mods that need it pause.
pub fn for_session(
    profile: Option<&Arc<LoadedProfile>>,
    here: JediAcademy,
    off: bool,
) -> Result<Option<Arc<LoadedProfile>>, String> {
    let state = if off { here.turned_off() } else { here };
    profile
        .map(|loaded| loaded.with_jedi_academy(state))
        .transpose()
}

/// The profile file that `path` names. A bare slug
/// (`mod_manager::slug::named_by`) names a profile of the mod manager, whose
/// files are in `manager`.
pub fn named_file(path: &Path, manager: Option<&mod_manager::Paths>) -> PathBuf {
    (mod_manager::slug::named_by(path).zip(manager))
        .map_or_else(|| path.to_path_buf(), |(slug, paths)| paths.profile(&slug))
}

/// The mod manager's paths, with this program's own way to find the games
/// ([`crate::discover`]). It is `None` when kjk finds no kjk folder.
pub fn manager_paths() -> Option<mod_manager::Paths> {
    let mut paths = mod_manager::Paths::from_env()?;
    paths.games = mod_manager::Games::Ask(|| {
        let discovery = crate::discover();
        mod_manager::Computer {
            jedi_academy: crate::jedi_academy_here(&discovery),
            installs: discovery.installs,
        }
    });
    Some(paths)
}

/// The games whose profiles the mod manager keeps.
const MANAGED: [vfs::Game; 2] = [vfs::Game::Kotor1, vfs::Game::Kotor2];

/// The mod manager's active profiles, at most one per game, that load more
/// than the game alone (plan sections 5.4 and 25). kjk reads them from
/// `settings.json` (`mods.profile.k1` and `mods.profile.tsl`) when it starts
/// without `--profile`. It first makes the Default profiles, so that each
/// game has an active profile. A profile that loads only the game is left
/// out, so a player who never touches mods plays exactly as before.
pub fn active_profiles() -> Vec<(PathBuf, Arc<LoadedProfile>)> {
    let Some(paths) = manager_paths() else {
        return Vec::new();
    };
    if let Err(error) = mod_manager::store::ensure_defaults(&paths, &MANAGED) {
        eprintln!("kjk could not make the Default profiles: {error}");
    }
    active_profiles_in(&paths, &MANAGED)
}

/// The active profiles of the games that a run with the profile of `game`
/// does not play (`installs::keep_beside`). Nothing is written to the mod
/// manager's folder.
pub fn active_beside(game: vfs::Game) -> Vec<Arc<LoadedProfile>> {
    let Some(paths) = manager_paths() else {
        return Vec::new();
    };
    let others: Vec<_> = MANAGED.into_iter().filter(|&other| other != game).collect();
    let active = active_profiles_in(&paths, &others);
    active.into_iter().map(|(_, loaded)| loaded).collect()
}

/// The active profile of each of `games` that loads more than the game
/// alone, as the settings of `paths` name them.
fn active_profiles_in(
    paths: &mod_manager::Paths,
    games: &[vfs::Game],
) -> Vec<(PathBuf, Arc<LoadedProfile>)> {
    let here = std::cell::LazyCell::new(|| crate::jedi_academy_here(&crate::discover()));
    let settings =
        mod_manager::store::read_settings(paths).unwrap_or_else(|_| serde_json::Map::new());
    (games.iter().copied())
        .filter_map(|game| {
            let slug = mod_manager::store::active_in(&settings, game)?;
            let path = paths.profile(&slug);
            let loaded = Profile::from_file(&path)
                .and_then(|profile| {
                    if profile.game != game || profile.is_stock_equivalent() {
                        return Ok(None);
                    }
                    LoadedProfile::from_profile_here(profile, path.parent(), *here).map(Some)
                })
                .unwrap_or_else(|error| {
                    eprintln!("kjk starts without the profile {slug}: {error}");
                    None
                })?;
            loaded.say_paused(&slug);
            Some((path, Arc::new(loaded)))
        })
        .collect()
}

/// What a run's manifest records about the mods (`mods`), with the mod
/// manager's newest revision. A run that plays the profile file `explicit`
/// records that file. Any other run records the slug of each game's active
/// profile.
pub fn run_mods(explicit: Option<&std::path::Path>) -> serde_json::Value {
    let Some(paths) = manager_paths() else {
        return serde_json::Value::Null;
    };
    let rev = mod_manager::store::State::read(&paths)
        .map(|state| state.rev)
        .ok();
    if let Some(file) = explicit {
        return serde_json::json!({ "file": file.display().to_string(), "rev": rev });
    }
    let settings =
        mod_manager::store::read_settings(&paths).unwrap_or_else(|_| serde_json::Map::new());
    let profiles: serde_json::Map<String, serde_json::Value> = MANAGED
        .into_iter()
        .filter_map(|game| {
            mod_manager::store::active_in(&settings, game)
                .map(|slug| (game.key().to_string(), slug.into()))
        })
        .collect();
    serde_json::json!({ "profiles": profiles, "rev": rev })
}

/// The mod manager's mark of the game that this kjk plays
/// (`mod_manager::live::PlayingFlag`), while a game session runs.
static PLAYING: std::sync::Mutex<Option<mod_manager::live::PlayingFlag>> =
    std::sync::Mutex::new(None);

/// The slug of each game's active profile when kjk started, by game key,
/// while kjk tells the mod manager that it runs ([`hold_running`]). The
/// running game plays these profiles, even when the player picks another
/// one while it runs.
static STARTED_WITH: std::sync::Mutex<Option<BTreeMap<String, String>>> =
    std::sync::Mutex::new(None);

fn started_with() -> std::sync::MutexGuard<'static, Option<BTreeMap<String, String>>> {
    STARTED_WITH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The mod manager's knowledge that kjk is running
/// (`mod_manager::live::Running`). It ends when this is dropped, and so does
/// the mark of the game that kjk plays.
pub struct HeldRunning {
    running: Option<mod_manager::live::Running>,
}

impl Drop for HeldRunning {
    fn drop(&mut self) {
        *started_with() = None;
        note_playing_ended();
        crate::profile_mode::finish_saves();
        drop(self.running.take());
    }
}

/// Tells the mod manager that kjk is running, until the answer is dropped
/// (`mod_manager::live::Running`). It also remembers each game's active
/// profile, which [`note_playing`] reports.
pub fn hold_running() -> Option<HeldRunning> {
    let paths = manager_paths()?;
    let running = mod_manager::live::Running::hold(&paths).ok()?;
    let settings =
        mod_manager::store::read_settings(&paths).unwrap_or_else(|_| serde_json::Map::new());
    let started: BTreeMap<String, String> = MANAGED
        .into_iter()
        .filter_map(|game| {
            mod_manager::store::active_in(&settings, game)
                .map(|slug| (game.key().to_string(), slug))
        })
        .collect();
    *started_with() = Some(started);
    Some(HeldRunning {
        running: Some(running),
    })
}

/// The slug of the profile file `file`, when it is one of the mod manager's.
pub(crate) fn managed_slug(paths: &mod_manager::Paths, file: &Path) -> Option<String> {
    file.parent()
        .filter(|dir| *dir == paths.profiles())
        .and_then(|_| file.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
}

/// Tells the mod manager that a game session of `game` started. `file` is
/// the profile file that the session plays, when kjk loaded one, and `name`
/// is that profile's name. Without a file, the session plays the game's
/// active profile from when kjk started. Only a kjk that told the mod
/// manager that it runs ([`hold_running`]) says what it plays, so kjk Studio
/// never does.
pub fn note_playing(game: vfs::Game, file: Option<&Path>, name: Option<String>) {
    let mut playing = PLAYING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // The old mark goes first, so that the files never name two sessions.
    drop(playing.take());
    let Some(started) = started_with().clone() else {
        return;
    };
    let Some(paths) = manager_paths() else {
        return;
    };
    let slug = match file {
        Some(file) => managed_slug(&paths, file),
        None => started.get(game.key()).cloned(),
    };
    let name = name.or_else(|| {
        let slug = slug.as_deref()?;
        Some(mod_manager::store::read_profile(&paths, slug).ok()?.name)
    });
    *playing = mod_manager::live::PlayingFlag::hold(&paths, game, slug, name).ok();
}

/// Tells the mod manager that the game session ended, such as when the
/// player goes back to the main menu.
pub fn note_playing_ended() {
    let flag = PLAYING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    drop(flag);
}

/// Whether the file at `rel`, a lower-case path inside a mod of `game`, can
/// break a save (plan section 8.5). These are the files that co-op compares
/// (`vfs::sim_entry`), without textures and models, because kjk falls back
/// to the base model when a model is missing. In a TSLPatcher mod's folder,
/// the `.ini` files count too, because they say what the patcher changes.
fn breaks_saves(game: vfs::Game, rel: &str, patcher: bool) -> bool {
    use fmt_odyssey::ResType;
    let looks = |restype: ResType| {
        matches!(
            restype,
            ResType::TXI | ResType::TPC | ResType::MDL | ResType::MDX
        )
    };
    if patcher {
        let ext = rel.rsplit_once('.').map_or("", |(_, ext)| ext);
        return ext == "ini"
            || ResType::from_extension(ext)
                .is_some_and(|restype| fmt_odyssey::is_sim_restype(restype) && !looks(restype));
    }
    match vfs::sim_entry(game, rel) {
        Some(vfs::SimEntry::Override(restype) | vfs::SimEntry::Root(restype)) => !looks(restype),
        Some(_) => true,
        None => false,
    }
}

/// The BLAKE3 hash (hex) of `files`, each a lower-case path and the digest
/// of its bytes, and of `extra`. It is empty when `files` is empty, because
/// a mod that changes no file that a save needs cannot break a save.
fn fingerprint_of(files: impl IntoIterator<Item = (String, [u8; 32])>, extra: &[String]) -> String {
    let mut hasher = blake3::Hasher::new();
    let mut any = false;
    for (rel, digest) in files {
        any = true;
        hasher.update(&(rel.len() as u64).to_le_bytes());
        hasher.update(rel.as_bytes());
        hasher.update(&digest);
    }
    if !any {
        return String::new();
    }
    for text in extra {
        hasher.update(&(text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// The save fingerprint of the folder `dir`: its files that can break a
/// save. A mod folder leaves out its hidden files. A patcher's hidden files
/// name files of its output, so they and its install option go into the
/// hash instead. It is empty when kjk cannot read the folder.
fn save_fingerprint(game: vfs::Game, dir: &Path, layer: &vfs::profile::ProfileLayer) -> String {
    let patcher = layer.kind == LayerKind::TslPatch;
    let Ok(mut index) = vfs::DirIndex::of_mod_folder(dir) else {
        return String::new();
    };
    let mut extra = Vec::new();
    if patcher {
        extra.push(format!(
            "namespace={}",
            layer.namespace.as_deref().unwrap_or("")
        ));
        let mut hidden: Vec<String> = layer
            .hidden_files
            .iter()
            .map(|file| format!("hidden={}", file.to_ascii_lowercase()))
            .collect();
        hidden.sort();
        extra.extend(hidden);
    } else {
        index = index.without_files(layer.hidden_files.iter().map(String::as_str));
    }
    let files = index
        .iter()
        .filter(|(rel, _)| breaks_saves(game, rel, patcher))
        .map(|(rel, path)| {
            (
                rel.to_string(),
                vfs::profile::blake3_file(path).unwrap_or([0; 32]),
            )
        })
        .collect::<Vec<_>>();
    fingerprint_of(files, &extra)
}

/// The save fingerprint of the `.kjkmod` file `file`: its entries that can
/// break a save. It reads the archive that `sources` already has. It is
/// empty when kjk cannot read the file.
fn kjkmod_fingerprint(game: vfs::Game, file: &Path, sources: &record::ModSources) -> String {
    let Ok(record::ModSource::Archive(archive)) = sources.get(file) else {
        return String::new();
    };
    // Each entry records the digest of its bytes, so nothing is unpacked.
    let mut files: Vec<(String, [u8; 32])> = archive
        .entries()
        .iter()
        .filter_map(|entry| {
            let rel = entry.path.replace('\\', "/").to_ascii_lowercase();
            breaks_saves(game, &rel, false).then_some((rel, entry.file_blake3))
        })
        .collect();
    files.sort();
    fingerprint_of(files, &[])
}

/// The layers of `profile` that are on, as a save records them.
fn saved_layers(
    profile: &Profile,
    base_dir: &Path,
    solved: &[record::SolvedMod],
    sources: &record::ModSources,
) -> Vec<saves::ProfileLayerMeta> {
    profile
        .layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.enabled)
        .map(|(index, layer)| {
            let dir = layer.path.as_deref().map(|rel| resolve_path(base_dir, rel));
            let fingerprint = match (layer.kind, &dir) {
                (LayerKind::ModFolder | LayerKind::TslPatch, Some(dir)) => {
                    save_fingerprint(profile.game, dir, layer)
                }
                (LayerKind::KjkMod, Some(file)) => kjkmod_fingerprint(profile.game, file, sources),
                _ => String::new(),
            };
            saves::ProfileLayerMeta {
                name: layer.name.clone(),
                kind: layer.kind.as_str().to_string(),
                version: solved
                    .iter()
                    .find(|solved| solved.profile_index == Some(index))
                    .map(|solved| solved.manifest.version.clone()),
                fingerprint,
            }
        })
        .collect()
}

impl LoadedProfile {
    /// The profile without the save records of the patchers that failed. A
    /// patcher that failed changed nothing, so a save does not depend on it.
    pub fn without_failed_patches(mut self, failed: &[crate::installs::PatchFailure]) -> Self {
        self.saved_layers
            .retain(|layer| !failed.iter().any(|failure| failure.layer == layer.name));
        self
    }
}

fn split_mod_labels(
    solved_mods: &[record::SolvedMod],
    sim_mod_indices: &[(u32, usize)],
) -> (BTreeMap<String, u32>, Vec<String>) {
    let sim_mod_index_map: BTreeMap<String, u32> = sim_mod_indices
        .iter()
        .map(|&(sim_idx, pos)| (solved_mods[pos].manifest.id.clone(), sim_idx))
        .collect();
    let client_only_mods = solved_mods
        .iter()
        .filter(|solved| !sim_mod_index_map.contains_key(&solved.manifest.id))
        .map(|solved| solved.manifest.id.clone())
        .collect();
    (sim_mod_index_map, client_only_mods)
}

fn default_tofu_store() -> Result<record::trust::TofuStore, String> {
    if let Ok(home) = std::env::var("KJK_HOME")
        && !home.trim().is_empty()
    {
        return record::trust::TofuStore::from_file(&PathBuf::from(home).join("trusted_keys.toml"));
    }
    Ok(record::trust::TofuStore::default())
}

fn resolve_path(base: &Path, path: &Path) -> PathBuf {
    if path.is_relative() {
        base.join(path)
    } else {
        path.to_path_buf()
    }
}
