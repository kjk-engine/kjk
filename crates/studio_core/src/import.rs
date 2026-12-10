//! Importer for legacy `kjk-editor` 0.20.x projects and `override/kjk-*`
//! exports (plan section 5.15, decision D10).
//!
//! **Removal policy (decision D10, plan section 5.15):** this importer is
//! removed two releases after the first release of kjk Studio, or three
//! months after it, whichever is later. The game itself never reads old
//! projects or `override/kjk-*` files; only kjk Studio imports them.
//!
//! What this importer converts:
//! - Old `kjk-editor` 0.20.x project folders (`project.toml`, `<area>.git`,
//!   `<area>.are`, `kjk-area*.toml`, `kjk-map*.toml`, `kjk-lighting.toml`,
//!   `global.jrl`, templates, `.dlg`, `.nss`, `modules/<map>.mod`).
//! - Old `override/kjk-*` exports (`kjk-mod-<name>.toml`,
//!   `kjk-area-<area>.toml`, `kjk-lighting-*.toml`, `kjk-journal-*.jrl`,
//!   plus exported override and `modules/*.mod` files), returning the list
//!   of old files the player can delete after reviewing the import.
//! - Legacy unnamed `[[link]]`, `[[light]]`, and `[[lamp]]` entries are
//!   given deterministic `<mod-id>.<kind>-N` names (D10, D19).
//! - Legacy exported `modules/<map>.mod` files that have no map recipe are
//!   kept under `modules/<map>.mod` with `redistributable = false` (D10).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use level_data::area::{
    AreaFile, BoxRole, CollisionBox, EVERY_START, Effect, Fixture, Lamp, Light, LinkKind, NavLink,
    PITCH_START, Panel, Prop, Source, Sun,
};
use level_data::kinds::{LightKind, Shine};
use level_data::map::{MapFile, MapRoom, RoomSource};
use record::validate_mod_id;

use crate::area::{NEW_PANEL, effect_path};
use crate::journal;
use crate::project::{Level, OtherArea, Project, write_atomic};
use crate::template::{self, Template};

/// Result returned by [`import_old_project`] and [`import_override_export`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub mod_id: String,
    pub dest_folder: PathBuf,
    pub redistributable: bool,
    pub warnings: Vec<String>,
    /// Old `override/kjk-*` (and legacy export) files that the player can
    /// safely delete after verifying the imported mod folder.
    pub removable_old_files: Vec<PathBuf>,
}

/// Converts a legacy `kjk-editor` 0.20.x project folder into a valid
/// `engine_api = "0.4"` kjk Studio mod folder at `dest_folder`.
pub fn import_old_project(
    old_folder: &Path,
    dest_folder: &Path,
    mod_id_override: Option<&str>,
) -> Result<ImportReport, String> {
    let project_toml = old_folder.join("project.toml");
    let text = std::fs::read_to_string(&project_toml)
        .map_err(|err| format!("{}: {err}", project_toml.display()))?;
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("{}: {err}", project_toml.display()))?;

    let game = doc
        .get("game")
        .and_then(toml_edit::Item::as_str)
        .ok_or("legacy project.toml missing `game`")?
        .to_ascii_lowercase();
    let home_module = doc
        .get("module")
        .and_then(toml_edit::Item::as_str)
        .ok_or("legacy project.toml missing `module`")?
        .to_ascii_lowercase();
    let home_area = doc
        .get("area")
        .and_then(toml_edit::Item::as_str)
        .ok_or("legacy project.toml missing `area`")?
        .to_ascii_lowercase();
    let version = doc
        .get("version")
        .and_then(toml_edit::Item::as_str)
        .map(normalize_version)
        .unwrap_or_else(|| "0.1.0".to_string());

    let folder_name = old_folder
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("imported-project");
    let raw_id = mod_id_override.unwrap_or(folder_name);
    let mod_id = sanitize_mod_id(raw_id)?;

    let mut level_pairs: Vec<(String, String)> = vec![(home_module.clone(), home_area.clone())];
    for pair in parse_pair_array(&doc, "levels") {
        if !level_pairs.contains(&pair) {
            level_pairs.push(pair);
        }
    }

    // Legacy 0.20.x `project.toml` stores `others = [[module, area], ...]` as
    // an array of pairs (matching `levels`). Fall back to an `[others]` table
    // only if a hand-written file used `area = "module"`.
    let mut other_pairs: Vec<(String, String)> = parse_pair_array(&doc, "others");
    if other_pairs.is_empty()
        && let Some(tbl) = doc.get("others").and_then(toml_edit::Item::as_table)
    {
        for (area, val) in tbl.iter() {
            if let Some(module) = val.as_str() {
                other_pairs.push((module.to_ascii_lowercase(), area.to_ascii_lowercase()));
            }
        }
    }

    let mut warnings = Vec::new();

    // Load home level GIT
    let home_git = read_legacy_gff(old_folder, &home_area, "git")?;
    let mut project = Project::new(
        &mod_id,
        folder_name,
        dest_folder.to_path_buf(),
        &game,
        &home_module,
        &home_area,
        home_git,
    )?;
    project.version = version;

    // Load each level's ARE, kjk-area*.toml, and kjk-map*.toml
    for (idx, (module, area)) in level_pairs.iter().enumerate() {
        let is_home = idx == 0;
        let area_path = if is_home {
            old_folder.join("kjk-area.toml")
        } else {
            old_folder.join(format!("kjk-area-{area}.toml"))
        };
        let area_file = if area_path.is_file() {
            let src = std::fs::read_to_string(&area_path)
                .map_err(|err| format!("{}: {err}", area_path.display()))?;
            parse_legacy_area(&src, module, &mod_id)?
        } else {
            AreaFile {
                module: module.clone(),
                ..AreaFile::default()
            }
        };

        let map_path = if is_home {
            old_folder.join("kjk-map.toml")
        } else {
            old_folder.join(format!("kjk-map-{area}.toml"))
        };
        let map_file = if map_path.is_file() {
            let src = std::fs::read_to_string(&map_path)
                .map_err(|err| format!("{}: {err}", map_path.display()))?;
            Some(parse_legacy_map(&src, module)?)
        } else {
            None
        };

        let are = read_opt_legacy_gff(old_folder, area, "are")?;
        if is_home {
            project.area_file = area_file;
            project.are = are;
            project.map = map_file;
        } else {
            let git = read_legacy_gff(old_folder, area, "git")?;
            project.parked.insert(
                module.clone(),
                Level {
                    area: area.clone(),
                    git,
                    area_file,
                    are,
                    map: map_file,
                },
            );
        }
    }

    // Other areas
    for (module, area) in other_pairs {
        if let Some(git) = read_opt_legacy_gff(old_folder, &area, "git")? {
            project.others.insert(area, OtherArea { module, git });
        }
    }

    // Legacy lighting (kjk-lighting.toml)
    let lighting_path = old_folder.join("kjk-lighting.toml");
    if lighting_path.is_file() {
        let src = std::fs::read_to_string(&lighting_path)
            .map_err(|err| format!("{}: {err}", lighting_path.display()))?;
        let (kinds, mut bake_levels) = parse_legacy_lighting(&src)?;
        project.kinds = kinds;
        if let Some(home_levels) = bake_levels.remove(&home_module) {
            project.levels = home_levels;
        }
        project.parked_levels = bake_levels;
    }

    // Templates, conversations, scripts, and global.jrl
    import_loose_files(old_folder, &mut project, dest_folder)?;

    // Legacy modules/*.mod without a recipe -> keep with redistributable = false (D10)
    let legacy_mods_dir = old_folder.join("modules");
    if legacy_mods_dir.is_dir() {
        let mut copied_mod = false;
        for entry in std::fs::read_dir(&legacy_mods_dir)
            .map_err(|err| format!("{}: {err}", legacy_mods_dir.display()))?
            .flatten()
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mod"))
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let has_recipe = project.map.as_ref().is_some_and(|m| m.module == stem)
                    || project.parked.get(&stem).is_some_and(|l| l.map.is_some());
                if !has_recipe {
                    let bytes =
                        std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
                    write_atomic(
                        &dest_folder.join("modules").join(format!("{stem}.mod")),
                        &bytes,
                    )?;
                    copied_mod = true;
                }
            }
        }
        if copied_mod {
            project.redistributable = false;
            warnings.push(
                "Kept legacy modules/*.mod without a map recipe and marked redistributable = false."
                    .to_string(),
            );
        }
    }

    project.save()?;
    Ok(ImportReport {
        mod_id: project.id,
        dest_folder: dest_folder.to_path_buf(),
        redistributable: project.redistributable,
        warnings,
        removable_old_files: Vec::new(),
    })
}

/// Converts a legacy `override/kjk-*` export (identified by its
/// `override/kjk-mod-<name>.toml` manifest, or by scanning `kjk-*` files in
/// `override_folder`) into a valid `engine_api = "0.4"` kjk Studio mod
/// folder at `dest_folder`.
///
/// Returns `removable_old_files` listing every legacy `override/kjk-*`
/// (and manifest-listed) file the player can delete after import.
pub fn import_override_export(
    override_folder: &Path,
    dest_folder: &Path,
    game: &str,
    mod_name_filter: Option<&str>,
) -> Result<ImportReport, String> {
    let mut removable = Vec::new();
    let mut warnings = Vec::new();

    let install_root = override_folder.parent().unwrap_or(override_folder);
    let allowed_roots = [
        override_folder.to_path_buf(),
        install_root.join("modules"),
    ];

    // Locate kjk-mod-<name>.toml if present.
    let manifest_file = find_legacy_mod_manifest(override_folder, mod_name_filter)?;
    let (raw_name, version, listed_files) = match &manifest_file {
        Some(path) => {
            let resolved_manifest = crate::inside(path, &allowed_roots)?;
            removable.push(resolved_manifest.clone());
            let text = std::fs::read_to_string(&resolved_manifest)
                .map_err(|err| format!("{}: {err}", resolved_manifest.display()))?;
            parse_legacy_mod_manifest(&text, &resolved_manifest)?
        }
        None => {
            let name = mod_name_filter.unwrap_or("imported-override-mod");
            (name.to_string(), "0.1.0".to_string(), Vec::new())
        }
    };

    let mod_id = sanitize_mod_id(&raw_name)?;

    // Gather all relevant files in override_folder (manifest-listed + kjk-* prefix).
    // Maps lowercase module name -> (lowercase area resref, AreaFile).
    let mut area_files: BTreeMap<String, (String, AreaFile)> = BTreeMap::new();
    let mut gits: BTreeMap<String, Gff> = BTreeMap::new();
    let mut ares: BTreeMap<String, Gff> = BTreeMap::new();
    let mut templates: BTreeMap<String, Template> = BTreeMap::new();
    let mut conversations: BTreeMap<String, Gff> = BTreeMap::new();
    let mut own_quest_tags = std::collections::BTreeSet::new();
    let mut kinds: Vec<LightKind> = Vec::new();
    let mut scripts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut kept_legacy_mod = false;

    let mut candidates: Vec<PathBuf> = Vec::new();
    if !listed_files.is_empty() {
        for rel in &listed_files {
            let path =
                resolve_manifest_path(rel, override_folder, install_root, &allowed_roots)?;
            if path.is_file() {
                candidates.push(path);
            }
        }
    } else {
        for entry in std::fs::read_dir(override_folder)
            .map_err(|err| format!("{}: {err}", override_folder.display()))?
            .flatten()
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.starts_with("kjk-")
                && let Ok(resolved) = crate::inside(&path, &allowed_roots)
            {
                candidates.push(resolved);
            }
        }
    }

    for path in candidates {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let lower = file_name.to_ascii_lowercase();
        if !removable.contains(&path) {
            removable.push(path.clone());
        }

        if let Some(stem_area) = lower
            .strip_prefix("kjk-area-")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            let src = std::fs::read_to_string(&path)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            let (hdr_module, hdr_area) = parse_legacy_area_header(&src)?;
            let area_name = hdr_area.unwrap_or_else(|| stem_area.to_string());
            let module_name = hdr_module.unwrap_or_else(|| area_name.clone());
            let parsed = parse_legacy_area(&src, &module_name, &mod_id)?;
            area_files.insert(module_name, (area_name, parsed));
            continue;
        }
        if lower.starts_with("kjk-lighting") && lower.ends_with(".toml") {
            let src = std::fs::read_to_string(&path)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            let (parsed_kinds, _) = parse_legacy_lighting(&src)?;
            kinds.extend(parsed_kinds);
            continue;
        }
        if lower.starts_with("kjk-journal") && lower.ends_with(".jrl") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let jrl = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            for cat in jrl.root.list("Categories") {
                let tag = journal::category_tag(cat).to_ascii_lowercase();
                if !tag.is_empty() {
                    own_quest_tags.insert(tag);
                }
            }
            templates.insert(
                journal::NAME.to_string(),
                Template {
                    restype: ResType::JRL,
                    from: journal::NAME.to_string(),
                    gff: jrl,
                },
            );
            continue;
        }
        if lower.ends_with(".mod") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            write_atomic(&dest_folder.join("modules").join(&lower), &bytes)?;
            kept_legacy_mod = true;
            continue;
        }
        if let Some(stem) = lower.strip_suffix(".git") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            gits.insert(stem.to_string(), gff);
            continue;
        }
        if let Some(stem) = lower.strip_suffix(".are") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            ares.insert(stem.to_string(), gff);
            continue;
        }
        if let Some(stem) = lower.strip_suffix(".dlg") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            conversations.insert(stem.to_string(), gff);
            continue;
        }
        if let Some(stem) = lower.strip_suffix(".nss") {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            scripts.push((stem.to_string(), bytes));
            continue;
        }
        if let Some((stem, ext)) = lower.rsplit_once('.')
            && let Some(&(restype, _)) = template::TYPES.iter().find(|&&(_, e)| e == ext)
        {
            if restype == ResType::JRL {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            templates.insert(
                stem.to_string(),
                Template {
                    restype,
                    from: stem.to_string(),
                    gff,
                },
            );
        }
    }

    if area_files.is_empty()
        && gits.is_empty()
        && templates.is_empty()
        && conversations.is_empty()
        && kinds.is_empty()
        && scripts.is_empty()
        && !kept_legacy_mod
    {
        return Err(format!(
            "No legacy kjk-* export files found in {}.",
            override_folder.display()
        ));
    }

    let (home_module, home_area, home_area_file) = if let Some((module, (area, area_file))) =
        area_files.pop_first()
    {
        (module, area, Some(area_file))
    } else if let Some(area) = gits.keys().next().cloned() {
        (area.clone(), area, None)
    } else {
        ("imported".to_string(), "imported".to_string(), None)
    };
    let home_git = gits.remove(&home_area).unwrap_or_else(crate::git::empty);
    let mut project = Project::new(
        &mod_id,
        &raw_name,
        dest_folder.to_path_buf(),
        game,
        &home_module,
        &home_area,
        home_git,
    )?;
    project.version = version;
    if let Some(area) = home_area_file {
        project.area_file = area;
    }
    project.are = ares.remove(&home_area);
    project.templates = templates;
    project.own_quest_tags = own_quest_tags;
    project.conversations = conversations;
    project.kinds = kinds;

    // Any remaining modules from the export become parked levels.
    for (module, (area, area_file)) in area_files {
        let git = gits.remove(&area).unwrap_or_else(crate::git::empty);
        let are = ares.remove(&area);
        project.parked.insert(
            module,
            Level {
                area,
                git,
                area_file,
                are,
                map: None,
            },
        );
    }
    for (area, git) in gits {
        let are = ares.remove(&area);
        project.parked.insert(
            area.clone(),
            Level {
                area: area.clone(),
                git,
                area_file: AreaFile {
                    module: area,
                    ..AreaFile::default()
                },
                are,
                map: None,
            },
        );
    }

    if kept_legacy_mod {
        project.redistributable = false;
        warnings.push(
            "Kept legacy exported modules/*.mod without a map recipe and marked redistributable = false."
                .to_string(),
        );
    }

    for (stem, bytes) in scripts {
        write_atomic(
            &dest_folder.join("override").join(format!("{stem}.nss")),
            &bytes,
        )?;
    }

    project.save()?;
    removable.sort();
    removable.dedup();
    Ok(ImportReport {
        mod_id: project.id,
        dest_folder: dest_folder.to_path_buf(),
        redistributable: project.redistributable,
        warnings,
        removable_old_files: removable,
    })
}

fn sanitize_mod_id(raw: &str) -> Result<String, String> {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == '-');
    validate_mod_id(trimmed)
}

fn normalize_version(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "0.1.0".to_string()
    } else if !trimmed.contains('.') {
        format!("{trimmed}.0.0")
    } else {
        trimmed.to_string()
    }
}

fn read_legacy_gff(folder: &Path, stem: &str, ext: &str) -> Result<Gff, String> {
    let path = folder.join(format!("{stem}.{ext}"));
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))
}

fn read_opt_legacy_gff(folder: &Path, stem: &str, ext: &str) -> Result<Option<Gff>, String> {
    let path = folder.join(format!("{stem}.{ext}"));
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    Gff::parse(&bytes)
        .map(Some)
        .map_err(|err| format!("{}: {err}", path.display()))
}

fn import_loose_files(
    old_folder: &Path,
    project: &mut Project,
    dest_folder: &Path,
) -> Result<(), String> {
    for entry in std::fs::read_dir(old_folder)
        .map_err(|err| format!("{}: {err}", old_folder.display()))?
        .flatten()
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext_lower = ext.to_ascii_lowercase();
        let stem_lower = stem.to_ascii_lowercase();

        if ext_lower == "dlg" {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            project.conversations.insert(stem_lower, gff);
        } else if ext_lower == "nss" {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            write_atomic(
                &dest_folder
                    .join("override")
                    .join(format!("{stem_lower}.nss")),
                &bytes,
            )?;
        } else if ext_lower == "ndb" {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            write_atomic(
                &dest_folder
                    .join(crate::project::STUDIO_DIR)
                    .join("debug")
                    .join(format!("{stem_lower}.ndb")),
                &bytes,
            )?;
        } else if ext_lower == "jrl" && stem_lower == journal::NAME {
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let jrl = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            if let Some(own) = journal::own_quests(&jrl) {
                for cat in own.root.list("Categories") {
                    let tag = journal::category_tag(cat).to_ascii_lowercase();
                    if !tag.is_empty() {
                        project.own_quest_tags.insert(tag);
                    }
                }
                project.templates.insert(
                    journal::NAME.to_string(),
                    Template {
                        restype: ResType::JRL,
                        from: journal::NAME.to_string(),
                        gff: own,
                    },
                );
            }
        } else if let Some(&(restype, _)) = template::TYPES.iter().find(|&&(_, e)| e == ext_lower) {
            if restype == ResType::JRL {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            let gff = Gff::parse(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
            project.templates.insert(
                stem_lower.clone(),
                Template {
                    restype,
                    from: stem_lower,
                    gff,
                },
            );
        }
    }
    Ok(())
}

/// Parses a legacy `kjk-area*.toml` into a valid `level_data::area::AreaFile`,
/// generating deterministic `<mod-id>.<kind>-N` names for any unnamed
/// `[[link]]`, `[[light]]`, `[[lamp]]`, `[[prop]]`, `[[panel]]`, `[[box]]`,
/// or `[[effect]]` entries (decision D10 & D19).
pub fn parse_legacy_area(text: &str, module: &str, mod_id: &str) -> Result<AreaFile, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("legacy area TOML parse error: {err}"))?;
    let mut area = AreaFile {
        module: module.to_ascii_lowercase(),
        own_lights: doc.get("own_lights").and_then(toml_edit::Item::as_bool),
        ..AreaFile::default()
    };

    let make_name = |table: &toml_edit::Table, kind: &str, idx: usize| -> String {
        match table
            .get("name")
            .and_then(toml_edit::Item::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(existing) => existing.to_string(),
            None => format!("{mod_id}.{kind}-{}", idx + 1),
        }
    };

    if let Some(tables) = doc
        .get("prop")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            let source = match tbl.get("source").and_then(toml_edit::Item::as_str) {
                Some("kotor") => Source::Kotor,
                _ => Source::Ja,
            };
            let bounds = match (
                opt_triple(tbl.get("box_low")),
                opt_triple(tbl.get("box_high")),
            ) {
                (Some(low), Some(high)) => Some((low, high)),
                _ => None,
            };
            area.props.push(Prop {
                name: make_name(tbl, "prop", idx),
                source,
                model: opt_str(tbl, "model").to_ascii_lowercase(),
                position: opt_triple(tbl.get("position")).unwrap_or([0.0; 3]),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                scale: opt_f32(tbl, "scale").unwrap_or(1.0),
                solid: opt_bool(tbl, "solid").unwrap_or(false),
                bounds,
            });
        }
    }

    if let Some(tables) = doc
        .get("panel")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            area.panels.push(Panel {
                name: make_name(tbl, "panel", idx),
                texture: opt_str(tbl, "texture").to_ascii_lowercase(),
                position: opt_triple(tbl.get("position")).unwrap_or([0.0; 3]),
                size: opt_triple(tbl.get("size")).unwrap_or(NEW_PANEL.0),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                scale: opt_f32(tbl, "scale").unwrap_or(1.0),
                tile: opt_f32(tbl, "tile").unwrap_or(NEW_PANEL.1),
                offset: opt_pair(tbl.get("offset")).unwrap_or([0.0; 2]),
                solid: opt_bool(tbl, "solid").unwrap_or(true),
            });
        }
    }

    if let Some(tables) = doc.get("box").and_then(toml_edit::Item::as_array_of_tables) {
        for (idx, tbl) in tables.iter().enumerate() {
            let role = match tbl.get("role").and_then(toml_edit::Item::as_str) {
                Some("walkable") => BoxRole::Walkable,
                Some("block") => BoxRole::Block,
                Some("floor") => BoxRole::Floor,
                _ => BoxRole::Solid,
            };
            area.boxes.push(CollisionBox {
                name: make_name(tbl, "box", idx),
                centre: opt_triple(tbl.get("centre")).unwrap_or([0.0; 3]),
                size: opt_triple(tbl.get("size")).unwrap_or([1.0, 1.0, 1.0]),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                role,
            });
        }
    }

    if let Some(tables) = doc
        .get("link")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            let kind = match tbl.get("kind").and_then(toml_edit::Item::as_str) {
                Some("drop") => LinkKind::Drop,
                _ => LinkKind::Jump,
            };
            area.links.push(NavLink {
                name: make_name(tbl, "link", idx),
                kind,
                from: opt_triple(tbl.get("from")).unwrap_or([0.0; 3]),
                to: opt_triple(tbl.get("to")).unwrap_or([0.0; 3]),
            });
        }
    }

    if let Some(tables) = doc
        .get("effect")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            area.effects.push(Effect {
                name: make_name(tbl, "effect", idx),
                source: Source::Ja,
                effect: effect_path(&opt_str(tbl, "effect")),
                at: opt_triple(tbl.get("at")).unwrap_or([0.0; 3]),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                pitch: opt_f32(tbl, "pitch").unwrap_or(PITCH_START),
                every: opt_f32(tbl, "every").unwrap_or(EVERY_START),
            });
        }
    }

    if let Some(tables) = doc
        .get("light")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            area.lights.push(Light {
                name: make_name(tbl, "light", idx),
                at: opt_triple(tbl.get("at")).unwrap_or([0.0; 3]),
                colour: opt_triple(tbl.get("colour")).unwrap_or([1.0, 1.0, 1.0]),
                radius: opt_f32(tbl, "radius").unwrap_or(3.0),
                aim: opt_triple(tbl.get("aim")).unwrap_or([0.0, 0.0, 0.0]),
                cone: opt_f32(tbl, "cone").unwrap_or(0.0).max(0.0),
                way: opt_triple(tbl.get("way")).unwrap_or([0.0, 0.0, 0.0]),
                half: opt_f32(tbl, "half").unwrap_or(0.0).max(0.0),
                texture: opt_str(tbl, "texture").to_ascii_lowercase(),
                reason: opt_str(tbl, "reason"),
            });
        }
    }

    if let Some(tables) = doc
        .get("lamp")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for (idx, tbl) in tables.iter().enumerate() {
            let mesh = opt_str(tbl, "mesh").to_ascii_lowercase();
            let on = match tbl.get("on").and_then(toml_edit::Item::as_str) {
                Some("room") => Fixture::Room,
                Some("placeable") => Fixture::Placeable,
                _ if mesh.is_empty() => Fixture::Placeable,
                _ => Fixture::Room,
            };
            area.lamps.push(Lamp {
                name: make_name(tbl, "lamp", idx),
                model: opt_str(tbl, "model").to_ascii_lowercase(),
                mesh,
                on,
                at: opt_triple(tbl.get("at")).unwrap_or([0.0; 3]),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                pitch: opt_f32(tbl, "pitch").unwrap_or(0.0),
                roll: opt_f32(tbl, "roll").unwrap_or(0.0),
                reason: opt_str(tbl, "reason"),
            });
        }
    }

    if let Some(tbl) = doc.get("sun").and_then(toml_edit::Item::as_table) {
        area.sun = Some(Sun {
            at: opt_triple(tbl.get("at")).unwrap_or([0.0, 0.0, 150.0]),
            colour: opt_triple(tbl.get("colour")).unwrap_or([1.0, 1.0, 1.0]),
            multiplier: opt_f32(tbl, "multiplier").unwrap_or(1.0),
            radius: opt_f32(tbl, "radius").unwrap_or(200.0),
        });
    }

    area.check()?;
    Ok(area)
}

fn parse_legacy_map(text: &str, module: &str) -> Result<MapFile, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("legacy map TOML parse error: {err}"))?;
    let title = doc
        .get("title")
        .and_then(toml_edit::Item::as_str)
        .unwrap_or(module)
        .to_string();
    let base = doc
        .get("base")
        .and_then(toml_edit::Item::as_str)
        .ok_or("legacy kjk-map.toml missing `base`")?
        .to_ascii_lowercase();
    let entry = opt_triple(doc.get("entry")).unwrap_or([0.0; 3]);
    let entry_facing = doc
        .get("entry_facing")
        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
        .map(|v| v as f32)
        .unwrap_or(0.0);
    let ja_sky = doc
        .get("ja_sky")
        .and_then(toml_edit::Item::as_str)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty());

    let mut module_scripts = BTreeMap::new();
    if let Some(tbl) = doc
        .get("module_scripts")
        .and_then(toml_edit::Item::as_table)
    {
        for (k, v) in tbl.iter() {
            if let Some(s) = v.as_str()
                && !s.is_empty()
            {
                module_scripts.insert(k.to_string(), s.to_ascii_lowercase());
            }
        }
    }

    let mut rooms = Vec::new();
    if let Some(tables) = doc
        .get("room")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for tbl in tables.iter() {
            let source = if let (Some(level), Some(room)) = (
                tbl.get("ja_level").and_then(toml_edit::Item::as_str),
                tbl.get("ja_room").and_then(toml_edit::Item::as_str),
            ) {
                RoomSource::Ja {
                    level: level.to_ascii_lowercase(),
                    room: room.to_string(),
                }
            } else {
                RoomSource::Kotor {
                    model: opt_str(tbl, "model").to_ascii_lowercase(),
                }
            };
            rooms.push(MapRoom {
                source,
                from: opt_triple(tbl.get("from")).unwrap_or([0.0; 3]),
                position: opt_triple(tbl.get("position")).unwrap_or([0.0; 3]),
                yaw: opt_f32(tbl, "yaw").unwrap_or(0.0),
                dry: opt_bool(tbl, "dry").unwrap_or(false),
            });
        }
    }

    let map = MapFile {
        module: module.to_ascii_lowercase(),
        title,
        base,
        entry,
        entry_facing,
        module_scripts,
        ja_sky,
        rooms,
    };
    map.check()?;
    Ok(map)
}

#[allow(clippy::type_complexity)]
fn parse_legacy_lighting(
    text: &str,
) -> Result<(Vec<LightKind>, BTreeMap<String, BTreeMap<String, f32>>), String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("legacy lighting TOML parse error: {err}"))?;
    let mut kinds = Vec::new();
    if let Some(tables) = doc
        .get("kind")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for tbl in tables.iter() {
            let texture = opt_str(tbl, "texture").to_ascii_lowercase();
            let on = match tbl.get("on").and_then(toml_edit::Item::as_str) {
                Some(v) if v.eq_ignore_ascii_case("placeable") => Fixture::Placeable,
                _ => Fixture::Room,
            };
            let is_lamp = opt_bool(tbl, "lamp").unwrap_or(true);
            let shine = is_lamp.then(|| Shine {
                form: tbl
                    .get("form")
                    .and_then(toml_edit::Item::as_str)
                    .unwrap_or("point")
                    .to_string(),
                colour: opt_triple(tbl.get("colour")).unwrap_or([1.0, 1.0, 1.0]),
                reach: opt_f32(tbl, "reach").unwrap_or(2.5),
                strength: opt_f32(tbl, "strength").unwrap_or(1.0),
                cone: opt_f32(tbl, "cone").unwrap_or(0.0),
                line: opt_bool(tbl, "line").unwrap_or(false),
                gather: opt_bool(tbl, "gather").unwrap_or(false),
                off: opt_f32(tbl, "off"),
                bright: tbl.get("lamps").and_then(toml_edit::Item::as_str) == Some("bright"),
                longest: opt_f32(tbl, "longest"),
                tint: opt_bool(tbl, "tint").unwrap_or(false),
                always: opt_bool(tbl, "always").unwrap_or(false),
                grow: opt_bool(tbl, "grow").unwrap_or(false),
                dark: opt_bool(tbl, "dark").unwrap_or(false),
                lift: opt_f32(tbl, "lift"),
                door: opt_bool(tbl, "door").unwrap_or(false),
            });
            kinds.push(LightKind {
                texture,
                on,
                shine,
                reason: opt_str(tbl, "reason"),
            });
        }
    }
    let mut levels = BTreeMap::new();
    if let Some(mods) = doc.get("levels").and_then(toml_edit::Item::as_table) {
        for (module, rooms) in mods.iter() {
            if let Some(tbl) = rooms.as_table() {
                let mut map = BTreeMap::new();
                for (room, val) in tbl.iter() {
                    if let Some(num) = val
                        .as_float()
                        .or_else(|| val.as_integer().map(|v| v as f64))
                        .map(|v| v as f32)
                        .filter(|v| v.is_finite())
                    {
                        map.insert(room.to_ascii_lowercase(), num);
                    }
                }
                levels.insert(module.to_ascii_lowercase(), map);
            }
        }
    }
    Ok((kinds, levels))
}

fn find_legacy_mod_manifest(
    override_folder: &Path,
    name_filter: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let mut matches = Vec::new();
    for entry in std::fs::read_dir(override_folder)
        .map_err(|err| format!("{}: {err}", override_folder.display()))?
        .flatten()
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(stem) = lower
            .strip_prefix("kjk-mod-")
            .and_then(|rest| rest.strip_suffix(".toml"))
        {
            if let Some(wanted) = name_filter {
                if stem.eq_ignore_ascii_case(wanted) {
                    matches.push(path);
                }
            } else {
                matches.push(path);
            }
        }
    }
    matches.sort();
    Ok(matches.into_iter().next())
}

fn parse_legacy_mod_manifest(
    text: &str,
    path: &Path,
) -> Result<(String, String, Vec<String>), String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let name = doc
        .get("name")
        .and_then(toml_edit::Item::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("imported-mod")
                .trim_start_matches("kjk-mod-")
                .to_string()
        });
    let version = doc
        .get("version")
        .and_then(toml_edit::Item::as_str)
        .map(normalize_version)
        .unwrap_or_else(|| "0.1.0".to_string());
    let mut files = Vec::new();
    // Real `kjk-editor` 0.20.x manifests list entries in `[[file]]` tables
    // with `path`, `size`, and `hash` (`c85128f65:crates/level_edit/src/mods.rs`).
    if let Some(tables) = doc
        .get("file")
        .and_then(toml_edit::Item::as_array_of_tables)
    {
        for tbl in tables.iter() {
            if let Some(s) = tbl.get("path").and_then(toml_edit::Item::as_str) {
                files.push(s.to_string());
            }
        }
    }
    if files.is_empty()
        && let Some(arr) = doc.get("files").and_then(toml_edit::Item::as_array)
    {
        for val in arr.iter() {
            if let Some(s) = val.as_str() {
                files.push(s.to_string());
            }
        }
    }
    Ok((name, version, files))
}

fn parse_pair_array(doc: &toml_edit::DocumentMut, key: &str) -> Vec<(String, String)> {
    let Some(arr) = doc.get(key).and_then(toml_edit::Item::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let pair = item.as_array()?;
            if pair.len() != 2 {
                return None;
            }
            let module = pair.get(0)?.as_str()?.to_ascii_lowercase();
            let area = pair.get(1)?.as_str()?.to_ascii_lowercase();
            Some((module, area))
        })
        .collect()
}

fn parse_legacy_area_header(text: &str) -> Result<(Option<String>, Option<String>), String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err| format!("legacy area TOML parse error: {err}"))?;
    let module = doc
        .get("module")
        .and_then(toml_edit::Item::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let area = doc
        .get("area")
        .and_then(toml_edit::Item::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    Ok((module, area))
}

/// Validates and resolves a path entry from a legacy `kjk-mod-*.toml`
/// manifest, rejecting absolute paths, drive prefixes, `..` traversal, and
/// symlinks escaping `[override_folder, install_root/modules]`.
fn resolve_manifest_path(
    rel: &str,
    override_folder: &Path,
    install_root: &Path,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, String> {
    let norm = rel.replace('\\', "/");
    let trimmed = norm.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains(':') {
        return Err(format!("Unsafe legacy manifest path {rel:?}."));
    }
    let rel_path = Path::new(trimmed);
    for comp in rel_path.components() {
        match comp {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            std::path::Component::Prefix(_)
            | std::path::Component::RootDir
            | std::path::Component::ParentDir => {
                return Err(format!("Unsafe legacy manifest path {rel:?}."));
            }
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    let candidate = if lower.starts_with("override/") {
        override_folder.join(&trimmed["override/".len()..])
    } else if lower.starts_with("modules/") {
        install_root.join(trimmed)
    } else {
        override_folder.join(trimmed)
    };
    crate::inside(&candidate, allowed_roots)
        .map_err(|_| format!("Legacy manifest path {rel:?} escapes the install folders."))
}

fn opt_str(table: &toml_edit::Table, key: &str) -> String {
    table
        .get(key)
        .and_then(toml_edit::Item::as_str)
        .unwrap_or("")
        .to_string()
}

fn opt_bool(table: &toml_edit::Table, key: &str) -> Option<bool> {
    table.get(key).and_then(toml_edit::Item::as_bool)
}

fn opt_f32(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let item = table.get(key)?;
    item.as_float()
        .or_else(|| item.as_integer().map(|v| v as f64))
        .map(|v| v as f32)
        .filter(|v| v.is_finite())
}

fn opt_triple(item: Option<&toml_edit::Item>) -> Option<[f32; 3]> {
    let arr = item?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let mut out = [0.0f32; 3];
    for (slot, val) in out.iter_mut().zip(arr.iter()) {
        let num = val
            .as_float()
            .or_else(|| val.as_integer().map(|v| v as f64))? as f32;
        if !num.is_finite() {
            return None;
        }
        *slot = num;
    }
    Some(out)
}

fn opt_pair(item: Option<&toml_edit::Item>) -> Option<[f32; 2]> {
    let arr = item?.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let mut out = [0.0f32; 2];
    for (slot, val) in out.iter_mut().zip(arr.iter()) {
        let num = val
            .as_float()
            .or_else(|| val.as_integer().map(|v| v as f64))? as f32;
        if !num.is_finite() {
            return None;
        }
        *slot = num;
    }
    Some(out)
}
