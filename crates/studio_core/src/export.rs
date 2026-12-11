//! Export planner for `.kjkmod` archives (plan section 5.14, decision D9).
//!
//! Studio has one export path: packing the mod folder as a `.kjkmod`
//! archive (no export for the original games, D9). Before packing,
//! [`plan_export`] checks the manifest and level files, walks the mod
//! folder skipping editor-only and system files (with symlink-cycle and
//! depth-64 protection), and compares sizes and counts against both the
//! `KJKM` archive hard limits and the 64 MiB co-op sync limit.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use record::{ModManifest, ModSource, check_level_files};
use vfs::kjkm::{
    MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_ENTRY_UNCOMPRESSED, MAX_PATH_BYTES, MAX_TOTAL_UNCOMPRESSED,
};

/// Co-op lobby mod sync size limit (64 MiB, plan section 5.14).
pub const COOP_SYNC_LIMIT_BYTES: u64 = 64 * 1024 * 1024;
/// Warn when a project with kept bakes reaches 80% of the co-op sync limit.
pub const COOP_SYNC_WARN_BYTES: u64 = COOP_SYNC_LIMIT_BYTES * 4 / 5;
/// Maximum directory walk depth (plan section 5.4 / finding 67).
const MAX_WALK_DEPTH: usize = 64;

/// One file that would be included in a packed `.kjkmod` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportEntry {
    pub rel_path: String,
    pub bytes: u64,
    pub is_bake: bool,
}

/// Pre-export analysis produced by [`plan_export`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPlan {
    pub mod_id: String,
    pub redistributable: bool,
    pub entries: Vec<ExportEntry>,
    pub total_bytes: u64,
    pub bake_bytes: u64,
    pub largest_entry: Option<(String, u64)>,
    pub has_kept_bakes: bool,
    /// Hard-limit or validation errors that block packing.
    pub errors: Vec<String>,
    /// Advisory warnings (for example approaching or exceeding the 64 MiB
    /// co-op sync limit with kept bakes).
    pub warnings: Vec<String>,
}

impl ExportPlan {
    /// Whether the project can be packed without hard-limit errors.
    pub fn can_pack(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Analyzes `project_folder` against `mod.toml` validation, level-file
/// capability checks, `KJKM` archive hard limits, and the 64 MiB co-op
/// sync limit.
pub fn plan_export(project_folder: &Path) -> Result<ExportPlan, String> {
    let manifest_path = project_folder.join("mod.toml");
    let manifest_text = std::fs::read_to_string(&manifest_path)
        .map_err(|err| format!("{}: {err}", manifest_path.display()))?;
    let manifest = ModManifest::from_toml(&manifest_text)
        .map_err(|err| format!("{}: {err}", manifest_path.display()))?;

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let source = ModSource::Dir(project_folder.to_path_buf());
    if let Err(err) = check_level_files(&manifest, &source) {
        errors.push(err);
    }

    let root_canon = project_folder
        .canonicalize()
        .map_err(|err| format!("{}: {err}", project_folder.display()))?;
    let mut visited = BTreeSet::new();
    visited.insert(root_canon.clone());
    let mut entries = Vec::new();
    collect_entries(
        project_folder,
        &root_canon,
        "",
        0,
        &mut visited,
        &mut entries,
        &mut errors,
    )?;
    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let mut total_bytes = 0u64;
    let mut bake_bytes = 0u64;
    let mut largest_entry: Option<(String, u64)> = None;

    for entry in &entries {
        total_bytes = total_bytes.saturating_add(entry.bytes);
        if entry.is_bake {
            bake_bytes = bake_bytes.saturating_add(entry.bytes);
        }
        if largest_entry
            .as_ref()
            .is_none_or(|(_, size)| entry.bytes > *size)
        {
            largest_entry = Some((entry.rel_path.clone(), entry.bytes));
        }
        if entry.rel_path.len() > MAX_PATH_BYTES {
            errors.push(format!(
                "Entry path {:?} is {} bytes, exceeding the {MAX_PATH_BYTES}-byte archive path limit.",
                entry.rel_path,
                entry.rel_path.len()
            ));
        }
        if entry.bytes > MAX_ENTRY_UNCOMPRESSED as u64 {
            errors.push(format!(
                "Entry {:?} is {} MiB, exceeding the 32 MiB per-entry archive limit.",
                entry.rel_path,
                mib(entry.bytes)
            ));
        }
    }

    if entries.len() > MAX_ENTRIES {
        errors.push(format!(
            "Project has {} packable files, exceeding the {MAX_ENTRIES}-entry archive limit.",
            entries.len()
        ));
    }
    if total_bytes > MAX_TOTAL_UNCOMPRESSED {
        errors.push(format!(
            "Project uncompressed size is {:.1} MiB, exceeding the 256 MiB uncompressed archive limit.",
            mib(total_bytes)
        ));
    }

    let has_kept_bakes = bake_bytes > 0;
    let archive_warn = (MAX_ARCHIVE_BYTES as u64) * 4 / 5;
    if has_kept_bakes && total_bytes >= COOP_SYNC_WARN_BYTES {
        let detail = if total_bytes > COOP_SYNC_LIMIT_BYTES {
            format!(
                "Project size ({:.1} MiB, including {:.1} MiB of kept bakes) exceeds the 64 MiB co-op sync limit.",
                mib(total_bytes),
                mib(bake_bytes)
            )
        } else {
            format!(
                "Project size ({:.1} MiB, including {:.1} MiB of kept bakes) is close to the 64 MiB co-op sync limit.",
                mib(total_bytes),
                mib(bake_bytes)
            )
        };
        warnings.push(format!(
            "{detail} Move the kept bakes into a separate client-only mod so co-op players can sync the main mod."
        ));
    } else if total_bytes > COOP_SYNC_LIMIT_BYTES && manifest.redistributable {
        warnings.push(format!(
            "Project size ({:.1} MiB) exceeds the 64 MiB co-op sync limit for redistributable mods.",
            mib(total_bytes)
        ));
    }

    if total_bytes >= archive_warn && total_bytes <= MAX_TOTAL_UNCOMPRESSED {
        let bake_hint = if has_kept_bakes {
            " Consider moving kept bakes into a separate client-only mod."
        } else {
            ""
        };
        warnings.push(format!(
            "Project size ({:.1} MiB) is close to the 128 MiB compressed / 256 MiB uncompressed archive hard limits.{bake_hint}",
            mib(total_bytes)
        ));
    }

    Ok(ExportPlan {
        mod_id: manifest.id,
        redistributable: manifest.redistributable,
        entries,
        total_bytes,
        bake_bytes,
        largest_entry,
        has_kept_bakes,
        errors,
        warnings,
    })
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn collect_entries(
    dir: &Path,
    root_canon: &Path,
    prefix: &str,
    depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ExportEntry>,
    errors: &mut Vec<String>,
) -> Result<(), String> {
    if depth > MAX_WALK_DEPTH {
        errors.push(format!(
            "Directory nesting under {:?} exceeds maximum depth of {MAX_WALK_DEPTH}.",
            dir.display()
        ));
        return Ok(());
    }
    let rd = std::fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let rel = if prefix.is_empty() {
            name_str.to_string()
        } else {
            format!("{prefix}/{name_str}")
        };
        let rel_lower = rel.to_ascii_lowercase();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let check_rel = if file_type.is_dir() {
            format!("{rel_lower}/")
        } else {
            rel_lower.clone()
        };
        if vfs::not_part_of_mod(&check_rel) {
            continue;
        }
        let path = entry.path();
        if file_type.is_symlink() {
            let Ok(canon) = path.canonicalize() else {
                errors.push(format!("Broken symbolic link in mod folder: {rel:?}."));
                continue;
            };
            if !canon.starts_with(root_canon) {
                errors.push(format!(
                    "Symbolic link {rel:?} points outside the mod folder."
                ));
                continue;
            }
            if canon.is_dir() {
                if !visited.insert(canon.clone()) {
                    errors.push(format!("Directory symbolic link loop at {rel:?}."));
                    continue;
                }
                collect_entries(&path, root_canon, &rel, depth + 1, visited, out, errors)?;
                visited.remove(&canon);
                continue;
            }
            if canon.is_file() {
                let target_rel = canon
                    .strip_prefix(root_canon)
                    .ok()
                    .map(|p| {
                        p.components()
                            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_else(|| rel_lower.clone());
                if vfs::not_part_of_mod(&target_rel) {
                    continue;
                }
                let bytes = canon.metadata().map(|m| m.len()).unwrap_or(0);
                let is_bake = rel_lower.starts_with("bakes/") || target_rel.starts_with("bakes/");
                out.push(ExportEntry {
                    rel_path: rel_lower,
                    bytes,
                    is_bake,
                });
                continue;
            }
        }
        if file_type.is_dir() {
            let canon = path
                .canonicalize()
                .map_err(|err| format!("{}: {err}", path.display()))?;
            if !visited.insert(canon.clone()) {
                errors.push(format!("Directory cycle at {rel:?}."));
                continue;
            }
            collect_entries(&path, root_canon, &rel, depth + 1, visited, out, errors)?;
            visited.remove(&canon);
        } else if file_type.is_file() {
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let is_bake = rel_lower.starts_with("bakes/");
            out.push(ExportEntry {
                rel_path: rel_lower,
                bytes,
                is_bake,
            });
        }
    }
    Ok(())
}
