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
        let sim_mod_indices =
            record::sim_mod_indices_with_stock(&self.solved_mods, Some(built_indices), Some(stock));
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
            let source = record::ModSource::open(&m.root)?;
            record::check_level_files(&m.manifest, &source)?;
        }
        let sim_mod_indices = record::sim_mod_indices(&solved_mods);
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
            if folder.is_file() {
                // Direct zero-extraction `KJKM` v1 archive (`LayerKind::KjkMod`, PR 4.4).
                let source = record::ModSource::open(&folder)?;
                let rule_entries = source.list_subdir("rules", "toml")?;
                for rel in rule_entries {
                    let text = source.read_to_string(&rel, 2 * 1024 * 1024)?;
                    let changed = match owner {
                        Some(id) => book.apply_mod_toml(&text, id),
                        None => book.apply_toml(&text),
                    }
                    .map_err(|err| format!("{}::{rel}: {err}", folder.display()))?;
                    applied_rule_files.push(folder.join(&rel));
                    applied_rule_count += changed;
                }
                continue;
            }
            let rules_dir = folder.join("rules");
            if !rules_dir.is_dir() {
                continue;
            }
            let mut entries: Vec<PathBuf> = fs::read_dir(&rules_dir)
                .map_err(|err| format!("reading mod rules dir {}: {err}", rules_dir.display()))?
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| {
                    path.is_file()
                        && path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
                })
                .collect();
            entries.sort();
            for file in entries {
                let text = fs::read_to_string(&file)
                    .map_err(|err| format!("reading mod rule overlay {}: {err}", file.display()))?;
                let changed = match owner {
                    Some(id) => book.apply_mod_toml(&text, id),
                    None => book.apply_toml(&text),
                }
                .map_err(|err| format!("{}: {err}", file.display()))?;
                applied_rule_files.push(file);
                applied_rule_count += changed;
            }
        }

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
