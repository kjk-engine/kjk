//! Tier-1 `mod.toml` v0.1 manifest schema and parser.

use std::fs;
use std::path::Path;

use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};
use vfs::Game;

/// Supported Tier-1 engine API contract version.
pub const SUPPORTED_ENGINE_API: &str = "0.1";
/// Supported mod tier number for `mod.toml` v0.1.
pub const SUPPORTED_TIER: u8 = 1;

/// Declared mod capabilities in `[capabilities]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ModCapabilities {
    pub rules: bool,
    pub records: bool,
    pub assets: bool,
    pub tsl_patch: bool,
    /// The mod declares power shapes in `powers/*.toml`.
    pub powers: bool,
    /// The mod declares lightsaber styles in `styles/*.toml`.
    pub styles: bool,
}

/// Parsed Tier-1 `mod.toml` manifest (`engine_api = "0.1"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub game: Game,
    pub tier: u8,
    pub engine_api: String,
    pub authors: Vec<String>,
    pub description: Option<String>,
    pub requires_mods: Vec<String>,
    pub conflicts: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    pub optional_after: Vec<String>,
    pub capabilities: ModCapabilities,
}

impl ModManifest {
    /// Parses and validates a `mod.toml` document.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid mod.toml syntax: {err}"))?;

        for (key, _) in doc.iter() {
            if !matches!(key, "mod" | "requires" | "order" | "capabilities") {
                return Err(format!("unknown top-level section {key:?} in mod.toml"));
            }
        }

        let mod_tbl = doc
            .get("mod")
            .and_then(Item::as_table_like)
            .ok_or_else(|| "mod.toml missing required `[mod]` table".to_string())?;

        for (key, _) in mod_tbl.iter() {
            if !matches!(
                key,
                "id" | "name"
                    | "version"
                    | "game"
                    | "tier"
                    | "engine_api"
                    | "authors"
                    | "description"
            ) {
                return Err(format!("unknown key `{key}` in `[mod]`"));
            }
        }

        let id_raw = required_str(mod_tbl, "id", "[mod]")?;
        let id = validate_mod_id(&id_raw)?;
        let name = required_str(mod_tbl, "name", "[mod]")?;
        let version = required_str(mod_tbl, "version", "[mod]")?;
        let game_raw = required_str(mod_tbl, "game", "[mod]")?;
        let game = Game::from_key(&game_raw)
            .ok_or_else(|| format!("mod.toml `[mod].game` has unknown value {game_raw:?}"))?;

        let tier = match mod_tbl.get("tier") {
            None => SUPPORTED_TIER,
            Some(item) => {
                let raw = item
                    .as_integer()
                    .ok_or_else(|| "mod.toml `[mod].tier` must be an integer".to_string())?;
                let parsed = u8::try_from(raw)
                    .map_err(|_| format!("mod.toml `[mod].tier` out of range: {raw}"))?;
                if parsed != SUPPORTED_TIER {
                    return Err(format!(
                        "unsupported mod.toml `[mod].tier` {parsed} (expected {SUPPORTED_TIER})"
                    ));
                }
                parsed
            }
        };

        let engine_api = required_str(mod_tbl, "engine_api", "[mod]")?;
        if engine_api != SUPPORTED_ENGINE_API {
            return Err(format!(
                "unsupported `[mod].engine_api` {engine_api:?} (expected {SUPPORTED_ENGINE_API:?})"
            ));
        }

        let authors = optional_str_array(mod_tbl, "authors", "[mod]", false)?;
        let description = match mod_tbl.get("description") {
            None => None,
            Some(item) => Some(
                item.as_str()
                    .ok_or_else(|| "mod.toml `[mod].description` must be a string".to_string())?
                    .to_string(),
            ),
        };

        let (requires_mods, conflicts) = match doc.get("requires") {
            None => (Vec::new(), Vec::new()),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[requires]` must be a table".to_string())?;
                for (key, _) in tbl.iter() {
                    if !matches!(key, "mods" | "conflicts") {
                        return Err(format!("unknown key `{key}` in `[requires]`"));
                    }
                }
                (
                    validate_id_list(optional_str_array(tbl, "mods", "[requires]", true)?)?,
                    validate_id_list(optional_str_array(tbl, "conflicts", "[requires]", true)?)?,
                )
            }
        };

        let (after, before, optional_after) = match doc.get("order") {
            None => (Vec::new(), Vec::new(), Vec::new()),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[order]` must be a table".to_string())?;
                for (key, _) in tbl.iter() {
                    if !matches!(key, "after" | "before" | "optional_after") {
                        return Err(format!("unknown key `{key}` in `[order]`"));
                    }
                }
                (
                    validate_id_list(optional_str_array(tbl, "after", "[order]", true)?)?,
                    validate_id_list(optional_str_array(tbl, "before", "[order]", true)?)?,
                    validate_id_list(optional_str_array(tbl, "optional_after", "[order]", true)?)?,
                )
            }
        };

        let capabilities = match doc.get("capabilities") {
            None => ModCapabilities::default(),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[capabilities]` must be a table".to_string())?;
                let mut caps = ModCapabilities::default();
                for (key, val) in tbl.iter() {
                    let b = val.as_bool().ok_or_else(|| {
                        format!("mod.toml `[capabilities].{key}` must be a boolean")
                    })?;
                    match key {
                        "rules" => caps.rules = b,
                        "records" => caps.records = b,
                        "assets" => caps.assets = b,
                        "tsl_patch" => caps.tsl_patch = b,
                        "powers" => caps.powers = b,
                        "styles" => caps.styles = b,
                        _ => return Err(format!("unknown key `{key}` in `[capabilities]`")),
                    }
                }
                caps
            }
        };

        Ok(ModManifest {
            id,
            name,
            version,
            game,
            tier,
            engine_api,
            authors,
            description,
            requires_mods,
            conflicts,
            after,
            before,
            optional_after,
            capabilities,
        })
    }

    /// Reads and validates a `mod.toml` manifest file on disk.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let src = fs::read_to_string(path)
            .map_err(|err| format!("failed reading {}: {err}", path.display()))?;
        Self::from_toml(&src).map_err(|err| format!("{}: {err}", path.display()))
    }
}

/// Validates and lowercases a mod identifier (`[a-z0-9._-]`).
pub fn validate_mod_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("mod id must be non-empty".to_string());
    }
    if id.starts_with('.') || id.ends_with('.') || id.starts_with('-') || id.ends_with('-') {
        return Err(format!(
            "mod id {raw:?} cannot start or end with `.` or `-`"
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "mod id {raw:?} may contain only ASCII letters, digits, `.`, `_`, and `-`"
        ));
    }
    Ok(id)
}

fn validate_id_list(items: Vec<String>) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(validate_mod_id(&item)?);
    }
    Ok(out)
}

fn required_str(tbl: &dyn TableLike, key: &str, section: &str) -> Result<String, String> {
    let val = tbl
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("mod.toml `{section}` missing non-empty string `{key}`"))?;
    Ok(val.to_string())
}

fn optional_str_array(
    tbl: &dyn TableLike,
    key: &str,
    section: &str,
    lowercase: bool,
) -> Result<Vec<String>, String> {
    let Some(item) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let arr = item
        .as_array()
        .ok_or_else(|| format!("mod.toml `{section}.{key}` must be an array of strings"))?;
    let mut out = Vec::with_capacity(arr.len());
    for elem in arr {
        let s = elem
            .as_str()
            .ok_or_else(|| format!("mod.toml `{section}.{key}` elements must all be strings"))?;
        let trimmed = s.trim();
        out.push(if lowercase {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        });
    }
    Ok(out)
}
