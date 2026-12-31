//! What keeps the book whole (the approved test `rulebook`, `cargo xtask
//! rulebook`): every rule read by the code, and no number the sim plays by
//! kept outside the book. A literal constant in `crates/sim`,
//! `crates/sim_core`, `crates/sim_world`, `crates/mod_abi`,
//! `crates/combat_*`, `crates/vehicle_*`, or `crates/space_*`
//! is either a rule's
//! alias or listed in `data/rules/not-rules.txt` with why it is no rule (a
//! table's row, a bit flag, a format's version).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use toml_edit::{Document, Item, Key, TableLike};

use crate::{BOOK, Kind};

/// Where the sim's sources are, below the workspace root.
pub const SIM: &str = "crates/sim/src";
/// Where the sources of the sim's core crate are, below the workspace root.
pub const SIM_CORE: &str = "crates/sim_core/src";
/// Where the sources of the shared sim world crate are, below the workspace root.
pub const SIM_WORLD: &str = "crates/sim_world/src";
/// Where the sources of the mods' value types are, below the workspace root.
pub const MOD_ABI: &str = "crates/mod_abi/src";
/// Where the sources of the real-time combat crate are, below the workspace root.
pub const COMBAT_ACTION: &str = "crates/combat_action/src";
/// Where the sources of the combat mode contract crate are, below the workspace root.
pub const COMBAT_API: &str = "crates/combat_api/src";
/// Where the sources of the built-in combat wiring crate are, below the workspace root.
pub const COMBAT_BUILTIN: &str = "crates/combat_builtin/src";
/// Where the sources of the shared combat rules crate are, below the workspace root.
pub const COMBAT_RULES: &str = "crates/combat_rules/src";
/// Where the sources of the Classic combat types crate are, below the workspace root.
pub const COMBAT_RTWP_TYPES: &str = "crates/combat_rtwp_types/src";
/// Where the sources of the Classic combat mode are, below the workspace root.
pub const COMBAT_RTWP: &str = "crates/combat_rtwp/src";
/// Where the sources of the vehicle contract crate are, below the workspace root.
pub const VEHICLE_API: &str = "crates/vehicle_api/src";
/// Where the sources of the built-in vehicle handling crate are, below the workspace root.
pub const VEHICLE_HANDLING: &str = "crates/vehicle_handling/src";
/// Where the sources of the built-in vehicle AI crate are, below the workspace root.
pub const VEHICLE_AI: &str = "crates/vehicle_ai/src";
/// Where the sources of the built-in vehicle wiring crate are, below the workspace root.
pub const VEHICLE_BUILTIN: &str = "crates/vehicle_builtin/src";
/// Where the sources of the space contract crate are, below the workspace root.
pub const SPACE_API: &str = "crates/space_api/src";
/// Where the sources of the built-in space models crate are, below the workspace root.
pub const SPACE_CORE: &str = "crates/space_core/src";
/// Where the sources of the built-in space wiring crate are, below the workspace root.
pub const SPACE_BUILTIN: &str = "crates/space_builtin/src";
/// Where the sources of the KOTOR space records crate are, below the workspace root.
pub const SPACE_KOTOR: &str = "crates/space_kotor/src";
/// The constants that are no rules, below the workspace root.
pub const NOT_RULES: &str = "data/rules/not-rules.txt";
/// The workspace's own manifest, below the workspace root.
pub const WORKSPACE_MANIFEST: &str = "Cargo.toml";

/// A crate whose manifest may name only the dependencies in `allowed`.
#[derive(Debug, Clone, Copy)]
pub struct Firewall {
    /// The crate's manifest, below the workspace root.
    pub manifest: &'static str,
    /// The real names of the only crates it may depend on.
    pub allowed: &'static [&'static str],
}

/// Every crate with a firewall. `cargo xtask publish-check` and the approved
/// test `phase2a1_sim_core` check each one. A new crate with a firewall is
/// one more line here.
///
/// The mod host and `sim` both build on `sim_core`, so a dependency on a
/// game crate would tie the mod host to the game (`docs/SIM.md`, section
/// "The core crate"). `sim_core` may depend only on `mod_abi`. A mod
/// depends on `mod_abi`, so `mod_abi` may depend on nothing (`docs/WASM.md`).
/// Both `sim` and every native combat mode depend on `combat_api`, so it may
/// depend only on `sim_core`, `rules`, and `mod_abi`. Both `sim` and
/// `combat_rtwp` depend on `combat_rules`, so it may depend only on `rules`
/// and `sim_core`. Both `combat_rtwp` and `game_rtwp_hud` depend on
/// `combat_rtwp_types`, so it may depend only on `sim_core`. Both `sim` and
/// extracted combat crates depend on `sim_world`, so it may depend only on
/// `bevy_ecs`, `collision`, `combat_rules`, `rules`, and `sim_core`.
/// `combat_action` registers into `sim`'s schedule through `sim_world`, so it
/// may depend only on `bevy_ecs`, `collision`, `combat_rules`, `rules`,
/// `sim_core`, and `sim_world`, and never on `sim`.
/// `combat_builtin` lists the built-in combat crates without depending on
/// `sim`, `game`, or `launcher`.
/// `sim` depends on `vehicle_api`, which names what a vehicle and its handling
/// are. `vehicle_handling`, `vehicle_ai` and `vehicle_builtin` plug into it from
/// outside and never depend on `sim`. `sim` also depends on `space_api`, which has
/// the star systems. `space_core`, `space_builtin` and `space_kotor` fill them from outside. It
/// depends on `faction_api` too, which has the records of factions, and `faction_builtin` adds
/// those of the games. `sim` depends on `kjk_anim` as well, which has the animations of mods.
/// `record_types` reads the fields of a record for all of them,
/// so it depends on no crate of the workspace. `content_catalog` makes the vehicles and the
/// star systems of a level from the records, and it knows none of the crates that bring them.
pub const FIREWALLS: [Firewall; 22] = [
    Firewall {
        manifest: "crates/sim_core/Cargo.toml",
        allowed: &["mod_abi"],
    },
    Firewall {
        manifest: "crates/mod_abi/Cargo.toml",
        allowed: &[],
    },
    Firewall {
        manifest: "crates/combat_api/Cargo.toml",
        allowed: &["sim_core", "rules"],
    },
    Firewall {
        manifest: "crates/combat_rules/Cargo.toml",
        allowed: &["rules", "sim_core"],
    },
    Firewall {
        manifest: "crates/combat_rtwp_types/Cargo.toml",
        allowed: &["sim_core"],
    },
    Firewall {
        manifest: "crates/sim_world/Cargo.toml",
        allowed: &[
            "bevy_ecs",
            "blake3",
            "collision",
            "combat_api",
            "combat_rules",
            "rules",
            "sim_core",
        ],
    },
    Firewall {
        manifest: "crates/combat_action/Cargo.toml",
        allowed: &[
            "bevy_ecs",
            "collision",
            "combat_rules",
            "rules",
            "sim_core",
            "sim_world",
        ],
    },
    Firewall {
        manifest: "crates/combat_rtwp/Cargo.toml",
        allowed: &[
            "bevy_ecs",
            "collision",
            "combat_api",
            "combat_rules",
            "combat_rtwp_types",
            "mod_abi",
            "rules",
            "sim_core",
            "sim_world",
        ],
    },
    Firewall {
        manifest: "crates/combat_builtin/Cargo.toml",
        allowed: &["combat_action", "combat_api", "combat_rtwp", "sim_world"],
    },
    Firewall {
        manifest: "crates/record_types/Cargo.toml",
        allowed: &["serde_json"],
    },
    Firewall {
        manifest: "crates/faction_api/Cargo.toml",
        allowed: &["record_types", "sim_core"],
    },
    Firewall {
        manifest: "crates/kjk_anim/Cargo.toml",
        allowed: &["record_types"],
    },
    Firewall {
        manifest: "crates/faction_builtin/Cargo.toml",
        allowed: &["faction_api", "record", "sim_world"],
    },
    Firewall {
        manifest: "crates/vehicle_api/Cargo.toml",
        allowed: &[
            "collision",
            "record_types",
            "rules",
            "sim_core",
            "sim_world",
        ],
    },
    Firewall {
        manifest: "crates/vehicle_handling/Cargo.toml",
        allowed: &["rules", "sim_core", "sim_world", "vehicle_api"],
    },
    Firewall {
        manifest: "crates/vehicle_ai/Cargo.toml",
        allowed: &["collision", "rules", "sim_core", "sim_world", "vehicle_api"],
    },
    Firewall {
        manifest: "crates/vehicle_builtin/Cargo.toml",
        allowed: &[
            "content_catalog",
            "record",
            "sim_world",
            "vehicle_ai",
            "vehicle_api",
            "vehicle_handling",
        ],
    },
    Firewall {
        manifest: "crates/space_api/Cargo.toml",
        allowed: &[
            "collision",
            "record_types",
            "sim_core",
            "sim_world",
            "vehicle_api",
        ],
    },
    Firewall {
        manifest: "crates/space_builtin/Cargo.toml",
        allowed: &[
            "content_catalog",
            "record",
            "serde_json",
            "sim_world",
            "space_api",
            "space_core",
        ],
    },
    Firewall {
        manifest: "crates/space_core/Cargo.toml",
        allowed: &["sim_core", "space_api", "vehicle_api"],
    },
    Firewall {
        manifest: "crates/space_kotor/Cargo.toml",
        allowed: &["record", "sim_world", "vfs"],
    },
    Firewall {
        manifest: "crates/content_catalog/Cargo.toml",
        allowed: &["record", "sim_world", "space_api", "vehicle_api", "vfs"],
    },
];

/// The names of the tables that list a crate's dependencies. Cargo accepts
/// both spellings of the two with a dash.
const DEPENDENCY_TABLES: [&str; 5] = [
    "dependencies",
    "dev-dependencies",
    "dev_dependencies",
    "build-dependencies",
    "build_dependencies",
];

/// A dependency that a firewall refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    /// The real name of the crate, which is the `package` key when the
    /// manifest renames the dependency.
    pub name: String,
    /// The line of the manifest that names the dependency, counted from 1.
    pub line: usize,
}

/// A literal constant: its file (from the workspace root) and its name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Literal {
    pub file: String,
    pub name: String,
}

impl Literal {
    /// Its line in `not-rules.txt` (without the why).
    pub fn key(&self) -> String {
        format!("{} {}", self.file, self.name)
    }
}

/// Every `.rs` file under `dir`, sorted.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// A probe's file: checks, not the game, never holding a rule.
fn is_probe(file: &str) -> bool {
    file.contains("probes")
}

/// The constants `crates/sim`, `crates/sim_core`, `crates/sim_world`,
/// `crates/mod_abi`, `crates/combat_*`, `crates/vehicle_*`, and
/// `crates/space_*` write as a literal number (or an array or tuple of
/// them), their probes left out.
pub fn literal_constants(root: &Path) -> Vec<Literal> {
    let mut out = Vec::new();
    for path in [
        SIM,
        SIM_CORE,
        SIM_WORLD,
        COMBAT_ACTION,
        MOD_ABI,
        COMBAT_API,
        COMBAT_BUILTIN,
        COMBAT_RULES,
        COMBAT_RTWP_TYPES,
        COMBAT_RTWP,
        VEHICLE_API,
        VEHICLE_HANDLING,
        VEHICLE_AI,
        VEHICLE_BUILTIN,
        SPACE_API,
        SPACE_CORE,
        SPACE_BUILTIN,
        SPACE_KOTOR,
    ]
    .iter()
    .flat_map(|dir| sources(&root.join(dir)))
    {
        let file = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_probe(&file) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let Some((name, value)) = constant(line) else {
                continue;
            };
            // A value on the lines after the `=`.
            let value = match value.trim() {
                "" => lines[at + 1..]
                    .iter()
                    .map(|line| line.trim())
                    .find(|line| !line.is_empty())
                    .unwrap_or(""),
                value => value,
            };
            if value.starts_with(|c: char| c.is_ascii_digit() || "-[(".contains(c)) {
                out.push(Literal {
                    file: file.clone(),
                    name: name.to_string(),
                });
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A line's constant: its name and what follows its `=`.
fn constant(line: &str) -> Option<(&str, &str)> {
    let mut rest = line.trim_start();
    for visibility in ["pub(crate) ", "pub(super) ", "pub(in crate) ", "pub "] {
        if let Some(after) = rest.strip_prefix(visibility) {
            rest = after;
            break;
        }
    }
    let rest = rest.strip_prefix("const ")?;
    let (name, rest) = rest.split_once(':')?;
    let name = name.trim();
    let named = name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !named {
        return None;
    }
    let (_, value) = rest.split_once('=')?;
    Some((name, value))
}

/// `not-rules.txt`'s entries (`file NAME`, the why after a `#` dropped).
pub fn not_rules(root: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(root.join(NOT_RULES))
        .unwrap_or_else(|_| String::new())
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

/// The rules no code reads: each must be named by its whole path
/// (`rules::combat::damage::PACE`), or by its module after a `use` of it
/// (`use rules::combat::damage;` … `damage::PACE`), in code (comments
/// aside) of the workspace's crates other than this one.
pub fn unread_rules(root: &Path) -> Vec<&'static str> {
    let texts: Vec<String> = std::fs::read_dir(root.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name != "rules"))
        .flat_map(|crate_dir| sources(&crate_dir))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| uncommented(&text))
        .collect();
    BOOK.iter()
        .filter_map(|entry| match entry.kind {
            Kind::Rule { constant, .. } => Some(constant),
            Kind::Section => None,
        })
        .filter(|constant| !texts.iter().any(|text| reads(text, constant)))
        .collect()
}

/// `text` without its `//` comments (a `//` in a string literal cuts its
/// line short too, which only ever hides a read, never invents one).
fn uncommented(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `name` stands in `text` as a whole word (no identifier's letter
/// right after it: `grip::LIFT` is not `grip::LIFT_EVERY_MS`).
fn names(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        text[at + name.len()..]
            .chars()
            .next()
            .is_none_or(|next| !(next.is_alphanumeric() || next == '_'))
    })
}

/// Whether `text` names `constant` (`rules::a::b::NAME`) as `unread_rules`
/// asks, either via compile-time `rules::...` constants or via runtime
/// `RuleBook` field reads (`rules.a.b.name` or section borrows `.a.b` + `.name`).
fn reads(text: &str, constant: &str) -> bool {
    if names(text, constant) {
        return true;
    }
    let Some((module, name)) = constant.rsplit_once("::") else {
        return false;
    };
    let last = module.rsplit("::").next().unwrap_or(module);
    if text.contains(&format!("use {module};")) && names(text, &format!("{last}::{name}")) {
        return true;
    }
    if let Some(rel) = module.strip_prefix("rules::") {
        let section_chain = rel.replace("::", ".");
        let field = name.to_ascii_lowercase();
        let field_chain = format!(".{section_chain}.{field}");
        let raw_chain = format!(".{section_chain}.r#{field}");
        if names(text, &field_chain) || names(text, &raw_chain) {
            return true;
        }
        if text.contains(&format!(".{section_chain}"))
            && (names(text, &format!(".{field}")) || names(text, &format!(".r#{field}")))
        {
            return true;
        }
    }
    false
}

/// Everything wrong with the book against the code at `root`: rules no
/// code reads, literal constants neither rules nor listed, listed ones
/// gone. Empty when whole.
pub fn problems(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = unread_rules(root)
        .into_iter()
        .map(|constant| format!("{constant}: no code reads this rule"))
        .collect();
    let listed = not_rules(root);
    let found = literal_constants(root);
    let keys: BTreeSet<String> = found.iter().map(Literal::key).collect();
    for literal in &found {
        if !listed.contains(&literal.key()) {
            out.push(format!(
                "{}: a number outside the rulebook (make it a rule in data/rules/, or list it in {NOT_RULES} with why it is none)",
                literal.key()
            ));
        }
    }
    for key in listed.difference(&keys) {
        out.push(format!(
            "{NOT_RULES}: `{key}` names no literal constant now"
        ));
    }
    out
}

/// The dependencies that `manifest` names and that are not in `allowed`.
///
/// The check parses both texts as TOML, so every way of writing a table or
/// a key reads the same. It reads the tables `dependencies`,
/// `dev-dependencies` and `build-dependencies`, in either spelling, at the
/// top of the manifest and in each `target` table. A dependency's real name
/// is its `package` key when it has one. A dependency written with
/// `workspace = true` takes the `package` key of its entry in the table
/// `workspace.dependencies` of `workspace`, the text of the workspace's own
/// manifest. The result is an error when either text is not valid TOML, or
/// when a dependency table or a `target` table is not a table.
pub fn foreign_dependencies(
    manifest: &str,
    workspace: &str,
    allowed: &[&str],
) -> Result<Vec<Foreign>, String> {
    let renamed = workspace_renames(workspace)?;
    let document = parse_toml(manifest)?;
    let root: &dyn TableLike = document.as_table();
    let mut scopes = vec![root];
    if let Some(targets) = root.get("target") {
        for (name, target) in table_like(targets, "target")?.iter() {
            scopes.push(table_like(target, &format!("target.{name}"))?);
        }
    }
    let mut out = Vec::new();
    for scope in scopes {
        for kind in DEPENDENCY_TABLES {
            let Some(table) = scope.get(kind) else {
                continue;
            };
            let table = table_like(table, kind)?;
            for (key, item) in table.iter() {
                let name = real_name(key, item, &renamed);
                if allowed.contains(&name.as_str()) {
                    continue;
                }
                let start = table
                    .key(key)
                    .and_then(Key::span)
                    .map_or(0, |span| span.start);
                out.push(Foreign {
                    name,
                    line: manifest[..start].matches('\n').count() + 1,
                });
            }
        }
    }
    Ok(out)
}

/// The text parsed as TOML, or the parser's message.
fn parse_toml(text: &str) -> Result<Document<&str>, String> {
    Document::parse(text).map_err(|error| error.to_string())
}

/// `item` as a table, or an error that names it.
fn table_like<'a>(item: &'a Item, what: &str) -> Result<&'a dyn TableLike, String> {
    item.as_table_like()
        .ok_or_else(|| format!("`{what}` is not a table"))
}

/// The real name of the dependency written as `key = item`.
fn real_name(key: &str, item: &Item, renamed: &HashMap<String, String>) -> String {
    let Some(entry) = item.as_table_like() else {
        return key.to_string();
    };
    if let Some(package) = entry.get("package").and_then(Item::as_str) {
        return package.to_string();
    }
    if entry.get("workspace").and_then(Item::as_bool) == Some(true)
        && let Some(package) = renamed.get(key)
    {
        return package.clone();
    }
    key.to_string()
}

/// The entries of the table `workspace.dependencies` that have a `package`
/// key, from the name the members use to the real name.
fn workspace_renames(workspace: &str) -> Result<HashMap<String, String>, String> {
    let document = parse_toml(workspace)?;
    let Some(table) = document
        .get("workspace")
        .and_then(Item::as_table_like)
        .and_then(|table| table.get("dependencies"))
    else {
        return Ok(HashMap::new());
    };
    Ok(table_like(table, "workspace.dependencies")?
        .iter()
        .filter_map(|(key, item)| {
            let package = item.as_table_like()?.get("package")?.as_str()?;
            Some((key.to_string(), package.to_string()))
        })
        .collect())
}
