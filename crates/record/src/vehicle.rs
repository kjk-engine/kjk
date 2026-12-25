//! The sections of `mod.toml` for the parts of a mod that work on vehicles, such as
//! `[vehicle.handling.<name>]` and `[vehicle.parts.<name>]`, and the names of the functions that
//! think for AI pilots, gunners and missiles.

use mod_abi::pilots::{
    EXPORT_MISSILE_GUIDE, EXPORT_PILOT_DECIDE, EXPORT_PILOT_PLAN, EXPORT_TURRET_CHOOSE,
    MOST_PILOT_HOOKS,
};
use mod_abi::vehicle::{
    EXPORT_HANDLING, EXPORT_PART_TICK, MOST_HANDLING_KEYS, MOST_HANDLING_MODELS, MOST_PART_HOOKS,
    PART_MS, PART_MS_DEFAULT,
};
use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::campaign::{known, named, table, truth};
use crate::manifest::WasmSection;

/// The most bytes of the name of a number of a handling model.
const MOST_KEY_BYTES: usize = 48;

/// A number that the records of a handling model have
/// (`[vehicle.handling.<name>.keys.<key>]`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandlingKeySection {
    pub name: String,
    pub least: f32,
    pub most: f32,
    /// What it is in a record that leaves it out. A key without a default has to be in every
    /// record.
    pub default: Option<f32>,
    /// What the number does, for a person who writes a record.
    pub summary: String,
}

/// A way for vehicles to move that the module of the mod works out
/// (`[vehicle.handling.<name>]`). The record of a handling names it as `<mod id>:<name>`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandlingSection {
    pub name: String,
    /// The pilot's keys for left and right turn the vehicle. Otherwise they push it to the side.
    pub side_keys_turn: bool,
    /// The invisible walls around the ground where characters can walk do not stop the vehicle.
    pub flies: bool,
    /// In the order of the file. The module gets the numbers in the same order.
    pub keys: Vec<HandlingKeySection>,
}

/// A function of the mod's module that parts of vehicles (`[vehicle.parts.<name>]`) or AI pilots
/// (`[vehicle.planners.<name>]`) have. The record of the part or of the pilot names it as
/// `<mod id>:<name>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TurnSection {
    pub name: String,
    /// How many milliseconds are between two turns of a part or of a pilot.
    pub every_ms: u32,
}

// The numbers of a key are finite, which `handling_key` checks.
impl Eq for HandlingKeySection {}
impl Eq for HandlingSection {}

/// The parts of a mod that work on vehicles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct VehicleSections {
    /// In the order of their names.
    pub handling: Vec<HandlingSection>,
    /// In the order of their names.
    pub parts: Vec<TurnSection>,
    /// In the order of their names.
    pub planners: Vec<TurnSection>,
    /// What the records of pilots can name as their `choices`, in alphabetical order. The other
    /// two lists work in the same way.
    pub choices: Vec<String>,
    /// What the records of gunners can name as their `policy`.
    pub gunners: Vec<String>,
    /// What the records of guidances can name as their `guide`.
    pub guides: Vec<String>,
}

/// What one kind of function is called in the messages of this file.
struct Kind {
    /// Where it is in `mod.toml`.
    section: &'static str,
    /// Several of them.
    many: &'static str,
    /// Who has a turn.
    who: &'static str,
    most: usize,
}

impl VehicleSections {
    /// Reads the sections of a manifest. `wasm` is its `[wasm]` section.
    pub(crate) fn of(doc: &DocumentMut, wasm: Option<&WasmSection>) -> Result<Self, String> {
        let mut sections = Self::default();
        if let Some(item) = doc.get("vehicle") {
            let of = table(item, "vehicle")?;
            let keys = [
                "handling", "parts", "planners", "choices", "gunners", "guides",
            ];
            known(of, "vehicle", &keys)?;
            sections.handling = of.get("handling").map_or(Ok(Vec::new()), handlings)?;
            let with_turns = |key: &str, kind: Kind| {
                (of.get(key)).map_or(Ok(Vec::new()), |item| turns(item, &kind))
            };
            sections.parts = with_turns(
                "parts",
                Kind {
                    section: "vehicle.parts",
                    many: "part functions",
                    who: "a part",
                    most: MOST_PART_HOOKS,
                },
            )?;
            sections.planners = with_turns(
                "planners",
                Kind {
                    section: "vehicle.planners",
                    many: "planners",
                    who: "a pilot",
                    most: MOST_PILOT_HOOKS,
                },
            )?;
            sections.choices = names(of, "choices")?;
            sections.gunners = names(of, "gunners")?;
            sections.guides = names(of, "guides")?;
        }
        let has_hook = |name: &str| {
            let hooks = wasm.into_iter().flat_map(|wasm| &wasm.hooks);
            hooks.into_iter().any(|(export, _)| export == name)
        };
        let list =
            |key: &str, names: &[String]| (!names.is_empty()).then(|| format!("[vehicle].{key}"));
        let handling =
            (sections.handling.first()).map(|own| format!("[vehicle.handling.{}]", own.name));
        let part = (sections.parts.first()).map(|own| format!("[vehicle.parts.{}]", own.name));
        let planner =
            (sections.planners.first()).map(|own| format!("[vehicle.planners.{}]", own.name));
        // Each hook with the section that needs it, and with what a manifest without one lacks.
        let of_hooks = [
            (
                EXPORT_HANDLING,
                handling,
                "there is no `[vehicle.handling.<name>]` section that says which numbers its records have",
            ),
            (
                EXPORT_PART_TICK,
                part,
                "there is no `[vehicle.parts.<name>]` section whose name the records of parts can use",
            ),
            (
                EXPORT_PILOT_PLAN,
                planner,
                "there is no `[vehicle.planners.<name>]` section whose name the records of pilots can use",
            ),
            (
                EXPORT_PILOT_DECIDE,
                list("choices", &sections.choices),
                "`[vehicle].choices` has no name that the records of pilots can use",
            ),
            (
                EXPORT_TURRET_CHOOSE,
                list("gunners", &sections.gunners),
                "`[vehicle].gunners` has no name that the records of gunners can use",
            ),
            (
                EXPORT_MISSILE_GUIDE,
                list("guides", &sections.guides),
                "`[vehicle].guides` has no name that the records of guidances can use",
            ),
        ];
        for (hook, section, lacks) in of_hooks {
            match (section, has_hook(hook)) {
                (Some(section), false) => {
                    return Err(format!(
                        "mod.toml `{section}` needs the hook function `{hook}`. Add it to `[wasm.hooks]`"
                    ));
                }
                (None, true) => {
                    return Err(format!(
                        "mod.toml lists the hook function `{hook}`, but {lacks}"
                    ));
                }
                _ => {}
            }
        }
        Ok(sections)
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A number with or without a decimal point.
pub(crate) fn decimal(of: &dyn TableLike, section: &str, key: &str) -> Result<Option<f32>, String> {
    let Some(value) = of.get(key) else {
        return Ok(None);
    };
    let whole = value.as_integer().map(|value| value as f64);
    let value = value.as_float().or(whole).map(|value| value as f32);
    let value = value.filter(|value| value.is_finite());
    let wrong = || format!("mod.toml `[{section}].{key}` must be a number");
    value.map(Some).ok_or_else(wrong)
}

fn handlings(item: &Item) -> Result<Vec<HandlingSection>, String> {
    let mut out: Vec<HandlingSection> = Vec::new();
    for (name, item) in table(item, "vehicle.handling")?.iter() {
        let name = named(name, "vehicle.handling")?;
        let section = &format!("vehicle.handling.{name}");
        let of = table(item, section)?;
        known(of, section, &["side_keys_turn", "flies", "keys"])?;
        let of_keys = &format!("{section}.keys");
        let mut keys = Vec::new();
        if let Some(item) = of.get("keys") {
            for (key, item) in table(item, of_keys)?.iter() {
                keys.push(handling_key(of_keys, key, item)?);
            }
        }
        if keys.len() > MOST_HANDLING_KEYS {
            return Err(format!(
                "mod.toml `[{of_keys}]` has {} numbers, and a handling model may have at most {MOST_HANDLING_KEYS}",
                keys.len()
            ));
        }
        let number = mod_abi::interop::method(&name);
        let same = |other: &&HandlingSection| mod_abi::interop::method(&other.name) == number;
        if let Some(other) = out.iter().find(same) {
            return Err(format!(
                "mod.toml has the handling models `{}` and `{name}`, whose names give the same number. Give one of them another name",
                other.name
            ));
        }
        out.push(HandlingSection {
            side_keys_turn: truth(of, section, "side_keys_turn")?,
            flies: truth(of, section, "flies")?,
            name,
            keys,
        });
    }
    if out.len() > MOST_HANDLING_MODELS {
        return Err(format!(
            "mod.toml has {} handling models, and a mod may have at most {MOST_HANDLING_MODELS}",
            out.len()
        ));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn handling_key(section: &str, name: &str, item: &Item) -> Result<HandlingKeySection, String> {
    let is_name = (1..=MOST_KEY_BYTES).contains(&name.len())
        && (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !is_name {
        return Err(format!(
            "mod.toml `[{section}]` has the key `{name}`. The name of a number has 1 to {MOST_KEY_BYTES} small letters, digits and underscores"
        ));
    }
    let own = &format!("{section}.{name}");
    let of = table(item, own)?;
    known(of, own, &["least", "most", "default", "summary"])?;
    let (Some(least), Some(most)) = (decimal(of, own, "least")?, decimal(of, own, "most")?) else {
        return Err(format!(
            "mod.toml `[{own}]` needs `least` and `most`, the smallest and the largest number that a record may have"
        ));
    };
    if least > most {
        return Err(format!(
            "mod.toml `[{own}]` has `least = {least}`, which is more than `most = {most}`"
        ));
    }
    let default = decimal(of, own, "default")?;
    if let Some(default) = default.filter(|default| !(least..=most).contains(default)) {
        return Err(format!(
            "mod.toml `[{own}].default` is {default}, which is not from {least} to {most}"
        ));
    }
    let summary = of.get("summary").and_then(Item::as_str).map(str::trim);
    let summary = summary.filter(|summary| !summary.is_empty());
    let summary = summary.ok_or_else(|| {
        format!(
            "mod.toml `[{own}]` needs `summary`, a sentence that says what the number does. Studio and `kjk mod schemas` show it"
        )
    })?;
    Ok(HandlingKeySection {
        name: name.to_string(),
        least,
        most,
        default,
        summary: summary.to_string(),
    })
}

/// Refuses two of the names in `names`, in alphabetical order, whose numbers are equal. The
/// module of a mod knows a function by the number of its name.
pub(crate) fn apart(many: &str, names: &[&str]) -> Result<(), String> {
    let mut numbers: Vec<(u32, &str)> = (names.iter())
        .map(|name| (mod_abi::interop::method(name), *name))
        .collect();
    numbers.sort_unstable();
    match numbers.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        Some(pair) => Err(format!(
            "mod.toml has the {many} `{}` and `{}`, whose names give the same number. Give one of them another name",
            pair[0].1, pair[1].1
        )),
        None => Ok(()),
    }
}

/// The list `key` of `[vehicle]` with the names of functions.
fn names(of: &dyn TableLike, key: &str) -> Result<Vec<String>, String> {
    let Some(item) = of.get(key) else {
        return Ok(Vec::new());
    };
    let wrong = || {
        format!("mod.toml `[vehicle].{key}` must be a list of names, such as `{key} = [\"brave\"]`")
    };
    let mut out = Vec::new();
    for name in item.as_array().ok_or_else(wrong)? {
        out.push(named(name.as_str().ok_or_else(wrong)?, "vehicle")?);
    }
    if out.len() > MOST_PILOT_HOOKS {
        return Err(format!(
            "mod.toml `[vehicle].{key}` has {} names, and it may have at most {MOST_PILOT_HOOKS}",
            out.len()
        ));
    }
    out.sort();
    if let Some(twice) = out.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(format!(
            "mod.toml `[vehicle].{key}` has the name `{}` twice",
            twice[0]
        ));
    }
    apart(key, &out.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(out)
}

/// The sections of functions that have regular turns.
fn turns(item: &Item, kind: &Kind) -> Result<Vec<TurnSection>, String> {
    let mut out: Vec<TurnSection> = Vec::new();
    for (name, item) in table(item, kind.section)?.iter() {
        let name = named(name, kind.section)?;
        let section = &format!("{}.{name}", kind.section);
        let of = table(item, section)?;
        known(of, section, &["every_ms"])?;
        let [least, most] = PART_MS;
        let every_ms = match of.get("every_ms") {
            None => PART_MS_DEFAULT,
            Some(value) => (value.as_integer())
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| (least..=most).contains(value))
                .ok_or_else(|| {
                    format!(
                        "mod.toml `[{section}].every_ms` must be a whole number from {least} to {most}. It says how many milliseconds are between two turns of {}",
                        kind.who
                    )
                })?,
        };
        out.push(TurnSection { name, every_ms });
    }
    if out.len() > kind.most {
        return Err(format!(
            "mod.toml has {} {}, and a mod may have at most {}",
            out.len(),
            kind.many,
            kind.most
        ));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = out.iter().map(|own| own.name.as_str()).collect();
    apart(kind.many, &names)?;
    Ok(out)
}
