//! The suns, planets, moons, belts and stations in the sky of open space, and the ships that are
//! too far away for their models.
//!
//! The stars of the galaxy are painted on a box around the camera (`space_sky`). They stay where
//! they are as long as the ship is in one star system. A body moves over the sky and grows while a
//! ship flies to it. [`Bodies`] keeps where each one is, and `space_view` puts them into
//! [`SpaceSky`] in every frame. The crate `game_space` draws what is there. It works out each
//! pixel of a planet on the graphics card, so nothing is painted for a new place.
//!
//! Everything in the sky is drawn between the ships of the cell and the box of the stars. A body
//! stands there in its direction, and it is as much smaller as it is nearer. So it looks as it does
//! at its real distance, and its place has enough digits.
//!
//! A ship of the cell can be too far away for the camera, too ([`Far`]). Up to [`MODELS_M`] its
//! model stands at its place. Behind that, the model comes closer and shrinks by the same factor.
//! A ship that is seen smaller than [`TINY`] has no model. Then `game_space` draws a box with its
//! size, and at last a point of light.

use std::collections::BTreeMap;

use bevy::math::{Quat, Vec3};
use bevy::prelude::{Resource, SystemSet, Transform};
use sim::{InGalaxy, InternId, SimId};
use space_api::{Spot, UniverseCatalog};

use crate::active_scenes::RenderCell;
use crate::lights::GpuLight;
use crate::space_sky::{Body, Look};

/// How many bodies and far ships are drawn at most.
pub const MOST: usize = 96;

/// The model of a ship stands at its own place up to this distance from the camera, in metres.
/// The camera sees a little farther (`space_view::FAR`).
pub const MODELS_M: f32 = 18_000.0;

/// A ship that is seen smaller than this has no model. The number is the sine of half the angle.
/// On a screen with 1,080 lines such a ship is about 6 pixels long.
pub const TINY: f32 = 0.003;

/// How long a body takes to go most of the way to its new place, in seconds. The host tells the
/// place of a slow ship once in a minute. The place of a ship in a fast flight is in every
/// snapshot.
const EASE: f32 = 6.0;
const EASE_FAST: f32 = 0.08;

/// How each box of the stars is turned, by the name of its model. `game_render::sky_box` turns the
/// one of the shown cell, and `game_render::doorway_view` those behind the doorways.
#[derive(Resource, Default)]
pub struct SkyBodies(pub BTreeMap<String, Transform>);

/// A body in the sky as it is drawn now, along the axes of the game.
#[derive(Clone)]
pub struct Shown {
    pub id: InternId,
    pub look: Look,
}

/// What is in the sky around the camera. It is empty where no space is seen.
#[derive(Resource, Default)]
pub struct SpaceSky {
    /// Whether the camera sees space. Between the stars there are no bodies.
    pub is_space: bool,
    /// The nearest body comes first.
    pub bodies: Vec<Shown>,
    /// The way to the star that lights the place, and the colour of its light.
    pub star: Option<(Vec3, Vec3)>,
    /// What is seen through the windows of the ships behind the doorways. It is empty when the
    /// shown cell is in space, because such a ship is at the same place then.
    pub behind: Vec<SkyBehind>,
}

/// What is in the sky around the rooms of a ship behind a doorway. All directions are along the
/// axes of the shown cell.
pub struct SkyBehind {
    pub cell: RenderCell,
    /// The nearest body comes first. The station at which the ship is docked is not among them.
    pub bodies: Vec<Shown>,
    /// The same as in [`SpaceSky::star`].
    pub star: Option<(Vec3, Vec3)>,
    /// The star as a light of a scene. It has no strength at a place without a star.
    pub light: GpuLight,
}

/// A ship that is seen too small for its model.
#[derive(Clone, Debug, PartialEq)]
pub struct FarCraft {
    pub id: SimId,
    /// The record of the ship.
    pub class: InternId,
    /// The direction from the camera, along the axes of the game.
    pub way: Vec3,
    /// How far away it is, in radii of the ship.
    pub away: f32,
    pub rot: Quat,
    /// Half of its size along its own axes, in radii of the ship.
    pub half: Vec3,
}

/// The ships that are seen too small for their models. The nearest one comes first.
#[derive(Resource, Default)]
pub struct FarCrafts(pub Vec<FarCraft>);

/// The models of the ships are at their places, and [`FarCrafts`] is that of this frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShipsPlaced;

/// How a ship is drawn that is far away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Far {
    /// Its model has this share of its distance from the camera and of its size.
    Model(f32),
    /// It is seen too small for its model.
    Tiny,
}

impl Far {
    /// How a ship is drawn whose farthest corner is `radius` metres from its middle, when it is
    /// `distance` metres away.
    pub fn of(radius: f32, distance: f32) -> Self {
        if radius < distance * TINY {
            return Self::Tiny;
        }
        Self::Model(if distance > MODELS_M {
            MODELS_M / distance
        } else {
            1.0
        })
    }
}

/// The bodies that are seen from `at`.
pub fn seen(universe: &UniverseCatalog, at: &InGalaxy) -> Vec<Body> {
    let Some(Spot::In { system, at_mm }) = at.spot else {
        return Vec::new();
    };
    let lean = crate::space_view::lean(at);
    let bodies = Body::all(universe, system, at_mm, at.galaxy_ms);
    let leaning = |body: Body| Body {
        look: body.look.leaning(lean),
        ..body
    };
    bodies.into_iter().flatten().map(leaning).collect()
}

/// A body on its way to the place where it is now.
struct Moving {
    look: Look,
    /// How far away it is, in millimetres.
    distance: f64,
}

/// The bodies in the sky of a scene.
#[derive(Default)]
pub struct Bodies(BTreeMap<InternId, Moving>);

impl Bodies {
    /// Moves the bodies towards their places in `bodies`. A new body is at its place at once.
    /// `is_fast` is for a ship in a fast flight. `seconds` is the length of the frame.
    pub fn follow(&mut self, bodies: Vec<Body>, is_fast: bool, seconds: f32) {
        let ease = if is_fast { EASE_FAST } else { EASE };
        let share = 1.0 - (-seconds / ease).exp();
        let mut had = std::mem::take(&mut self.0);
        for Body { id, distance, look } in bodies {
            let look = match had.remove(&id) {
                None => look,
                Some(had) => {
                    let ((from, near), (to, far)) = (had.look.place(), look.place());
                    let way = from.lerp(to, share).normalize_or(to);
                    // A point of light has no size, so a planet that was one begins with its own.
                    let near = if had.look.is_point() { far } else { near };
                    // The distance changes by the same factor in each frame, so a planet grows
                    // evenly.
                    look.placed(way, near * (far / near).powf(share))
                }
            };
            self.0.insert(id, Moving { look, distance });
        }
    }

    /// Turns all bodies by `turn` at once. Their cell has other axes now, and the stars turn at once
    /// too.
    pub fn lean(&mut self, turn: Quat) {
        for body in self.0.values_mut() {
            body.look = body.look.clone().leaning(turn);
        }
    }

    /// The bodies for a viewer who is turned by `turn`. The nearest one comes first.
    pub fn shown(&self, turn: Quat) -> Vec<Shown> {
        self.list(turn, |_| true)
    }

    /// The same without the stations that are so near that a ship there sees their hulls.
    pub fn without_near_stations(&self, turn: Quat) -> Vec<Shown> {
        self.list(turn, |body| {
            let is_near = body.distance <= f64::from(MODELS_M) * 1e3;
            !(is_near && matches!(body.look, Look::Station { .. }))
        })
    }

    fn list(&self, turn: Quat, is_seen: impl Fn(&Moving) -> bool) -> Vec<Shown> {
        let seen = self.0.iter().filter(|(_, body)| is_seen(body));
        let mut order: Vec<_> = seen.collect();
        order.sort_by(|(_, one), (_, other)| one.distance.total_cmp(&other.distance));
        let shown = |(id, body): (&InternId, &Moving)| Shown {
            id: *id,
            look: body.look.clone().leaning(turn),
        };
        order.into_iter().map(shown).collect()
    }
}

#[cfg(feature = "probes")]
#[path = "space_bodies_probes.rs"]
pub mod probes;
