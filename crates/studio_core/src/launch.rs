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

use crate::mod_files::{self, write_atomic};
use crate::project::{Project, TestPlayMode};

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

/// Default path for the profile that shows project `mod_id` in Studio's window:
/// `<kjk>/studio/profiles/<mod-id>-studio.toml`. Bakes, audits and tests of a
/// script use it too.
pub fn work_profile_path(
    mod_id: &str,
    var: impl Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let play = temp_profile_path(mod_id, var)?;
    Ok(play.with_file_name(format!("{}-studio.toml", validate_mod_id(mod_id)?)))
}

/// Reads the profile in `file` for a temporary profile in another folder. A
/// profile names its mods from its own folder, so their paths become whole.
pub fn read_base_profile(file: &Path) -> Result<Profile, String> {
    let named = |why: String| format!("{}: {why}", file.display());
    let text = std::fs::read_to_string(file).map_err(|why| named(why.to_string()))?;
    let mut profile = Profile::from_toml(&text).map_err(named)?;
    // A name alone has no folder in it.
    let whole = std::path::absolute(file).map_err(|why| named(why.to_string()))?;
    let folder = whole.parent().unwrap_or(&whole);
    let paths = (profile.layers.iter_mut())
        .filter_map(|layer| layer.path.as_mut())
        .chain(&mut profile.rules_override);
    for path in paths {
        *path = folder.join(&*path);
    }
    Ok(profile)
}

/// Builds an ephemeral [`Profile`] for running `project` according to its
/// [`TestPlayMode`] (plan section 5.13, decision D8, and section 11.3 of the
/// mod manager's plan):
///
/// 1. `ActiveProfile` (default) and `BaseProfile(name)`: the layers and the
///    Game setup of `base_profile` (required).
/// 2. `CleanInstall`: `Install` enabled, `Override` and `Workshop` disabled.
/// 3. `WithInstallOverrides`: `Install`, `Override`, and `Workshop` enabled.
///
/// The project is in the profile once, from its own folder, so every save in
/// Studio is picked up without packing. When `base_profile` has the project
/// already, it keeps its place in the load order, and a layer that is on counts
/// before one that is off. Otherwise it loads last. The mods that the project
/// needs are turned on, and the missing ones load before it.
pub fn build_test_profile(
    project: &Project,
    base_profile: Option<&Profile>,
    required_mod_paths: &BTreeMap<String, PathBuf>,
) -> Result<Profile, String> {
    let game = Game::from_key(&project.game)
        .ok_or_else(|| format!("unknown game key {:?}", project.game))?;
    let name = format!("studio-test-{}", project.id);
    let mut profile = match &project.test_play {
        TestPlayMode::ActiveProfile | TestPlayMode::BaseProfile(_) => {
            let base = base_profile
                .ok_or("The test-play profile is missing. Choose one in kjk Studio's Play menu.")?;
            if base.game != game {
                return Err(format!(
                    "The test-play profile \"{}\" is for another game. Choose another profile in the Play menu.",
                    base.name
                ));
            }
            Profile {
                name,
                manager: Default::default(),
                ..base.clone()
            }
        }
        TestPlayMode::CleanInstall => {
            let mut stock = Profile::stock(&name, game);
            for layer in &mut stock.layers {
                layer.enabled = layer.kind == LayerKind::Install;
            }
            stock
        }
        TestPlayMode::WithInstallOverrides => Profile::stock(&name, game),
    };

    // The project's own layers go, and one of them says where it loads and
    // which of its files the player hid.
    let mut own = mod_layer(&project.id, &project.folder);
    let mut place: Option<(bool, usize)> = None;
    let mut layers = Vec::new();
    for layer in std::mem::take(&mut profile.layers) {
        if !is_in(&layer, &project.folder) && !has_mod(&layer, &project.id) {
            layers.push(layer);
        } else if place.is_none_or(|(on, _)| layer.enabled || !on) {
            own.hidden_files = layer.hidden_files;
            place = Some((layer.enabled, layers.len()));
        }
    }
    let place = place.map(|(_, at)| at);
    // Another mod can have the project's id as the name of its layer.
    let mut number = 2;
    while layers.iter().any(|layer| layer.name == own.name) {
        own.name = format!("{}-{number}", project.id);
        number += 1;
    }

    let mut added = Vec::new();
    for req_id in &project.requires_mods {
        let lower = req_id.to_ascii_lowercase();
        let there: Vec<usize> = (0..layers.len())
            .filter(|at| has_mod(&layers[*at], &lower))
            .collect();
        if let Some(last) = there.last() {
            if !there.iter().any(|at| layers[*at].enabled) {
                layers[*last].enabled = true;
            }
            continue;
        }
        let path = required_mod_paths
            .get(&lower)
            .or_else(|| required_mod_paths.get(req_id))
            .ok_or_else(|| {
                format!(
                    "The project needs the mod {req_id}, and kjk has no copy of it for this game. Add the mod in the kjk launcher."
                )
            })?;
        added.push(mod_layer(&lower, path));
    }
    added.push(own);
    let place = place.unwrap_or(layers.len());
    layers.splice(place..place, added);
    profile.layers = layers;
    Ok(profile)
}

/// A layer with the mod in `path`, which is a folder or a packed mod.
fn mod_layer(name: &str, path: &Path) -> ProfileLayer {
    ProfileLayer {
        name: name.to_string(),
        kind: if path.is_file() {
            LayerKind::KjkMod
        } else {
            LayerKind::ModFolder
        },
        path: Some(path.to_path_buf()),
        namespace: None,
        enabled: true,
        hidden_files: Vec::new(),
    }
}

/// Atomically writes `profile` to `path` and verifies it parses back cleanly.
pub fn write_temp_profile(path: &Path, profile: &Profile) -> Result<PathBuf, String> {
    let text = profile.to_toml();
    Profile::from_toml(&text)
        .map_err(|err| format!("internal error: generated profile failed validation: {err}"))?;
    write_atomic(path, text.as_bytes())?;
    Ok(path.to_path_buf())
}

/// Discovers mods of `game` by id inside `search_roots` (such as kjk's `mods/`
/// folder and profile mod folders, per decision D8). Supports both mod folders
/// (`mod.toml`) and packed `.kjkmod` archives.
pub fn find_required_mods(
    mod_ids: &[String],
    game: Game,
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
            if let Some(manifest) = manifest_of(&path).filter(|manifest| manifest.game == game) {
                let lower = manifest.id.to_ascii_lowercase();
                if wanted.contains(&lower) {
                    found.entry(lower).or_insert(path);
                }
            }
        }
    }
    found
}

/// The `mod.toml` of the mod in `path`, which is a folder or a packed mod.
fn manifest_of(path: &Path) -> Option<ModManifest> {
    if path.is_dir() {
        mod_files::read_text(path, &path.join("mod.toml"))
            .ok()
            .and_then(|text| ModManifest::from_toml(&text).ok())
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
    } else {
        None
    }
}

/// The name of the layer that is on in `profile` and has its files in `folder`.
pub fn layer_of(profile: &Profile, folder: &Path) -> Option<String> {
    (profile.layers.iter())
        .find(|layer| layer.enabled && is_in(layer, folder))
        .map(|layer| layer.name.clone())
}

/// Whether `folder` has the files of `layer`.
fn is_in(layer: &ProfileLayer, folder: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    (layer.path.as_deref()).is_some_and(|path| real(path) == real(folder))
}

/// Whether `layer` is the mod `mod_id`. The mod's own `mod.toml` says so. The
/// name of the layer counts only when that file cannot be read. A folder
/// without a `mod.toml` is a mod without an id.
fn has_mod(layer: &ProfileLayer, mod_id: &str) -> bool {
    if !matches!(layer.kind, LayerKind::ModFolder | LayerKind::KjkMod) {
        return false;
    }
    let path = layer.path.as_deref().unwrap_or(Path::new(""));
    match manifest_of(path) {
        Some(manifest) => manifest.id.eq_ignore_ascii_case(mod_id),
        None if path.is_dir() && !path.join("mod.toml").is_file() => false,
        None => layer.name.eq_ignore_ascii_case(mod_id),
    }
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
