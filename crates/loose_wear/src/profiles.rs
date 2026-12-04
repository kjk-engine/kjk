//! The robe and cape profiles files: `data/loose/k1.toml` and
//! `data/loose/tsl.toml`, or the file `KJK_LOOSE_PROFILES` names. Each
//! table is a body model. It changes the values of the garments the cloth
//! found on that body (`loose::Override`), and widens parts of its body
//! (`loose::Body::offset`). The files ship with no table, so every body
//! gets what the cloth finds on its own.

use loose::{Class, Fabric, Override};
use toml_edit::{DocumentMut, Item, TableLike};
use tracing::warn;
use vfs::Game;

const K1: &str = include_str!("../../../data/loose/k1.toml");
const TSL: &str = include_str!("../../../data/loose/tsl.toml");

/// Optional per-body overrides for [`loose::Fabric`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FabricOverride {
    pub stretch: Option<f32>,
    pub most_stretch: Option<f32>,
    pub bend: Option<f32>,
    pub damping: Option<f32>,
    pub edge_damping: Option<f32>,
    pub inertia: Option<f32>,
    pub aero: Option<f32>,
    pub thickness: Option<f32>,
    pub fold: Option<f32>,
    pub self_friction: Option<f32>,
    pub untangle: Option<f32>,
    pub along: Option<f32>,
}

impl FabricOverride {
    /// Applies any overridden fields onto `base`.
    pub fn apply(&self, mut base: Fabric) -> Fabric {
        macro_rules! put {
            ($($field:ident),* $(,)?) => {
                $(if let Some(v) = self.$field {
                    base.$field = v;
                })*
            };
        }
        put!(
            stretch,
            most_stretch,
            bend,
            damping,
            edge_damping,
            inertia,
            aero,
            thickness,
            fold,
            self_friction,
            untangle,
            along,
        );
        base
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What a profiles file sets for one body model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub fabric: FabricOverride,
    pub garments: Vec<Override>,
    /// Each body part's name and the metres added to its radii.
    pub offsets: Vec<(String, f32)>,
}

/// What `game`'s profiles file sets for the body model `body`. A file that
/// does not parse, or a value of the wrong kind, is warned about and left
/// out.
pub fn of(game: Game, body: &str) -> Profile {
    let text = match std::env::var("KJK_LOOSE_PROFILES") {
        Ok(path) => match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(why) => {
                warn!("KJK_LOOSE_PROFILES: {path}: {why}");
                return Profile::default();
            }
        },
        Err(_) => String::from(match game {
            Game::Kotor1 => K1,
            _ => TSL,
        }),
    };
    parse(&text, body).unwrap_or_else(|why| {
        warn!("robe profiles: {why}");
        Profile::default()
    })
}

/// The table of `body` in the profiles file `text`.
fn parse(text: &str, body: &str) -> Result<Profile, String> {
    let document: DocumentMut = text.parse().map_err(|why| format!("{why}"))?;
    let mut profile = Profile::default();
    let Some(table) = (document.iter())
        .find(|(name, _)| name.eq_ignore_ascii_case(body))
        .and_then(|(_, item)| item.as_table_like())
    else {
        return Ok(profile);
    };
    if let Some(fabric_table) = table.get("fabric").and_then(Item::as_table_like) {
        profile.fabric = parse_fabric(body, fabric_table)?;
    }
    if let Some(garments) = table.get("garment").and_then(Item::as_table_like) {
        for (name, item) in garments.iter() {
            let Some(values) = item.as_table_like() else {
                continue;
            };
            profile.garments.push(garment(body, name, values)?);
        }
    }
    if let Some(parts) = table.get("body").and_then(Item::as_table_like) {
        for (name, item) in parts.iter() {
            let offset = (item.as_table_like())
                .and_then(|values| values.get("radius_offset"))
                .and_then(number)
                .ok_or(format!(
                    "{body}.body.{name}: radius_offset must be a number"
                ))?;
            profile.offsets.push((name.to_string(), offset));
        }
    }
    Ok(profile)
}

fn garment(body: &str, name: &str, values: &dyn TableLike) -> Result<Override, String> {
    let at = |key: &str| format!("{body}.garment.{name}.{key}");
    let float = |key: &str| {
        values
            .get(key)
            .map(|item| number(item).ok_or(format!("{} must be a number", at(key))))
            .transpose()
    };
    let flag = |key: &str| {
        values
            .get(key)
            .map(|item| {
                item.as_bool()
                    .ok_or(format!("{} must be true or false", at(key)))
            })
            .transpose()
    };
    let class = (values.get("class"))
        .map(|item| {
            item.as_str().and_then(Class::named).ok_or(format!(
                "{} must be cape, flap, robe skirt or legs skirt",
                at("class")
            ))
        })
        .transpose()?;
    for (key, _) in values.iter() {
        if !KEYS.contains(&key) {
            return Err(format!("{} is not a garment value", at(key)));
        }
    }
    Ok(Override {
        garment: name.to_string(),
        class,
        lift: float("lift")?,
        self_collision: flag("self_collision")?,
        edge_separation: flag("edge_separation")?,
        fold_damping: float("fold_damping")?,
        reach: float("reach")?,
        floor_follows_skin: flag("floor_follows_skin")?,
        one_sided_body: flag("one_sided_body")?,
        drawn_limbs: flag("drawn_limbs")?,
    })
}

fn parse_fabric(body: &str, values: &dyn TableLike) -> Result<FabricOverride, String> {
    let at = |key: &str| format!("{body}.fabric.{key}");
    let mut out = FabricOverride::default();
    for (key, item) in values.iter() {
        let value = number(item).ok_or_else(|| format!("{} must be a number", at(key)))?;
        match key {
            "stretch" => out.stretch = Some(value),
            "most_stretch" => out.most_stretch = Some(value),
            "bend" => out.bend = Some(value),
            "damping" => out.damping = Some(value),
            "edge_damping" => out.edge_damping = Some(value),
            "inertia" => out.inertia = Some(value),
            "aero" => out.aero = Some(value),
            "thickness" => out.thickness = Some(value),
            "fold" => out.fold = Some(value),
            "self_friction" => out.self_friction = Some(value),
            "untangle" => out.untangle = Some(value),
            "along" => out.along = Some(value),
            _ => return Err(format!("{} is not a fabric value", at(key))),
        }
    }
    Ok(out)
}

const KEYS: [&str; 9] = [
    "class",
    "lift",
    "self_collision",
    "edge_separation",
    "fold_damping",
    "reach",
    "floor_follows_skin",
    "one_sided_body",
    "drawn_limbs",
];

fn number(item: &Item) -> Option<f32> {
    (item.as_float())
        .or_else(|| item.as_integer().map(|i| i as f64))
        .map(|f| f as f32)
}
