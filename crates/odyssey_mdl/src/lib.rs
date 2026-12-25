//! Rust-native Odyssey `.mdl`/`.mdx`/`.tpc` ↔ `.glb` model compiler and
//! contract validator (`kjk mdl`), built directly on `fmt_odyssey` without any
//! Bevy or Blender dependencies.

pub mod check;
pub mod coord;
pub mod glb;
pub mod limits;
pub mod mesh_ops;
pub mod mod_source;
pub mod pack;
pub mod shapes;
pub mod sidecar;
pub mod tex;
pub mod unpack;

use std::fs;
use std::path::{Path, PathBuf};

/// Writes `bytes` to `path` atomically via a sibling `.tmp` file + rename.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("creating directory {}: {e}", parent.display()))?;
    }
    let tmp = tmp_path_for(path);
    fs::write(&tmp, bytes).map_err(|e| format!("writing {}: {e}", tmp.display()))?;
    if let Err(rename_err) = fs::rename(&tmp, path) {
        // On Windows, replacing an existing file with `fs::rename` can fail if another handle
        // touched it or on certain filesystems; remove and retry cleanly.
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!(
                    "atomically replacing {} (initial: {rename_err}): {e}",
                    path.display()
                )
            })?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "renaming {} -> {}: {rename_err}",
                tmp.display(),
                path.display()
            ));
        }
    }
    Ok(())
}

/// Writes an `.mdl` and `.mdx` pair atomically into `mdl_path` and `mdx_path`.
/// Writes and renames `.mdx` first and `.mdl` last so file watchers treating
/// `.mdl` as the commit signal never observe a new `.mdl` paired with a stale
/// or absent `.mdx`.
pub fn write_mdl_mdx_atomic(
    mdl_path: &Path,
    mdx_path: &Path,
    mdl: &[u8],
    mdx: &[u8],
) -> Result<(), String> {
    write_file_atomic(mdx_path, mdx)?;
    write_file_atomic(mdl_path, mdl)?;
    Ok(())
}

/// Reads an `.mdl` file and its sibling `.mdx` file (if present, else empty).
pub fn read_mdl_mdx(mdl_path: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mdl = fs::read(mdl_path).map_err(|e| format!("reading {}: {e}", mdl_path.display()))?;
    let mdx_path = mdl_path.with_extension("mdx");
    let mdx = if mdx_path.exists() {
        fs::read(&mdx_path).map_err(|e| format!("reading {}: {e}", mdx_path.display()))?
    } else {
        Vec::new()
    };
    Ok((mdl, mdx))
}

fn tmp_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(format!(".tmp.{}", std::process::id()));
    PathBuf::from(os)
}
