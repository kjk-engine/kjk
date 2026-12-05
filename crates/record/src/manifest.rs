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
    /// The mod has a WebAssembly module with hooks (`[wasm]`).
    pub wasm: bool,
}

/// The hook functions a WASM mod may export, as `[wasm.hooks]` names them.
pub const WASM_HOOKS: [&str; 5] = [
    mod_abi::wasm::EXPORT_DAMAGE,
    mod_abi::wasm::EXPORT_STATUS,
    mod_abi::wasm::EXPORT_POWER,
    mod_abi::wasm::EXPORT_TACTIC,
    mod_abi::wasm::EXPORT_SABER_MOVE,
];

/// The most numbers that `[wasm].rules` and `[wasm].rows` may list together.
pub const MOST_WASM_NUMBERS: usize = mod_abi::wasm::MOST_INIT_NUMBERS;

/// A mod's `[wasm]` section: its WebAssembly module and the hooks it offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WasmSection {
    /// The module's file, relative to the mod's folder. It ends in `.wasm`
    /// and stays inside the folder.
    pub module: String,
    /// The hook functions the module exports, each with its priority, in the
    /// order of `WASM_HOOKS`. A lower priority runs first.
    pub hooks: Vec<(String, i32)>,
    /// The keys of the mod's rule numbers (`mods.<id>.<key>`) that the host
    /// passes to `init_post_load`, in this order.
    pub rules: Vec<String>,
    /// The rows that the host passes to `init_post_load` after the rules, in
    /// this order, each as a table and a label (`spells.SITH_BLEED`).
    pub rows: Vec<(String, String)>,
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
    /// The mod's `[wasm]` section, if it has one.
    pub wasm: Option<WasmSection>,
}

impl ModManifest {
    /// Parses and validates a `mod.toml` document.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid mod.toml syntax: {err}"))?;

        for (key, _) in doc.iter() {
            if !matches!(key, "mod" | "requires" | "order" | "capabilities" | "wasm") {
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
                        "wasm" => caps.wasm = b,
                        _ => return Err(format!("unknown key `{key}` in `[capabilities]`")),
                    }
                }
                caps
            }
        };

        let wasm = match doc.get("wasm") {
            None => None,
            Some(item) => Some(wasm_section(item)?),
        };
        match (capabilities.wasm, wasm.is_some()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.wasm = true` but no `[wasm]` section".to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has a `[wasm]` section but `capabilities.wasm` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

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
            wasm,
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

/// Reads and checks a `[wasm]` section.
fn wasm_section(item: &Item) -> Result<WasmSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[wasm]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(key, "module" | "hooks" | "rules" | "rows") {
            return Err(format!("unknown key `{key}` in `[wasm]`"));
        }
    }
    let module = required_str(tbl, "module", "[wasm]")?;
    let inside = Path::new(&module)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    if !inside || !module.ends_with(".wasm") {
        return Err(format!(
            "mod.toml `[wasm].module` {module:?} must be a `.wasm` file inside the mod's folder"
        ));
    }
    let hooks_tbl = tbl
        .get("hooks")
        .and_then(Item::as_table_like)
        .ok_or_else(|| "mod.toml `[wasm.hooks]` must be a table of hook functions".to_string())?;
    let mut hooks = Vec::new();
    for (key, val) in hooks_tbl.iter() {
        if !WASM_HOOKS.contains(&key) {
            return Err(format!(
                "unknown hook function `{key}` in `[wasm.hooks]`. The hook functions are {}",
                WASM_HOOKS.join(", ")
            ));
        }
        let priority = val
            .as_integer()
            .and_then(|raw| i32::try_from(raw).ok())
            .ok_or_else(|| format!("mod.toml `[wasm.hooks].{key}` must be an integer priority"))?;
        hooks.push((key.to_string(), priority));
    }
    if hooks.is_empty() {
        return Err("mod.toml `[wasm.hooks]` lists no hook function".to_string());
    }
    hooks.sort_by_key(|(name, _)| WASM_HOOKS.iter().position(|hook| hook == name));
    let rules = optional_str_array(tbl, "rules", "[wasm]", false)?;
    let mut rows = Vec::new();
    for row in optional_str_array(tbl, "rows", "[wasm]", false)? {
        let (table, label) = row
            .split_once('.')
            .filter(|(table, label)| !table.is_empty() && !label.is_empty())
            .ok_or_else(|| {
                format!("mod.toml `[wasm].rows` entry {row:?} must be a table and a label, as `spells.SITH_BLEED`")
            })?;
        rows.push((table.to_ascii_lowercase(), label.to_string()));
    }
    if rules.len() + rows.len() > MOST_WASM_NUMBERS {
        return Err(format!(
            "mod.toml `[wasm]` lists {} rules and rows, and the host passes at most {MOST_WASM_NUMBERS}",
            rules.len() + rows.len()
        ));
    }
    Ok(WasmSection {
        module,
        hooks,
        rules,
        rows,
    })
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
