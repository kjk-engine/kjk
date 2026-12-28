//! Scoped virtual mod-profile staging and read-only install purity checks.
//!
//! Profiles live in TOML (`profiles/<name>.toml`), order virtual layers
//! (`Install`, `Override`, `Workshop`, `MovieDuels`, `ModFolder`) lowest-to-highest
//! precedence, and never mutate game installs. All state lives on [`Profile`] and
//! [`ProfileMount`] instances with zero process-wide singletons.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use toml_edit::{DocumentMut, Table};

use crate::{DirIndex, Game};

/// Kind of layer in a [`Profile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// Base game install archives (`chitin.key`, RIMs, ERFs).
    Install,
    /// Stock/direct install `override/` directory.
    Override,
    /// Steam Workshop mod directories.
    Workshop,
    /// Movie Duels mod archive / directory.
    MovieDuels,
    /// Virtual staged mod folder layered over base install & Workshop.
    ModFolder,
    /// Declarative TSLPatcher mod folder materialized virtually into `store::Store`.
    TslPatch,
    /// Canonical `KJKM` v1 `.kjkmod` archive mounted directly with zero extraction (PR 4.4).
    KjkMod,
}

impl LayerKind {
    /// Canonical TOML string key for this layer kind.
    pub fn as_str(self) -> &'static str {
        match self {
            LayerKind::Install => "install",
            LayerKind::Override => "override",
            LayerKind::Workshop => "workshop",
            LayerKind::MovieDuels => "movie_duels",
            LayerKind::ModFolder => "mod_folder",
            LayerKind::TslPatch => "tsl_patch",
            LayerKind::KjkMod => "kjkmod",
        }
    }

    /// Whether the layer switches a whole folder of the game on or off at
    /// any position in the list: `install`, `override`, `workshop` or
    /// `movie_duels`.
    pub fn is_foundation(self) -> bool {
        matches!(
            self,
            LayerKind::Install | LayerKind::Override | LayerKind::Workshop | LayerKind::MovieDuels
        )
    }

    /// Parses a layer kind from a profile TOML string.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "install" => Ok(LayerKind::Install),
            "override" => Ok(LayerKind::Override),
            "workshop" => Ok(LayerKind::Workshop),
            "movie_duels" | "movie-duels" | "movieduels" => Ok(LayerKind::MovieDuels),
            "mod_folder" | "mod-folder" | "modfolder" => Ok(LayerKind::ModFolder),
            "tsl_patch" | "tsl-patch" | "tslpatch" | "tslpatcher" => Ok(LayerKind::TslPatch),
            "kjkmod" | "kjk_mod" | "kjk-mod" => Ok(LayerKind::KjkMod),
            other => Err(format!("unknown layer kind: {other:?}")),
        }
    }
}

/// One ordered entry in a [`Profile`]. Earlier entries are lower precedence;
/// later enabled entries win resource lookups on collision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileLayer {
    pub name: String,
    pub kind: LayerKind,
    /// Path to a virtual mod folder / archive (required for `ModFolder` and `TslPatch`).
    pub path: Option<PathBuf>,
    /// Optional `namespaces.ini` selection name for `TslPatch` layers.
    pub namespace: Option<String>,
    pub enabled: bool,
    /// Files of this layer that staging leaves out, as paths relative to the
    /// layer's folder. The player picks them so that another layer's copy of
    /// the same file loads. For a `tsl_patch` layer the paths are relative to
    /// the patcher's output. Older kjk builds ignore the key.
    pub hidden_files: Vec<String>,
}

/// Whether a profile's sessions use the player's Jedi Academy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum JediAcademy {
    /// Jedi Academy is installed and on.
    #[default]
    On,
    /// The player turned Jedi Academy off, in the profile or for this run.
    Off,
    /// kjk cannot find Jedi Academy.
    Missing,
}

impl JediAcademy {
    /// `Missing` when kjk did not find Jedi Academy, and `On` otherwise.
    pub fn installed(found: bool) -> JediAcademy {
        if found {
            JediAcademy::On
        } else {
            JediAcademy::Missing
        }
    }

    pub fn is_on(self) -> bool {
        self == JediAcademy::On
    }

    /// The name of the state in kjk's files and in the answers of the mod
    /// service.
    pub fn key(self) -> &'static str {
        match self {
            JediAcademy::On => "on",
            JediAcademy::Off => "off",
            JediAcademy::Missing => "missing",
        }
    }

    /// The state after something turned Jedi Academy off. A Jedi Academy
    /// that kjk cannot find stays `Missing`, because turning it on again
    /// would not help.
    pub fn turned_off(self) -> JediAcademy {
        match self {
            JediAcademy::On => JediAcademy::Off,
            other => other,
        }
    }

    /// The text that tells the player why the mod `name`, which needs Jedi
    /// Academy, does not load. A mod does load while Jedi Academy is `On`.
    pub fn pause_reason(self, name: &str) -> String {
        match self {
            JediAcademy::Missing => {
                format!("{name} needs Jedi Academy, and kjk cannot find it.")
            }
            JediAcademy::On | JediAcademy::Off => {
                format!("{name} is paused while Jedi Academy is off.")
            }
        }
    }
}

/// Per-profile choices about the player's own files and the combat mode,
/// stored as optional top-level keys. Older kjk builds ignore the keys that
/// they do not know.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Foundation {
    /// Whether the profile uses Jedi Academy's assets (`jedi_academy`).
    pub jedi_academy: Option<bool>,
    /// The combat mode of the profile, as `game.combat_mode` stores it in
    /// `settings.json` (`combat_mode`).
    pub combat_mode: Option<String>,
    /// The order of the Steam Workshop items, by item ID, lowest first
    /// (`workshop_items`). An item that is not in the list loads after the
    /// listed ones ([`Profile::workshop_order`]).
    pub workshop_items: Option<Vec<String>>,
    /// The Steam Workshop items that are off, by item ID (`workshop_off`).
    pub workshop_off: Option<Vec<String>>,
}

/// A Steam Workshop item in the order of a profile, and whether the profile
/// has it on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkshopSwitch {
    pub id: u64,
    pub on: bool,
}

impl Foundation {
    /// Whether no foundation key is set.
    pub fn is_empty(&self) -> bool {
        *self == Foundation::default()
    }

    /// Only the keys that choose the files that the game loads. Jedi Academy
    /// is not one of them, because kjk turns off the mods that wait for it
    /// in the profile that it loads. The combat mode loads no other file.
    fn files(&self) -> Foundation {
        let ids = |list: &Option<Vec<String>>| list.clone().filter(|ids| !ids.is_empty());
        Foundation {
            workshop_items: ids(&self.workshop_items),
            workshop_off: ids(&self.workshop_off),
            ..Foundation::default()
        }
    }

    /// The combat mode of the profile, when it has one.
    pub fn chosen_mode(&self) -> Option<&str> {
        let mode = self.combat_mode.as_deref().map(str::trim)?;
        (!mode.is_empty()).then_some(mode)
    }

    /// Whether the profile has its own order of the Workshop items, or turns
    /// one of them off.
    pub fn arranges_workshop(&self) -> bool {
        !self.files().is_empty()
    }
}

/// A named group of mods in the manager's list (`[[manager.groups]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagerGroup {
    pub name: String,
    /// The layer names in the group.
    pub mods: Vec<String>,
}

/// A saved order rule: the layer `first` loads before the layer `then`
/// (`[[manager.order_rules]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrderRule {
    pub first: String,
    pub then: String,
}

/// A warning that the player chose to ignore for a set of layers
/// (`[[manager.ignored]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IgnoredIssue {
    /// The issue code, such as `M202`.
    pub code: String,
    /// The layer names the warning is about, in the order that the warning
    /// names them.
    pub mods: Vec<String>,
    /// A stamp of each layer in `mods` when the player ignored the warning.
    /// The mod manager shows the warning again when a layer's stamp changes.
    pub stamps: Vec<String>,
}

/// The mod manager's own data for a profile (`[manager]`). None of it
/// changes what the game loads, so [`Profile::digest`] leaves it out, and
/// older kjk builds ignore the table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manager {
    /// The playthrough lock. While it is on, the manager refuses changes
    /// from an AI and asks a person first.
    pub locked: bool,
    /// The layer names whose positions Sort keeps.
    pub pins: Vec<String>,
    pub groups: Vec<ManagerGroup>,
    pub order_rules: Vec<OrderRule>,
    pub ignored: Vec<IgnoredIssue>,
    /// The player's notes, by layer name.
    pub notes: BTreeMap<String, String>,
}

impl Manager {
    /// Whether the table is empty, so that writing it is skipped.
    pub fn is_empty(&self) -> bool {
        *self == Manager::default()
    }
}

/// One `[[power]]` entry of a Tier-1 mod's `powers/*.toml` file: the
/// `spells.2da` row labelled `row` casts as the engine's power shape named
/// `shape`, at `level` (1 to 3). The `record` crate reads these files, and
/// the level's script library turns the labels into row numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerShape {
    pub row: String,
    pub shape: String,
    pub level: u8,
    /// The id of the mod that declares it.
    pub by: String,
}

/// One `[[style]]` entry of a Tier-1 mod's `styles/*.toml` file: a
/// lightsaber style `id` that varies the base style `base` (`fast`,
/// `medium`, `strong`, `dual` or `staff`). Its characters stand in a copy of
/// the stance set `skeleton`. Each multiplier is in thousandths of the base
/// style's number. `player`, `templates` and `tags` name the characters who
/// take it, as a row of `data/duel_stances.toml` does. The `record` crate
/// reads these files.
/// A lightsaber style declared by a mod (`styles/*.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaberStyle {
    pub id: String,
    pub base: String,
    pub skeleton: String,
    pub damage_permille: u32,
    pub swing_time_permille: u32,
    pub block_cost_permille: u32,
    pub player: bool,
    pub templates: Vec<String>,
    pub tags: Vec<String>,
    /// Optional `feat.2da` labels (rank 1..=3) that unlock this style directly
    /// as a selectable melee feat line (works with or without Movie Duels).
    pub unlock_feats: Vec<String>,
    /// Optional HUD display name override.
    pub display_name: Option<String>,
    /// Optional HUD badge RGB color override (0..=255 per channel).
    pub hud_color: Option<[u8; 3]>,
    /// The id of the mod that declares it.
    pub by: String,
    /// The position of that mod in the profile's load order. It orders the
    /// style among the mods' hooks (`sim::hooks::HookKey::mod_index`).
    pub load_index: u32,
}

/// Serializable mod-staging profile (`profiles/<name>.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub schema_version: u32,
    pub name: String,
    pub game: Game,
    pub layers: Vec<ProfileLayer>,
    /// Optional path to a runtime `RuleBook` TOML overlay.
    pub rules_override: Option<PathBuf>,
    /// The optional foundation keys (`jedi_academy`, `combat_mode`,
    /// `workshop_items`, `workshop_off`).
    pub foundation: Foundation,
    /// The mod manager's `[manager]` table.
    pub manager: Manager,
}

impl Profile {
    /// Supported `profile.toml` schema version for Phase 0+.
    pub const SCHEMA_VERSION: u32 = 1;

    /// Parses a [`Profile`] from TOML text.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid profile TOML: {err}"))?;

        let schema_version = match doc.get("schema_version") {
            None => Self::SCHEMA_VERSION,
            Some(item) => {
                let raw = item.as_integer().ok_or_else(|| {
                    "profile field `schema_version` must be an integer".to_string()
                })?;
                let parsed = u32::try_from(raw)
                    .map_err(|_| format!("profile `schema_version` out of range: {raw}"))?;
                if parsed != Self::SCHEMA_VERSION {
                    return Err(format!(
                        "unsupported profile `schema_version` {parsed} (expected {})",
                        Self::SCHEMA_VERSION
                    ));
                }
                parsed
            }
        };

        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "profile missing non-empty string field `name`".to_string())?
            .to_string();

        let game_raw = doc
            .get("game")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "profile missing string field `game`".to_string())?;
        let game = Game::from_key(game_raw)
            .ok_or_else(|| format!("profile has unknown game key: {game_raw:?}"))?;

        let rules_override = match doc.get("rules_override") {
            None => None,
            Some(item) => {
                let s = item
                    .as_str()
                    .ok_or_else(|| "profile `rules_override` must be a string".to_string())?;
                Some(PathBuf::from(s))
            }
        };

        let mut layers = Vec::new();
        if let Some(item) = doc.get("layers") {
            let table_array = item.as_array_of_tables().ok_or_else(|| {
                "profile `layers` must be an array of tables (`[[layers]]`)".to_string()
            })?;
            for (idx, tbl) in table_array.iter().enumerate() {
                layers.push(parse_layer(idx, tbl)?);
            }
        }

        let foundation = Foundation {
            jedi_academy: match doc.get("jedi_academy") {
                None => None,
                Some(item) => Some(
                    item.as_bool()
                        .ok_or_else(|| "profile `jedi_academy` must be a boolean".to_string())?,
                ),
            },
            combat_mode: optional_str(doc.as_table(), "combat_mode", "profile")?,
            workshop_items: optional_strings(doc.as_table(), "workshop_items", "profile")?,
            workshop_off: optional_strings(doc.as_table(), "workshop_off", "profile")?,
        };
        let manager = match doc.get("manager") {
            None => Manager::default(),
            Some(item) => parse_manager(
                item.as_table()
                    .ok_or_else(|| "profile `manager` must be a table".to_string())?,
            )?,
        };

        Ok(Profile {
            schema_version,
            name,
            game,
            layers,
            rules_override,
            foundation,
            manager,
        })
    }

    /// Reads and parses a [`Profile`] from disk without mutating anything.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|err| format!("failed reading profile {}: {err}", path.display()))?;
        Self::from_toml(&text)
    }

    /// Serializes this [`Profile`] to TOML text.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("schema_version = {}\n", self.schema_version));
        out.push_str("name = ");
        push_toml_string(&mut out, &self.name);
        out.push('\n');
        out.push_str("game = ");
        push_toml_string(&mut out, self.game.key());
        out.push('\n');
        if let Some(ref rules_path) = self.rules_override {
            out.push_str("rules_override = ");
            push_toml_string(&mut out, rules_path.to_string_lossy().as_ref());
            out.push('\n');
        }
        let foundation = &self.foundation;
        if let Some(on) = foundation.jedi_academy {
            out.push_str(&format!("jedi_academy = {on}\n"));
        }
        if let Some(mode) = &foundation.combat_mode {
            push_toml_key(&mut out, "combat_mode", mode);
        }
        for (key, items) in [
            ("workshop_items", &foundation.workshop_items),
            ("workshop_off", &foundation.workshop_off),
        ] {
            if let Some(items) = items {
                push_toml_list(&mut out, key, items);
            }
        }
        for layer in &self.layers {
            out.push_str("\n[[layers]]\n");
            out.push_str("name = ");
            push_toml_string(&mut out, &layer.name);
            out.push('\n');
            out.push_str("kind = ");
            push_toml_string(&mut out, layer.kind.as_str());
            out.push('\n');
            if let Some(ref path) = layer.path {
                out.push_str("path = ");
                push_toml_string(&mut out, path.to_string_lossy().as_ref());
                out.push('\n');
            }
            if let Some(ref namespace) = layer.namespace {
                out.push_str("namespace = ");
                push_toml_string(&mut out, namespace);
                out.push('\n');
            }
            out.push_str("enabled = ");
            out.push_str(if layer.enabled { "true\n" } else { "false\n" });
            if !layer.hidden_files.is_empty() {
                push_toml_list(&mut out, "hidden_files", &layer.hidden_files);
            }
        }
        push_manager(&mut out, &self.manager);
        out
    }

    /// Deterministic BLAKE3 digest of the parts of this profile that change
    /// the files that the game loads. It covers `schema_version`, `game`,
    /// `rules_override`, the order of the Workshop items and which of them
    /// are off, whether the game's `override/` folder and the Workshop items
    /// load, and each enabled layer with its `hidden_files`. It leaves out
    /// the profile's name, the combat mode, the Jedi Academy key, the
    /// disabled mod layers and the `[manager]` table. A note, a group, a pin,
    /// a rename or another combat mode therefore keeps every cache that this
    /// digest keys.
    pub fn digest(&self) -> [u8; 32] {
        let hidden = |layer: &ProfileLayer| {
            let mut files: Vec<String> = layer
                .hidden_files
                .iter()
                .map(|f| normalize_rel(f))
                .collect();
            files.sort();
            files.dedup();
            files
        };
        let game_view = Profile {
            name: String::new(),
            layers: self
                .layers
                .iter()
                .filter(|layer| layer.enabled)
                .map(|layer| ProfileLayer {
                    hidden_files: hidden(layer),
                    ..layer.clone()
                })
                .collect(),
            foundation: self.foundation.files(),
            manager: Manager::default(),
            ..self.clone()
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-digest-v2\n");
        hasher.update(&[
            u8::from(self.uses_override()),
            u8::from(self.uses_workshop()),
        ]);
        hasher.update(game_view.to_toml().as_bytes());
        *hasher.finalize().as_bytes()
    }

    /// Whether the sessions of this profile use Jedi Academy, on a computer
    /// where its state is `here`. `jedi_academy = false` turns it off.
    /// `true` or no key means that kjk uses it when it is installed.
    pub fn jedi_academy(&self, here: JediAcademy) -> JediAcademy {
        if self.foundation.jedi_academy == Some(false) {
            here.turned_off()
        } else {
            here
        }
    }

    /// Whether the game loads exactly what it loads without a profile: the
    /// game's `override/` folder and the Workshop items are on, and the
    /// profile has no mod layer that is on, no rule overlay, no foundation
    /// key and no hidden file. The `Default` profile that the game makes is
    /// one.
    pub fn is_stock_equivalent(&self) -> bool {
        self.foundation.is_empty() && self.loads_stock_files()
    }

    /// Whether the game loads the same files as without a profile. The
    /// profile can still turn Jedi Academy off or choose a combat mode.
    /// Neither one changes the files of the game that the simulation, a save
    /// or a co-op host compares.
    pub fn loads_stock_files(&self) -> bool {
        self.uses_override()
            && self.uses_workshop()
            && self.rules_override.is_none()
            && !self.foundation.arranges_workshop()
            && self.layers.iter().all(|layer| {
                !layer.enabled
                    || (matches!(
                        layer.kind,
                        LayerKind::Install | LayerKind::Override | LayerKind::Workshop
                    ) && layer.hidden_files.is_empty())
            })
    }

    /// The profile that a game starts with: the game folder, its
    /// `override/` folder and the Steam Workshop items, all on, in the
    /// stock order. It loads the same files as no profile at all.
    pub fn stock(name: &str, game: Game) -> Profile {
        let layer = |name: &str, kind| ProfileLayer {
            name: name.to_string(),
            kind,
            path: None,
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        };
        Profile {
            schema_version: Self::SCHEMA_VERSION,
            name: name.to_string(),
            game,
            layers: vec![
                layer("install", LayerKind::Install),
                layer("override", LayerKind::Override),
                layer("workshop", LayerKind::Workshop),
            ],
            rules_override: None,
            foundation: Foundation::default(),
            manager: Manager::default(),
        }
    }

    /// Whether this profile enables the last layer matching `kind` (defaulting to `true` when absent).
    fn uses_layer(&self, kind: LayerKind) -> bool {
        self.layers
            .iter()
            .rfind(|layer| layer.kind == kind)
            .is_none_or(|layer| layer.enabled)
    }

    /// Whether this profile allows mounting the game install's `override/`.
    /// Defaults to `true` unless an explicit `override` layer is disabled.
    pub fn uses_override(&self) -> bool {
        self.uses_layer(LayerKind::Override)
    }

    /// Whether this profile allows mounting Steam Workshop items.
    /// Defaults to `true` unless an explicit `workshop` layer is disabled.
    pub fn uses_workshop(&self) -> bool {
        self.uses_layer(LayerKind::Workshop)
    }

    /// The Workshop items `installed` in the order of this profile, lowest
    /// first, and whether each is on. The items that `workshop_items` lists
    /// come first, in the order of that list. Every other item follows, in
    /// the order of `installed`, which is Steam's. An ID in the profile that
    /// is not installed is left out.
    pub fn workshop_order(&self, installed: &[u64]) -> Vec<WorkshopSwitch> {
        let ids = |list: &Option<Vec<String>>| -> Vec<u64> {
            (list.iter().flatten())
                .filter_map(|id| id.trim().parse().ok())
                .collect()
        };
        let off = ids(&self.foundation.workshop_off);
        let mut order: Vec<u64> = Vec::with_capacity(installed.len());
        let listed = ids(&self.foundation.workshop_items);
        for id in (listed.into_iter())
            .filter(|id| installed.contains(id))
            .chain(installed.iter().copied())
        {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        order
            .into_iter()
            .map(|id| WorkshopSwitch {
                id,
                on: !off.contains(&id),
            })
            .collect()
    }
}

fn parse_layer(index: usize, tbl: &Table) -> Result<ProfileLayer, String> {
    let name = tbl
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("profile layer #{index} missing non-empty string `name`"))?
        .to_string();

    let kind_raw = tbl
        .get("kind")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("profile layer {name:?} missing string `kind`"))?;
    let kind = LayerKind::parse(kind_raw)?;

    let enabled = match tbl.get("enabled") {
        None => true,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| format!("profile layer {name:?} `enabled` must be a boolean"))?,
    };

    let path = match tbl.get("path") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| format!("profile layer {name:?} `path` must be a string"))?;
            Some(PathBuf::from(s))
        }
    };

    let namespace = match tbl.get("namespace") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| format!("profile layer {name:?} `namespace` must be a string"))?;
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
    };

    if matches!(
        kind,
        LayerKind::ModFolder | LayerKind::TslPatch | LayerKind::KjkMod
    ) && path.is_none()
    {
        return Err(format!(
            "profile layer {name:?} with kind `{}` requires a `path`",
            kind.as_str()
        ));
    }
    let hidden_files = optional_strings(tbl, "hidden_files", &format!("profile layer {name:?}"))?
        .unwrap_or_else(Vec::new);

    Ok(ProfileLayer {
        name,
        kind,
        path,
        namespace,
        enabled,
        hidden_files,
    })
}

/// The string at `key` of `tbl`, if it has one. `what` names the table in
/// the error.
fn optional_str(tbl: &Table, key: &str, what: &str) -> Result<Option<String>, String> {
    tbl.get(key)
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{what} `{key}` must be a string"))
        })
        .transpose()
}

/// The list of strings at `key` of `tbl`, if it has one. `what` names the
/// table in the error.
fn optional_strings(tbl: &Table, key: &str, what: &str) -> Result<Option<Vec<String>>, String> {
    let Some(item) = tbl.get(key) else {
        return Ok(None);
    };
    let error = || format!("{what} `{key}` must be a list of strings");
    let array = item.as_array().ok_or_else(error)?;
    array
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(error))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// Each table of the array of tables at `key` of `tbl`, read by `read`.
fn table_array<T>(
    tbl: &Table,
    key: &str,
    read: impl Fn(&Table, &str) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let Some(item) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let what = format!("profile `manager.{key}`");
    let array = item
        .as_array_of_tables()
        .ok_or_else(|| format!("{what} must be an array of tables"))?;
    array.iter().map(|entry| read(entry, &what)).collect()
}

/// A required string of a `[manager]` entry.
fn required_str(tbl: &Table, key: &str, what: &str) -> Result<String, String> {
    optional_str(tbl, key, what)?.ok_or_else(|| format!("{what} entry needs a string `{key}`"))
}

fn parse_manager(tbl: &Table) -> Result<Manager, String> {
    let what = "profile `manager`";
    let locked = match tbl.get("locked") {
        None => false,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| format!("{what} `locked` must be a boolean"))?,
    };
    let notes = match tbl.get("notes") {
        None => BTreeMap::new(),
        Some(item) => {
            let notes = item
                .as_table_like()
                .ok_or_else(|| format!("{what} `notes` must be a table"))?;
            notes
                .iter()
                .map(|(key, value)| {
                    value
                        .as_str()
                        .map(|text| (key.to_string(), text.to_string()))
                        .ok_or_else(|| format!("{what} note {key:?} must be a string"))
                })
                .collect::<Result<_, _>>()?
        }
    };
    Ok(Manager {
        locked,
        pins: optional_strings(tbl, "pins", what)?.unwrap_or_else(Vec::new),
        groups: table_array(tbl, "groups", |entry, what| {
            Ok(ManagerGroup {
                name: required_str(entry, "name", what)?,
                mods: optional_strings(entry, "mods", what)?.unwrap_or_else(Vec::new),
            })
        })?,
        order_rules: table_array(tbl, "order_rules", |entry, what| {
            Ok(OrderRule {
                first: required_str(entry, "first", what)?,
                then: required_str(entry, "then", what)?,
            })
        })?,
        ignored: table_array(tbl, "ignored", |entry, what| {
            Ok(IgnoredIssue {
                code: required_str(entry, "code", what)?,
                mods: optional_strings(entry, "mods", what)?.unwrap_or_else(Vec::new),
                stamps: optional_strings(entry, "stamps", what)?.unwrap_or_else(Vec::new),
            })
        })?,
        notes,
    })
}

/// Writes the `[manager]` table, if it is not empty.
fn push_manager(out: &mut String, manager: &Manager) {
    if manager.is_empty() {
        return;
    }
    out.push_str("\n[manager]\n");
    if manager.locked {
        out.push_str("locked = true\n");
    }
    if !manager.pins.is_empty() {
        push_toml_list(out, "pins", &manager.pins);
    }
    for group in &manager.groups {
        out.push_str("\n[[manager.groups]]\n");
        push_toml_key(out, "name", &group.name);
        push_toml_list(out, "mods", &group.mods);
    }
    for rule in &manager.order_rules {
        out.push_str("\n[[manager.order_rules]]\n");
        push_toml_key(out, "first", &rule.first);
        push_toml_key(out, "then", &rule.then);
    }
    for ignored in &manager.ignored {
        out.push_str("\n[[manager.ignored]]\n");
        push_toml_key(out, "code", &ignored.code);
        push_toml_list(out, "mods", &ignored.mods);
        if !ignored.stamps.is_empty() {
            push_toml_list(out, "stamps", &ignored.stamps);
        }
    }
    if !manager.notes.is_empty() {
        out.push_str("\n[manager.notes]\n");
        for (key, note) in &manager.notes {
            push_toml_string(out, key);
            out.push_str(" = ");
            push_toml_string(out, note);
            out.push('\n');
        }
    }
}

fn push_toml_key(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    push_toml_string(out, value);
    out.push('\n');
}

fn push_toml_list(out: &mut String, key: &str, values: &[String]) {
    out.push_str(key);
    out.push_str(" = [");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        push_toml_string(out, value);
    }
    out.push_str("]\n");
}

/// Expected clean-install file digest manifest used by [`check_install_purity`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanManifest {
    pub game: Game,
    /// Lowercased `/`-separated relative paths mapped to expected 32-byte BLAKE3 digests.
    pub files: BTreeMap<String, [u8; 32]>,
    /// Lowercased `/`-separated relative prefixes where extra files flag an install
    /// as dirty (empty checks all extra non-manifest files under the install root).
    pub watched_prefixes: Vec<String>,
}

impl CleanManifest {
    /// Captures a [`CleanManifest`] directly from a clean install directory on disk.
    pub fn from_dir(
        game: Game,
        install_root: &Path,
        watched_prefixes: Vec<String>,
    ) -> io::Result<Self> {
        let index = DirIndex::build(install_root)?;
        let mut files = BTreeMap::new();
        for (rel, path) in index.iter() {
            if let Some(name) = rel.rsplit('/').next()
                && crate::system_file(name)
            {
                continue;
            }
            files.insert(rel.to_string(), blake3_file(path)?);
        }
        let watched_prefixes = watched_prefixes
            .into_iter()
            .map(|p| normalize_rel(&p))
            .collect();
        Ok(CleanManifest {
            game,
            files,
            watched_prefixes,
        })
    }

    /// Parses a [`CleanManifest`] from TOML text.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid clean manifest TOML: {err}"))?;
        let game_raw = doc
            .get("game")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "clean manifest missing string `game`".to_string())?;
        let game = Game::from_key(game_raw)
            .ok_or_else(|| format!("clean manifest has unknown game key: {game_raw:?}"))?;

        let mut watched_prefixes = Vec::new();
        if let Some(item) = doc.get("watched_prefixes") {
            let arr = item
                .as_array()
                .ok_or_else(|| "clean manifest `watched_prefixes` must be an array".to_string())?;
            for elem in arr {
                let s = elem
                    .as_str()
                    .ok_or_else(|| "clean manifest prefix must be a string".to_string())?;
                watched_prefixes.push(normalize_rel(s));
            }
        }

        let mut files = BTreeMap::new();
        if let Some(item) = doc.get("files") {
            let tbl = item
                .as_table()
                .ok_or_else(|| "clean manifest `files` must be a table".to_string())?;
            for (rel, hex_item) in tbl {
                let hex = hex_item
                    .as_str()
                    .ok_or_else(|| format!("manifest digest for {rel:?} must be a hex string"))?;
                let hash = blake3::Hash::from_hex(hex)
                    .map_err(|err| format!("invalid BLAKE3 digest for {rel:?}: {err}"))?;
                files.insert(normalize_rel(rel), *hash.as_bytes());
            }
        }

        Ok(CleanManifest {
            game,
            files,
            watched_prefixes,
        })
    }

    /// Serializes this [`CleanManifest`] to TOML text.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("game = ");
        push_toml_string(&mut out, self.game.key());
        out.push('\n');
        if !self.watched_prefixes.is_empty() {
            out.push_str("watched_prefixes = [");
            for (idx, prefix) in self.watched_prefixes.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                push_toml_string(&mut out, prefix);
            }
            out.push_str("]\n");
        }
        out.push_str("\n[files]\n");
        for (rel, bytes) in &self.files {
            let hex = blake3::Hash::from_bytes(*bytes).to_hex();
            push_toml_string(&mut out, rel);
            out.push_str(" = ");
            push_toml_string(&mut out, hex.as_str());
            out.push('\n');
        }
        out
    }
}

/// Purity classification of a game install on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallPurity {
    /// Every manifest file matches its BLAKE3 digest and no unexpected files are present.
    Clean,
    /// Existing files were modified/removed (`modified`) or unexpected files exist (`extra`).
    Dirty {
        modified: Vec<String>,
        extra: Vec<String>,
    },
    /// No manifest was available to verify the install against.
    Unknown,
}

impl InstallPurity {
    /// Whether the install matched cleanly without modifications or extra files.
    pub fn is_clean(&self) -> bool {
        matches!(self, InstallPurity::Clean)
    }

    /// Whether the install has detected modifications or extra files.
    pub fn is_dirty(&self) -> bool {
        matches!(self, InstallPurity::Dirty { .. })
    }
}

/// Computes the BLAKE3 digest of a single file using streaming reads.
pub fn blake3_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Checks an install directory read-only against an optional [`CleanManifest`].
pub fn check_install_purity(
    install_root: &Path,
    manifest: Option<&CleanManifest>,
) -> io::Result<InstallPurity> {
    let Some(manifest) = manifest else {
        return Ok(InstallPurity::Unknown);
    };
    let index = DirIndex::build(install_root)?;
    let mut modified = Vec::new();
    let mut extra = Vec::new();

    for (rel, expected_hash) in &manifest.files {
        match index.get(rel) {
            None => modified.push(rel.clone()),
            Some(disk_path) => {
                if blake3_file(disk_path)? != *expected_hash {
                    modified.push(rel.clone());
                }
            }
        }
    }

    for (rel, _) in index.iter() {
        if let Some(name) = rel.rsplit('/').next()
            && crate::system_file(name)
        {
            continue;
        }
        if !manifest.files.contains_key(rel) {
            let watched = manifest.watched_prefixes.is_empty()
                || manifest
                    .watched_prefixes
                    .iter()
                    .any(|prefix| rel.starts_with(prefix));
            if watched {
                extra.push(rel.to_string());
            }
        }
    }

    modified.sort();
    extra.sort();
    if modified.is_empty() && extra.is_empty() {
        Ok(InstallPurity::Clean)
    } else {
        Ok(InstallPurity::Dirty { modified, extra })
    }
}

/// One resolved, enabled layer held by [`ProfileMount`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedLayer {
    pub name: String,
    pub kind: LayerKind,
    pub path: PathBuf,
    pub namespace: Option<String>,
    pub materialized_path: Option<PathBuf>,
    /// Directly mounted `KJKM` v1 archive for [`LayerKind::KjkMod`] (zero disk extraction).
    pub archive: Option<Arc<crate::kjkm::KjkmArchive>>,
    /// The layer's `hidden_files`, which [`ProfileMount::folder_index`]
    /// leaves out of the layer's folder.
    pub hidden_files: Vec<String>,
    /// The game files that kjk made from the mod's `.glb` models and `.png`
    /// pictures: each file's path in the mod, and where its bytes are.
    /// [`ProfileMount::folder_index`] adds them to the layer's folder.
    pub converted: Vec<(String, PathBuf)>,
    /// The position of the layer in [`ProfileMount::profile`]'s `layers`.
    pub profile_index: usize,
}

/// One mod layer of a [`ProfileMount`]: a folder of loose files, or a
/// packed mod.
#[derive(Clone, Copy, Debug)]
pub enum MountedMod<'a> {
    Folder(&'a Path),
    Archive(&'a Arc<crate::kjkm::KjkmArchive>),
}

/// Scoped virtual mount state for a [`Profile`].
///
/// Holds ordered read-only layers and the detected [`InstallPurity`] of the
/// underlying base install without ever writing to the install directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileMount {
    pub profile: Profile,
    pub base_dir: Option<PathBuf>,
    pub active_layers: Vec<MountedLayer>,
    /// Materialized cache/generated virtual overlay roots attached above `ModFolder`
    /// layers (for example `LayerKind::TslPatch` outputs stored in `store::Store`).
    pub materialized_overlays: Vec<(String, PathBuf)>,
    pub purity: InstallPurity,
}

impl ProfileMount {
    /// Stages a [`Profile`] against `install_root` read-only, verifying enabled
    /// `ModFolder` and `TslPatch` directories exist on disk and checking install purity.
    pub fn stage(
        profile: Profile,
        base_dir: Option<&Path>,
        install_root: &Path,
        clean_manifest: Option<&CleanManifest>,
    ) -> io::Result<Self> {
        Self::stage_opened(
            profile,
            base_dir,
            install_root,
            clean_manifest,
            &BTreeMap::new(),
        )
    }

    /// Like [`Self::stage`], mounting the packed mods in `opened`, by their
    /// file's path, as they are. A packed mod that is not in `opened` is
    /// opened here.
    pub fn stage_opened(
        profile: Profile,
        base_dir: Option<&Path>,
        install_root: &Path,
        clean_manifest: Option<&CleanManifest>,
        opened: &BTreeMap<PathBuf, Arc<crate::kjkm::KjkmArchive>>,
    ) -> io::Result<Self> {
        if !install_root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("install root does not exist: {}", install_root.display()),
            ));
        }

        let purity = check_install_purity(install_root, clean_manifest)?;
        let mut active_layers = Vec::new();

        for (profile_index, layer) in profile.layers.iter().enumerate() {
            if !layer.enabled {
                continue;
            }
            let mut archive = None;
            let resolved = match layer.kind {
                LayerKind::Install | LayerKind::Override | LayerKind::Workshop => {
                    install_root.to_path_buf()
                }
                LayerKind::ModFolder | LayerKind::TslPatch => {
                    let raw = layer.path.as_ref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!(
                                "{} layer {:?} missing path",
                                layer.kind.as_str(),
                                layer.name
                            ),
                        )
                    })?;
                    let path = resolve_layer_path(base_dir, raw);
                    if !path.is_dir() {
                        return Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            format!(
                                "virtual {} folder {:?} not found: {}",
                                layer.kind.as_str(),
                                layer.name,
                                path.display()
                            ),
                        ));
                    }
                    path
                }
                LayerKind::KjkMod => {
                    let raw = layer.path.as_ref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("kjkmod layer {:?} missing path", layer.name),
                        )
                    })?;
                    let path = resolve_layer_path(base_dir, raw);
                    archive = Some(match opened.get(&path) {
                        Some(kept) => Arc::clone(kept),
                        None => Arc::new(crate::kjkm::KjkmArchive::open(&path).map_err(|err| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!(
                                    "opening kjkmod layer {:?} ({}): {err}",
                                    layer.name,
                                    path.display()
                                ),
                            )
                        })?),
                    });
                    path
                }
                LayerKind::MovieDuels => match &layer.path {
                    Some(raw) => resolve_layer_path(base_dir, raw),
                    None => install_root.to_path_buf(),
                },
            };
            active_layers.push(MountedLayer {
                name: layer.name.clone(),
                kind: layer.kind,
                path: resolved,
                namespace: layer.namespace.clone(),
                materialized_path: None,
                archive,
                hidden_files: layer.hidden_files.clone(),
                converted: Vec::new(),
                profile_index,
            });
        }

        Ok(ProfileMount {
            profile,
            base_dir: base_dir.map(Path::to_path_buf),
            active_layers,
            materialized_overlays: Vec::new(),
            purity,
        })
    }

    /// Returns enabled direct-mounted `KJKM` v1 archive layers `(name, archive)` in ascending precedence.
    pub fn kjkm_archives(&self) -> impl Iterator<Item = (&str, &Arc<crate::kjkm::KjkmArchive>)> {
        self.active_layers.iter().filter_map(|layer| {
            (layer.kind == LayerKind::KjkMod)
                .then(|| layer.archive.as_ref().map(|a| (layer.name.as_str(), a)))
                .flatten()
        })
    }

    /// Returns enabled virtual mod folder layers `(name, path)` in ascending precedence.
    pub fn mod_folders(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.active_layers
            .iter()
            .filter(|layer| layer.kind == LayerKind::ModFolder)
            .map(|layer| (layer.name.as_str(), layer.path.as_path()))
    }

    /// Returns enabled virtual `TslPatch` layers `(name, path, namespace)` in ascending precedence.
    pub fn tsl_patches(&self) -> impl Iterator<Item = (&str, &Path, Option<&str>)> {
        self.active_layers
            .iter()
            .filter(|layer| layer.kind == LayerKind::TslPatch)
            .map(|layer| {
                (
                    layer.name.as_str(),
                    layer.path.as_path(),
                    layer.namespace.as_deref(),
                )
            })
    }

    /// Returns a prefix mount containing only the first `end` active layers
    /// (used to evaluate a `TslPatch` layer against strictly preceding layers).
    ///
    /// The prefix's profile keeps the game's foundation layers (`install`,
    /// `override`, `workshop` and `movie_duels`) wherever they are, because
    /// they switch whole folders on or off at any position. It drops every
    /// mod layer from the layer at `end` onward. A change to a later layer
    /// therefore keeps the `vpatch-v2` cache key of an earlier patch.
    pub fn prefix_mount(&self, end: usize) -> ProfileMount {
        let active_layers = self.active_layers[..end].to_vec();
        let cut = self
            .active_layers
            .get(end)
            .map_or(self.profile.layers.len(), |layer| layer.profile_index);
        let profile = Profile {
            layers: (self.profile.layers.iter().enumerate())
                .filter(|(index, layer)| *index < cut || layer.kind.is_foundation())
                .map(|(_, layer)| layer.clone())
                .collect(),
            ..self.profile.clone()
        };
        let materialized_overlays = active_layers
            .iter()
            .filter_map(|layer| {
                (layer.kind == LayerKind::TslPatch)
                    .then(|| {
                        layer
                            .materialized_path
                            .as_ref()
                            .map(|path| (layer.name.clone(), path.clone()))
                    })
                    .flatten()
            })
            .collect();
        ProfileMount {
            profile,
            base_dir: self.base_dir.clone(),
            active_layers,
            materialized_overlays,
            purity: self.purity.clone(),
        }
    }

    /// The files of the mod layer folder `dir` (a `mod_folder` layer's
    /// folder or a `tsl_patch` layer's materialized output), as
    /// [`DirIndex::of_mod_folder`] walks it, with the layer's `converted`
    /// files and without its `hidden_files`.
    pub fn folder_index(&self, dir: &Path) -> io::Result<DirIndex> {
        let index = DirIndex::of_mod_folder(dir)?;
        let layer = self.active_layers.iter().find(|layer| {
            !(layer.hidden_files.is_empty() && layer.converted.is_empty())
                && match layer.kind {
                    LayerKind::TslPatch => layer.materialized_path.as_deref() == Some(dir),
                    _ => layer.path == dir,
                }
        });
        let Some(layer) = layer else {
            return Ok(index);
        };
        let converted = layer.converted.iter();
        Ok(index
            .with_files(converted.map(|(rel, path)| (rel.as_str(), path.as_path())))?
            .without_files(layer.hidden_files.iter().map(String::as_str)))
    }

    /// Whether the mount loads the same files as an unprofiled install
    /// ([`Profile::loads_stock_files`]).
    pub fn is_stock_equivalent(&self) -> bool {
        self.profile.loads_stock_files()
    }

    /// Attaches a materialized virtual overlay directory to the `TslPatch` layer
    /// at `active_idx` in `active_layers`, preserving exact profile layer ordering.
    pub fn attach_tsl_patch_overlay(&mut self, active_idx: usize, path: PathBuf) {
        let layer = &mut self.active_layers[active_idx];
        layer.materialized_path = Some(path.clone());
        self.materialized_overlays.push((layer.name.clone(), path));
    }

    /// Attaches a materialized virtual overlay directory (such as cached `patcher` output)
    /// to the matching unmaterialized `TslPatch` layer without writing to the base game install.
    pub fn with_materialized_overlay(&mut self, name: impl Into<String>, path: PathBuf) {
        let name = name.into();
        let target_idx = self
            .active_layers
            .iter()
            .position(|l| {
                l.kind == LayerKind::TslPatch && l.materialized_path.is_none() && l.name == name
            })
            .or_else(|| {
                self.active_layers
                    .iter()
                    .position(|l| l.kind == LayerKind::TslPatch && l.materialized_path.is_none())
            });
        if let Some(idx) = target_idx {
            self.active_layers[idx].materialized_path = Some(path.clone());
        }
        self.materialized_overlays.push((name, path));
    }

    /// Every mod layer in ascending profile precedence: `ModFolder` layers,
    /// materialized `TslPatch` layers and packed mods (`KjkMod`).
    pub fn mod_layers(&self) -> impl Iterator<Item = (&str, MountedMod<'_>)> {
        self.active_layers.iter().filter_map(|layer| {
            let name = layer.name.as_str();
            match layer.kind {
                LayerKind::ModFolder => Some((name, MountedMod::Folder(layer.path.as_path()))),
                LayerKind::TslPatch => layer
                    .materialized_path
                    .as_deref()
                    .map(|path| (name, MountedMod::Folder(path))),
                LayerKind::KjkMod => layer
                    .archive
                    .as_ref()
                    .map(|archive| (name, MountedMod::Archive(archive))),
                _ => None,
            }
        })
    }

    /// Returns all active virtual overlay directories (`ModFolder` layers and
    /// materialized `TslPatch` layers) in ascending profile precedence.
    pub fn overlay_dirs(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.active_layers
            .iter()
            .filter_map(|layer| match layer.kind {
                LayerKind::ModFolder => Some((layer.name.as_str(), layer.path.as_path())),
                LayerKind::TslPatch => layer
                    .materialized_path
                    .as_deref()
                    .map(|path| (layer.name.as_str(), path)),
                _ => None,
            })
    }

    /// Deterministic BLAKE3 digest of all active virtual world overlays (`override`
    /// / `workshop` toggles, enabled `ModFolder` files, materialized virtual overlays
    /// and packed mods, together in ascending precedence).
    ///
    /// Returns `Ok(None)` when the profile is equivalent to an unprofiled stock mount
    /// (`uses_override() && uses_workshop() && no overlay_dirs`), so stock-equivalent
    /// profiles remain wire-compatible with unprofiled sessions.
    pub fn content_digest(&self) -> io::Result<Option<[u8; 32]>> {
        self.content_digest_with(&BTreeMap::new())
    }

    /// Like [`Self::content_digest`], reusing any prebuilt [`DirIndex`] entries
    /// keyed by overlay directory path to avoid redundant directory scans.
    pub fn content_digest_with(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
    ) -> io::Result<Option<[u8; 32]>> {
        let uses_override = self.profile.uses_override();
        let uses_workshop = self.profile.uses_workshop();
        let mod_layers: Vec<(&str, MountedMod<'_>)> = self.mod_layers().collect();
        if uses_override && uses_workshop && mod_layers.is_empty() {
            return Ok(None);
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-world-v1\0");
        hasher.update(&[u8::from(uses_override), u8::from(uses_workshop)]);
        // The layers in the profile's load order. Each kind counts its own
        // layers, so a profile of only folders or only packed mods hashes
        // the same bytes as when folders and packed mods were hashed in two
        // separate passes.
        let (mut folders, mut archives) = (0u32, 0u32);
        for (_, layer) in &mod_layers {
            match layer {
                MountedMod::Folder(dir) => {
                    hasher.update(b"layer\0");
                    hasher.update(&folders.to_le_bytes());
                    folders += 1;
                    let owned_index;
                    let index = if let Some(cached) = built.get(*dir) {
                        cached.as_ref()
                    } else {
                        owned_index = self.folder_index(dir)?;
                        &owned_index
                    };
                    // A cached index may come from a plain walk, so the files
                    // that are not part of the mod are left out here too.
                    for (rel, disk_path) in index.iter() {
                        if crate::not_part_of_mod(rel) {
                            continue;
                        }
                        hasher.update(&(rel.len() as u64).to_le_bytes());
                        hasher.update(rel.as_bytes());
                        hasher.update(&mod_file_digest(disk_path)?);
                    }
                }
                MountedMod::Archive(archive) => {
                    hasher.update(b"kjkmod\0");
                    hasher.update(&archives.to_le_bytes());
                    archives += 1;
                    hasher.update(&archive.mod_digest());
                }
            }
        }
        Ok(Some(*hasher.finalize().as_bytes()))
    }

    /// Simulation-only BLAKE3 digest of all active virtual world overlays,
    /// using conservative additive TXI checks when no install stock lookup is
    /// provided. Prefer [`Self::sim_content_digest_with_stock`] when an install
    /// is open.
    pub fn sim_content_digest_with(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
    ) -> io::Result<(Option<[u8; 32]>, OverlayTxiImpact)> {
        self.sim_content_digest_with_stock(built, None)
    }

    /// Simulation-only BLAKE3 digest of all active virtual world overlays:
    /// - Loose sim-affecting files in `override/` and mod root are hashed
    ///   last-wins by `(resref, restype)`.
    /// - Single-copy module archives (`modules/*.rim`, `modules/*_s.rim`) are
    ///   hashed last-wins by relative path.
    /// - Stacked module archives (`modules/*.mod`, `modules/*_dlg.erf`, and
    ///   other non-`.rim` sim module files) plus `lips/*.mod` archives whose
    ///   ERF resource table contains any sim-affecting `ResType` are hashed in
    ///   load order across every overlay copy.
    /// - Texture `.txi`/`.tpc` stems are hashed as `(stem, effective_additive)`
    ///   only when their effective additive flag differs from `stock` (or
    ///   conservatively when `stock` is `None`).
    ///
    /// The profile's switches for the `override/` folder and the Workshop
    /// items are no part of the digest. The files that they leave out are not
    /// in the install's index ([`DirIndex::of_install_for`]), so the digest
    /// of the install's own files covers the switches. Two players who both
    /// skip their `override/` folder therefore have the same digests.
    ///
    /// Returns `Ok((None, impact))` when the profile contributes zero
    /// sim-affecting overlay resources and zero additive-TXI diffs against
    /// stock.
    pub fn sim_content_digest_with_stock(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
        stock: Option<&crate::resolver::StockTxiLookup>,
    ) -> io::Result<(Option<[u8; 32]>, OverlayTxiImpact)> {
        // Folders and packed mods in load order, each file by `sim_entry`.
        let mut collected = CollectedSimOverlays::default();
        for (_, layer) in self.mod_layers() {
            match layer {
                MountedMod::Folder(dir) => {
                    let owned_index;
                    let index = if let Some(cached) = built.get(dir) {
                        cached.as_ref()
                    } else {
                        owned_index = self.folder_index(dir)?;
                        &owned_index
                    };
                    collect_sim_overlay_files(
                        self.profile.game,
                        folder_rows(index),
                        &mut collected,
                    )?;
                }
                MountedMod::Archive(archive) => {
                    collect_sim_overlay_files(
                        self.profile.game,
                        archive_rows(archive),
                        &mut collected,
                    )?;
                }
            }
        }

        let diffs =
            crate::resolver::diff_additive_txi(&collected.txi_flags, &collected.tpc_flags, stock);
        let impact = OverlayTxiImpact {
            txi_flags: collected.txi_flags,
            tpc_flags: collected.tpc_flags,
            diffs,
        };

        if collected.resolved_override.is_empty()
            && collected.resolved_rim_modules.is_empty()
            && collected.stacked_modules.is_empty()
            && impact.diffs.is_empty()
        {
            return Ok((None, impact));
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-sim-world-v3\0");
        // These two bytes were the switches for the `override/` folder and
        // the Workshop items. They stay at 1, so that the digest of a profile
        // with both on is the same as before.
        hasher.update(&[1, 1]);
        hasher.update(b"override\0");
        for ((resref, restype), file) in &collected.resolved_override {
            hasher.update(&(resref.len() as u64).to_le_bytes());
            hasher.update(resref.as_bytes());
            hasher.update(&restype.0.to_le_bytes());
            hasher.update(&file.digest()?);
        }
        hasher.update(b"rim_modules\0");
        for (rel, file) in &collected.resolved_rim_modules {
            hasher.update(&(rel.len() as u64).to_le_bytes());
            hasher.update(rel.as_bytes());
            hasher.update(&file.digest()?);
        }
        hasher.update(b"stacked_modules\0");
        for (rel, files) in &collected.stacked_modules {
            hasher.update(&(rel.len() as u64).to_le_bytes());
            hasher.update(rel.as_bytes());
            hasher.update(&(files.len() as u64).to_le_bytes());
            for file in files {
                hasher.update(&file.digest()?);
            }
        }
        hasher.update(b"additive_txi\0");
        for (stem, &effective) in &impact.diffs {
            hasher.update(&(stem.len() as u64).to_le_bytes());
            hasher.update(stem.as_bytes());
            hasher.update(&[u8::from(effective)]);
        }
        Ok((Some(*hasher.finalize().as_bytes()), impact))
    }
}

/// Winning loose `.txi` and embedded `.tpc` additive flags collected across
/// active virtual profile overlays, together with the `(stem, effective_additive)`
/// diffs against the stock layers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayTxiImpact {
    pub txi_flags: BTreeMap<String, bool>,
    pub tpc_flags: BTreeMap<String, bool>,
    pub diffs: BTreeMap<String, bool>,
}

#[derive(Default)]
struct CollectedSimOverlays {
    resolved_override: BTreeMap<(String, fmt_odyssey::ResType), SimFile>,
    resolved_rim_modules: BTreeMap<String, SimFile>,
    stacked_modules: BTreeMap<String, Vec<SimFile>>,
    txi_flags: BTreeMap<String, bool>,
    tpc_flags: BTreeMap<String, bool>,
}

impl CollectedSimOverlays {
    /// Whether any file was collected that changes the simulation, and the
    /// texture files whose additive blending differs from `stock`.
    fn impact(
        &self,
        stock: Option<&crate::resolver::StockTxiLookup>,
    ) -> (bool, BTreeMap<String, bool>) {
        let diffs = crate::resolver::diff_additive_txi(&self.txi_flags, &self.tpc_flags, stock);
        let has_sim = !self.resolved_override.is_empty()
            || !self.resolved_rim_modules.is_empty()
            || !self.stacked_modules.is_empty()
            || !diffs.is_empty();
        (has_sim, diffs)
    }
}

/// A file of a mod that can change the simulation, on disk in a mod folder
/// or as an entry of a packed mod.
#[derive(Clone, Debug)]
enum SimFile {
    Disk(PathBuf),
    Entry(Arc<crate::kjkm::KjkmArchive>, String),
}

impl SimFile {
    /// The BLAKE3 hash of the file's bytes. A packed entry's hash is the one
    /// its archive records, which is the hash of the same bytes, so a file
    /// hashes the same in a folder and in an archive.
    fn digest(&self) -> io::Result<[u8; 32]> {
        match self {
            SimFile::Disk(path) => blake3_file(path),
            SimFile::Entry(archive, path) => archive
                .entry(path)
                .map(|entry| entry.file_blake3)
                .ok_or_else(|| io::Error::other(format!("{path} is not in the archive"))),
        }
    }

    /// The bytes of a packed entry, at most the archive's limit for one
    /// entry.
    fn entry_bytes(archive: &crate::kjkm::KjkmArchive, path: &str) -> io::Result<Vec<u8>> {
        archive
            .read_entry_bounded(path, crate::kjkm::MAX_ENTRY_UNCOMPRESSED as u64)
            .map_err(|error| io::Error::other(format!("{path}: {error:?}")))
    }

    /// Whether the texture file sets `blending additive`.
    fn sets_additive_blending(
        &self,
        restype: fmt_odyssey::ResType,
        size: u64,
        modified: Option<u128>,
    ) -> io::Result<bool> {
        match self {
            SimFile::Disk(path) => {
                crate::resolver::cached_path_sets_additive_blending(restype, path, size, modified)
            }
            SimFile::Entry(archive, path) => Ok(fmt_odyssey::texture::file_sets_additive_blending(
                restype,
                &Self::entry_bytes(archive, path)?,
            )),
        }
    }

    /// Whether the lips archive holds a resource of a simulation type, or
    /// cannot be read cleanly.
    fn lips_have_sim_resources(&self) -> bool {
        match self {
            SimFile::Disk(path) => erf_has_sim_resources(path),
            SimFile::Entry(archive, path) => Self::entry_bytes(archive, path)
                .map_or(true, |bytes| erf_bytes_have_sim_resources(&bytes)),
        }
    }
}

/// One file of a mod layer for [`collect_sim_overlay_files`]: its path
/// inside the mod, the file, its size and its modification time when known.
type SimRow<'a> = (&'a str, SimFile, u64, Option<u128>);

fn folder_rows(index: &DirIndex) -> impl Iterator<Item = SimRow<'_>> {
    index
        .iter_with_meta()
        .map(|(rel, path, size, modified)| (rel, SimFile::Disk(path.to_path_buf()), size, modified))
}

fn archive_rows(archive: &Arc<crate::kjkm::KjkmArchive>) -> impl Iterator<Item = SimRow<'_>> {
    archive.entries().iter().map(|entry| {
        (
            entry.path.as_str(),
            SimFile::Entry(archive.clone(), entry.path.clone()),
            u64::from(entry.uncompressed_len),
            None,
        )
    })
}

/// Checks whether a single mod or materialized overlay directory contains any
/// simulation-affecting resource files (in mod root, `override/`, `modules/`,
/// or `lips/*.mod` with sim-affecting entries) or any `.txi`/`.tpc` texture
/// setting `blending additive` (conservatively, with no install stock lookup).
pub fn dir_sim_file_impact(game: Game, dir: &Path) -> io::Result<(bool, BTreeMap<String, bool>)> {
    dir_sim_file_impact_with_stock(game, dir, None, None)
}

/// Like [`dir_sim_file_impact`], reusing `cached_index` when already built and
/// comparing `.txi`/`.tpc` additive flags against `stock` when an install is open.
pub fn dir_sim_file_impact_with_stock(
    game: Game,
    dir: &Path,
    cached_index: Option<&DirIndex>,
    stock: Option<&crate::resolver::StockTxiLookup>,
) -> io::Result<(bool, BTreeMap<String, bool>)> {
    dir_sim_file_impact_with_made(game, dir, cached_index, BTreeMap::new(), stock)
}

/// Like [`dir_sim_file_impact_with_stock`] for a mod whose index does not
/// have the textures that kjk makes from its pictures. `made` has the name of
/// each of them, and whether it sets `blending additive`.
pub fn dir_sim_file_impact_with_made(
    game: Game,
    dir: &Path,
    cached_index: Option<&DirIndex>,
    made: BTreeMap<String, bool>,
    stock: Option<&crate::resolver::StockTxiLookup>,
) -> io::Result<(bool, BTreeMap<String, bool>)> {
    if !dir.is_dir() {
        return Ok((false, BTreeMap::new()));
    }
    let owned_index;
    let index = match cached_index {
        Some(idx) => idx,
        None => {
            owned_index = DirIndex::of_mod_folder(dir)?;
            &owned_index
        }
    };
    let mut collected = CollectedSimOverlays::default();
    collect_sim_overlay_files(game, folder_rows(index), &mut collected)?;
    collected.tpc_flags.extend(made);
    Ok(collected.impact(stock))
}

/// Like [`dir_sim_file_impact_with_stock`] for a packed mod. It counts the
/// same files as for the mod's folder.
pub fn archive_sim_file_impact_with_stock(
    game: Game,
    archive: &Arc<crate::kjkm::KjkmArchive>,
    stock: Option<&crate::resolver::StockTxiLookup>,
) -> io::Result<(bool, BTreeMap<String, bool>)> {
    let mut collected = CollectedSimOverlays::default();
    collect_sim_overlay_files(game, archive_rows(archive), &mut collected)?;
    Ok(collected.impact(stock))
}

/// Returns whether `dir` contains any `.txi` or `.tpc` files in `override/` or
/// the mod root (checked by file name only, without reading any file contents).
pub fn dir_has_txi_or_tpc(game: Game, dir: &Path) -> io::Result<bool> {
    if !dir.is_dir() {
        return Ok(false);
    }
    let index = DirIndex::of_mod_folder(dir)?;
    for (rel, _) in index.iter() {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let in_scope = if let Some(rest) = rel.strip_prefix("override/") {
            crate::resolver::read_from_override(game, rest)
        } else {
            !rel.contains('/') && rel != "dialog.tlk" && crate::resolver::resource_file(rel)
        };
        if !in_scope {
            continue;
        }
        if let Some((_, ext)) = name.rsplit_once('.')
            && let Some(rt) = fmt_odyssey::ResType::from_extension(ext)
            && matches!(rt, fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Maximum ERF header + key/resource table size inspected before falling back
/// to treating an archive as sim-affecting (64 MiB).
const MAX_ERF_TABLE_BYTES: usize = 64 * 1024 * 1024;

/// Inspects only the ERF header and key/resource tables of a `lips/*.mod`
/// archive, returning `true` if any entry has a sim-affecting `ResType` or if
/// the archive cannot be parsed cleanly (default-strict).
pub fn erf_has_sim_resources(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return true;
    };
    let mut header = [0u8; fmt_odyssey::erf::HEADER_LEN];
    if file.read_exact(&mut header).is_err() {
        return true;
    }
    let Ok(table_end) = fmt_odyssey::erf::Erf::table_end(&header) else {
        return true;
    };
    if table_end > MAX_ERF_TABLE_BYTES {
        return true;
    }
    let mut buf = vec![0u8; table_end];
    buf[..fmt_odyssey::erf::HEADER_LEN].copy_from_slice(&header);
    if table_end > fmt_odyssey::erf::HEADER_LEN
        && file
            .read_exact(&mut buf[fmt_odyssey::erf::HEADER_LEN..])
            .is_err()
    {
        return true;
    }
    erf_bytes_have_sim_resources(&buf)
}

/// Like [`erf_has_sim_resources`] for the bytes of a `lips/*.mod` archive.
fn erf_bytes_have_sim_resources(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(..fmt_odyssey::erf::HEADER_LEN) else {
        return true;
    };
    let Ok(table_end) = fmt_odyssey::erf::Erf::table_end(header) else {
        return true;
    };
    let Some(table) = bytes.get(..table_end) else {
        return true;
    };
    let Ok(erf) = fmt_odyssey::erf::Erf::parse(table) else {
        return true;
    };
    erf.entries
        .iter()
        .any(|entry| fmt_odyssey::is_sim_restype(entry.restype))
}

/// Collects the files of one mod layer that change the simulation, by
/// [`crate::sim_entry`], into `out`. A mod folder and a packed mod give the
/// same rows for the same files.
fn collect_sim_overlay_files<'a>(
    game: Game,
    rows: impl Iterator<Item = SimRow<'a>>,
    out: &mut CollectedSimOverlays,
) -> io::Result<()> {
    use crate::SimEntry;
    // Within a single overlay's `override/`, top-level files beat subfolders
    // and alphabetical first wins, matching `Resolver::folder`. Mod-root files
    // sit above `override/` within the same overlay (`Resolver::base_with_options`).
    let mut override_entries: Vec<(&str, fmt_odyssey::ResType, SimFile, u64, Option<u128>)> =
        Vec::new();
    let mut root_entries: Vec<(&str, fmt_odyssey::ResType, SimFile, u64, Option<u128>)> =
        Vec::new();

    for (rel, file, size, modified) in rows {
        match crate::sim_entry(game, rel) {
            Some(SimEntry::Override(restype)) => {
                let rest = &rel["override/".len()..];
                override_entries.push((rest, restype, file, size, modified));
            }
            Some(SimEntry::Root(restype)) => {
                root_entries.push((rel, restype, file, size, modified))
            }
            // `Resolver::with_module` picks one `.rim` / `_s.rim` copy (last overlay wins).
            Some(SimEntry::SingleModule) => {
                out.resolved_rim_modules.insert(rel.to_string(), file);
            }
            // `modules/*.mod` and `modules/*_dlg.erf` stack across overlays in load order.
            Some(SimEntry::StackedModule) => {
                out.stacked_modules
                    .entry(rel.to_string())
                    .or_default()
                    .push(file);
            }
            Some(SimEntry::Lips) if file.lips_have_sim_resources() => {
                out.stacked_modules
                    .entry(rel.to_string())
                    .or_default()
                    .push(file);
            }
            // The record readers hash their own data.
            Some(SimEntry::Lips | SimEntry::ModData) | None => {}
        }
    }

    override_entries.sort_by_key(|(rest, ..)| (rest.contains('/'), *rest));
    for entries in [override_entries, root_entries] {
        let mut layer = LayerSimSlot::default();
        for (rel, restype, file, size, modified) in entries {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            layer.record(stem, restype, file, size, modified)?;
        }
        layer.merge_into(out);
    }
    Ok(())
}

#[derive(Default)]
struct LayerSimSlot {
    resolved_override: BTreeMap<(String, fmt_odyssey::ResType), SimFile>,
    txi_flags: BTreeMap<String, bool>,
    tpc_flags: BTreeMap<String, bool>,
}

impl LayerSimSlot {
    fn record(
        &mut self,
        stem: &str,
        restype: fmt_odyssey::ResType,
        file: SimFile,
        size: u64,
        modified: Option<u128>,
    ) -> io::Result<()> {
        if matches!(
            restype,
            fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC
        ) {
            let stem_lower = stem.to_ascii_lowercase();
            let target = match restype {
                fmt_odyssey::ResType::TXI => &mut self.txi_flags,
                fmt_odyssey::ResType::TPC => &mut self.tpc_flags,
                _ => unreachable!(),
            };
            if target.contains_key(&stem_lower) {
                return Ok(());
            }
            let additive = file.sets_additive_blending(restype, size, modified)?;
            target.insert(stem_lower, additive);
            return Ok(());
        }
        if fmt_odyssey::is_sim_restype(restype) {
            self.resolved_override
                .entry((stem.to_ascii_lowercase(), restype))
                .or_insert(file);
        }
        Ok(())
    }

    fn merge_into(self, out: &mut CollectedSimOverlays) {
        out.resolved_override.extend(self.resolved_override);
        out.txi_flags.extend(self.txi_flags);
        out.tpc_flags.extend(self.tpc_flags);
    }
}

/// A digest of the path, size and modification time of every file under
/// each of `folders`, each folder once, in path order. A file written again
/// in place changes it, and reading it opens no file. A folder reached
/// through a link is not entered.
pub fn folders_stamp<'a>(folders: impl IntoIterator<Item = &'a Path>) -> [u8; 32] {
    stamp_folders(folders, |_| false, None)
}

/// The content-hash stamp of mod folders (`installs::OPENED` cache). Each
/// file's BLAKE3 content hash is cached by what [`FileState`] tells about the
/// file, once its modification time is past the filesystem's racy window, so
/// unchanged files are not re-read while a file saved twice in quick
/// succession still produces a new stamp. The hashes are kept in memory, and
/// in `store` for the next run. The stamp leaves out the files that are
/// not part of a mod ([`crate::not_part_of_mod`]), so a commit to a mod's
/// git repository or a change to its kjk Studio project leaves it the same.
pub fn mod_folders_stamp_in<'a>(
    folders: impl IntoIterator<Item = &'a Path>,
    store: Option<&store::Store>,
) -> [u8; 32] {
    // A second mount of the same profile waits here, and then finds every
    // hash in memory.
    let mut hashes = MOD_FILE_HASHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    hashes.stamp(folders, store)
}

/// [`mod_folders_stamp_in`] without a store.
pub fn mod_folders_stamp<'a>(folders: impl IntoIterator<Item = &'a Path>) -> [u8; 32] {
    mod_folders_stamp_in(folders, None)
}

/// What the file system tells about a file without opening it. A file that
/// still has all of it has not been written since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileState {
    size: u64,
    modified_ns: u128,
    /// The time of the last change to the file's entry on macOS and Linux,
    /// and the time the file was created on Windows. It tells a file that a
    /// copy with an old modification time replaced.
    changed_ns: u128,
}

fn unix_ns(time: std::time::SystemTime) -> u128 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos())
}

impl FileState {
    fn of(meta: &fs::Metadata) -> FileState {
        #[cfg(unix)]
        let changed_ns = {
            use std::os::unix::fs::MetadataExt as _;
            (meta.ctime().max(0) as u128) * 1_000_000_000 + meta.ctime_nsec().max(0) as u128
        };
        #[cfg(not(unix))]
        let changed_ns = meta.created().map_or(0, unix_ns);
        FileState {
            size: meta.len(),
            modified_ns: meta.modified().map_or(0, unix_ns),
            changed_ns,
        }
    }

    /// Whether the file was last written at least `RACY_WINDOW` before `at`.
    fn settled_at(&self, at: u128) -> bool {
        self.modified_ns > 0 && at >= self.modified_ns + RACY_WINDOW.as_nanos()
    }
}

/// Minimum age before a hash is trusted without re-reading the file's bytes,
/// guarding against two quick writes that land on the same filesystem
/// timestamp tick with equal length.
const RACY_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// The store's kind for the hashes of a mod folder's files. Its key is the
/// folder's path.
const FILE_HASHES_KIND: &str = "cache/mod-file-hashes-v1";

/// The bytes that a run has to hash in one folder before it writes the
/// folder's hashes to the store. Hashing less is as fast as reading them.
const WORTH_KEEPING_BYTES: u64 = 16 << 20;

/// One file's line in the store: its state, when it was hashed, the hash and
/// the length of its path, which follows.
const HASH_LINE_BYTES: usize = 8 + 16 + 16 + 16 + 32 + 4;

#[derive(Clone, Copy)]
struct FileHash {
    state: FileState,
    hashed_at_ns: u128,
    digest: [u8; 32],
}

/// The content hashes of mod files, by path ([`mod_folders_stamp_in`]).
#[derive(Default)]
struct FileHashes {
    files: BTreeMap<PathBuf, FileHash>,
    /// The folders whose hashes were read from the store at a path.
    read: std::collections::BTreeSet<(PathBuf, PathBuf)>,
    /// The store that a folder's new hashes go to.
    store: Option<store::Store>,
}

static MOD_FILE_HASHES: std::sync::LazyLock<std::sync::Mutex<FileHashes>> =
    std::sync::LazyLock::new(Default::default);

impl FileHashes {
    fn key(folder: &Path) -> store::Key {
        store::Key::of(FILE_HASHES_KIND, &[folder.as_os_str().as_encoded_bytes()])
    }

    fn stamp<'a>(
        &mut self,
        folders: impl IntoIterator<Item = &'a Path>,
        store: Option<&store::Store>,
    ) -> [u8; 32] {
        let folders: std::collections::BTreeSet<&Path> = folders.into_iter().collect();
        for folder in &folders {
            self.read_folder(folder, store);
        }
        stamp_folders(folders, crate::not_part_of_mod, Some(self))
    }

    fn read_folder(&mut self, folder: &Path, store: Option<&store::Store>) {
        self.store = store.cloned();
        let Some(store) = store else { return };
        if !(self.read).insert((folder.to_path_buf(), store.root().to_path_buf())) {
            return;
        }
        let Some(files) = store
            .get(FILE_HASHES_KIND, &Self::key(folder))
            .and_then(|bytes| decode_hashes(&bytes))
        else {
            return;
        };
        for (path, hash) in files {
            self.files.entry(folder.join(path)).or_insert(hash);
        }
    }

    /// The kept hash of `path`, when the file still has the state it was
    /// hashed in.
    fn trusted(&self, path: &Path, state: &FileState, now: u128) -> Option<[u8; 32]> {
        let hash = self.files.get(path)?;
        (hash.state == *state && state.settled_at(hash.hashed_at_ns.min(now)))
            .then_some(hash.digest)
    }

    /// Hashes each of `files` that has no trusted hash, on every core, and
    /// keeps the hashes of `folder` in the store when that was much work.
    fn refresh(&mut self, folder: &Path, files: &[(PathBuf, FileState)]) {
        let now = unix_ns(std::time::SystemTime::now());
        let stale: Vec<&(PathBuf, FileState)> = files
            .iter()
            .filter(|(path, state)| self.trusted(path, state, now).is_none())
            .collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let hash_some = || {
            let mut hashed = Vec::new();
            while let Some((path, state)) =
                stale.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
            {
                let hashed_at_ns = unix_ns(std::time::SystemTime::now());
                hashed.push((path, *state, hashed_at_ns, blake3_file(path).ok()));
            }
            hashed
        };
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .min(stale.len());
        let hashed: Vec<_> = if threads < 2 {
            hash_some()
        } else {
            std::thread::scope(|scope| {
                let workers: Vec<_> = (0..threads).map(|_| scope.spawn(hash_some)).collect();
                (workers.into_iter())
                    .flat_map(|worker| {
                        worker
                            .join()
                            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                    })
                    .collect()
            })
        };
        let mut bytes = 0;
        for (path, state, hashed_at_ns, digest) in hashed {
            bytes += state.size;
            match digest {
                Some(digest) => {
                    let hash = FileHash {
                        state,
                        hashed_at_ns,
                        digest,
                    };
                    self.files.insert(path.clone(), hash);
                }
                None => {
                    self.files.remove(path);
                }
            }
        }
        if bytes >= WORTH_KEEPING_BYTES
            && let Some(store) = &self.store
        {
            let lines = files.iter().filter_map(|(path, _)| {
                Some((path.strip_prefix(folder).ok()?, self.files.get(path)?))
            });
            let _ = store.put(FILE_HASHES_KIND, &Self::key(folder), &encode_hashes(lines));
        }
    }
}

/// The content hash of a mod's file: the kept one ([`mod_folders_stamp_in`]),
/// or that of its bytes.
fn mod_file_digest(path: &Path) -> io::Result<[u8; 32]> {
    let state = FileState::of(&fs::metadata(path)?);
    let kept = MOD_FILE_HASHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .trusted(path, &state, unix_ns(std::time::SystemTime::now()));
    match kept {
        Some(digest) => Ok(digest),
        None => blake3_file(path),
    }
}

/// The store's file of `files`, each path relative to its mod folder. A path
/// that is not Unicode is left out. The file ends with its own hash.
fn encode_hashes<'a>(files: impl Iterator<Item = (&'a Path, &'a FileHash)>) -> Vec<u8> {
    let mut out = Vec::new();
    for (path, hash) in files {
        let Some(path) = path.to_str() else { continue };
        out.extend(hash.state.size.to_le_bytes());
        out.extend(hash.state.modified_ns.to_le_bytes());
        out.extend(hash.state.changed_ns.to_le_bytes());
        out.extend(hash.hashed_at_ns.to_le_bytes());
        out.extend(hash.digest);
        out.extend((path.len() as u32).to_le_bytes());
        out.extend(path.as_bytes());
    }
    let own = blake3::hash(&out);
    out.extend(own.as_bytes());
    out
}

/// What [`encode_hashes`] wrote, or `None` when `bytes` are not whole.
fn decode_hashes(bytes: &[u8]) -> Option<Vec<(PathBuf, FileHash)>> {
    let (mut rest, own) = bytes.split_last_chunk::<32>()?;
    if blake3::hash(rest).as_bytes() != own {
        return None;
    }
    let mut files = Vec::new();
    while !rest.is_empty() {
        let (line, after) = rest.split_at_checked(HASH_LINE_BYTES)?;
        let time = |at: usize| Some(u128::from_le_bytes(line.get(at..at + 16)?.try_into().ok()?));
        let hash = FileHash {
            state: FileState {
                size: u64::from_le_bytes(line.get(..8)?.try_into().ok()?),
                modified_ns: time(8)?,
                changed_ns: time(24)?,
            },
            hashed_at_ns: time(40)?,
            digest: line.get(56..88)?.try_into().ok()?,
        };
        let length = u32::from_le_bytes(line.get(88..)?.try_into().ok()?);
        let (path, after) = after.split_at_checked(length as usize)?;
        files.push((PathBuf::from(std::str::from_utf8(path).ok()?), hash));
        rest = after;
    }
    Some(files)
}

fn stamp_folders<'a>(
    folders: impl IntoIterator<Item = &'a Path>,
    skip: fn(&str) -> bool,
    mut hashes: Option<&mut FileHashes>,
) -> [u8; 32] {
    let folders: std::collections::BTreeSet<&Path> = folders.into_iter().collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(if hashes.is_some() {
        b"kjk-mod-folders-stamp-v2\n"
    } else {
        b"kjk-folders-stamp-v1\n"
    });
    for folder in folders {
        hasher.update(folder.as_os_str().as_encoded_bytes());
        hasher.update(b"\n");
        let mut entries = Vec::new();
        walk_folder(&mut entries, folder, folder, skip, hashes.is_some());
        if let Some(hashes) = hashes.as_deref_mut() {
            let files: Vec<(PathBuf, FileState)> = (entries.iter().flatten())
                .map(|(path, meta)| (path.clone(), FileState::of(meta)))
                .collect();
            hashes.refresh(folder, &files);
        }
        for entry in &entries {
            let Some((path, meta)) = entry else {
                hasher.update(b"unreadable\n");
                continue;
            };
            hasher.update(path.as_os_str().as_encoded_bytes());
            match hashes.as_deref() {
                Some(hashes) => match hashes.files.get(path) {
                    Some(hash) => hasher.update(&hash.digest),
                    None => hasher.update(b"unreadable-file\n"),
                },
                None => {
                    hasher.update(&meta.len().to_le_bytes());
                    hasher.update(&meta.modified().map_or(0, unix_ns).to_le_bytes())
                }
            };
        }
    }
    *hasher.finalize().as_bytes()
}

/// Adds each file under `dir`, a folder inside `root`, to `entries`, in name
/// order, and `None` for a folder that cannot be read. Leaves out each file
/// and folder whose path inside `root` `skip` refuses. A folder's path ends
/// with `/`.
///
/// A folder's listing on Windows holds the size and times of its files, and
/// asking each file again opens it, which takes minutes for a game's files
/// that are not in memory. The listing can be out of date for a file that was
/// written through another hard link, so with `exact` each file is asked.
fn walk_folder(
    entries: &mut Vec<Option<(PathBuf, fs::Metadata)>>,
    root: &Path,
    dir: &Path,
    skip: fn(&str) -> bool,
    exact: bool,
) {
    let Ok(found) = fs::read_dir(dir) else {
        entries.push(None);
        return;
    };
    let mut listed: Vec<(PathBuf, fs::Metadata)> = (found.flatten())
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .collect();
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, link) in listed {
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
        let rel = match link.is_dir() {
            true => format!("{rel}/"),
            false => rel.into_owned(),
        };
        if skip(&rel) {
            continue;
        }
        if link.is_dir() {
            walk_folder(entries, root, &path, skip, exact);
        } else if !link.is_symlink() && !(exact && cfg!(windows)) {
            entries.push(Some((path, link)));
        } else if let Ok(meta) = fs::metadata(&path) {
            entries.push(Some((path, meta)));
        }
    }
}

fn resolve_layer_path(base_dir: Option<&Path>, raw: &Path) -> PathBuf {
    if raw.is_absolute() {
        raw.to_path_buf()
    } else if let Some(base) = base_dir {
        base.join(raw)
    } else {
        raw.to_path_buf()
    }
}

fn normalize_rel(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn push_toml_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04X}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod file_hash_tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn write(path: &Path, bytes: &[u8], modified: SystemTime) {
        fs::write(path, bytes).unwrap();
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[test]
    fn stored_mod_hashes_give_the_same_stamp_until_a_file_changes() {
        let at = std::env::temp_dir().join(format!("kjk-file-hashes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        let folder = at.join("mod");
        fs::create_dir_all(folder.join("rooms")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        let big = folder.join("rooms/big.glb");
        let mut bytes = vec![7u8; WORTH_KEEPING_BYTES as usize];
        write(&big, &bytes, old);
        write(&folder.join("mod.toml"), b"id = 1", old);
        let store = store::Store::at(at.join("store"));
        // Each stamp starts with an empty memory, as a new run does.
        let stored = || FileHashes::default().stamp([folder.as_path()], Some(&store));
        let fresh = || FileHashes::default().stamp([folder.as_path()], None);

        let first = stored();
        assert_eq!(first, fresh());
        assert_eq!(stored(), first);

        let key = FileHashes::key(&folder);
        let kept = store
            .get(FILE_HASHES_KIND, &key)
            .expect("the hashes were kept");
        let mut lines = decode_hashes(&kept).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(
            decode_hashes(&kept[..kept.len() - 1]).is_none(),
            "a cut file"
        );

        // A wrong hash in the store shows that the next run reads it from there.
        for (_, hash) in &mut lines {
            hash.digest[0] ^= 1;
        }
        let wrong = encode_hashes(lines.iter().map(|(path, hash)| (path.as_path(), hash)));
        store.put(FILE_HASHES_KIND, &key, &wrong).unwrap();
        assert_ne!(stored(), first);
        store.put(FILE_HASHES_KIND, &key, &kept).unwrap();
        assert_eq!(stored(), first);

        // The same length and the same modification time.
        bytes[100] = 8;
        std::thread::sleep(Duration::from_millis(20));
        fs::remove_file(&big).unwrap();
        write(&big, &bytes, old);
        #[cfg(unix)]
        assert_ne!(stored(), first);
        #[cfg(unix)]
        assert_eq!(stored(), fresh());

        write(&big, &bytes, old + Duration::from_secs(1));
        assert_ne!(stored(), first);
        assert_eq!(stored(), fresh());

        write(&folder.join("new.toml"), b"x", old);
        assert_eq!(stored(), fresh());
        let _ = fs::remove_dir_all(&at);
    }
}
