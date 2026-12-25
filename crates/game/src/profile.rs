//! Loaded mod staging profiles and runtime rulebook overlay resolution.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::Resource;
use rules::RuleBook;
use vfs::DirIndex;
use vfs::profile::{LayerKind, Profile};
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
    /// modifying any install directory.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let profile = Profile::from_file(path)?;
        let base_dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
        Self::from_profile(profile, base_dir)
    }

    /// [`Self::from_file`] without the mods that put people into areas, unless
    /// `living`: the option "Living areas" (`ui::screens::options`). What else
    /// such a mod brings goes with it.
    pub fn from_file_living(path: &Path, living: bool) -> Result<Self, String> {
        let mut profile = Profile::from_file(path)?;
        let base_dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
        let base = base_dir.unwrap_or(Path::new("."));
        for layer in profile.layers.iter_mut().filter(|_| !living) {
            let is_mod = matches!(layer.kind, LayerKind::ModFolder | LayerKind::KjkMod);
            let Some(root) = layer.path.as_ref().filter(|_| layer.enabled && is_mod) else {
                continue;
            };
            let source = record::ModSource::open(&resolve_path(base, root))?;
            layer.enabled = source.names("living", ".toml", false)?.is_empty();
        }
        Self::from_profile(profile, base_dir)
    }

    /// Resolves mod load order and rule overlays for an already-parsed [`Profile`],
    /// using `base_dir` (defaulting to `.`) for relative layer and override paths.
    /// Verifies every `LayerKind::KjkMod` archive against the bundled `data/trust_ring.toml`
    /// and local TOFU pins (`KJK_HOME/trusted_keys.toml`).
    pub fn from_profile(profile: Profile, base_dir: Option<&Path>) -> Result<Self, String> {
        let trust_ring = record::trust::TrustRing::bundled();
        let tofu = default_tofu_store()?;
        Self::from_profile_with_trust(profile, base_dir, &trust_ring, &tofu)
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
        let base_dir = base_dir
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let mut mod_entries = Vec::new();
        let mut plain_folders = Vec::new();
        let mut sources = record::ModSources::default();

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
                    if !folder.is_dir() {
                        return Err(format!(
                            "virtual mod_folder {:?} not found: {}",
                            layer.name,
                            folder.display()
                        ));
                    }
                    sources.insert(folder.clone(), record::ModSource::Dir(folder.clone()));
                    let manifest_path = folder.join("mod.toml");
                    if manifest_path.is_file() {
                        let manifest = record::ModManifest::from_file(&manifest_path)?;
                        mod_entries.push(record::ModEntry {
                            manifest,
                            root: folder,
                            profile_index: Some(idx),
                        });
                    } else {
                        plain_folders.push((idx, folder));
                    }
                }
                LayerKind::KjkMod => {
                    let Some(rel) = &layer.path else {
                        continue;
                    };
                    let archive_path = resolve_path(&base_dir, rel);
                    let source = record::ModSource::open(&archive_path).map_err(|err| {
                        format!(
                            "virtual kjkmod layer {:?} ({}): {err}",
                            layer.name,
                            archive_path.display()
                        )
                    })?;
                    let manifest = source.manifest()?;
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
                LayerKind::TslPatch => {
                    let Some(rel) = &layer.path else {
                        continue;
                    };
                    let folder = resolve_path(&base_dir, rel);
                    if !folder.is_dir() {
                        return Err(format!(
                            "virtual tsl_patch folder {:?} not found: {}",
                            layer.name,
                            folder.display()
                        ));
                    }
                }
                _ => {}
            }
        }

        let solved =
            record::solve_order(&mod_entries, Some(profile.game)).map_err(|err| err.to_string())?;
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

        // A mod folder and a packed mod both read the `.toml` files at the top
        // of `rules/`, in path order. Files in folders below `rules/` are not
        // rule files (`docs/modding-sdk/tier1-spec.md`, section 3).
        for (folder, owner) in ordered_rule_folders {
            if !folder.is_file() && !folder.join("rules").is_dir() {
                continue;
            }
            let source = sources.get(&folder)?;
            for (rel, text) in source.texts("rules", ".toml", false)? {
                let shown = match &source {
                    record::ModSource::Dir(_) => folder.join(&rel).display().to_string(),
                    record::ModSource::Archive(_) => format!("{}::{rel}", folder.display()),
                };
                let changed = match owner {
                    Some(id) => book.apply_mod_toml(&text, id),
                    None => book.apply_toml(&text),
                }
                .map_err(|err| format!("{shown}: {err}"))?;
                applied_rule_files.push(folder.join(&rel));
                applied_rule_count += changed;
            }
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

        Ok(Self {
            profile,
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
        })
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
