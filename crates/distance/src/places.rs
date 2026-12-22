//! The places `check` looks from: places a player can really reach, chosen
//! where the far view shows most. They are kept in a file that a person or
//! an AI may change.

use std::path::Path;

use bevy::math::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::ground::Ground;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub name: String,
    /// The character's soles, in game space.
    pub at: [f32; 3],
    /// The bearing the character faces.
    pub facing: f32,
    /// Also taken with the game's own camera behind the character.
    #[serde(default)]
    pub game_camera: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    module: String,
    place: Vec<Place>,
}

pub fn read(path: &Path, module: &str) -> Result<Vec<Place>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let file: File =
        toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    if !file.module.eq_ignore_ascii_case(module) {
        return Err(format!("{} is of {}", path.display(), file.module));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if let Some(place) = file
        .place
        .iter()
        .find(|p| p.name.is_empty() || !p.name.chars().all(plain))
    {
        return Err(format!(
            "{}: the name {:?} may hold only letters, digits, - and _",
            path.display(),
            place.name
        ));
    }
    Ok(file.place)
}

pub fn write(path: &Path, module: &str, places: &[Place]) -> Result<(), String> {
    let file = File {
        module: module.into(),
        place: places.to_vec(),
    };
    let text = toml::to_string(&file).map_err(|error| error.to_string())?;
    let text = format!(
        "# The places that `kjk distance check` looks from. `at` is where the character's\n\
         # soles stand, in metres. `facing` is in degrees counterclockwise from +X.\n\
         # Change, add or remove places freely.\n{text}"
    );
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// How many bearings a place's view is weighed over.
const BEARINGS: usize = 48;
const CRESTS: usize = 3;
/// How far a place at the edge stands from every other place.
const ANOTHER_M: f32 = 50.0;

/// The entry, the places that see farthest, the edge on four sides, and the
/// place that sees least.
pub fn choose(area: &Area, ground: &Ground) -> Vec<Place> {
    // The mean angle that the level itself covers: the lower, the more of
    // the far view shows.
    let mut seen: Vec<(f32, Vec3)> = (ground.stands.iter())
        .map(|&at| {
            let sum: f32 = (0..BEARINGS)
                .map(|i| ground.covered(at, i as f32 * 360.0 / BEARINGS as f32))
                .sum();
            (sum / BEARINGS as f32, at)
        })
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (low, high) = ground.span();
    let apart = (high - low).truncate().max_element() / 4.0;
    let middle = ground.middle();
    let outward = |at: Vec3| crate::bearing(at.truncate() - middle);
    let place = |name: String, at: Vec3, facing: f32, game_camera: bool| Place {
        name,
        at: at.to_array().map(|v| (v * 100.0).round() / 100.0),
        facing: facing.round(),
        game_camera,
    };
    let mut places = vec![place("entry".into(), area.entry, area.entry_bearing, false)];
    let mut crests: Vec<Vec3> = Vec::new();
    for (_, at) in &seen {
        if crests.len() < CRESTS && crests.iter().all(|had| had.distance(*at) > apart) {
            crests.push(*at);
            let n = crests.len();
            places.push(place(format!("crest-{n}"), *at, outward(*at), n == 1));
        }
    }
    for (name, way) in [
        ("east", Vec2::X),
        ("north", Vec2::Y),
        ("west", Vec2::NEG_X),
        ("south", Vec2::NEG_Y),
    ] {
        let by_edge = seen.iter().find(|(_, at)| {
            let from = at.truncate() - middle;
            from.normalize_or_zero().dot(way) > 0.8
                && places
                    .iter()
                    .all(|had| Vec3::from_array(had.at).distance(*at) > ANOTHER_M)
                && (ground.edges.iter()).any(|e| e.at.truncate().distance(at.truncate()) < 6.0)
        });
        if let Some((_, at)) = by_edge {
            places.push(place(
                format!("edge-{name}"),
                *at,
                way.to_angle().to_degrees(),
                false,
            ));
        }
    }
    // The lowest place in the open: close to a wall, the wall is all there is.
    let open = |at: Vec3| {
        (0..8).all(|n| {
            let near =
                at.truncate() + Vec2::from_angle(n as f32 * std::f32::consts::FRAC_PI_4) * 12.0;
            match (ground.solid.at(near), ground.drawn.at(near)) {
                (Some(solid), Some(drawn)) => solid - drawn < 1.0,
                _ => false,
            }
        })
    };
    if let Some((_, at)) = seen.iter().rfind(|(_, at)| open(*at)) {
        places.push(place("hollow".into(), *at, outward(*at), false));
    }
    places
}
