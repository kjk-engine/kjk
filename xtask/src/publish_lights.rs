//! `cargo xtask publish-lights <mod folder>` (decision D21):
//! writes a mod's lighting work into kjk's tracked `data/lights/` files:
//!
//! 1. `data/lights/<game>.toml` (`[[kind]]` entries from `lighting/kinds.toml`),
//! 2. `data/lights/fittings.toml` (`[[fitting]]` entries from `lighting/kinds.toml`),
//! 3. `data/lights/fittings.toml` (`[[placed]]` entries from each `areas/<module>.toml`),
//! 4. `data/lights/fittings.toml` (`[[lamp]]` entries from each `areas/<module>.toml`),
//! 5. `data/lights/levels/<module>.txt` and `data/lights/bake.toml` (room brightness
//!    targets from `.kjk-studio/levels/<module>.txt` and `.kjk-studio/bake-levels.toml`).
//!
//! New maps (modules that have `maps/<module>.toml`) are skipped for `fittings.toml`
//! and `bake.toml`, because their lighting ships with the mod rather than the game's
//! built-in lighting data. Every TOML file is edited block by block so unrelated
//! entries, order, and comments stay intact.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use level_data::area::{AreaFile, Lamp, Light};
use level_data::kinds::{KindsFile, LightKind};
use toml_edit::{DocumentMut, Item, Table, value};

/// Counts of entries published into `data/lights/`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub game: String,
    pub kinds: usize,
    pub placed_areas: usize,
    pub placed_lights: usize,
    pub lamp_areas: usize,
    pub lamps: usize,
    pub level_files: usize,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let (mod_dir, light_data_dir) = match args {
        [dir] if !dir.starts_with('-') => {
            (PathBuf::from(dir), crate::repo_root().join("data/lights"))
        }
        [dir, flag, out] if !dir.starts_with('-') && flag == "--out-dir" => {
            (PathBuf::from(dir), PathBuf::from(out))
        }
        _ => {
            return Err(
                "usage: cargo xtask publish-lights <mod folder> [--out-dir <lights dir>]"
                    .to_string(),
            );
        }
    };
    let summary = publish_lights_to(&mod_dir, &light_data_dir)?;
    println!(
        "publish-lights ({}): {} kind(s), {} light(s) in {} area(s), {} lamp(s) in {} area(s), {} level file(s)",
        summary.game,
        summary.kinds,
        summary.placed_lights,
        summary.placed_areas,
        summary.lamps,
        summary.lamp_areas,
        summary.level_files,
    );
    Ok(())
}

/// Publishes all five lighting outputs from `mod_dir` into `light_data_dir`.
pub fn publish_lights_to(mod_dir: &Path, light_data_dir: &Path) -> Result<Summary, String> {
    if !mod_dir.is_dir() {
        return Err(format!("mod folder does not exist: {}", mod_dir.display()));
    }
    let game = read_mod_game(mod_dir)?;
    let mut summary = Summary {
        game: game.clone(),
        ..Summary::default()
    };

    let game_toml_path = light_data_dir.join(format!("{game}.toml"));
    let fittings_path = light_data_dir.join("fittings.toml");
    let bake_toml_path = light_data_dir.join("bake.toml");

    let mut game_toml = read_optional_text(&game_toml_path)?;
    let mut fittings_toml = read_optional_text(&fittings_path)?;
    let mut game_toml_dirty = false;
    let mut fittings_dirty = false;

    // 1 & 2. `lighting/kinds.toml` -> `<game>.toml` (`[[kind]]`) and `fittings.toml` (`[[fitting]]`).
    let kinds_path = mod_dir.join("lighting").join("kinds.toml");
    if kinds_path.is_file() {
        let text = fs::read_to_string(&kinds_path)
            .map_err(|err| format!("reading {}: {err}", kinds_path.display()))?;
        let kinds = KindsFile::parse(&text)
            .map_err(|err| format!("parsing {}: {err}", kinds_path.display()))?;
        for kind in &kinds.kinds {
            game_toml = write_kind(&game_toml, kind)?;
            fittings_toml = write_fitting(&fittings_toml, &game, kind)?;
            game_toml_dirty = true;
            fittings_dirty = true;
            summary.kinds += 1;
        }
    }

    // 3 & 4. `areas/<module>.toml` -> `fittings.toml` (`[[placed]]` and `[[lamp]]`).
    let areas_dir = mod_dir.join("areas");
    if areas_dir.is_dir() {
        for path in sorted_toml_files(&areas_dir)? {
            let text = fs::read_to_string(&path)
                .map_err(|err| format!("reading {}: {err}", path.display()))?;
            let area = AreaFile::parse(&text)
                .map_err(|err| format!("parsing {}: {err}", path.display()))?;
            if is_new_map(mod_dir, &area.module) {
                continue;
            }
            let replace = area.own_lights == Some(true);
            if !area.lights.is_empty() || replace {
                let (updated, written) =
                    write_placed(&fittings_toml, &game, &area.module, &area.lights, replace)?;
                if updated != fittings_toml {
                    fittings_toml = updated;
                    fittings_dirty = true;
                }
                if replace || written > 0 {
                    summary.placed_areas += 1;
                    summary.placed_lights += written;
                }
            }
            if !area.lamps.is_empty() || replace {
                let (updated, written) =
                    write_lamps(&fittings_toml, &game, &area.module, &area.lamps, replace)?;
                if updated != fittings_toml {
                    fittings_toml = updated;
                    fittings_dirty = true;
                }
                if replace || written > 0 {
                    summary.lamp_areas += 1;
                    summary.lamps += written;
                }
            }
        }
    }

    if game_toml_dirty {
        write_text(&game_toml_path, &game_toml)?;
    }
    if fittings_dirty {
        write_text(&fittings_path, &fittings_toml)?;
    }

    // 5. `.kjk-studio/levels/<module>.txt` & `.kjk-studio/bake-levels.toml`
    //    -> `data/lights/levels/<module>.txt` and `data/lights/bake.toml`.
    let level_targets = collect_level_targets(mod_dir)?;
    if !level_targets.is_empty() {
        let mut bake_toml = read_optional_text(&bake_toml_path)?;
        let levels_dir = light_data_dir.join("levels");
        let mut bake_dirty = false;
        for (module, target) in level_targets {
            if is_new_map(mod_dir, &module) || target.rooms.is_empty() {
                continue;
            }
            let out_file = levels_dir.join(format!("{module}.txt"));
            let old = if out_file.is_file() {
                Some(
                    fs::read_to_string(&out_file)
                        .map_err(|err| format!("reading {}: {err}", out_file.display()))?,
                )
            } else {
                None
            };
            let note = target
                .note
                .unwrap_or_else(|| format!("Room brightness targets published for {module}."));
            let rendered = write_levels(old.as_deref(), &target.rooms, &note);
            write_text(&out_file, &rendered)?;

            let rel = format!("levels/{module}.txt");
            bake_toml = with_levels_file(&bake_toml, &module, &rel, target.of.as_deref())?;
            bake_dirty = true;
            summary.level_files += 1;
        }
        if bake_dirty {
            write_text(&bake_toml_path, &bake_toml)?;
        }
    }

    Ok(summary)
}

fn read_mod_game(mod_dir: &Path) -> Result<String, String> {
    let manifest_path = mod_dir.join("mod.toml");
    let text = fs::read_to_string(&manifest_path)
        .map_err(|err| format!("reading {}: {err}", manifest_path.display()))?;
    let doc: DocumentMut = text
        .parse()
        .map_err(|err| format!("parsing {}: {err}", manifest_path.display()))?;
    let game = doc
        .get("mod")
        .and_then(|item| item.get("game"))
        .and_then(Item::as_str)
        .map(str::trim)
        .ok_or_else(|| format!("{}: missing `[mod].game`", manifest_path.display()))?
        .to_ascii_lowercase();
    match game.as_str() {
        "k1" | "tsl" => Ok(game),
        other => Err(format!(
            "{}: unsupported game {other:?} for publish-lights (expected \"k1\" or \"tsl\")",
            manifest_path.display()
        )),
    }
}

fn is_new_map(mod_dir: &Path, module: &str) -> bool {
    mod_dir
        .join("maps")
        .join(format!("{}.toml", module.to_ascii_lowercase()))
        .is_file()
}

fn read_optional_text(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Ok(String::new());
    }
    fs::read_to_string(path).map_err(|err| format!("reading {}: {err}", path.display()))
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| format!("creating {}: {err}", parent.display()))?;
    }
    fs::write(path, text).map_err(|err| format!("writing {}: {err}", path.display()))
}

fn sorted_toml_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let entries =
        fs::read_dir(dir).map_err(|err| format!("reading directory {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("reading entry in {}: {err}", dir.display()))?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// A number as TOML in an f32's shortest form, so 0.2 is written as 0.2.
fn float(v: f32) -> Item {
    value(v.to_string().parse::<f64>().unwrap_or(f64::from(v)))
}

/// Three numbers as a TOML list, each in an f32's shortest form.
fn triple_value(v: [f32; 3]) -> Item {
    let mut array = toml_edit::Array::new();
    for x in v {
        array.push(x.to_string().parse::<f64>().unwrap_or(f64::from(x)));
    }
    value(array)
}

/// A TOML text cut at its table headers: the text before the first header,
/// then each table from its header line to the next header line.
fn blocks(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![String::new()];
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            parts.push(String::new());
        }
        parts.last_mut().expect("one at least").push_str(line);
    }
    parts
}

fn kind_names_table(kind: &LightKind, table: &Table) -> bool {
    let field = |key: &str| table.get(key).and_then(Item::as_str).unwrap_or("");
    field("texture").eq_ignore_ascii_case(&kind.texture) && field("on") == kind.on.word()
}

fn set_kind_fields(kind: &LightKind, table: &mut Table) {
    const SHINE_KEYS: [&str; 16] = [
        "form", "colour", "reach", "strength", "cone", "line", "gather", "off", "lamps", "longest",
        "tint", "always", "grow", "dark", "lift", "door",
    ];
    let Some(shine) = &kind.shine else {
        for key in SHINE_KEYS {
            table.remove(key);
        }
        table.insert("lamp", value(false));
        return;
    };
    table.remove("lamp");
    table.insert("form", value(shine.form.as_str()));
    table.insert("colour", triple_value(shine.colour));
    table.insert("reach", float(shine.reach));
    table.insert("strength", float(shine.strength));
    if shine.cone > 0.0 {
        table.insert("cone", float(shine.cone));
    } else {
        table.remove("cone");
    }
    for (key, flag) in [
        ("line", shine.line),
        ("gather", shine.gather),
        ("tint", shine.tint),
        ("always", shine.always),
        ("grow", shine.grow),
        ("dark", shine.dark),
        ("door", shine.door),
    ] {
        if flag {
            table.insert(key, value(true));
        } else {
            table.remove(key);
        }
    }
    if shine.bright {
        table.insert("lamps", value("bright"));
    } else {
        table.remove("lamps");
    }
    for (key, opt) in [
        ("off", shine.off),
        ("longest", shine.longest),
        ("lift", shine.lift),
    ] {
        match opt {
            Some(v) => {
                table.insert(key, float(v));
            }
            None => {
                table.remove(key);
            }
        }
    }
}

fn kind_entry(kind: &LightKind) -> String {
    let mut table = Table::new();
    table.insert("texture", value(kind.texture.as_str()));
    table.insert("on", value(kind.on.word()));
    set_kind_fields(kind, &mut table);
    format!("[[kind]]\n{table}")
}

/// `text` (`data/lights/<game>.toml`) with `kind`'s `[[kind]]` entry updated in
/// place, or appended at the end when absent.
fn write_kind(text: &str, kind: &LightKind) -> Result<String, String> {
    let mut parts = blocks(text);
    let mut found = false;
    for block in &mut parts {
        if !block.trim_start().starts_with("[[kind]]") {
            continue;
        }
        let Ok(mut document) = block.parse::<DocumentMut>() else {
            continue;
        };
        let Some(table) = document
            .get_mut("kind")
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|tables| tables.get_mut(0))
        else {
            continue;
        };
        if !kind_names_table(kind, table) {
            continue;
        }
        set_kind_fields(kind, table);
        let blank = if block.ends_with("\n\n") { "\n" } else { "" };
        *block = format!("{}{blank}", document.to_string().trim_end_matches('\n')) + "\n";
        found = true;
    }
    let mut out: String = parts.concat();
    if !found {
        if !out.is_empty() && !out.ends_with("\n\n") {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        out.push_str(&kind_entry(kind));
    }
    out.parse::<DocumentMut>()
        .map_err(|error| format!("kinds: {error}"))?;
    Ok(out)
}

/// `text` (`data/lights/fittings.toml`) with `game`'s `[[fitting]]` for `kind`
/// updated in place (last matching entry, keeping other fields), or appended.
fn write_fitting(text: &str, game: &str, kind: &LightKind) -> Result<String, String> {
    let mut parts = blocks(text);
    let ours = |block: &str| -> Option<DocumentMut> {
        if !block.trim_start().starts_with("[[fitting]]") {
            return None;
        }
        let document = block.parse::<DocumentMut>().ok()?;
        let table = document.get("fitting")?.as_array_of_tables()?.get(0)?;
        let of_game = table
            .get("game")
            .and_then(Item::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(game));
        (of_game && kind_names_table(kind, table)).then_some(document)
    };
    let last = parts.iter().rposition(|block| ours(block).is_some());
    let set_reason = |table: &mut Table| {
        if !kind.reason.is_empty() {
            table.insert("reason", value(kind.reason.as_str()));
        }
    };
    match last {
        Some(at) => {
            let mut document = ours(&parts[at]).expect("found above");
            let table = document
                .get_mut("fitting")
                .and_then(Item::as_array_of_tables_mut)
                .and_then(|tables| tables.get_mut(0))
                .expect("found above");
            set_kind_fields(kind, table);
            set_reason(table);
            let blank = if parts[at].ends_with("\n\n") {
                "\n"
            } else {
                ""
            };
            parts[at] = format!("{}\n{blank}", document.to_string().trim_end_matches('\n'));
        }
        None => {
            let mut table = Table::new();
            table.insert("game", value(game));
            table.insert("texture", value(kind.texture.as_str()));
            table.insert("on", value(kind.on.word()));
            set_kind_fields(kind, &mut table);
            set_reason(&mut table);
            let end = parts.last_mut().expect("one at least");
            if !end.is_empty() && !end.ends_with("\n\n") {
                if !end.ends_with('\n') {
                    end.push('\n');
                }
                end.push('\n');
            }
            parts.push(format!("[[fitting]]\n{table}"));
        }
    }
    let out = parts.concat();
    out.parse::<DocumentMut>()
        .map_err(|error| format!("fittings: {error}"))?;
    Ok(out)
}

fn is_of(table: &Table, game: &str, area: &str) -> bool {
    let field = |key: &str| table.get(key).and_then(Item::as_str).unwrap_or("");
    field("game").eq_ignore_ascii_case(game) && field("area").eq_ignore_ascii_case(area)
}

fn light_table(light: &Light, game: &str, area: &str) -> Table {
    let mut table = Table::new();
    table.insert("game", value(game));
    table.insert("area", value(area));
    if !light.texture.is_empty() {
        table.insert("texture", value(light.texture.as_str()));
        table.insert("on", value("room"));
    }
    table.insert("at", triple_value(light.at));
    table.insert("colour", triple_value(light.colour));
    table.insert("radius", float(light.radius));
    if light.cone > 0.0 {
        table.insert("aim", triple_value(light.aim));
        table.insert("cone", float(light.cone));
    }
    if light.half > 0.0 {
        table.insert("way", triple_value(light.way));
        table.insert("half", float(light.half));
    }
    if !light.reason.is_empty() {
        table.insert("reason", value(light.reason.as_str()));
    }
    table
}

fn lamp_table(lamp: &Lamp, game: &str, area: &str) -> Table {
    let mut table = Table::new();
    table.insert("game", value(game));
    table.insert("area", value(area));
    table.insert("model", value(lamp.model.as_str()));
    if !lamp.mesh.is_empty() {
        table.insert("mesh", value(lamp.mesh.as_str()));
    }
    table.insert("on", value(lamp.on.word()));
    table.insert("at", triple_value(lamp.at));
    for (key, degrees) in [
        ("yaw", lamp.yaw),
        ("pitch", lamp.pitch),
        ("roll", lamp.roll),
    ] {
        if degrees != 0.0 {
            table.insert(key, float(degrees));
        }
    }
    if !lamp.reason.is_empty() {
        table.insert("reason", value(lamp.reason.as_str()));
    }
    table
}

fn write_placed(
    text: &str,
    game: &str,
    area: &str,
    lights: &[Light],
    replace: bool,
) -> Result<(String, usize), String> {
    let tables: Vec<Table> = lights
        .iter()
        .map(|light| light_table(light, game, area))
        .collect();
    write_area_tables(text, "placed", game, area, &tables, replace)
}

fn write_lamps(
    text: &str,
    game: &str,
    area: &str,
    lamps: &[Lamp],
    replace: bool,
) -> Result<(String, usize), String> {
    let tables: Vec<Table> = lamps
        .iter()
        .map(|lamp| lamp_table(lamp, game, area))
        .collect();
    write_area_tables(text, "lamp", game, area, &tables, replace)
}

fn item_value_eq(a: &Item, b: &Item) -> bool {
    if let (Some(sa), Some(sb)) = (a.as_str(), b.as_str()) {
        return sa == sb;
    }
    if let (Some(ba), Some(bb)) = (a.as_bool(), b.as_bool()) {
        return ba == bb;
    }
    if let (Some(fa), Some(fb)) = (toml_f32(a), toml_f32(b)) {
        return (fa - fb).abs() <= 1e-6;
    }
    if let (Some(aa), Some(ab)) = (a.as_array(), b.as_array()) {
        if aa.len() != ab.len() {
            return false;
        }
        return aa.iter().zip(ab.iter()).all(|(va, vb)| {
            let ia = Item::Value(va.clone());
            let ib = Item::Value(vb.clone());
            item_value_eq(&ia, &ib)
        });
    }
    a.to_string().trim() == b.to_string().trim()
}

fn tables_equal(a: &Table, b: &Table) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .all(|(k, va)| b.get(k).is_some_and(|vb| item_value_eq(va, vb)))
}

fn write_area_tables(
    text: &str,
    key: &str,
    game: &str,
    area: &str,
    tables: &[Table],
    replace: bool,
) -> Result<(String, usize), String> {
    let header = format!("[[{key}]]");
    let mut parts = blocks(text);
    let parse_ours = |block: &str| -> Option<Vec<Table>> {
        if !block.trim_start().starts_with(&header) {
            return None;
        }
        let document = block.parse::<DocumentMut>().ok()?;
        let arr = document.get(key)?.as_array_of_tables()?;
        let matching: Vec<Table> = arr
            .iter()
            .filter(|table| is_of(table, game, area))
            .cloned()
            .collect();
        (!matching.is_empty()).then_some(matching)
    };

    if !replace {
        // Decision D23 additive mode: keep every existing built-in entry for
        // `(game, area)` and append only entries that are not already present.
        let mut existing: Vec<Table> = Vec::new();
        let mut last_ours: Option<usize> = None;
        for (index, block) in parts.iter().enumerate() {
            if let Some(found) = parse_ours(block) {
                existing.extend(found);
                last_ours = Some(index);
            }
        }
        let added: Vec<&Table> = tables
            .iter()
            .filter(|candidate| {
                !existing
                    .iter()
                    .any(|present| tables_equal(present, candidate))
            })
            .collect();
        if added.is_empty() {
            return Ok((text.to_string(), 0));
        }
        let new: Vec<String> = added
            .iter()
            .map(|table| format!("{header}\n{table}\n"))
            .collect();
        let at = last_ours.map_or(parts.len(), |idx| idx + 1);
        let mut out = String::new();
        for (index, block) in parts.iter().enumerate() {
            if index == at {
                if !out.is_empty() && !out.ends_with("\n\n") {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push('\n');
                }
                for table in &new {
                    out.push_str(table);
                }
            }
            out.push_str(block);
        }
        if at >= parts.len() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            for table in &new {
                out.push_str(table);
            }
            if out.ends_with("\n\n") {
                out.pop();
            }
        }
        out.parse::<DocumentMut>()
            .map_err(|error| format!("{key}: {error}"))?;
        return Ok((out, added.len()));
    }

    let first = parts.iter().position(|block| parse_ours(block).is_some());
    parts.retain(|block| parse_ours(block).is_none());
    let new: Vec<String> = tables
        .iter()
        .map(|table| format!("{header}\n{table}\n"))
        .collect();
    let mut out = String::new();
    let at = first.unwrap_or(parts.len());
    for (index, block) in parts.iter().enumerate() {
        if index == at {
            for table in &new {
                out.push_str(table);
            }
        }
        out.push_str(block);
    }
    if at >= parts.len() {
        if !new.is_empty() && !out.is_empty() && !out.ends_with("\n\n") {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        for table in &new {
            out.push_str(table);
        }
        if out.ends_with("\n\n") {
            out.pop();
        }
    }
    out.parse::<DocumentMut>()
        .map_err(|error| format!("{key}: {error}"))?;
    Ok((out, tables.len()))
}

#[derive(Default)]
struct LevelTarget {
    rooms: BTreeMap<String, f32>,
    of: Option<String>,
    note: Option<String>,
}

fn collect_level_targets(mod_dir: &Path) -> Result<BTreeMap<String, LevelTarget>, String> {
    let mut targets: BTreeMap<String, LevelTarget> = BTreeMap::new();
    let studio_dir = mod_dir.join(".kjk-studio");
    if !studio_dir.is_dir() {
        return Ok(targets);
    }

    // Plain `<room> <level>` files under `.kjk-studio/levels/<module>.txt`.
    let levels_dir = studio_dir.join("levels");
    if levels_dir.is_dir() {
        let mut txt_files = Vec::new();
        let entries = fs::read_dir(&levels_dir)
            .map_err(|err| format!("reading {}: {err}", levels_dir.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|err| format!("reading entry in {}: {err}", levels_dir.display()))?;
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
            {
                txt_files.push(path);
            }
        }
        txt_files.sort();
        for path in txt_files {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let module = stem.to_ascii_lowercase();
            let text = fs::read_to_string(&path)
                .map_err(|err| format!("reading {}: {err}", path.display()))?;
            let rooms = read_levels(&text);
            if !rooms.is_empty() {
                let entry = targets.entry(module).or_default();
                entry.rooms.extend(rooms);
            }
        }
    }

    // Structured `.kjk-studio/bake-levels.toml` with `[modules.<module>]`.
    let toml_path = studio_dir.join("bake-levels.toml");
    if toml_path.is_file() {
        let text = fs::read_to_string(&toml_path)
            .map_err(|err| format!("reading {}: {err}", toml_path.display()))?;
        let doc: DocumentMut = text
            .parse()
            .map_err(|err| format!("parsing {}: {err}", toml_path.display()))?;
        if let Some(modules) = doc.get("modules").and_then(Item::as_table_like) {
            for (module_key, item) in modules.iter() {
                let Some(table) = item.as_table_like() else {
                    continue;
                };
                let module = module_key.to_ascii_lowercase();
                let entry = targets.entry(module).or_default();
                if let Some(of) = table.get("of").and_then(Item::as_str) {
                    entry.of = Some(of.to_string());
                }
                if let Some(note) = table.get("note").and_then(Item::as_str) {
                    entry.note = Some(note.to_string());
                }
                if let Some(rooms_table) = table.get("rooms").and_then(Item::as_table_like) {
                    for (room, val) in rooms_table.iter() {
                        if let Some(level) = toml_f32(val) {
                            entry.rooms.insert(room.to_ascii_lowercase(), level);
                        }
                    }
                }
                for (key, val) in table.iter() {
                    if matches!(key, "of" | "note" | "rooms") {
                        continue;
                    }
                    if let Some(level) = toml_f32(val) {
                        entry.rooms.insert(key.to_ascii_lowercase(), level);
                    }
                }
            }
        }
    }

    Ok(targets)
}

fn toml_f32(item: &Item) -> Option<f32> {
    item.as_float()
        .or_else(|| item.as_integer().map(|v| v as f64))
        .map(|v| v as f32)
        .filter(|v| v.is_finite())
}

fn read_levels(text: &str) -> BTreeMap<String, f32> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let room = words.next()?.to_ascii_lowercase();
            let level = words.next()?.parse::<f32>().ok()?;
            level.is_finite().then_some((room, level))
        })
        .collect()
}

fn write_levels(old: Option<&str>, levels: &BTreeMap<String, f32>, note: &str) -> String {
    let mut out = String::new();
    let mut written: BTreeSet<String> = BTreeSet::new();
    match old {
        Some(text) => {
            for line in text.lines() {
                let mut words = line.split_whitespace();
                let room = words.next().filter(|word| !word.starts_with('#'));
                let stated = words.next().and_then(|word| word.parse::<f32>().ok());
                match (room, stated) {
                    (Some(room), Some(stated)) => {
                        let room = room.to_ascii_lowercase();
                        match levels.get(&room) {
                            Some(level) if *level == stated => out.push_str(line),
                            Some(level) => out.push_str(&format!("{room} {level:.4}")),
                            None => continue,
                        }
                        written.insert(room);
                    }
                    _ => out.push_str(line),
                }
                out.push('\n');
            }
        }
        None => out.push_str(&format!("# {note}\n")),
    }
    for (room, level) in levels {
        if !written.contains(room) {
            out.push_str(&format!("{room} {level:.4}\n"));
        }
    }
    out
}

fn with_levels_file(
    text: &str,
    module: &str,
    file: &str,
    of: Option<&str>,
) -> Result<String, String> {
    let header = format!("[modules.{module}]");
    let mut parts = blocks(text);
    let at = parts
        .iter()
        .position(|block| block.trim_start().starts_with(&header));
    match at {
        Some(at) => {
            let mut document: DocumentMut = parts[at]
                .parse()
                .map_err(|error| format!("bake.toml: {error}"))?;
            let table = document
                .get_mut("modules")
                .and_then(|modules| modules.get_mut(module))
                .and_then(Item::as_table_mut)
                .ok_or("bake.toml: the module's entry does not read")?;
            table.remove("share");
            table.remove("ceiling");
            table.insert("levels", value(file));
            if let Some(of) = of {
                table.insert("of", value(of));
            }
            let blank = if parts[at].ends_with("\n\n") {
                "\n"
            } else {
                ""
            };
            parts[at] = format!("{}\n{blank}", document.to_string().trim_end_matches('\n'));
        }
        None => {
            let end = parts.last_mut().expect("one at least");
            if !end.is_empty() && !end.ends_with("\n\n") {
                if !end.ends_with('\n') {
                    end.push('\n');
                }
                end.push('\n');
            }
            let mut table = Table::new();
            table.insert("levels", value(file));
            table.insert("of", value(of.unwrap_or("lit")));
            parts.push(format!("{header}\n{table}"));
        }
    }
    let out = parts.concat();
    out.parse::<DocumentMut>()
        .map_err(|error| format!("bake.toml: {error}"))?;
    Ok(out)
}

/// Counts `[[<key>]]` tables in `toml_text` matching `(game, area)`, for tests.
pub fn count_area_tables(toml_text: &str, key: &str, game: &str, area: &str) -> usize {
    let Ok(doc) = toml_text.parse::<DocumentMut>() else {
        return 0;
    };
    doc.get(key)
        .and_then(Item::as_array_of_tables)
        .map_or(0, |arr| arr.iter().filter(|t| is_of(t, game, area)).count())
}
