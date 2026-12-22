//! An area's sky file, `sky/<area>.toml` in a mod of the profile. It owns
//! the area's suns and moons and the colour of its soft light (`docs/SKY.md`).
//!
//! A file may start from a preset of its own mod's `sky/presets.toml`
//! (`like`). The preset's tables are filled into the file's, and the file's
//! own keys win. A list such as `[[sun]]` is taken whole from one of them.
//!
//! The game reads the suns from `sky_now::SkyNow`, never from here. The bake
//! takes them from `Sky::bake_args`. An area without a sky file keeps the
//! suns of its bake, and its light file's `[bake.sun]`.

use bevy::math::Vec3;
use toml_edit::{Item, Table};

/// The shader and the bake have room for two lights with shadows.
pub const MOST_LIGHTS: usize = 2;

/// A sun or a moon.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// The way toward it, in game space, as the file has it.
    pub toward: [f64; 3],
    /// The level a surface that faces it squarely shows of it, as a light
    /// file's `[bake.sun]` gives it: the linear light is its power 2.2.
    pub colour: [f64; 3],
    pub moon: bool,
}

impl Light {
    /// The way toward it in Bevy's space, worked out as the bake does.
    pub fn way(&self) -> Vec3 {
        let toward = vec3(self.toward).normalize();
        Vec3::new(toward.x, toward.z, -toward.y).normalize_or_zero()
    }

    /// Its linear light on a surface that faces it.
    pub fn linear(&self) -> Vec3 {
        vec3(self.colour).powf(crate::stored_fill::GAMMA)
    }
}

/// A sky file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sky {
    /// The suns, then the moons.
    pub lights: Vec<Light>,
    /// The level a surface that sees the whole sky shows of it.
    pub soft_light: Option<[f64; 3]>,
    /// Half the width of each light as the bake sees it, in radians.
    pub shadow_width: Option<f64>,
}

fn vec3(numbers: [f64; 3]) -> Vec3 {
    Vec3::from_array(numbers.map(|number| number as f32))
}

impl Sky {
    /// Reads the sky file `text`, with the text of its mod's presets.
    pub fn parse(text: &str, presets: Option<&str>) -> Result<Sky, String> {
        let mut table = table_of(text)?;
        if let Some(like) = table.remove("like") {
            let name = like.as_str().ok_or("`like` is not a preset's name")?;
            let presets = presets.ok_or_else(|| {
                format!("`like` names the preset {name}, but the mod has no sky/presets.toml")
            })?;
            let presets = table_of(presets).map_err(|why| format!("sky/presets.toml: {why}"))?;
            let preset = presets
                .get(name)
                .and_then(Item::as_table)
                .ok_or_else(|| format!("sky/presets.toml has no preset {name}"))?;
            fill(&mut table, preset);
        }
        Sky::of(&table)
    }

    fn of(table: &Table) -> Result<Sky, String> {
        known(table, "", &["sun", "moon", "soft_light", "shadow_width"])?;
        let mut lights = Vec::new();
        for (key, moon) in [("sun", false), ("moon", true)] {
            for entry in tables(table, key)? {
                lights.push(light(entry, key, moon)?);
            }
        }
        if lights.len() > MOST_LIGHTS {
            return Err(format!(
                "it has {} suns and moons, and the game draws the light of {MOST_LIGHTS} at most",
                lights.len()
            ));
        }
        let shadow_width = match table.get("shadow_width") {
            None => None,
            Some(item) => Some(
                number(item)
                    .filter(|width| (0.0..=0.5).contains(width))
                    .ok_or("`shadow_width` is not a number from 0 to 0.5")?,
            ),
        };
        let soft_light = match table.get("soft_light") {
            None => None,
            Some(item) => {
                Some(colour(item).ok_or("`soft_light` is not three numbers of 0 or more")?)
            }
        };
        Ok(Sky {
            lights,
            soft_light,
            shadow_width,
        })
    }

    /// The numbers `kjk detail-bake --sun` takes: the first light's way and
    /// colour, the soft light, the second light, and the width. None for a
    /// sky that gives no light at all.
    pub fn bake_args(&self) -> Option<String> {
        if self.lights.is_empty() && self.soft_light.is_none() {
            return None;
        }
        let dark = Light {
            toward: [0.0, 0.0, 1.0],
            colour: [0.0; 3],
            moon: false,
        };
        let first = self.lights.first().unwrap_or(&dark);
        let mut numbers = Vec::new();
        numbers.extend(first.toward);
        numbers.extend(first.colour);
        numbers.extend(self.soft_light.unwrap_or([0.0; 3]));
        if let Some(second) = self.lights.get(1) {
            numbers.extend(second.toward);
            numbers.extend(second.colour);
        }
        numbers.extend(self.shadow_width);
        let words: Vec<String> = numbers.iter().map(f64::to_string).collect();
        Some(words.join(" "))
    }

    /// The same numbers as the `[bake.sun]` table of a light file.
    pub fn bake_table(&self) -> Option<String> {
        let words = self.bake_args()?;
        let words: Vec<&str> = words.split(' ').collect();
        let list = |range: std::ops::Range<usize>| format!("[{}]", words[range].join(", "));
        let mut text = format!(
            "toward = {}\ncolour = {}\nsky = {}\n",
            list(0..3),
            list(3..6),
            list(6..9)
        );
        let two = self.lights.len() > 1;
        if two {
            text.push_str(&format!(
                "toward2 = {}\ncolour2 = {}\n",
                list(9..12),
                list(12..15)
            ));
        }
        if self.shadow_width.is_some() {
            text.push_str(&format!("width = {}\n", words[words.len() - 1]));
        }
        Some(text)
    }
}

/// Whether the light file `text` still names suns (`[bake.sun]`), which a
/// sky file of the same area overrules.
pub fn light_file_names_suns(text: &str) -> bool {
    text.parse::<toml_edit::DocumentMut>()
        .is_ok_and(|document| {
            document
                .get("bake")
                .and_then(|bake| bake.get("sun"))
                .is_some_and(|sun| {
                    ["toward", "colour", "sky"]
                        .iter()
                        .any(|key| sun.get(key).is_some())
                })
        })
}

fn table_of(text: &str) -> Result<Table, String> {
    text.parse::<toml_edit::DocumentMut>()
        .map(|document| document.as_table().clone())
        .map_err(|error| error.to_string().trim_end().to_string())
}

/// Gives `table` what it lacks of `preset`, table by table.
fn fill(table: &mut Table, preset: &Table) {
    for (key, item) in preset {
        match (table.get_mut(key), item) {
            (None, _) => {
                table.insert(key, item.clone());
            }
            (Some(Item::Table(own)), Item::Table(below)) => fill(own, below),
            _ => {}
        }
    }
}

/// Refuses a key that no part of the game reads, so a mistyped key is said.
fn known(table: &Table, place: &str, keys: &[&str]) -> Result<(), String> {
    match table.iter().find(|(key, _)| !keys.contains(key)) {
        None => Ok(()),
        Some((key, _)) => Err(format!("{place}`{key}` is not a key of a sky file")),
    }
}

fn tables<'a>(table: &'a Table, key: &str) -> Result<Vec<&'a Table>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(Item::ArrayOfTables(list)) => Ok(list.iter().collect()),
        Some(_) => Err(format!("`{key}` is not written as [[{key}]]")),
    }
}

fn light(table: &Table, key: &str, moon: bool) -> Result<Light, String> {
    known(table, &format!("[[{key}]] "), &["toward", "colour"])?;
    let toward = table
        .get("toward")
        .and_then(numbers)
        .filter(|toward| vec3(*toward).length_squared() > 1e-6)
        .ok_or_else(|| format!("a [[{key}]] has no `toward` with three numbers"))?;
    let colour = table
        .get("colour")
        .and_then(colour)
        .ok_or_else(|| format!("a [[{key}]] has no `colour` with three numbers of 0 or more"))?;
    Ok(Light {
        toward,
        colour,
        moon,
    })
}

fn number(item: &Item) -> Option<f64> {
    item.as_float()
        .or_else(|| item.as_integer().map(|value| value as f64))
        .filter(|value| value.is_finite())
}

fn numbers(item: &Item) -> Option<[f64; 3]> {
    let list = item.as_array()?;
    let found: Vec<f64> = list
        .iter()
        .filter_map(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|value| value as f64))
                .filter(|value| value.is_finite())
        })
        .collect();
    (list.len() == 3).then(|| found.try_into().ok())?
}

fn colour(item: &Item) -> Option<[f64; 3]> {
    numbers(item).filter(|colour| colour.iter().all(|part| *part >= 0.0))
}
