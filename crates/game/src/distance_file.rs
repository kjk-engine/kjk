//! An area's far view (`docs/DISTANCE.md`): the file `distance/<area>.toml`
//! in a mod folder. It describes the land beyond the area, the landmarks on
//! it, and the one haze over both. `game_distance` draws the land. Without
//! the file an area looks as before.

use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const FOLDER: &str = "distance";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Distance {
    #[serde(default)]
    pub edge: Edge,
    pub land: Option<Land>,
    #[serde(default, rename = "landmark")]
    pub landmarks: Vec<Landmark>,
    #[serde(default)]
    pub keep: Vec<Keep>,
    pub haze: Option<Haze>,
}

/// How the land joins the area's own ground.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Edge {
    /// The metres over which the ground's heights turn into the land's.
    pub blend_m: f32,
    /// How far the land runs on under the area's ground.
    pub overlap_m: f32,
}

impl Default for Edge {
    fn default() -> Edge {
        Edge {
            blend_m: 150.0,
            overlap_m: 20.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub reach_m: f32,
    /// The height of the plain that the shapes stand on.
    pub base_m: f32,
    /// Stored levels, as every colour of the file.
    pub colour: [f32; 3],
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Dunes,
    Ridges,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Where it starts and ends, in metres from the area's edge.
    pub from_m: [f32; 2],
    pub height_m: [f32; 2],
    /// From one crest to the next.
    pub length_m: [f32; 2],
    #[serde(default)]
    pub wind: [f32; 2],
    /// The colour of its rock. The land's own without it.
    pub colour: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landmark {
    pub name: String,
    /// A `.glb` in the file's folder, 1 m high, standing on 0.
    pub model: String,
    /// Degrees counterclockwise from east, from the middle of the area.
    pub bearing: f32,
    pub distance_m: f32,
    pub height_m: f32,
    #[serde(default)]
    pub turn: f32,
    pub colour: [f32; 3],
}

/// A room whose models beyond the edge stay, with land under them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    pub room: String,
    /// The height of the ground under its models.
    pub ground_m: f32,
}

/// One haze over the area and the land beyond it. It is the sum of a low
/// haze that is soon complete and a thin one that goes on.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haze {
    /// How much the low haze covers at most.
    pub low_most: f32,
    /// The metres over which it reaches two thirds of that.
    pub low_m: f32,
    /// The same for the thin haze, which covers the rest.
    pub thin_m: f32,
}

impl Distance {
    pub fn parse(text: &str) -> Result<Distance, String> {
        let file: Distance = toml::from_str(text).map_err(|error| error.to_string())?;
        if let Some(land) = &file.land
            && !(500.0..=20_000.0).contains(&land.reach_m)
        {
            return Err("reach_m must be from 500 to 20000".into());
        }
        if let Some(haze) = &file.haze
            && !((0.0..1.0).contains(&haze.low_most) && haze.low_m > 1.0 && haze.thin_m > 1.0)
        {
            return Err("[haze] needs low_most from 0 to 1, and low_m and thin_m over 1".into());
        }
        if (file.land.iter().flat_map(|land| &land.shapes)).any(|s| s.length_m[0] < 5.0) {
            return Err("a shape's length_m must be at least 5".into());
        }
        Ok(file)
    }
}

/// The far view of `area` from the last of `mods` that has one, with the
/// folder of its file.
pub fn find<'a>(
    mods: impl DoubleEndedIterator<Item = &'a Path>,
    area: &str,
) -> Option<Result<(PathBuf, Distance), String>> {
    mods.rev().find_map(|root| {
        let folder = root.join(FOLDER);
        let file = folder.join(format!("{}.toml", area.to_ascii_lowercase()));
        let text = std::fs::read_to_string(&file).ok()?;
        Some(
            Distance::parse(&text)
                .map(|distance| (folder, distance))
                .map_err(|why| format!("{}: {why}", file.display())),
        )
    })
}
