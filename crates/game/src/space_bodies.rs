//! The suns, planets and moons of the sky of open space, each as a model of its own.
//!
//! The stars of the galaxy are painted on a box around the camera (`space_sky`). They stay where
//! they are as long as the ship is in one star system. A sun, a planet or a moon moves over the
//! sky and grows while a ship flies to it. Each of them is a flat picture that faces the camera
//! and stands between the camera and the box. The picture is moved and scaled in every frame
//! ([`SkyBodies`]). It is painted again only when the body itself looks different, for example
//! because the ship sees more of its night side.
//!
//! A scene of open space has [`SLOTS`] such models from the start, so nothing is spawned when a
//! ship comes into another star system. A system with more bodies shows the first ones of its
//! records. A model without a body is hidden.

use std::collections::BTreeMap;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::TextureIr;
use bevy::math::{Mat3, Quat, Vec3};
use bevy::prelude::{Resource, Transform};
use sim::{InGalaxy, InternId};
use space_api::{Spot, UniverseCatalog};

use crate::space_sky::Body;

/// How many bodies a scene of open space can show.
pub const SLOTS: usize = 24;

/// What the name of a body's model has before the number of its slot.
const MARK: &str = "#body";

/// How far from the camera the nearest and the farthest body are drawn, in metres. All ships of
/// a cell are nearer. The corners of the largest picture are still in front of the sky's box.
const NEAR: f32 = 21_000.0;
const DEEP: f32 = 45_000.0;

/// By how many texels a picture may be wrong before it is painted again.
const WRONG: f32 = 1.5;

/// How long a body takes to go most of the way to its new place, in seconds. The host tells the
/// place of a slow ship once in a minute. The place of a ship in a fast flight is in every
/// snapshot.
const EASE: f32 = 6.0;
const EASE_FAST: f32 = 0.08;

/// Where the models of the bodies are around the camera. `game_render::sky_box` puts them there.
/// The box of the stars is among them, because it is turned for a room inside of a ship.
#[derive(Resource, Default)]
pub struct SkyBodies(pub BTreeMap<String, Transform>);

/// Whether the model `name` is that of a body in the sky.
pub fn is_body(name: &str) -> bool {
    name.contains(MARK)
}

/// The name of the model in a slot of the scene `level`.
fn model_name(level: &str, slot: usize) -> String {
    format!("{level}{MARK}{slot}{}", asset_ja::sky::SUFFIX)
}

/// The name of the picture in a slot of the scene `level`.
fn picture_name(level: &str, slot: usize) -> String {
    format!("kjk_{level}_body{slot}")
}

/// The bodies that are seen from `at`, by their slots.
pub fn seen(universe: &UniverseCatalog, at: &InGalaxy) -> BTreeMap<usize, Body> {
    let Some(Spot::In { system, at_mm }) = at.spot else {
        return BTreeMap::new();
    };
    let lean = crate::space_view::lean(at);
    let bodies = Body::all(universe, system, at_mm, at.galaxy_ms);
    let bodies = bodies.into_iter().flatten().enumerate().take(SLOTS);
    bodies
        .filter_map(|(slot, body)| Some((slot, body?.leaning(lean))))
        .collect()
}

/// A flat square of 2 by 2 metres, which is drawn with the picture `picture`.
fn square(name: String, picture: String) -> ModelIr {
    let mesh = MeshIr {
        node: 0,
        positions: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        uv1: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        uv2: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: Some(picture),
        lightmap: None,
        // It is blended over what is behind it (`surface::surface`).
        transparency_hint: 2,
        skinned: false,
        shadow: false,
        self_illum: [1.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    };
    let node = NodeIr {
        name: name.clone(),
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: false,
    };
    ModelIr {
        id: 0,
        name,
        supermodel: None,
        nodes: vec![node],
        meshes: vec![mesh],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// The models of all slots of the scene `level`, and their first pictures. The pictures are
/// those of the bodies that are seen from `at`.
pub fn models(
    level: &str,
    universe: &UniverseCatalog,
    at: Option<&InGalaxy>,
) -> (Vec<ModelIr>, Vec<(String, TextureIr)>) {
    let bodies = at.map_or_else(BTreeMap::new, |at| seen(universe, at));
    // A large planet takes a moment, so all of them are painted at once.
    let mut painted: BTreeMap<usize, TextureIr> = std::thread::scope(|scope| {
        let jobs = bodies.iter().map(|(slot, body)| {
            let paint = scope.spawn(|| body.picture(facing(body.way()), body.side()));
            (*slot, paint)
        });
        let jobs: Vec<_> = jobs.collect();
        jobs.into_iter()
            .filter_map(|(slot, job)| Some((slot, job.join().ok()?)))
            .collect()
    });
    (0..SLOTS)
        .map(|slot| {
            let picture = picture_name(level, slot);
            let image = painted.remove(&slot).unwrap_or_else(Body::nothing);
            (
                square(model_name(level, slot), picture.clone()),
                (picture, image),
            )
        })
        .unzip()
}

/// How a picture in the direction `way` is turned. Its right side is along X, its top along Y,
/// and Z points to the camera.
fn facing(way: Vec3) -> Quat {
    let up = if way.z.abs() < 0.98 { Vec3::Z } else { Vec3::X };
    let right = way.cross(up).normalize();
    Quat::from_mat3(&Mat3::from_cols(right, right.cross(way), -way))
}

/// A picture that a slot has.
#[derive(Clone)]
struct Pictured {
    /// The body as it was painted.
    body: Body,
    turn: Quat,
}

impl Pictured {
    fn new(body: Body) -> Self {
        let turn = facing(body.way());
        Self { body, turn }
    }

    /// The turn of the picture when the body is seen in the direction `way`. The picture goes
    /// the shortest way there.
    fn turned_to(&self, way: Vec3) -> Quat {
        (Quat::from_rotation_arc(self.body.way(), way) * self.turn).normalize()
    }

    /// How wrong the picture is for `body`, in parts of what is allowed. 1 is too much.
    fn wrong(&self, body: &Body) -> f32 {
        let arc = Quat::from_rotation_arc(self.body.way(), body.way());
        self.body.differs(body, arc) / WRONG
    }
}

/// A slot with a body.
struct Slot {
    pictured: Pictured,
    /// Where the player sees the body, and half of the width of its picture, as a tangent.
    way: Vec3,
    half: f32,
    distance: f64,
}

/// A picture to paint for a slot.
pub struct Order {
    slot: usize,
    next: Pictured,
}

/// A painted picture for a slot.
pub struct Picture {
    slot: usize,
    next: Pictured,
    image: TextureIr,
}

impl Order {
    pub fn paint(self) -> Picture {
        let Self { slot, next } = self;
        let image = next.body.picture(next.turn, next.body.side());
        Picture { slot, next, image }
    }
}

/// The bodies in the sky of the scene that is shown.
#[derive(Default)]
pub struct Bodies {
    slots: BTreeMap<usize, Slot>,
}

impl Bodies {
    /// The bodies of a scene as [`models`] painted them for `at`.
    pub fn as_spawned(universe: &UniverseCatalog, at: Option<&InGalaxy>) -> Self {
        let bodies = at.map_or_else(BTreeMap::new, |at| seen(universe, at));
        let slot = |(slot, body): (usize, Body)| (slot, Slot::new(Pictured::new(body)));
        Self {
            slots: bodies.into_iter().map(slot).collect(),
        }
    }

    /// Moves the bodies towards their places in `bodies`. `is_fast` is for a ship in a fast
    /// flight. `seconds` is the length of the frame.
    pub fn follow(&mut self, bodies: &BTreeMap<usize, Body>, is_fast: bool, seconds: f32) {
        (self.slots).retain(|slot, had| {
            (bodies.get(slot)).is_some_and(|body| body.id == had.pictured.body.id)
        });
        let ease = if is_fast { EASE_FAST } else { EASE };
        let share = 1.0 - (-seconds / ease).exp();
        for (slot, had) in &mut self.slots {
            let body = &bodies[slot];
            had.way = had.way.lerp(body.way(), share).normalize_or(body.way());
            had.half += (body.half() - had.half) * share;
            had.distance = body.distance;
        }
    }

    /// The picture that is needed most, if one is. A body without a picture comes first.
    pub fn order(&self, bodies: &BTreeMap<usize, Body>) -> Option<Order> {
        let wrong = |(slot, body): (&usize, &Body)| {
            let had = self.slots.get(slot);
            (
                *slot,
                had.map_or(f32::INFINITY, |had| had.pictured.wrong(body)),
            )
        };
        let worst = (bodies.iter().map(wrong)).max_by(|(_, one), (_, other)| one.total_cmp(other));
        let (slot, wrong) = worst?;
        let next = Pictured::new(bodies[&slot].clone());
        (wrong >= 1.0).then_some(Order { slot, next })
    }

    /// The pictures of all `bodies`, for a scene that is in another place now.
    pub fn orders(bodies: BTreeMap<usize, Body>) -> Vec<Order> {
        let order = |(slot, body)| Order {
            slot,
            next: Pictured::new(body),
        };
        bodies.into_iter().map(order).collect()
    }

    /// Takes a new picture. The answer is the picture with its name in the scene `level`.
    pub fn take(&mut self, level: &str, picture: Picture) -> (String, TextureIr) {
        let Picture { slot, next, image } = picture;
        let had = self.slots.get_mut(&slot);
        match had.filter(|had| had.pictured.body.id == next.body.id) {
            Some(had) => had.pictured = next,
            None => {
                self.slots.insert(slot, Slot::new(next));
            }
        }
        (picture_name(level, slot), image)
    }

    /// Where the models of the scene `level` are around the camera.
    pub fn places(&self, level: &str) -> BTreeMap<String, Transform> {
        let mut order: Vec<_> = self.slots.iter().collect();
        order.sort_by(|(_, one), (_, other)| one.distance.total_cmp(&other.distance));
        // The nearer body is drawn in front of the farther one.
        let step = (DEEP - NEAR) / SLOTS as f32;
        let place = |(rank, (slot, had)): (usize, (&usize, &Slot))| {
            let away = NEAR + step * rank as f32;
            let place = Transform {
                translation: had.way * away,
                rotation: had.pictured.turned_to(had.way),
                scale: Vec3::new(had.half * away, had.half * away, 1.0),
            };
            (model_name(level, *slot), place)
        };
        order.into_iter().enumerate().map(place).collect()
    }

    /// Which body is in which slot.
    pub fn ids(&self) -> BTreeMap<usize, InternId> {
        let id = |(slot, had): (&usize, &Slot)| (*slot, had.pictured.body.id);
        self.slots.iter().map(id).collect()
    }
}

impl Slot {
    fn new(pictured: Pictured) -> Self {
        let body = &pictured.body;
        Self {
            way: body.way(),
            half: body.half(),
            distance: body.distance,
            pictured,
        }
    }
}

#[cfg(feature = "probes")]
#[path = "space_bodies_probes.rs"]
pub mod probes;
