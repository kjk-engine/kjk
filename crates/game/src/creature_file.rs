//! Creature files: how a creature meets the ground (`docs/CREATURES.md`).
//!
//! A creature file is `creatures/<model>.toml` in a mod. The last mod in the
//! load order wins, with its whole file. A key that is not known is said in
//! the log and skipped, so that a file written for a later kjk keeps the parts
//! that this one knows.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::math::Vec2;
use record::ModSource;

use crate::ground_shake::StepShake;
use crate::level_data::ModFileRef;

/// The most pixels that a sole is kept in, on a side.
const SOLE_SIDE: u32 = 256;

/// A creature file.
#[derive(Clone, Debug, PartialEq)]
pub struct CreatureFile {
    pub weight_kg: f32,
    /// The minutes in which the wind fills a print in the open. 0 for never,
    /// and none for as long as a boot's print lasts.
    pub fill_minutes: Option<f32>,
    /// What the depth that the weight gives is multiplied by.
    pub depth: f32,
    pub feet: Vec<Foot>,
    /// How its steps shake the ground, where its weight does not say it well.
    pub step_shake: Option<StepShake>,
}

/// A `[[foot]]` table: one or several feet that leave the same print.
#[derive(Clone, Debug, PartialEq)]
pub struct Foot {
    pub bones: Vec<String>,
    pub sole: Arc<Sole>,
    pub size_m: f32,
    pub mirror: bool,
    pub turn_deg: f32,
    /// How far to the right and ahead of the bone the print's middle lies.
    pub offset_m: Vec2,
    /// Whether the print points where the body does, and not the foot.
    pub with_body: bool,
}

/// A sole as its picture draws it, from 0 (does not touch) to 1 (presses
/// deepest). The first row is its front.
#[derive(Clone, PartialEq)]
pub struct Sole {
    pub side: usize,
    pub press: Vec<f32>,
}

impl std::fmt::Debug for Sole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sole({0}x{0})", self.side)
    }
}

impl Sole {
    pub fn of(picture: image::DynamicImage) -> Result<Sole, String> {
        if picture.width() != picture.height() {
            return Err(format!(
                "the picture is {} by {}, and a sole's picture is square",
                picture.width(),
                picture.height()
            ));
        }
        let side = picture.width().min(SOLE_SIDE);
        let grey = image::DynamicImage::ImageLuma16(picture.into_luma16())
            .resize_exact(side, side, image::imageops::FilterType::Triangle)
            .into_luma16();
        let press: Vec<f32> = grey.pixels().map(|p| f32::from(p.0[0]) / 65535.0).collect();
        let sole = Sole {
            side: side as usize,
            press,
        };
        if sole.share() < 0.001 {
            return Err("the picture has no light part, so the foot touches nothing".into());
        }
        Ok(sole)
    }

    /// The share of the picture that carries the weight.
    pub fn share(&self) -> f32 {
        self.press.iter().sum::<f32>() / self.press.len() as f32
    }

    /// The press at `at`, from -1 to 1 to the right and ahead.
    pub fn at(&self, at: Vec2) -> f32 {
        let side = self.side as f32;
        let p = Vec2::new(0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y) * side - 0.5;
        let c = p.floor();
        let f = p - c;
        let read = |x: f32, y: f32| {
            if x < 0.0 || y < 0.0 || x >= side || y >= side {
                return 0.0;
            }
            self.press[y as usize * self.side + x as usize]
        };
        let top = read(c.x, c.y) * (1.0 - f.x) + read(c.x + 1.0, c.y) * f.x;
        let low = read(c.x, c.y + 1.0) * (1.0 - f.x) + read(c.x + 1.0, c.y + 1.0) * f.x;
        top * (1.0 - f.y) + low * f.y
    }
}

/// How hard a foot comes down, against a walking step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Walk,
    Run,
    Landing,
}

impl Step {
    pub fn harder(self) -> f32 {
        match self {
            Step::Walk => 1.0,
            Step::Run => 1.5,
            Step::Landing => 2.5,
        }
    }
}

/// How deep a plate sinks into dry sand, in metres: Bekker's formula, with the
/// numbers of dry sand in kilonewtons and metres.
pub fn sinks_m(newtons: f32, area_m2: f32, width_m: f32) -> f32 {
    let pressure = newtons / 1000.0 / area_m2.max(1.0e-5);
    (pressure / (1.0 / width_m.max(0.005) + 1530.0)).powf(1.0 / 1.1)
}

impl CreatureFile {
    /// How many feet the creature has.
    pub fn count(&self) -> usize {
        self.feet.iter().map(|foot| foot.bones.len()).sum()
    }

    /// How deep `foot` sinks into the softest dry sand, in metres. Half of the
    /// feet carry the weight.
    pub fn depth_m(&self, foot: &Foot, step: Step) -> f32 {
        let carrying = (self.count() as f32 * 0.5).max(1.0);
        let area = foot.sole.share() * foot.size_m * foot.size_m;
        let newtons = self.weight_kg * 9.81 * step.harder() / carrying;
        self.depth * sinks_m(newtons, area, area.sqrt())
    }

    /// The file `text`, whose pictures `picture` reads, and what is wrong with
    /// the parts that were left out.
    pub fn read(
        text: &str,
        picture: impl Fn(&str) -> Result<image::DynamicImage, String>,
    ) -> Result<(CreatureFile, Vec<String>), String> {
        let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut wrong = Vec::new();
        let mut file = CreatureFile {
            weight_kg: 0.0,
            fill_minutes: None,
            depth: 1.0,
            feet: Vec::new(),
            step_shake: None,
        };
        for (key, value) in &table {
            match key.as_str() {
                "weight_kg" => file.weight_kg = number(key, value, 0.01..=1.0e7)?,
                "prints" => {
                    let Some(prints) = value.as_table() else {
                        wrong.push("`prints` is a table".into());
                        continue;
                    };
                    for (key, value) in prints {
                        let read = match key.as_str() {
                            "fill_minutes" => number(key, value, 0.0..=1.0e6)
                                .map(|minutes| file.fill_minutes = Some(minutes)),
                            "depth" => {
                                number(key, value, 0.0..=10.0).map(|depth| file.depth = depth)
                            }
                            _ => Err(format!("`{key}` is not known")),
                        };
                        wrong.extend(read.err().map(|why| format!("[prints]: {why}")));
                    }
                }
                "foot" => {
                    let Some(feet) = value.as_array() else {
                        wrong.push("a foot is written `[[foot]]`".into());
                        continue;
                    };
                    for (i, foot) in feet.iter().enumerate() {
                        match read_foot(foot, &picture, &mut wrong) {
                            Ok(foot) => file.feet.push(foot),
                            Err(why) => wrong.push(format!("[[foot]] {}: {why}", i + 1)),
                        }
                    }
                }
                "step_shake" => match value.clone().try_into::<StepShake>() {
                    Ok(shake) => file.step_shake = Some(shake),
                    Err(why) => wrong.push(format!("[step_shake]: {why}")),
                },
                // `ground_shake::animation_shakes` reads these.
                "shake" => {}
                _ => wrong.push(format!("`{key}` is not known")),
            }
        }
        if file.weight_kg == 0.0 {
            return Err("it needs a `weight_kg`".into());
        }
        Ok((file, wrong))
    }
}

fn number(
    key: &str,
    value: &toml::Value,
    range: std::ops::RangeInclusive<f32>,
) -> Result<f32, String> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|i| i as f64))
        .map(|v| v as f32)
        .filter(|v| range.contains(v))
        .ok_or_else(|| {
            format!(
                "`{key}` is a number from {} to {}",
                range.start(),
                range.end()
            )
        })
}

fn read_foot(
    value: &toml::Value,
    picture: &impl Fn(&str) -> Result<image::DynamicImage, String>,
    wrong: &mut Vec<String>,
) -> Result<Foot, String> {
    let table = value.as_table().ok_or("it is not a table")?;
    let mut bones = Vec::new();
    let mut sole = None;
    let mut size_m = None;
    let mut mirror = false;
    let mut turn_deg = 0.0;
    let mut offset_m = Vec2::ZERO;
    let mut with_body = false;
    for (key, value) in table {
        match key.as_str() {
            "bones" => {
                bones = value
                    .as_array()
                    .and_then(|names| {
                        (names.iter())
                            .map(|name| Some(name.as_str()?.to_ascii_lowercase()))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or("`bones` is a list of names")?;
            }
            "picture" => {
                let name = value.as_str().ok_or("`picture` is a file's name")?;
                let read = picture(name).and_then(Sole::of);
                sole = Some(Arc::new(read.map_err(|why| format!("{name}: {why}"))?));
            }
            "size_m" => size_m = Some(number(key, value, 0.01..=20.0)?),
            "mirror" => mirror = value.as_bool().ok_or("`mirror` is true or false")?,
            "turn_deg" => turn_deg = number(key, value, -360.0..=360.0)?,
            "offset_m" => {
                let parts = value.as_array().filter(|parts| parts.len() == 2);
                let parts = parts.ok_or("`offset_m` is two numbers, right and ahead")?;
                offset_m = Vec2::new(
                    number(key, &parts[0], -20.0..=20.0)?,
                    number(key, &parts[1], -20.0..=20.0)?,
                );
            }
            "direction" => {
                with_body = match value.as_str() {
                    Some("body") => true,
                    Some("bone") => false,
                    _ => return Err("`direction` is \"bone\" or \"body\"".into()),
                }
            }
            _ => wrong.push(format!("[[foot]]: `{key}` is not known")),
        }
    }
    if bones.is_empty() {
        return Err("it needs `bones`".into());
    }
    Ok(Foot {
        bones,
        sole: sole.ok_or("it needs a `picture`")?,
        size_m: size_m.ok_or("it needs a `size_m`")?,
        mirror,
        turn_deg,
        offset_m,
        with_body,
    })
}

/// The creature files of `mods`, by the model's name in small letters. What is
/// wrong with one is said in the log.
pub fn read_all(mods: &[ModSource]) -> BTreeMap<String, Arc<CreatureFile>> {
    let mut latest = BTreeMap::new();
    for source in mods {
        for path in source.list_subdir("creatures", "toml").unwrap_or(Vec::new()) {
            let name = path.rsplit('/').next().unwrap_or(&path);
            let name = name.to_ascii_lowercase();
            let model = name.trim_end_matches(".toml").to_owned();
            let source = source.clone();
            latest.insert(model, ModFileRef { source, path });
        }
    }
    let mut files = BTreeMap::new();
    for (model, file) in latest {
        let picture = |name: &str| {
            let beside = ModFileRef {
                source: file.source.clone(),
                path: format!("creatures/{name}"),
            };
            let bytes = beside.read()?;
            image::load_from_memory(&bytes).map_err(|e| e.to_string())
        };
        let read = file.read().and_then(|bytes| {
            let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text")?;
            CreatureFile::read(&text, picture)
        });
        match read {
            Ok((creature, wrong)) => {
                for why in wrong {
                    bevy::log::warn!("creature: {}: {why}", file.label());
                }
                bevy::log::info!(
                    "creature: {model} from {} ({} kg, {} feet)",
                    file.label(),
                    creature.weight_kg,
                    creature.count()
                );
                files.insert(model, Arc::new(creature));
            }
            Err(why) => bevy::log::warn!("creature: {}: {why}", file.label()),
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(_: &str) -> Result<image::DynamicImage, String> {
        Ok(image::DynamicImage::ImageLuma8(
            image::GrayImage::from_pixel(8, 8, image::Luma([255])),
        ))
    }

    #[test]
    fn a_part_that_is_not_known_is_skipped() {
        let text = "weight_kg = 3000\ndust = 1\n[prints]\nfill_minutes = 0\nmoss = 2\n\
            [[foot]]\nbones = [\"A\", \"b\"]\npicture = \"p.png\"\nsize_m = 0.5\nnew = 1\n\
            [[shake]]\nanimation = \"roar\"";
        let (file, wrong) = CreatureFile::read(text, white).unwrap();
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        assert_eq!(file.fill_minutes, Some(0.0));
        assert_eq!(file.feet[0].bones, ["a", "b"]);
    }

    #[test]
    fn a_foot_that_cannot_be_read_leaves_the_others() {
        let text = "weight_kg = 1\n[[foot]]\nbones = [\"a\"]\nsize_m = 1\n\
            [[foot]]\nbones = [\"b\"]\npicture = \"p.png\"\nsize_m = 1";
        let (file, wrong) = CreatureFile::read(text, white).unwrap();
        assert_eq!((file.feet.len(), wrong.len()), (1, 1));
    }

    #[test]
    fn a_file_without_a_weight_is_refused() {
        assert!(CreatureFile::read("[prints]", white).is_err());
    }

    #[test]
    fn the_depths_of_the_guide() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.006;
        let kg = 9.81;
        assert!(near(sinks_m(80.0 * kg, 0.02, 0.10), 0.036));
        assert!(near(sinks_m(1500.0 * kg, 0.16, 0.45), 0.077));
        assert!(near(sinks_m(55_000.0 * kg, 1.8, 1.34), 0.228));
    }
}
