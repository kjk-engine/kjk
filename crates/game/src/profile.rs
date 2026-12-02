//! Loaded mod staging profiles and runtime rulebook overlay resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rules::RuleBook;
use vfs::profile::{LayerKind, Profile};

/// Validated [`Profile`] paired with its resolved base directory and frozen
/// runtime [`RuleBook`] built from enabled mod-folder `rules/*.toml` overlays
/// plus any profile-level `rules_override`.
#[derive(Clone, Debug)]
pub struct LoadedProfile {
    pub profile: Profile,
    pub base_dir: PathBuf,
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

    /// Resolves rule overlays for an already-parsed [`Profile`], using
    /// `base_dir` (defaulting to `.`) for relative layer and override paths.
    pub fn from_profile(profile: Profile, base_dir: Option<&Path>) -> Result<Self, String> {
        let base_dir = base_dir
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let mut book = RuleBook::defaults();
        let mut applied_rule_files = Vec::new();
        let mut applied_rule_count = 0usize;

        for layer in &profile.layers {
            if !layer.enabled || layer.kind != LayerKind::ModFolder {
                continue;
            }
            let Some(rel) = &layer.path else {
                continue;
            };
            let folder = resolve_path(&base_dir, rel);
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
