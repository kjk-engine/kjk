//! A Tier-1 mod's lightsaber styles (`styles/*.toml`). Each `[[style]]`
//! entry declares a variant of one of the five base styles, with a stance
//! set and three multipliers:
//!
//! ```toml
//! [[style]]
//! id = "form_zero"
//! base = "medium"
//! skeleton = "_humanoid_kotor"
//! damage_permille = 900
//! swing_time_permille = 1100
//! block_cost_permille = 800
//! who = { player = true }
//! ```
//!
//! This module reads the files and checks their form. Whether the skeleton
//! names a stance set is a question for the machine that plays the mod,
//! because the sets come from Movie Duels, and `kjk mod check` reports it.

use std::path::Path;

use toml_edit::{DocumentMut, Item, TableLike};
pub use vfs::profile::SaberStyle;

use crate::ModManifest;
use crate::pkg::ModSource;
use crate::powers::toml_files;

/// The keys of one `[[style]]` entry.
const KEYS: [&str; 10] = [
    "id",
    "base",
    "skeleton",
    "damage_permille",
    "swing_time_permille",
    "block_cost_permille",
    "who",
    "unlock_feats",
    "display_name",
    "hud_color",
];

/// The keys of an entry's `who` table.
const WHO_KEYS: [&str; 3] = ["player", "templates", "tags"];

/// The names of the base styles a mod style may vary or unlock.
pub const BASE_STYLES: [&str; 7] = [
    "fast", "medium", "strong", "desann", "tavion", "dual", "staff",
];

/// The least and the largest value of a multiplier, in thousandths.
pub const PERMILLE_RANGE: (u32, u32) = (500, 2000);

/// The lightsaber styles of one `styles/*.toml` file's text, declared by the
/// mod `by`. `display` names the file in errors.
pub fn parse_style_toml(text: &str, display: &str, by: &str) -> Result<Vec<SaberStyle>, String> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|err| format!("{display}: invalid TOML: {err}"))?;
    if let Some((key, _)) = doc.iter().find(|(key, _)| *key != "style") {
        return Err(format!(
            "{display}: unknown top-level key `{key}`. Only `[[style]]` entries are allowed"
        ));
    }
    let Some(entries) = doc.get("style") else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array_of_tables()
        .ok_or_else(|| format!("{display}: `style` must be an array of tables (`[[style]]`)"))?;
    entries
        .iter()
        .enumerate()
        .map(|(at, entry)| style(entry, &format!("{display}: style {}", at + 1), by))
        .collect()
}

/// One `[[style]]` entry.
fn style(entry: &dyn TableLike, display: &str, by: &str) -> Result<SaberStyle, String> {
    if entry.contains_key("sequences") {
        return Err(format!(
            "{display}: `sequences` is not supported yet. A style stands in a copy of the \
             stance set that `skeleton` names"
        ));
    }
    if let Some((key, _)) = entry.iter().find(|(key, _)| !KEYS.contains(key)) {
        return Err(format!(
            "{display}: unknown key `{key}`. The keys are {}",
            listed(&KEYS)
        ));
    }
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Item::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("{display}: `{key}` must be a non-empty string"))
    };
    let id = text("id")?;
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(format!(
            "{display}: the ID `{id}` may hold only lower-case letters, digits, `_` and `-`"
        ));
    }
    let base = text("base")?.to_ascii_lowercase();
    if !BASE_STYLES.contains(&base.as_str()) {
        return Err(format!(
            "{display}: the base style `{base}` is not one of {}",
            listed(&BASE_STYLES)
        ));
    }
    let permille = |key: &str| -> Result<u32, String> {
        let Some(item) = entry.get(key) else {
            return Ok(1000);
        };
        let (least, most) = PERMILLE_RANGE;
        item.as_integer()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| (least..=most).contains(value))
            .ok_or_else(|| {
                format!("{display}: `{key}` must be a whole number from {least} to {most}")
            })
    };
    let unlock_feats = match entry.get("unlock_feats") {
        None => Vec::new(),
        Some(item) => {
            let list = item.as_array().ok_or_else(|| {
                format!("{display}: `unlock_feats` must be a list of feat labels")
            })?;
            let feats: Vec<String> = list
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .ok_or_else(|| {
                            format!("{display}: `unlock_feats` entries must be non-empty strings")
                        })
                })
                .collect::<Result<_, _>>()?;
            if feats.is_empty() || feats.len() > 3 {
                return Err(format!(
                    "{display}: `unlock_feats` must list between 1 and 3 feat labels"
                ));
            }
            feats
        }
    };
    let display_name = match entry.get("display_name") {
        None => None,
        Some(_) => Some(text("display_name")?),
    };
    let hud_color = match entry.get("hud_color") {
        None => None,
        Some(item) => {
            let arr = item
                .as_array()
                .filter(|a| a.len() == 3)
                .ok_or_else(|| format!("{display}: `hud_color` must be `[r, g, b]` (0..=255)"))?;
            let mut rgb = [0u8; 3];
            for (slot, val) in rgb.iter_mut().zip(arr.iter()) {
                let n = val
                    .as_integer()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or_else(|| {
                        format!("{display}: `hud_color` channels must be integers 0..=255")
                    })?;
                *slot = n;
            }
            Some(rgb)
        }
    };
    let skeleton = match entry.get("skeleton") {
        Some(_) => text("skeleton")?,
        None if !unlock_feats.is_empty() => String::new(),
        None => {
            return Err(format!(
                "{display}: `skeleton` must be a non-empty string unless `unlock_feats` is set"
            ));
        }
    };
    let (player, templates, tags) = match entry.get("who") {
        None if !unlock_feats.is_empty() => (false, Vec::new(), Vec::new()),
        None => {
            return Err(format!(
                "{display}: `who` must be a table, such as `{{ player = true }}`"
            ));
        }
        Some(item) => {
            let who = item.as_table_like().ok_or_else(|| {
                format!("{display}: `who` must be a table, such as `{{ player = true }}`")
            })?;
            if let Some((key, _)) = who.iter().find(|(key, _)| !WHO_KEYS.contains(key)) {
                return Err(format!(
                    "{display}: unknown key `{key}` in `who`. The keys are {}",
                    listed(&WHO_KEYS)
                ));
            }
            let names = |key: &str| -> Result<Vec<String>, String> {
                let Some(item) = who.get(key) else {
                    return Ok(Vec::new());
                };
                let list = item
                    .as_array()
                    .ok_or_else(|| format!("{display}: `who.{key}` must be a list of strings"))?;
                list.iter()
                    .map(|value| {
                        value
                            .as_str()
                            .filter(|name| !name.trim().is_empty())
                            .map(str::to_string)
                            .ok_or_else(|| {
                                format!(
                                    "{display}: `who.{key}` must be a list of non-empty strings"
                                )
                            })
                    })
                    .collect()
            };
            let player = match who.get("player") {
                None => false,
                Some(item) => item
                    .as_bool()
                    .ok_or_else(|| format!("{display}: `who.player` must be true or false"))?,
            };
            let (templates, tags) = (names("templates")?, names("tags")?);
            if !player && templates.is_empty() && tags.is_empty() && unlock_feats.is_empty() {
                return Err(format!(
                    "{display}: `who` names no character. Give `player = true`, `templates` or `tags`"
                ));
            }
            (player, templates, tags)
        }
    };
    Ok(SaberStyle {
        id,
        base,
        skeleton,
        damage_permille: permille("damage_permille")?,
        swing_time_permille: permille("swing_time_permille")?,
        block_cost_permille: permille("block_cost_permille")?,
        player,
        templates,
        tags,
        unlock_feats,
        display_name,
        hud_color,
        by: by.to_string(),
        load_index: 0,
    })
}

/// `names` as text: each in back quotes, the last after "and".
fn listed(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// Refuses the `styles/*.toml` files `files` of a mod for Jedi Academy,
/// whose stance sets no mod style can reach. A mod for KOTOR 1 or KOTOR 2,
/// and a mod with no style files, passes.
pub fn styles_allowed(manifest: &ModManifest, files: &[String]) -> Result<(), String> {
    if manifest.game == vfs::Game::JediAcademy && !files.is_empty() {
        return Err(format!(
            "{}: Jedi Academy (`ja`) mods do not support `styles/*.toml` lightsaber styles",
            manifest.id
        ));
    }
    Ok(())
}

/// The `styles/*.toml` files of the mod at `mod_root` (a mod folder or a
/// packed mod), by their paths inside the mod, sorted by name. None when
/// the mod has no `styles` folder.
pub fn style_files(mod_root: &Path) -> Result<Vec<String>, String> {
    toml_files(mod_root, "styles")
}

/// Every lightsaber style the mod `by` at `mod_root` (a mod folder or a
/// packed mod) declares, file by file in name order.
pub fn mod_saber_styles(mod_root: &Path, by: &str) -> Result<Vec<SaberStyle>, String> {
    mod_saber_styles_in(&ModSource::open(mod_root)?, by)
}

/// Every lightsaber style the mod `by` declares, read from its opened
/// `source`.
pub fn mod_saber_styles_in(source: &ModSource, by: &str) -> Result<Vec<SaberStyle>, String> {
    let mut styles = Vec::new();
    for (rel, text) in source.texts("styles", ".toml", false)? {
        styles.extend(parse_style_toml(&text, &format!("{by}/{rel}"), by)?);
    }
    Ok(styles)
}

/// Deterministic BLAKE3 digest of all declared `styles/*.toml` lightsaber styles.
pub fn saber_styles_digest(styles: &[SaberStyle]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-saber-styles-v1\n");
    for s in styles {
        for part in [
            s.by.as_str(),
            s.id.as_str(),
            s.base.as_str(),
            s.skeleton.as_str(),
        ] {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        hasher.update(&s.damage_permille.to_le_bytes());
        hasher.update(&s.swing_time_permille.to_le_bytes());
        hasher.update(&s.block_cost_permille.to_le_bytes());
        hasher.update(&[u8::from(s.player)]);
        hasher.update(&s.load_index.to_le_bytes());
        hasher.update(&(s.templates.len() as u64).to_le_bytes());
        for t in &s.templates {
            hasher.update(&(t.len() as u64).to_le_bytes());
            hasher.update(t.as_bytes());
        }
        hasher.update(&(s.tags.len() as u64).to_le_bytes());
        for t in &s.tags {
            hasher.update(&(t.len() as u64).to_le_bytes());
            hasher.update(t.as_bytes());
        }
        hasher.update(&(s.unlock_feats.len() as u64).to_le_bytes());
        for f in &s.unlock_feats {
            hasher.update(&(f.len() as u64).to_le_bytes());
            hasher.update(f.as_bytes());
        }
        if let Some(name) = &s.display_name {
            hasher.update(&[1]);
            hasher.update(&(name.len() as u64).to_le_bytes());
            hasher.update(name.as_bytes());
        } else {
            hasher.update(&[0]);
        }
        if let Some(rgb) = s.hud_color {
            hasher.update(&[1, rgb[0], rgb[1], rgb[2]]);
        } else {
            hasher.update(&[0]);
        }
    }
    *hasher.finalize().as_bytes()
}
