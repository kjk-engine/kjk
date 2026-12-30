//! Which points the camera sees through a doorway into another cell.
//!
//! Two cells are drawn in one picture while a doorway leads from one to the other. Each point of
//! them is drawn only when the player can see it there. The test is the same for every point. The
//! line from the camera to the point either goes through the opening of the doorway or it does
//! not.
//!
//! - While the camera is in the shown cell, a point of the other cell is drawn when that line goes
//!   through the opening. A point of the shown cell is drawn when it does not.
//! - The camera can already be in the other cell while the character is still in the shown one. Then
//!   both rules are turned round. So the picture stays the same while the camera goes through the
//!   opening.
//!
//! The shaders work this out for each pixel ([`Cut`], `odyssey_doorway.wesl`). The renderer works
//! out for each mesh whether anything of it can be seen ([`Opening::shows_box`]).
//!
//! The test makes a surface slower to draw. So the renderer leaves it out for walls of the shown
//! cell that have nothing behind the opening ([`Walls`]), and while the opening is not in the
//! picture ([`Opening::is_in_picture`]).

use std::collections::BTreeMap;

use bevy::math::{Affine3A, DVec3};
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;

use crate::doorways::SeenDoorway;
use crate::scene::{
    CellRootXform, RenderOrigin, game_to_bevy, local_triangles, placement, to_bevy_exact,
};
use crate::viewer::LoadedScene;

/// The most openings that one cell is cut at (`odyssey_doorway.wesl`'s `OPENINGS`).
pub const OPENINGS: usize = 4;

/// The opening is this much larger for the test on each side, in metres. The edge of what is cut
/// away is then behind the frame of the door, where nobody sees it.
const OUTSET_M: f32 = 0.01;

/// Somebody who walks through a doorway can be this far behind the opening before the game counts
/// them as being in the other cell, in metres.
pub const THRESHOLD_M: f32 = 1.5;

/// A person in the doorway is wider than the way they walk, in metres.
const PERSON_M: f32 = 0.4;

/// The hull of a ship can stand so far out of an opening in it, in metres. The hull of a docked ship
/// is then in the doorway of the other one.
const HULL_M: f32 = 0.3;

/// The passage behind an opening can be a little wider than the opening, in metres. The hull is left
/// out in the gap as well.
const HULL_GAP_M: f32 = 0.05;

/// A point that is nearer to the camera than this, along the way through the opening, counts as being
/// this far from it, in metres. Nothing is divided by 0 then.
const AHEAD_M: f32 = 1.0e-4;

/// An opening counts as being in the picture up to this many times the width and the height of the
/// picture. A change of the field of view can come one frame later than the picture.
const AROUND_PICTURE: f32 = 1.15;

/// A triangle of a wall is behind the opening when a corner is more than this behind it, in metres.
const BEHIND_M: f32 = 0.001;

/// The triangles of a model are looked at one by one only when at most so many are behind the
/// opening.
const MOST_TRIANGLES: usize = 4_000;

/// The opening of a doorway in the drawn world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// From the drawn world to the opening. The first axis goes into the other cell, the second
    /// one to the side, and the third one up.
    pub from_world: Affine3A,
    /// Half of its width and half of its height, in metres.
    pub half: Vec2,
}

impl Opening {
    /// The opening of `doorway`, drawn with the origin `origin`.
    pub fn of(doorway: &SeenDoorway, origin: Option<&RenderOrigin>) -> Self {
        let turn = Mat3::from_quat(game_to_bevy()) * Mat3::from(doorway.at.matrix3);
        let middle = to_bevy_exact(Vec3::from(doorway.at.translation).as_dvec3(), origin);
        Self {
            from_world: Affine3A::from_mat3_translation(turn, middle).inverse(),
            half: doorway.half + OUTSET_M,
        }
    }

    /// Its middle in the drawn world.
    pub fn middle(&self) -> Vec3 {
        self.from_world.inverse().translation.into()
    }

    /// How far `at` is from the nearest point of the opening, in metres.
    pub fn distance(&self, at: Vec3) -> f32 {
        let at = self.from_world.transform_point3(at);
        let beside = (at.yz().abs() - self.half).max(Vec2::ZERO);
        Vec3::new(at.x, beside.x, beside.y).length()
    }

    /// Whether the line from `from` to `to` goes through the opening, in either direction.
    pub fn is_crossed(&self, from: Vec3, to: Vec3) -> bool {
        let from = self.from_world.transform_point3(from);
        let to = self.from_world.transform_point3(to);
        if from.x * to.x >= 0.0 {
            return false;
        }
        let at = from.yz().lerp(to.yz(), from.x / (from.x - to.x));
        at.abs().cmple(self.half).all()
    }

    /// Whether the camera at `eye` is in the other cell while the character is at `character` in
    /// the shown one. It is there when the line between them goes through the opening. The
    /// character can be a little behind the opening already ([`THRESHOLD_M`]) and still count as in
    /// front of it.
    pub fn is_passed(&self, character: Vec3, eye: Vec3) -> bool {
        let mut stands = self.from_world.transform_point3(character);
        let is_in_doorway = (stands.yz().abs() - self.half).max_element() < PERSON_M;
        if (0.0..THRESHOLD_M).contains(&stands.x) && is_in_doorway {
            stands.x = -OUTSET_M;
        }
        stands.x < 0.0 && self.is_crossed(self.from_world.inverse().transform_point3(stands), eye)
    }

    /// Whether the camera at `eye` can see through the opening, from the shown cell into the other
    /// one or, when it `is_passed`, back. An opening does nothing for a camera on its wrong side,
    /// such as one that looks at it from inside of the wall.
    pub fn faces(&self, eye: Vec3, is_passed: bool) -> bool {
        let ahead = self.from_world.transform_point3(eye).x;
        if is_passed { ahead > 0.0 } else { ahead < 0.0 }
    }

    /// Whether the camera at `eye` may see a part of a box through the opening. The box has its
    /// middle and its half axes in the drawn world. The answer can be yes for a box that is just
    /// beside the edge.
    pub fn shows_box(&self, eye: Vec3, middle: Vec3, half_axes: [Vec3; 3]) -> bool {
        self.shows_from(0.0, eye, middle, half_axes)
    }

    /// The same for a box around a part of a ship's hull. A part that stands out of the opening
    /// towards the camera counts as well, because it is left out with the rest (`Cut::for_hulls`).
    pub fn shows_hull(&self, eye: Vec3, middle: Vec3, half_axes: [Vec3; 3]) -> bool {
        let wider = Self {
            half: self.half + HULL_GAP_M,
            ..*self
        };
        wider.shows_from(HULL_M, eye, middle, half_axes) || wider.reaches_into(middle, half_axes)
    }

    /// Whether a part of the box is in the doorway, at most [`HULL_M`] before or behind the
    /// opening. The answer can be yes for a box that is just beside it.
    fn reaches_into(&self, middle: Vec3, half_axes: [Vec3; 3]) -> bool {
        let middle = self.from_world.transform_point3(middle).abs();
        let reach: Vec3 = (half_axes.iter())
            .map(|axis| self.from_world.transform_vector3(*axis).abs())
            .sum();
        let half = Vec3::new(HULL_M, self.half.x, self.half.y);
        (middle - reach).cmple(half).all()
    }

    /// Whether a part of the box is seen through the opening and is at most `before` metres before
    /// it.
    fn shows_from(&self, before: f32, eye: Vec3, middle: Vec3, half_axes: [Vec3; 3]) -> bool {
        let eye = self.from_world.transform_point3(eye);
        let middle = self.from_world.transform_point3(middle);
        let axes = half_axes.map(|axis| self.from_world.transform_vector3(axis));
        let mut sides = self.sides(eye);
        // The first one is the plane of the opening.
        sides[0].1 -= sides[0].0 * before;
        !sides.into_iter().any(|(normal, on)| {
            let reach: f32 = axes.iter().map(|axis| normal.dot(*axis).abs()).sum();
            normal.dot(middle - on) < -reach
        })
    }

    /// The five planes around everything that is seen through the opening. `eye` is the camera
    /// along the axes of the opening, and so are the planes. Each has a direction to its inner side
    /// and a point on it.
    fn sides(&self, eye: Vec3) -> [(Vec3, Vec3); 5] {
        let ahead = if eye.x < 0.0 { 1.0 } else { -1.0 };
        let depth = eye.x.abs();
        // It goes through the eye and through the edge at `half` along `side`. The inner side is
        // that of the middle of the opening.
        let edge =
            |side: Vec3, half: f32, at: f32| (Vec3::X * ahead * (half - at) - side * depth, eye);
        [
            (Vec3::X * ahead, Vec3::ZERO),
            edge(Vec3::Y, self.half.x, eye.y),
            edge(Vec3::NEG_Y, self.half.x, -eye.y),
            edge(Vec3::Z, self.half.y, eye.z),
            edge(Vec3::NEG_Z, self.half.y, -eye.z),
        ]
    }

    /// Whether a part of the opening may be in the picture of a camera. `clip_from_world` is how the
    /// camera makes its picture. The answer can be yes for an opening that is just outside of it.
    pub fn is_in_picture(&self, clip_from_world: &Mat4) -> bool {
        let at = self.from_world.inverse();
        let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)].map(|(y, z)| {
            let corner = Vec3::new(0.0, y * self.half.x, z * self.half.y);
            *clip_from_world * at.transform_point3(corner).extend(1.0)
        });
        // The opening is out of the picture when all its corners are beyond the same side of it.
        let sides = [
            Vec4::new(1.0, 0.0, 0.0, AROUND_PICTURE),
            Vec4::new(-1.0, 0.0, 0.0, AROUND_PICTURE),
            Vec4::new(0.0, 1.0, 0.0, AROUND_PICTURE),
            Vec4::new(0.0, -1.0, 0.0, AROUND_PICTURE),
            Vec4::W,
        ];
        let is_beyond = |side: &Vec4| corners.iter().all(|corner| side.dot(*corner) < 0.0);
        !sides.iter().any(is_beyond)
    }
}

/// What the walls of the shown cell have behind an opening. The box around a wall often reaches
/// behind the opening, although no part of the wall is there.
pub struct Walls {
    /// The way from the opening to the shown cell ([`SeenDoorway::at`]).
    pub at: Affine3A,
    /// The models of the rooms by their number in the scene. Each has its triangles that are behind
    /// the opening, along the axes of the opening. A model that moves or that has too many of them
    /// is not here.
    models: BTreeMap<usize, Vec<[Vec3; 3]>>,
}

impl Walls {
    /// The walls of `scene` behind an opening. `at` leads from the opening to the places of the
    /// scene. The rooms of a ship are plain models of its scene.
    pub fn of(scene: &LoadedScene, at: Affine3A) -> Self {
        let from_scene = at.inverse();
        let behind = |model: usize| {
            let placed = scene.models.get(model)?;
            let is_still = !scene.own_fx.iter().any(|own| own.model == model)
                && placed.clip.is_none()
                && (placed.ir.meshes.iter())
                    .all(|mesh| mesh.skin.is_none() && mesh.dangly.is_none());
            if !is_still {
                return None;
            }
            let way = from_scene * Affine3A::from_mat4(placement(placed));
            let triangles: Vec<[Vec3; 3]> = (local_triangles(&placed.ir).into_iter())
                .map(|corners| corners.map(|corner| way.transform_point3(corner)))
                .filter(|corners| corners.iter().any(|corner| corner.x > BEHIND_M))
                .take(MOST_TRIANGLES + 1)
                .collect();
            (triangles.len() <= MOST_TRIANGLES).then_some((model, triangles))
        };
        let of_ship = (0..scene.models.len()).filter(|model| {
            let mut things = scene.instance_models.values();
            scene.windowed && !things.any(|thing| thing == model)
        });
        let rooms = scene.rooms.iter().filter_map(|room| room.model);
        Self {
            at,
            models: rooms.chain(of_ship).filter_map(behind).collect(),
        }
    }

    /// Whether the camera at `eye` may see a part of each model through `opening`. The camera is in
    /// front of the opening. A model that is not in the list may be seen.
    pub fn seen(&self, opening: &Opening, eye: Vec3) -> BTreeMap<usize, bool> {
        let sides = opening.sides(opening.from_world.transform_point3(eye));
        let is_seen = |corners: &[Vec3; 3]| {
            !(sides.iter())
                .any(|(normal, on)| corners.iter().all(|corner| normal.dot(*corner - *on) < 0.0))
        };
        let models = self.models.iter();
        models
            .map(|(model, triangles)| (*model, triangles.iter().any(is_seen)))
            .collect()
    }
}

/// Where the root of the cell behind `doorway` is in the world drawn with the origin `origin`.
pub fn root_through(doorway: &SeenDoorway, origin: Option<&RenderOrigin>) -> CellRootXform {
    let way = &doorway.way;
    let delta: [f64; 3] = std::array::from_fn(|axis| {
        way.delta_mm[axis] as f64 / 1e3 + f64::from(way.delta_um[axis]) / 1e6
    });
    let middle = DVec3::from_array(way.to.inverse().turn(delta));
    let turn = way.rotation().unit().map(|part| part as f32);
    let turn = Quat::from_array(turn).normalize();
    CellRootXform {
        translation: to_bevy_exact(middle, origin),
        frame_rotation: match way.turns() {
            true => game_to_bevy() * turn * game_to_bevy().inverse(),
            false => Quat::IDENTITY,
        },
    }
}

/// The half axes and the middle of a mesh's own box `aabb` in the drawn world.
pub fn box_of(aabb: &bevy::camera::primitives::Aabb, at: &GlobalTransform) -> (Vec3, [Vec3; 3]) {
    let affine = at.affine();
    let half = aabb.half_extents;
    let axes = [
        affine.matrix3.x_axis * half.x,
        affine.matrix3.y_axis * half.y,
        affine.matrix3.z_axis * half.z,
    ];
    let middle = affine.transform_point3a(aabb.center);
    (middle.into(), axes.map(Vec3::from))
}

/// An opening as the shaders read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct CutOpening {
    /// How a point of the drawn world becomes one of the opening. Each has the parts for one axis,
    /// and then what is added.
    to_x: Vec4,
    to_y: Vec4,
    to_z: Vec4,
    /// Half of its width and half of its height. Then how far before and behind the opening a point
    /// is always drawn, and how much wider than the opening that is. When the third number is less
    /// than 0, a point so far before the opening counts as behind it, and nothing is drawn where the
    /// opening is so much wider (`Cut::for_hulls`). Nothing is drawn in the doorway itself either.
    half: Vec4,
}

/// Where the points of a cell are drawn, as the shaders read it (`odyssey_doorway.wesl`).
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct Cut {
    openings: [CutOpening; OPENINGS],
    /// How many openings there are of which the line to a point has to go through one, and how many
    /// there are after them through which it must not go.
    counts: UVec4,
    /// How a point of the drawn world becomes one of the other cell, along the axes of Bevy.
    own_x: Vec4,
    own_y: Vec4,
    own_z: Vec4,
}

impl Default for Cut {
    /// Nothing is cut away.
    fn default() -> Self {
        let [own_x, own_y, own_z] = rows(&Affine3A::IDENTITY);
        Self {
            openings: [CutOpening::default(); OPENINGS],
            counts: UVec4::ZERO,
            own_x,
            own_y,
            own_z,
        }
    }
}

/// `way` as three rows, each with what is added behind it.
fn rows(way: &Affine3A) -> [Vec4; 3] {
    let turned = way.matrix3.transpose();
    let add = way.translation;
    [
        Vec3::from(turned.x_axis).extend(add.x),
        Vec3::from(turned.y_axis).extend(add.y),
        Vec3::from(turned.z_axis).extend(add.z),
    ]
}

impl Cut {
    /// A point is drawn when the line to it goes through one of `through` and through none of
    /// `not_through`. Without any `through`, only the second part counts.
    pub fn new(through: &[Opening], not_through: &[Opening]) -> Self {
        let mut cut = Self::default();
        let through = &through[..through.len().min(OPENINGS)];
        let not_through = &not_through[..not_through.len().min(OPENINGS - through.len())];
        for (slot, opening) in cut
            .openings
            .iter_mut()
            .zip(through.iter().chain(not_through))
        {
            let [to_x, to_y, to_z] = rows(&opening.from_world);
            *slot = CutOpening {
                to_x,
                to_y,
                to_z,
                half: opening.half.extend(0.0).extend(0.0),
            };
        }
        cut.counts = UVec4::new(through.len() as u32, not_through.len() as u32, 0, 0);
        cut
    }

    /// The same for people. Somebody who stands in the doorway is drawn whole, also when only a
    /// part of them is through it.
    pub fn for_people(mut self) -> Self {
        for opening in &mut self.openings {
            opening.half.z = THRESHOLD_M;
            opening.half.w = PERSON_M;
        }
        self
    }

    /// The same for the hulls of ships. What stands out of the opening is left out with the rest,
    /// also for a camera that sees it from the side, past the edge of the opening.
    pub fn for_hulls(mut self) -> Self {
        for opening in &mut self.openings {
            opening.half.z = -HULL_M;
            opening.half.w = HULL_GAP_M;
        }
        self
    }

    /// The same for a cell with places of its own. `own_from_world` leads from the drawn world to
    /// them.
    pub fn in_cell(mut self, own_from_world: &Affine3A) -> Self {
        [self.own_x, self.own_y, self.own_z] = rows(own_from_world);
        self
    }

    /// What the shaders work out for the point `at` and the camera at `eye`. The checks compare the
    /// pictures with it.
    pub fn draws(&self, eye: Vec3, at: Vec3) -> bool {
        let [through, not_through] = [self.counts.x as usize, self.counts.y as usize];
        let mut is_drawn = through == 0;
        for (nth, opening) in self.openings.iter().take(through + not_through).enumerate() {
            let to = |at: Vec3| {
                let at = at.extend(1.0);
                Vec3::new(
                    opening.to_x.dot(at),
                    opening.to_y.dot(at),
                    opening.to_z.dot(at),
                )
            };
            let (eye, at) = (to(eye), to(at));
            let (half, wider) = (opening.half.xy(), opening.half.w);
            if at.x.abs() < opening.half.z && at.yz().abs().cmple(half + wider).all() {
                return true;
            }
            // How far the point is behind the opening, as the camera sees it, and how far it is
            // from the camera in this direction. The camera sees no point through the opening that
            // is beside it or behind it.
            let behind = if eye.x < 0.0 { at.x } else { -at.x };
            let ahead = eye.x.abs() + behind;
            let share = eye.x.abs() / ahead.max(AHEAD_M);
            let through_at = eye.yz().lerp(at.yz(), share).abs();
            let is_through = |half: Vec2| ahead > 0.0 && through_at.cmple(half).all();
            let stands_out = (-opening.half.z).max(0.0);
            if nth < through {
                is_drawn |= behind > stands_out && is_through(half);
            } else {
                let gap = if stands_out > 0.0 { wider } else { 0.0 };
                let is_in_doorway =
                    at.x.abs() < stands_out && at.yz().abs().cmple(half + gap).all();
                is_drawn &= !is_in_doorway && !(behind > -stands_out && is_through(half + gap));
            }
        }
        is_drawn
    }
}

#[cfg(feature = "probes")]
pub mod probes;
