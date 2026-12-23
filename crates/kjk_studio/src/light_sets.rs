//! The light sets of the neutral stage. Each set has a main light, a soft
//! fill from the other side, a light from behind, and the light that comes
//! from the sky and the floor. `light_set <name>` and `rig=<name>` in a repro
//! line choose one. `light_set load <file>` adds sets from a file, or changes
//! the ones that are here.

use std::path::Path;
use std::sync::RwLock;

use bevy::prelude::Vec3;
use serde::Deserialize;

/// One lamp and its soft panel. Angles are in degrees in game space, where a
/// character at rest looks along +X and Z points up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lamp {
    pub(crate) azimuth: f32,
    pub(crate) elevation: f32,
    pub(crate) color: Vec3,
    /// The panel's radiance, which only reflections and the fill use.
    pub(crate) panel: f32,
    /// Half of the panel's width and height, in degrees.
    pub(crate) size: [f32; 2],
    /// The strength of the point light at the panel's middle, or 0 for none.
    pub(crate) power: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LightSet {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) key: Lamp,
    pub(crate) fill: Lamp,
    pub(crate) rim: Lamp,
    /// The sky's radiance at the horizon and straight up, for reflections and for the soft light.
    pub(crate) sky: [[Vec3; 2]; 2],
    /// The floor's radiance at the horizon and straight down, for reflections and for the soft light.
    pub(crate) floor: [[Vec3; 2]; 2],
    /// How far the main light's shadows blur, as the half angle of the light in radians.
    pub(crate) softness: f32,
    /// The colour behind the stage, as a picture value from 0 to 1.
    pub(crate) backdrop: [f32; 3],
}

const fn grey(v: f32) -> Vec3 {
    Vec3::splat(v)
}

pub(crate) const SETS: [LightSet; 5] = [
    LightSet {
        name: "studio",
        label: "Studio",
        key: Lamp {
            azimuth: -38.0,
            elevation: 28.0,
            color: Vec3::new(1.0, 0.96, 0.91),
            panel: 2.60,
            size: [22.0, 16.0],
            power: 0.75,
        },
        fill: Lamp {
            azimuth: 58.0,
            elevation: 16.0,
            color: Vec3::new(0.86, 0.92, 1.0),
            panel: 0.80,
            size: [32.0, 24.0],
            power: 0.00,
        },
        rim: Lamp {
            azimuth: 142.0,
            elevation: 34.0,
            color: Vec3::new(0.92, 0.96, 1.0),
            panel: 1.30,
            size: [18.0, 14.0],
            power: 0.34,
        },
        sky: [[grey(0.045), grey(0.075)], [grey(0.045), grey(0.075)]],
        floor: [[grey(0.035), grey(0.03)], [grey(0.04), grey(0.035)]],
        softness: 0.10,
        backdrop: [0.14, 0.145, 0.155],
    },
    LightSet {
        name: "portrait",
        label: "Portrait",
        key: Lamp {
            azimuth: -32.0,
            elevation: 36.0,
            color: Vec3::new(1.0, 0.985, 0.965),
            panel: 2.20,
            size: [40.0, 34.0],
            power: 0.66,
        },
        fill: Lamp {
            azimuth: 40.0,
            elevation: 8.0,
            color: Vec3::new(0.95, 0.975, 1.0),
            panel: 0.40,
            size: [46.0, 38.0],
            power: 0.12,
        },
        rim: Lamp {
            azimuth: 150.0,
            elevation: 44.0,
            color: Vec3::new(0.96, 0.98, 1.0),
            panel: 1.70,
            size: [26.0, 18.0],
            power: 0.50,
        },
        sky: [[grey(0.06), grey(0.095)], [grey(0.06), grey(0.095)]],
        floor: [[grey(0.045), grey(0.04)], [grey(0.05), grey(0.045)]],
        softness: 0.30,
        backdrop: [0.14, 0.145, 0.155],
    },
    LightSet {
        name: "daylight",
        label: "Overcast day",
        key: Lamp {
            azimuth: -20.0,
            elevation: 40.0,
            color: Vec3::new(1.0, 0.99, 0.97),
            panel: 1.40,
            size: [50.0, 32.0],
            power: 0.31,
        },
        fill: Lamp {
            azimuth: 20.0,
            elevation: 30.0,
            color: Vec3::new(0.95, 0.98, 1.0),
            panel: 0.35,
            size: [70.0, 45.0],
            power: 0.0,
        },
        rim: Lamp {
            azimuth: 170.0,
            elevation: 50.0,
            color: Vec3::new(0.95, 0.98, 1.0),
            panel: 0.60,
            size: [50.0, 30.0],
            power: 0.15,
        },
        sky: [
            [
                Vec3::new(0.193, 0.201, 0.213),
                Vec3::new(0.313, 0.325, 0.344),
            ],
            [
                Vec3::new(0.193, 0.201, 0.213),
                Vec3::new(0.313, 0.325, 0.344),
            ],
        ],
        floor: [
            [
                Vec3::new(0.137, 0.130, 0.120),
                Vec3::new(0.110, 0.105, 0.097),
            ],
            [
                Vec3::new(0.137, 0.130, 0.120),
                Vec3::new(0.110, 0.105, 0.097),
            ],
        ],
        softness: 0.35,
        backdrop: [0.42, 0.45, 0.48],
    },
    // A large soft window on the character's left. A camera on the other side
    // sees the shaded cheek, so the face has its full shape.
    LightSet {
        name: "window",
        label: "Window light",
        key: Lamp {
            azimuth: 32.0,
            elevation: 38.0,
            color: Vec3::new(1.0, 0.99, 0.97),
            panel: 2.20,
            size: [42.0, 34.0],
            power: 0.62,
        },
        fill: Lamp {
            azimuth: -40.0,
            elevation: 12.0,
            color: Vec3::new(0.95, 0.98, 1.0),
            panel: 0.22,
            size: [50.0, 40.0],
            power: 0.0,
        },
        rim: Lamp {
            azimuth: -150.0,
            elevation: 40.0,
            color: Vec3::new(0.95, 0.98, 1.0),
            panel: 0.90,
            size: [50.0, 30.0],
            power: 0.20,
        },
        sky: [
            [
                Vec3::new(0.100, 0.108, 0.118),
                Vec3::new(0.170, 0.182, 0.198),
            ],
            [
                Vec3::new(0.100, 0.108, 0.118),
                Vec3::new(0.170, 0.182, 0.198),
            ],
        ],
        floor: [
            [
                Vec3::new(0.075, 0.071, 0.066),
                Vec3::new(0.060, 0.057, 0.053),
            ],
            [
                Vec3::new(0.075, 0.071, 0.066),
                Vec3::new(0.060, 0.057, 0.053),
            ],
        ],
        softness: 0.35,
        backdrop: [0.30, 0.32, 0.34],
    },
    LightSet {
        name: "dark",
        label: "Dark room",
        key: Lamp {
            azimuth: -70.0,
            elevation: 34.0,
            color: Vec3::new(1.0, 0.86, 0.70),
            panel: 3.0,
            size: [12.0, 10.0],
            power: 1.05,
        },
        fill: Lamp {
            azimuth: 80.0,
            elevation: 10.0,
            color: Vec3::new(0.55, 0.72, 1.0),
            panel: 0.45,
            size: [28.0, 22.0],
            power: 0.10,
        },
        rim: Lamp {
            azimuth: 150.0,
            elevation: 24.0,
            color: Vec3::new(0.50, 0.70, 1.0),
            panel: 2.2,
            size: [12.0, 20.0],
            power: 0.80,
        },
        sky: [[grey(0.02), grey(0.03)], [grey(0.035), grey(0.05)]],
        floor: [[grey(0.02), grey(0.015)], [grey(0.03), grey(0.02)]],
        softness: 0.08,
        backdrop: [0.03, 0.032, 0.038],
    },
];

/// Sets from files. A set here hides the one in `SETS` with the same name.
static LOADED: RwLock<Vec<&'static LightSet>> = RwLock::new(Vec::new());

/// Every set that can be chosen.
pub(crate) fn all() -> Vec<&'static LightSet> {
    let loaded = LOADED.read().map(|sets| sets.clone()).unwrap_or_default();
    let hidden = |set: &LightSet| loaded.iter().any(|l| l.name == set.name);
    let own = SETS.iter().filter(|set| !hidden(set));
    own.chain(loaded.iter().copied()).collect()
}

/// The set with this name, or the first one.
pub(crate) fn named(name: &str) -> &'static LightSet {
    find(name).unwrap_or(&SETS[0])
}

pub(crate) fn find(name: &str) -> Option<&'static LightSet> {
    all()
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
}

/// A lamp in a file. What is left out stays as it is in the set `like`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LampText {
    azimuth: Option<f32>,
    elevation: Option<f32>,
    color: Option<[f32; 3]>,
    panel: Option<f32>,
    size: Option<[f32; 2]>,
    power: Option<f32>,
}

impl LampText {
    fn over(&self, base: Lamp) -> Lamp {
        Lamp {
            azimuth: self.azimuth.unwrap_or(base.azimuth),
            elevation: self.elevation.unwrap_or(base.elevation),
            color: self.color.map_or(base.color, Vec3::from),
            panel: self.panel.unwrap_or(base.panel),
            size: self.size.unwrap_or(base.size),
            power: self.power.unwrap_or(base.power),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SetText {
    name: String,
    label: Option<String>,
    /// The set that this one starts from. Without it, a set starts from the one with its own name.
    like: Option<String>,
    key: LampText,
    fill: LampText,
    rim: LampText,
    sky: Option<[[[f32; 3]; 2]; 2]>,
    floor: Option<[[[f32; 3]; 2]; 2]>,
    softness: Option<f32>,
    backdrop: Option<[f32; 3]>,
}

/// Reads sets from a file with a list of them. Returns their names.
pub(crate) fn load(path: &Path) -> Result<Vec<&'static str>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    add(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn add(text: &str) -> Result<Vec<&'static str>, String> {
    let sets: Vec<SetText> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let colors = |c: [[[f32; 3]; 2]; 2]| c.map(|pair| pair.map(Vec3::from));
    let mut names = Vec::new();
    for set in sets {
        let name = set.name.trim().to_ascii_lowercase();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(format!("\"{}\" is not a name for a light set", set.name));
        }
        let base = set.like.as_deref().unwrap_or(&name);
        let base = *find(base).ok_or_else(|| format!("there is no light set \"{base}\""))?;
        let label = set.label.unwrap_or_else(|| {
            if base.name == name {
                base.label.into()
            } else {
                name.clone()
            }
        });
        // A few small sets that stay until Studio closes.
        let new: &'static LightSet = Box::leak(Box::new(LightSet {
            name: Box::leak(name.into_boxed_str()),
            label: Box::leak(label.into_boxed_str()),
            key: set.key.over(base.key),
            fill: set.fill.over(base.fill),
            rim: set.rim.over(base.rim),
            sky: set.sky.map_or(base.sky, colors),
            floor: set.floor.map_or(base.floor, colors),
            softness: set.softness.unwrap_or(base.softness),
            backdrop: set.backdrop.unwrap_or(base.backdrop),
        }));
        let mut loaded = LOADED.write().map_err(|e| e.to_string())?;
        loaded.retain(|l| l.name != new.name);
        loaded.push(new);
        names.push(new.name);
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_light_set_is_found_by_its_name() {
        for set in &SETS {
            assert_eq!(find(set.name), Some(set));
        }
        assert_eq!(find("no such set"), None);
        assert_eq!(named("no such set").name, "studio");
    }

    #[test]
    fn a_file_adds_light_sets() {
        let text = r#"[{"name": "Test_Rim", "like": "dark", "rim": {"power": 2.0}, "backdrop": [0.1, 0.2, 0.3]}]"#;
        assert_eq!(add(text), Ok(vec!["test_rim"]));
        let set = named("test_rim");
        assert_eq!(set.rim.power, 2.0);
        assert_eq!(set.backdrop, [0.1, 0.2, 0.3]);
        let dark = named("dark");
        assert_eq!(
            (set.key, set.fill, set.rim.color),
            (dark.key, dark.fill, dark.rim.color)
        );
        assert_eq!(all().len(), SETS.len() + 1);
        assert!(add(r#"[{"name": "x", "like": "no such set"}]"#).is_err());
        assert!(add(r#"[{"name": "x", "like": "dark", "colour": 1}]"#).is_err());
    }
}
