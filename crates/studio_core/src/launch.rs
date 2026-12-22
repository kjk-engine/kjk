//! Ephemeral test-play `--profile` builder and test-save folder helper
//! (plan section 5.13, decision D8).
//!
//! Studio launches `kjk` as a child process for test play, lightmap bakes,
//! collision audits, and script/conversation trials. Every launch writes a
//! temporary profile atomically into `<kjk>/studio/profiles/` and passes it
//! via `--profile`, never mutating any game install folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use record::{ModManifest, validate_mod_id};
use vfs::Game;
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::project::{Project, TestPlayMode, write_atomic};

/// Dedicated save folder for test plays of project `mod_id`:
/// `<kjk>/studio/test-saves/<mod-id>/` (plan section 5.7).
pub fn test_saves_folder(
    mod_id: &str,
    var: impl Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let id = validate_mod_id(mod_id)?;
    let studio =
        crate::studio_folder(var).ok_or_else(|| "no Studio folder: set KJK_HOME".to_string())?;
    Ok(studio.join("test-saves").join(id))
}

/// Default path for the ephemeral test-play profile of project `mod_id`:
/// `<kjk>/studio/profiles/<mod-id>-test-play.toml`.
pub fn temp_profile_path(
    mod_id: &str,
    var: impl Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let id = validate_mod_id(mod_id)?;
    let studio =
        crate::studio_folder(var).ok_or_else(|| "no Studio folder: set KJK_HOME".to_string())?;
    Ok(studio.join("profiles").join(format!("{id}-test-play.toml")))
}

/// Builds an ephemeral [`Profile`] for running `project` according to its
/// [`TestPlayMode`] (plan section 5.13, decision D8):
///
/// 1. `CleanInstall` (default): `Install` enabled, `Override` and
///    `Workshop` explicitly disabled, `project.requires_mods` mounted in
///    order, and `project.folder` mounted last.
/// 2. `BaseProfile(name)`: starts from `base_profile` (required) with its
///    Game setup, appends any missing required mods, and appends
///    `project.folder` last.
/// 3. `WithInstallOverrides`: `Install`, `Override`, and `Workshop` all
///    enabled, followed by required mods and `project.folder` last.
pub fn build_test_profile(
    project: &Project,
    base_profile: Option<&Profile>,
    required_mod_paths: &BTreeMap<String, PathBuf>,
) -> Result<Profile, String> {
    let game = Game::from_key(&project.game)
        .ok_or_else(|| format!("unknown game key {:?}", project.game))?;
    let mut layers = Vec::new();
    let mut rules_override = None;
    let mut foundation = Default::default();

    match &project.test_play {
        TestPlayMode::CleanInstall => {
            layers.push(ProfileLayer {
                name: "install".to_string(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
            layers.push(ProfileLayer {
                name: "override".to_string(),
                kind: LayerKind::Override,
                path: None,
                namespace: None,
                enabled: false,
                hidden_files: Vec::new(),
            });
            layers.push(ProfileLayer {
                name: "workshop".to_string(),
                kind: LayerKind::Workshop,
                path: None,
                namespace: None,
                enabled: false,
                hidden_files: Vec::new(),
            });
        }
        TestPlayMode::BaseProfile(name) => {
            let base = base_profile
                .ok_or_else(|| format!("Base profile {name:?} was not provided for test play."))?;
            if base.game != game {
                return Err(format!(
                    "Base profile {:?} targets {}, not {}.",
                    base.name,
                    base.game.key(),
                    game.key()
                ));
            }
            layers.extend(
                base.layers
                    .iter()
                    .filter(|layer| !layer_matches_mod_id(layer, &project.id))
                    .cloned(),
            );
            rules_override = base.rules_override.clone();
            foundation = base.foundation.clone();
        }
        TestPlayMode::WithInstallOverrides => {
            layers.push(ProfileLayer {
                name: "install".to_string(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
            layers.push(ProfileLayer {
                name: "override".to_string(),
                kind: LayerKind::Override,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
            layers.push(ProfileLayer {
                name: "workshop".to_string(),
                kind: LayerKind::Workshop,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
        }
    }

    for req_id in &project.requires_mods {
        let lower = req_id.to_ascii_lowercase();
        let already_in_base = layers
            .iter()
            .any(|l| l.enabled && layer_matches_mod_id(l, &lower));
        if already_in_base {
            continue;
        }
        let path = required_mod_paths
            .get(&lower)
            .or_else(|| required_mod_paths.get(req_id))
            .ok_or_else(|| {
                format!("Required mod {req_id:?} was not found in the mods or profile folders.")
            })?;
        let kind = if path.is_file() {
            LayerKind::KjkMod
        } else {
            LayerKind::ModFolder
        };
        layers.push(ProfileLayer {
            name: lower,
            kind,
            path: Some(path.clone()),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        });
    }

    // Mount the Studio project folder itself LAST so every save in Studio is
    // picked up directly without packing.
    layers.push(ProfileLayer {
        name: project.id.clone(),
        kind: LayerKind::ModFolder,
        path: Some(project.folder.clone()),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    });

    Ok(Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: format!("studio-test-{}", project.id),
        game,
        layers,
        rules_override,
        foundation,
        manager: Default::default(),
    })
}

/// Atomically writes `profile` to `path` and verifies it parses back cleanly.
pub fn write_temp_profile(path: &Path, profile: &Profile) -> Result<PathBuf, String> {
    let text = profile.to_toml();
    Profile::from_toml(&text)
        .map_err(|err| format!("internal error: generated profile failed validation: {err}"))?;
    write_atomic(path, text.as_bytes())?;
    Ok(path.to_path_buf())
}

/// Discovers mods by id inside `search_roots` (such as kjk's `mods/` folder
/// and profile mod folders, per decision D8). Supports both mod folders
/// (`mod.toml`) and packed `.kjkmod` archives.
pub fn find_required_mods(
    mod_ids: &[String],
    search_roots: &[PathBuf],
) -> BTreeMap<String, PathBuf> {
    let wanted: std::collections::BTreeSet<String> =
        mod_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
    let mut found = BTreeMap::new();
    if wanted.is_empty() {
        return found;
    }
    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(id) = read_layer_mod_id(&path) {
                let lower = id.to_ascii_lowercase();
                if wanted.contains(&lower) && !found.contains_key(&lower) {
                    found.insert(lower, path);
                }
            }
        }
    }
    found
}

fn read_layer_mod_id(path: &Path) -> Option<String> {
    if path.is_dir() {
        let manifest_path = path.join("mod.toml");
        std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|text| ModManifest::from_toml(&text).ok())
            .map(|m| m.id)
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("kjkmod"))
    {
        record::ModSource::open(path)
            .ok()
            .and_then(|src| src.read_file("mod.toml", 1024 * 1024).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| ModManifest::from_toml(&text).ok())
            .map(|m| m.id)
    } else {
        None
    }
}

fn layer_matches_mod_id(layer: &ProfileLayer, mod_id: &str) -> bool {
    if !matches!(layer.kind, LayerKind::ModFolder | LayerKind::KjkMod) {
        return false;
    }
    if layer.name.eq_ignore_ascii_case(mod_id) {
        return true;
    }
    layer
        .path
        .as_deref()
        .and_then(read_layer_mod_id)
        .is_some_and(|id| id.eq_ignore_ascii_case(mod_id))
}

/// Builds the CLI arguments for launching `kjk` in test-play mode with
/// `--profile`, optional `--bake`, and optional `--headless`.
pub fn test_play_args(
    profile_path: &Path,
    module: &str,
    bake_folder: Option<&Path>,
    headless: bool,
) -> Vec<String> {
    let mut args = vec![
        "--profile".to_string(),
        profile_path.to_string_lossy().into_owned(),
    ];
    if let Some(bake) = bake_folder {
        args.push("--bake".to_string());
        args.push(bake.to_string_lossy().into_owned());
    }
    args.push("play".to_string());
    args.push("--stage".to_string());
    args.push(module.to_string());
    if headless {
        args.push("--headless".to_string());
    }
    args
}
