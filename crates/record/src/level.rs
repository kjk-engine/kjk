//! The level files a mod has: area files, maps, light kinds, light bakes
//! and Jedi Academy cuts. The game and `kjk mod check` read them through
//! here, so both refuse the same mods.

use std::collections::BTreeMap;

use level_data::{AreaFile, Capability, FOLDERS, LevelPath, LevelSummary};
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;

use crate::manifest::{EngineApi, LEVEL_DATA_ENGINE_API, ModManifest};
use crate::{ModSource, ModSources, SolvedMod};

/// The area files of the mods, each with the ID of its mod, by the name of the area.
pub type AreaLayers = BTreeMap<String, Vec<(String, AreaFile)>>;

/// The files `areas/<module>.toml` of `mods`, which are in their load order.
pub fn area_layers(mods: &[SolvedMod], sources: &ModSources) -> Result<AreaLayers, String> {
    let mut layers = AreaLayers::new();
    for SolvedMod { manifest, root, .. } in mods {
        let id = &manifest.id;
        for (rel, text) in sources.get(root)?.texts("areas", ".toml", false)? {
            let Some(LevelPath::Area(module)) = LevelPath::of(&rel).transpose()? else {
                continue;
            };
            let area = AreaFile::parse(&text).map_err(|why| format!("mod {id:?}: {rel}: {why}"))?;
            if area.module != module {
                return Err(format!(
                    "mod {id:?}: {rel}: the file names {:?}, and its file name must then be {}.toml",
                    area.module, area.module
                ));
            }
            layers.entry(module).or_default().push((id.clone(), area));
        }
    }
    Ok(layers)
}

/// Reads and checks every level file of a mod. The error names the first
/// bad file.
pub fn mod_level_files(source: &ModSource) -> Result<LevelSummary, String> {
    let mut paths = Vec::new();
    for folder in FOLDERS {
        paths.extend(source.list_subdir(folder, "")?);
    }
    level_data::summarize(paths.iter().map(String::as_str), |rel| {
        source.read_file(rel, MAX_ENTRY_UNCOMPRESSED as u64)
    })
}

/// Reads the level files of a mod and checks them against its manifest.
/// A mod with level files must ask for `engine_api` 0.4 or newer, and it
/// must declare every capability its files need.
pub fn check_level_files(
    manifest: &ModManifest,
    source: &ModSource,
) -> Result<LevelSummary, String> {
    let id = &manifest.id;
    let summary = mod_level_files(source).map_err(|error| format!("mod {id}: {error}"))?;
    if summary.files == 0 {
        return Ok(summary);
    }
    if manifest.engine_api_version() < EngineApi::of(LEVEL_DATA_ENGINE_API) {
        return Err(format!(
            "mod {id} has level files, which need `[mod].engine_api = \"{LEVEL_DATA_ENGINE_API}\"` or newer, but it asks for \"{}\"",
            manifest.engine_api
        ));
    }
    let declared = manifest.capabilities.level();
    let missing: Vec<&str> = summary
        .needs
        .iter()
        .filter(|need| !declared.contains(need))
        .map(|need: &Capability| need.key())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "mod {id} has level files that need the capabilities {}, which its mod.toml does not declare under [capabilities]",
            missing.join(", ")
        ));
    }
    Ok(summary)
}
