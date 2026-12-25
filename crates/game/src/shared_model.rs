//! Shared models: one file of a mod, `shared/<name>.glb`, that many rooms
//! show. A room's placement file says where each stands. It is
//! `rooms/<room>.toml`, with the rules of the room's own file, or
//! `rooms/<room>/<part>.toml`, with the rules of a part (`replacement`).
//!
//! ```toml
//! hide = [56, 57]            # the room's own meshes to leave out
//!
//! [[place]]
//! model = "ebon-hawk"        # shared/ebon-hawk.glb
//! at = [34.16, 42.16, -9.73] # metres, in the room's own space
//! turn = -123.5              # degrees, counterclockwise from above
//! light = "m17ab_00c_lm0"    # this placement's light picture
//! alpha = { glass = 0.6 }    # how opaque the model's mesh "glass" is here
//! size = 1.5                 # times the model's own size
//! hide = ["cloth"]           # meshes of the model that are not here
//! still = true               # nothing of it moves here
//! [place.moves.head]         # or one of its movements is changed
//! speed = 0.5
//! ```
//!
//! A shared file has its points in the model's own space, with Z up. A mesh
//! that takes baked light has a material named `texture|light`, and each
//! placement gives the name of its own light picture in place of the word
//! after the bar. Lighter versions (`kjk_lod`) come along with the model.
//! `shared/<name>.toml` says which of its parts move (`moving_parts`).

use std::collections::HashMap;
use std::sync::Arc;

use asset_odyssey::model::Matrix;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::area_data::AreaData;
use crate::moving_parts::{Change, Moves, MovesFile};
use crate::replacement::FileMesh;

/// A room's placement file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placements {
    /// The room's own meshes that are not drawn, by index.
    #[serde(default)]
    pub hide: Vec<usize>,
    /// As `kjk_solid` in a `.glb`: drawn without a bake too.
    #[serde(default)]
    pub solid: bool,
    /// As `kjk_unbaked` in a `.glb`: drawn only without a bake.
    #[serde(default)]
    pub unbaked: bool,
    #[serde(default)]
    pub place: Vec<Placement>,
}

/// Where one shared model stands in a room.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub model: String,
    pub at: [f64; 3],
    #[serde(default)]
    pub turn: f64,
    pub light: Option<String>,
    /// The placement's rectangle of its light picture (left, top, width and
    /// height, from 0 to 1), so that several placements can share one.
    pub light_rect: Option<[f32; 4]>,
    /// How opaque a mesh of the model is here, by its name, from 0 to 1. A
    /// mesh that is not named is opaque.
    #[serde(default)]
    pub alpha: HashMap<String, f32>,
    /// Times the model's own size, in every direction.
    #[serde(default = "own_size")]
    pub size: f64,
    /// The model's meshes that are not here, by their names, such as a cloth
    /// that only some copies have.
    #[serde(default)]
    pub hide: Vec<String>,
    /// None of the model's parts moves here, and its blinking lamps are dark.
    #[serde(default)]
    pub still: bool,
    /// What is changed of the model's movements here, by their names.
    #[serde(default)]
    pub moves: HashMap<String, Change>,
}

fn own_size() -> f64 {
    1.0
}

/// The smallest and the largest size of a placement.
const SIZES: std::ops::RangeInclusive<f64> = 0.05..=20.0;

impl Placements {
    pub fn parse(bytes: &[u8]) -> Result<Placements, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
        let file: Placements = toml::from_str(text).map_err(|why| why.to_string())?;
        for place in &file.place {
            if place.at.iter().chain([&place.turn]).any(|v| !v.is_finite()) {
                return Err(format!("{}: at or turn is not a number", place.model));
            }
            let fits = |[x, y, w, h]: [f32; 4]| {
                x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0001 && y + h <= 1.0001
            };
            if place.light_rect.is_some_and(|rect| !fits(rect)) {
                return Err(format!("{}: light_rect does not lie between 0 and 1", place.model));
            }
            if place.alpha.values().any(|alpha| !(0.0..=1.0).contains(alpha)) {
                return Err(format!("{}: an alpha is not between 0 and 1", place.model));
            }
            if !SIZES.contains(&place.size) {
                return Err(format!("{}: size is not between {} and {}", place.model, SIZES.start(), SIZES.end()));
            }
            for (name, change) in &place.moves {
                change.check().map_err(|why| format!("{}: {name}: {why}", place.model))?;
            }
        }
        Ok(file)
    }

    /// One copy of the shared model `model`, at its own middle.
    pub(crate) fn alone(model: &str) -> Placements {
        let place = Placement {
            model: model.to_string(),
            at: [0.0; 3],
            turn: 0.0,
            light: None,
            light_rect: None,
            alpha: HashMap::new(),
            size: own_size(),
            hide: Vec::new(),
            still: false,
            moves: HashMap::new(),
        };
        Placements {
            hide: Vec::new(),
            solid: false,
            unbaked: false,
            place: vec![place],
        }
    }

    /// The meshes of the file: those it hides, then each placement's, with
    /// where they stand. Fails when a shared file is missing or broken.
    pub(crate) fn meshes(&self, area_data: &AreaData) -> Result<Vec<Group>, String> {
        let hidden = (self.hide.iter())
            .map(|index| {
                let mut hide = FileMesh::default();
                hide.0.name = format!("hide {index}");
                hide.0.extras = json!({"kjk_index": index});
                hide
            })
            .collect();
        let mut out = vec![(None, hidden)];
        let mut read: HashMap<&str, (Vec<FileMesh>, MovesFile)> = HashMap::new();
        for place in &self.place {
            let model = place.model.as_str();
            if !read.contains_key(model) {
                let file = (area_data.shared_model(model))
                    .ok_or_else(|| format!("no mod holds shared/{model}.glb"))?;
                let meshes = crate::replacement::read_meshes(&file.read_up_to(crate::replacement::MOST_BYTES)?)
                    .map_err(|why| format!("{}: {why}", file.label()))?;
                read.insert(model, (meshes, read_moves(area_data, model)?));
            }
            let (own, moves) = &read[model];
            if let Some(name) = moves.meshes().find(|name| !own.iter().any(|(mesh, _)| mesh.name == **name && mesh.extras["kjk_lod"].is_null())) {
                return Err(format!("{model}: a movement names the mesh {name}, which the model does not have"));
            }
            let moves = moves
                .at_placement(place.still, &place.moves, crate::moving_parts::ahead_at(place.at))
                .map_err(|why| format!("{model}: {why}"))?;
            if let Some(name) = place.hide.iter().find(|name| !own.iter().any(|(mesh, _)| mesh.name == **name)) {
                return Err(format!("{model}: the model has no mesh {name} to hide"));
            }
            let left_out = |mesh: &FileMesh| {
                let full = mesh.0.extras["kjk_lod"]["of"].as_str().unwrap_or(&mesh.0.name);
                matches!(moves.get(full), Some(None)) || place.hide.iter().any(|name| name == full)
            };
            let meshes: Vec<FileMesh> =
                own.iter().filter(|mesh| !left_out(mesh)).cloned().map(|mesh| place.dress(mesh)).collect::<Result<_, _>>()?;
            if place.light.is_some() && meshes.iter().all(|(mesh, _)| mesh.material.ends_with('|')) {
                return Err(format!("{model}: no mesh of the model takes a light picture"));
            }
            if let Some(name) = place.alpha.keys().find(|name| own.iter().all(|(mesh, _)| mesh.name != **name)) {
                return Err(format!("{model}: the model has no mesh {name}"));
            }
            let moves = moves.into_iter().filter_map(|(mesh, moves)| Some((mesh, moves?))).collect();
            out.push((Some(Stand::of(place, moves)), meshes));
        }
        Ok(out)
    }
}

/// How the parts of the shared model `model` move, none without a file.
fn read_moves(area_data: &AreaData, model: &str) -> Result<MovesFile, String> {
    let Some(file) = area_data.shared_moves(model) else {
        return Ok(MovesFile::default());
    };
    (file.read_up_to(MOST_MOVES_BYTES))
        .and_then(|bytes| MovesFile::parse(&bytes))
        .map_err(|why| format!("{}: {why}", file.label()))
}

/// The most bytes read of `shared/<name>.toml`.
const MOST_MOVES_BYTES: u64 = 1 << 20;

impl Placement {
    /// `mesh` of the shared file with this placement's light picture.
    fn dress(&self, (mut mesh, blown): FileMesh) -> Result<FileMesh, String> {
        if !mesh.extras["kjk_index"].is_null() {
            return Err(format!(
                "{}: {} has a kjk_index, which only a room's file may have",
                self.model, mesh.name
            ));
        }
        if mesh.extras["kjk_lod"].is_null() {
            if !mesh.extras.is_object() {
                mesh.extras = json!({});
            }
            mesh.extras["kjk_add"] = Value::Bool(true);
            mesh.extras["alpha"] = json!(self.alpha.get(&mesh.name).copied().unwrap_or(1.0));
        }
        let (texture, lit) = mesh.material.split_once('|').unwrap_or((&mesh.material, ""));
        let light = self.light.as_deref().filter(|_| !lit.is_empty()).unwrap_or("");
        mesh.material = format!("{texture}|{light}");
        if let Some([x, y, w, h]) = self.light_rect {
            for uv in &mut mesh.uv2 {
                *uv = [x + uv[0] * w, y + uv[1] * h];
            }
        }
        Ok((mesh, blown))
    }
}

/// Meshes of a room's file, and where they stand when they are a shared
/// model's.
pub(crate) type Group = (Option<Stand>, Vec<FileMesh>);

/// Where a shared model stands in its room. The turn is worked out in double
/// precision, so that the points come out as a tool would have written them.
#[derive(Clone, Debug)]
pub(crate) struct Stand {
    at: [f64; 3],
    sin: f64,
    cos: f64,
    pub(crate) size: f64,
    /// How the model's meshes move, by their names, in the model's space.
    moves: HashMap<String, Arc<Moves>>,
}

impl Stand {
    fn of(place: &Placement, moves: HashMap<String, Arc<Moves>>) -> Stand {
        let (sin, cos) = place.turn.to_radians().sin_cos();
        Stand { at: place.at, sin, cos, size: place.size, moves }
    }

    fn turned(&self, [x, y, z]: [f32; 3]) -> [f64; 3] {
        let (x, y) = (f64::from(x), f64::from(y));
        [self.cos * x - self.sin * y, self.sin * x + self.cos * y, f64::from(z)]
    }

    pub(crate) fn dir(&self, dir: [f32; 3]) -> [f32; 3] {
        self.turned(dir).map(|v| v as f32)
    }

    pub(crate) fn point(&self, point: [f32; 3]) -> [f32; 3] {
        let turned = self.turned(point);
        [0, 1, 2].map(|i| (turned[i] * self.size + self.at[i]) as f32)
    }

    pub(crate) fn moves_of(&self, mesh: &str) -> Option<&Moves> {
        self.moves.get(mesh).map(Arc::as_ref)
    }

    pub(crate) fn matrix(&self) -> Matrix {
        let (sin, cos) = ((self.sin * self.size) as f32, (self.cos * self.size) as f32);
        let [x, y, z] = self.at.map(|v| v as f32);
        [[cos, -sin, 0.0, x], [sin, cos, 0.0, y], [0.0, 0.0, self.size as f32, z], [0.0, 0.0, 0.0, 1.0]]
    }
}
