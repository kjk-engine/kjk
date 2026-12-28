//! The table `[space]` of `mod.toml`: in which decisions about space a mod takes part, and how.

use std::collections::BTreeSet;

use mod_abi::providers::{
    EXPORT_SPACE_DETAIL, EXPORT_SPACE_ENCOUNTER, EXPORT_SPACE_GENERATE, EXPORT_SPACE_PRICES,
    EXPORT_SPACE_SENSORS, EXPORT_SPACE_TRADE, EXPORT_SPACE_TRAVEL, MOST_GENERATORS, SENSOR_REACH,
};
use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::campaign::{known, named, table};
use crate::id::RecordId;
use crate::manifest::WasmSection;
use crate::vehicle::{apart, decimal};

/// The most records that a mod can claim for one decision.
const MOST_CLAIMS: usize = 256;

/// How a mod takes part in a decision of the engine (`way`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceWay {
    /// It decides in the place of the engine.
    Replace,
    /// It decides about the records in its list `claims`.
    Claim,
    /// It changes what was decided before it.
    Modify,
}

/// One of the sections `[space.sensors]`, `[space.detail]`, `[space.travel]`, `[space.economy]`
/// and `[space.encounters]`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProviderSection {
    pub way: SpaceWay,
    /// The ids of the records that the mod decides about, in alphabetical order. Only the way
    /// `claim` has them.
    pub claims: Vec<String>,
    /// How many times as far as usual the engine looks for other crafts. Only the sensors have
    /// it, and it is 1 for everything else.
    pub reach: f32,
}

// `reach` is finite, which `provider` checks.
impl Eq for ProviderSection {}

/// A generator of star systems (`[space.generators.<name>]`). The record of a galaxy names it as
/// `<mod id>:<name>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GeneratorSection {
    pub name: String,
    /// The versions that the module can still write, from the oldest to the newest.
    pub versions: Vec<u32>,
}

/// The decisions about space that a mod takes part in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SpaceSections {
    /// Ships fly between the areas of the campaign (`flight = true`). The game then runs the
    /// areas and the open space between them side by side.
    pub flight: bool,
    pub sensors: Option<ProviderSection>,
    pub detail: Option<ProviderSection>,
    pub travel: Option<ProviderSection>,
    pub economy: Option<ProviderSection>,
    pub encounters: Option<ProviderSection>,
    /// In the order of their names.
    pub generators: Vec<GeneratorSection>,
}

/// The kinds of records that a mod can claim for each decision.
const CLAIMED: [(&str, &[&str]); 5] = [
    ("sensors", &["vehicle"]),
    ("detail", &["vehicle"]),
    (
        "travel",
        &["vehicle", "system", "body", "station", "poi", "lane"],
    ),
    (
        "economy",
        &["market", "good", "body", "station", "system", "traffic"],
    ),
    ("encounters", &["poi", "system", "encounter"]),
];

impl SpaceSections {
    /// Reads the table of a manifest. `wasm` is its `[wasm]` section.
    pub(crate) fn of(doc: &DocumentMut, wasm: Option<&WasmSection>) -> Result<Self, String> {
        let mut sections = Self::default();
        if let Some(item) = doc.get("space") {
            let of = table(item, "space")?;
            let keys = [
                "flight",
                "sensors",
                "detail",
                "travel",
                "economy",
                "encounters",
                "generators",
            ];
            known(of, "space", &keys)?;
            let [sensors, detail, travel, economy, encounters] =
                CLAIMED.map(|(name, kinds)| provider(of, name, kinds));
            let flight = of.get("flight").map_or(Ok(false), |item| {
                item.as_bool()
                    .ok_or("mod.toml `[space].flight` must be `true` or `false`")
            })?;
            sections = Self {
                flight,
                sensors: sensors?,
                detail: detail?,
                travel: travel?,
                economy: economy?,
                encounters: encounters?,
                generators: of.get("generators").map_or(Ok(Vec::new()), generators)?,
            };
        }
        let has_hook = |name: &str| {
            let hooks = wasm.into_iter().flat_map(|wasm| &wasm.hooks);
            hooks.into_iter().any(|(export, _)| export == name)
        };
        let generator = sections.generators.first();
        let generators = generator.map(|own| format!("[space.generators.{}]", own.name));
        let section = |name: &str, is_there: bool| is_there.then(|| format!("[space.{name}]"));
        // Each section with the hooks of which it needs at least one.
        let of_hooks: [(&str, Option<String>, &[&str]); 6] = [
            (
                "sensors",
                section("sensors", sections.sensors.is_some()),
                &[EXPORT_SPACE_SENSORS],
            ),
            (
                "detail",
                section("detail", sections.detail.is_some()),
                &[EXPORT_SPACE_DETAIL],
            ),
            (
                "travel",
                section("travel", sections.travel.is_some()),
                &[EXPORT_SPACE_TRAVEL],
            ),
            (
                "economy",
                section("economy", sections.economy.is_some()),
                &[EXPORT_SPACE_PRICES, EXPORT_SPACE_TRADE],
            ),
            (
                "encounters",
                section("encounters", sections.encounters.is_some()),
                &[EXPORT_SPACE_ENCOUNTER],
            ),
            ("generators.<name>", generators, &[EXPORT_SPACE_GENERATE]),
        ];
        for (name, own, hooks) in of_hooks {
            let hook = hooks.iter().find(|hook| has_hook(hook));
            match (own, hook) {
                (Some(own), None) => {
                    let hooks: Vec<String> = hooks.iter().map(|hook| format!("`{hook}`")).collect();
                    return Err(format!(
                        "mod.toml `{own}` needs the hook function {}. Add it to `[wasm.hooks]`",
                        hooks.join(" or ")
                    ));
                }
                (None, Some(hook)) => {
                    return Err(format!(
                        "mod.toml lists the hook function `{hook}`, but it has no `[space.{name}]` section"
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

    /// The five decisions by the names of their sections, without those that the mod leaves
    /// alone.
    pub fn providers(&self) -> impl Iterator<Item = (&'static str, &ProviderSection)> {
        let all = [
            ("sensors", &self.sensors),
            ("detail", &self.detail),
            ("travel", &self.travel),
            ("economy", &self.economy),
            ("encounters", &self.encounters),
        ];
        all.into_iter()
            .filter_map(|(name, own)| Some((name, own.as_ref()?)))
    }
}

/// The section `[space.<name>]`. The mod can claim records of the kinds `kinds`.
fn provider(
    of: &dyn TableLike,
    name: &str,
    kinds: &[&str],
) -> Result<Option<ProviderSection>, String> {
    let Some(item) = of.get(name) else {
        return Ok(None);
    };
    let section = &format!("space.{name}");
    let of = table(item, section)?;
    let is_sensors = name == "sensors";
    let keys: &[&str] = match is_sensors {
        true => &["way", "claims", "reach"],
        false => &["way", "claims"],
    };
    known(of, section, keys)?;
    let way = match of.get("way").and_then(Item::as_str) {
        Some("replace") => SpaceWay::Replace,
        Some("claim") => SpaceWay::Claim,
        Some("modify") => SpaceWay::Modify,
        _ => {
            return Err(format!(
                "mod.toml `[{section}]` needs `way`, which is \"replace\" when the mod decides in the place of the engine, \"claim\" when it decides only about the records in `claims`, and \"modify\" when it changes what was decided before it"
            ));
        }
    };
    let mut claims = Vec::new();
    if let Some(item) = of.get("claims") {
        let wrong =
            || format!("mod.toml `[{section}].claims` must be a list of the ids of records");
        for id in item.as_array().ok_or_else(wrong)? {
            claims.push(claim(section, id.as_str().ok_or_else(wrong)?, kinds)?);
        }
    }
    match way {
        SpaceWay::Claim if claims.is_empty() => {
            return Err(format!(
                "mod.toml `[{section}]` has `way = \"claim\"` and needs `claims`, a list of the ids of the records that the mod decides about"
            ));
        }
        SpaceWay::Replace | SpaceWay::Modify if !claims.is_empty() => {
            return Err(format!(
                "mod.toml `[{section}]` has `claims`, and they count only with `way = \"claim\"`"
            ));
        }
        _ => {}
    }
    if claims.len() > MOST_CLAIMS {
        return Err(format!(
            "mod.toml `[{section}].claims` has {} records, and it may have at most {MOST_CLAIMS}",
            claims.len()
        ));
    }
    claims.sort();
    if let Some(twice) = claims.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(format!(
            "mod.toml `[{section}].claims` has `{}` twice",
            twice[0]
        ));
    }
    let [least, most] = SENSOR_REACH;
    let reach = decimal(of, section, "reach")?.unwrap_or(least);
    if !(least..=most).contains(&reach) {
        return Err(format!(
            "mod.toml `[{section}].reach` is {reach}, and it must be from {least} to {most}. It says how many times as far as usual the engine looks for other vehicles"
        ));
    }
    Ok(Some(ProviderSection { way, claims, reach }))
}

/// The id of a record of one of `kinds`.
fn claim(section: &str, id: &str, kinds: &[&str]) -> Result<String, String> {
    let wrong = |why: String| format!("mod.toml `[{section}].claims` has `{id}`. {why}");
    let record =
        RecordId::parse(id).map_err(|why| wrong(format!("It is no id of a record: {why}")))?;
    match record.content_kind() {
        Some(kind) if kinds.contains(&kind) => Ok(record.to_string()),
        _ => Err(wrong(format!(
            "The records here are of the kinds {}",
            kinds.join(", ")
        ))),
    }
}

fn generators(item: &Item) -> Result<Vec<GeneratorSection>, String> {
    let mut out: Vec<GeneratorSection> = Vec::new();
    for (name, item) in table(item, "space.generators")?.iter() {
        let name = named(name, "space.generators")?;
        let section = &format!("space.generators.{name}");
        let of = table(item, section)?;
        known(of, section, &["versions"])?;
        let wrong = || {
            format!(
                "mod.toml `[{section}]` needs `versions`, a list of whole numbers from 1 on, such as `versions = [1]`. A galaxy keeps the version that it was made with, so a new version of the generator is added to the list and the old one stays"
            )
        };
        let versions = of
            .get("versions")
            .and_then(Item::as_array)
            .ok_or_else(wrong)?;
        let versions = (versions.iter())
            .map(|version| {
                let version = version.as_integer();
                let version = version.and_then(|version| u32::try_from(version).ok());
                version.filter(|version| *version > 0).ok_or_else(wrong)
            })
            .collect::<Result<BTreeSet<u32>, String>>()?;
        if versions.is_empty() {
            return Err(wrong());
        }
        out.push(GeneratorSection {
            name,
            versions: versions.into_iter().collect(),
        });
    }
    if out.len() > MOST_GENERATORS {
        return Err(format!(
            "mod.toml has {} generators of star systems, and a mod may have at most {MOST_GENERATORS}",
            out.len()
        ));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = out.iter().map(|own| own.name.as_str()).collect();
    apart("generators", &names)?;
    Ok(out)
}
