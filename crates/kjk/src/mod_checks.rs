//! What `kjk mod check` says about a mod's own content.

use std::path::Path;

use record::ModManifest;
use vfs::DirIndex;

/// Converts the models and pictures of `mods`, each a manifest and its
/// folder. Returns the files of each mod folder together with the files that
/// kjk made for it, and `None` for a packed mod, which has no sources. The
/// error names each file that kjk cannot convert, one on a line.
pub fn assets_checked(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
) -> Result<Vec<Option<DirIndex>>, String> {
    let store = kjk_game::installs::mod_store();
    let mut failures = Vec::new();
    let mut indices = Vec::new();
    for (manifest, dir) in mods {
        if !dir.is_dir() {
            indices.push(None);
            continue;
        }
        let id = &manifest.id;
        let unreadable = |error: std::io::Error| format!("{id}: reading the mod's folder: {error}");
        let index = DirIndex::of_mod_folder(dir).map_err(unreadable)?;
        let sources = mod_assets::Sources::of(&index);
        let done = mod_assets::convert(&sources, manifest.game, &store);
        failures.extend(
            done.failures
                .iter()
                .map(|failure| format!("{id}/{failure}")),
        );
        warnings.extend(sources.unused.iter().map(|unused| format!("{id}/{unused}")));
        warnings.extend(sources.replaced.iter().map(|(source, ready)| {
            format!(
                "{id}/{}: the mod also has {ready}, so the game uses that file and not this one",
                source.file
            )
        }));
        let files = done.files.iter();
        let index = index
            .with_files(files.map(|(rel, path)| (rel.as_str(), path.as_path())))
            .map_err(unreadable)?;
        indices.push(Some(index));
    }
    if failures.is_empty() {
        Ok(indices)
    } else {
        Err(failures.join("\n"))
    }
}
