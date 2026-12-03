//! Loaded mod staging profiles and runtime rulebook overlay resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rules::RuleBook;
use vfs::profile::{LayerKind, Profile};

/// Validated [`Profile`] paired with its resolved base directory, solved
/// Tier-1 mods (`mod.toml`), and frozen runtime [`RuleBook`] built from
/// enabled mod-folder `rules/*.toml` overlays plus any profile-level
/// `rules_override`.
#[derive(Clone, Debug)]
pub struct LoadedProfile {
    pub profile: Profile,
    pub base_dir: PathBuf,
    pub solved_mods: Vec<record::SolvedMod>,
    pub rules: Arc<RuleBook>,
    pub applied_rule_files: Vec<PathBuf>,
    pub applied_rule_count: usize,
}

impl LoadedProfile {
    /// Reads, validates, and resolves a profile TOML file from disk without
    /// modifying any install directory.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let profile = Profile::from_file(path)?;
        let base_dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
        Self::from_profile(profile, base_dir)
    }

    /// Resolves mod load order and rule overlays for an already-parsed [`Profile`],
    /// using `base_dir` (defaulting to `.`) for relative layer and override paths.
    pub fn from_profile(profile: Profile, base_dir: Option<&Path>) -> Result<Self, String> {
        let base_dir = base_dir
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let mut mod_entries = Vec::new();
        let mut plain_folders = Vec::new();

        for (idx, layer) in profile.layers.iter().enumerate() {
            if !layer.enabled || layer.kind != LayerKind::ModFolder {
                continue;
            }
            let Some(rel) = &layer.path else {
                continue;
            };
            let folder = resolve_path(&base_dir, rel);
            let manifest_path = folder.join("mod.toml");
            if manifest_path.is_file() {
                let manifest = record::ModManifest::from_file(&manifest_path)?;
                mod_entries.push(record::ModEntry {
                    manifest,
                    root: folder,
                    profile_index: Some(idx),
                });
            } else {
                plain_folders.push(folder);
            }
        }

        let solved =
            record::solve_order(&mod_entries, Some(profile.game)).map_err(|err| err.to_string())?;
        let solved_mods = solved.mods;

        let mut book = RuleBook::defaults();
        let mut applied_rule_files = Vec::new();
        let mut applied_rule_count = 0usize;

        for folder in plain_folders
            .into_iter()
            .chain(solved_mods.iter().map(|m| m.root.clone()))
        {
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
                let changed = book
                    .apply_toml(&text)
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
            rules: Arc::new(book),
            applied_rule_files,
            applied_rule_count,
        })
    }
}

fn resolve_path(base: &Path, path: &Path) -> PathBuf {
    if path.is_relative() {
        base.join(path)
    } else {
        path.to_path_buf()
    }
}
