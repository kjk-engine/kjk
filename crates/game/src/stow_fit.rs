//! Lays a pistol on the thigh and a rifle or a blade on the back against what
//! a dressed body wears there (`Rests`).
//!
//! `weapons::Stow::place` says where the bodies of KOTOR carry these weapons.
//! Those bodies are all about as wide as each other. A hero body
//! (`crate::remade`) can be slim or wide, and it can wear a thick armor or a
//! robe, so a fixed place would leave the weapon in the air or sink it into
//! the clothes. Here the outer surface of the dressed body in its rest pose is
//! kept as a map of heights, once for each body. A weapon is moved out or in,
//! and tilted a little, until it lies on that surface.
//!
//! The hips move against the upper back as a person moves, so the lower end of
//! a weapon on the back then follows the clothes (`follow`).
//!
//! A hilt on the belt is fitted and swings in its own way (`crate::hilt_stow`).
//! It is moved out where the clothes still reach it (`stand_off`).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use asset_odyssey::model::{Matrix, ModelIr};
use bevy::prelude::*;
use loose_wear::hilt::clothes::{Clothes, Part};
use loose_wear::hilt::stand_off as beside_hilt;

use crate::hilt_stow::{BodySkin, HipRig};
use crate::scene::to_mat4;
use crate::weapons::{Stow, stow_nodes};

mod clothes;
mod follow;
mod stand_off;
pub use clothes::ClothesMount;
pub use follow::Follow;
pub use stand_off::StandOff;

/// The side of a cell of a map of heights, in metres.
const CELL: f32 = 0.005;

/// The part of the body that a map covers, in the space of the node that the
/// place is measured from: how far to both sides, how far down and how far up,
/// in metres.
const THIGH: (f32, f32, f32) = (0.20, 0.55, 0.20);
const BACK: (f32, f32, f32) = (0.40, 0.40, 0.75);

/// The back as `Follow` keeps it. It reaches down to the feet. The lower end of a
/// sword meets the thighs when a person sits, and the lower end of a staff meets
/// the feet when a person kneels.
const BACK_PART: Part = Part {
    out: Vec3::NEG_Y,
    across: Vec3::X,
    size: (BACK.0, 1.30, BACK.2),
    cell: 0.02,
    around: Some((0.0, 0.03)),
};

/// A weapon may sink this far into the clothes, in metres. It then touches them
/// along a line and does not float on a single point.
const SUNK_BY: f32 = 0.002;

/// How far a weapon may move in and out from its place on the bodies of KOTOR,
/// in metres. The upper back of a slim woman lies up to 10 cm further in than
/// that place.
const SHIFT: (f32, f32) = (-0.12, 0.20);

/// The tilts that are tried, in degrees. A positive tilt brings the lower end
/// of the weapon nearer to the body.
const TILTS: [f32; 13] = [
    -10.0, -8.0, -6.0, -4.0, -2.0, 0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0,
];

/// A degree of tilt must bring the weapon this much nearer to the body on
/// average, in metres. Otherwise the weapon keeps its angle.
const TILT_COSTS: f32 = 0.0003;

/// The side of the cells that thin out the points of a weapon, in metres.
const OUTLINE_CELL: f32 = 0.015;

/// Points along the edge from `from` to `to`, close enough for `outline`. The
/// ends are left out.
pub fn along(from: Vec3, to: Vec3) -> impl Iterator<Item = Vec3> {
    let steps = (from.distance(to) / OUTLINE_CELL).ceil().max(1.0) as usize;
    (1..steps).map(move |step| from.lerp(to, step as f32 / steps as f32))
}

/// The points of `points` that lie outermost, for `Rests::laid`. A remade weapon
/// has many thousand points. In each small cube only those stay that lie
/// farthest along an axis.
pub fn outline(points: impl Iterator<Item = Vec3>) -> Vec<Vec3> {
    let mut cells: BTreeMap<[i32; 3], [Vec3; 6]> = BTreeMap::new();
    for point in points {
        let cell = (point / OUTLINE_CELL).floor().to_array().map(|x| x as i32);
        let most = cells.entry(cell).or_insert([point; 6]);
        for axis in 0..3 {
            if point[axis] < most[axis * 2][axis] {
                most[axis * 2] = point;
            }
            if point[axis] > most[axis * 2 + 1][axis] {
                most[axis * 2 + 1] = point;
            }
        }
    }
    let mut out: Vec<Vec3> = cells.into_values().flatten().collect();
    out.sort_by(|a, b| {
        a.x.total_cmp(&b.x)
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
    });
    out.dedup();
    out
}

/// How far the outer surface of a body stands out over a flat grid.
#[derive(Debug, Clone, PartialEq)]
struct Heights {
    /// The way out of the body, and the way across it. The grid's other way is
    /// up. All of them are in the space of the map.
    out: Vec3,
    across: Vec3,
    /// The lowest corner of the grid, across and up.
    low: Vec2,
    size: [usize; 2],
    /// Below every surface where the body has none.
    heights: Vec<f32>,
}

impl Heights {
    fn new(
        triangles: impl Iterator<Item = [Vec3; 3]>,
        (out, across): (Vec3, Vec3),
        (side, down, up): (f32, f32, f32),
    ) -> Self {
        let cells = |length: f32| (length / CELL).ceil() as usize;
        let mut map = Self {
            out,
            across,
            low: Vec2::new(-side, -down),
            size: [cells(side * 2.0), cells(down + up)],
            heights: Vec::new(),
        };
        map.heights = vec![f32::NEG_INFINITY; map.size[0] * map.size[1]];
        for corners in triangles {
            map.add(corners);
        }
        map
    }

    /// Where `point` is on the grid, in cells, and how far out it lies.
    fn on(&self, point: Vec3) -> (Vec2, f32) {
        let at = Vec2::new(point.dot(self.across), point.z) - self.low;
        (at / CELL, point.dot(self.out))
    }

    fn raise(&mut self, at: Vec2, height: f32) {
        let inside = |axis: usize| at[axis] >= 0.0 && (at[axis] as usize) < self.size[axis];
        if height > 0.0 && inside(0) && inside(1) {
            let cell = &mut self.heights[at.y as usize * self.size[0] + at.x as usize];
            *cell = cell.max(height);
        }
    }

    fn add(&mut self, corners: [Vec3; 3]) {
        let [a, b, c] = corners.map(|corner| self.on(corner));
        for (at, height) in [a, b, c] {
            self.raise(at, height);
        }
        let low = a.0.min(b.0).min(c.0).floor().max(Vec2::ZERO);
        let most = Vec2::new(self.size[0] as f32, self.size[1] as f32) - 1.0;
        let high = a.0.max(b.0).max(c.0).ceil().min(most);
        let area = (b.0 - a.0).perp_dot(c.0 - a.0);
        if area.abs() < 1e-9 || low.x > high.x || low.y > high.y {
            return;
        }
        for y in low.y as usize..=high.y as usize {
            for x in low.x as usize..=high.x as usize {
                let middle = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let v = (middle - a.0).perp_dot(c.0 - a.0) / area;
                let w = (b.0 - a.0).perp_dot(middle - a.0) / area;
                if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
                    self.raise(middle, a.1 * (1.0 - v - w) + b.1 * v + c.1 * w);
                }
            }
        }
    }

    /// How far the surface under `point` lies above it, in metres. None where
    /// the body has no surface.
    fn over(&self, point: Vec3) -> Option<f32> {
        let (at, height) = self.on(point);
        if at.x < 0.0 || at.y < 0.0 || at.x as usize >= self.size[0] {
            return None;
        }
        let surface = *(self.heights).get(at.y as usize * self.size[0] + at.x as usize)?;
        surface.is_finite().then_some(surface - height)
    }

    /// `place` moved out or in, and tilted, so that a weapon with the outline
    /// `points` lies on the surface. None when it does not lie over the body.
    fn laid(&self, place: Transform, points: &[Vec3]) -> Option<Transform> {
        // The outline as its place turns it, about the place itself.
        let points: Vec<Vec3> = (points.iter())
            .map(|point| place.rotation * (*point * place.scale))
            .collect();
        let tilted = |degrees: f32| {
            // About the way across, with the lower end toward the body.
            let axis = Vec3::Z.cross(self.out).normalize_or_zero();
            Quat::from_axis_angle(axis, degrees.to_radians())
        };
        let mut best: Option<(f32, f32, Quat)> = None;
        for degrees in TILTS {
            let turn = tilted(degrees);
            let (mut most, mut sum, mut count) = (f32::NEG_INFINITY, 0.0, 0.0);
            for point in &points {
                if let Some(over) = self.over(place.translation + turn * *point) {
                    most = most.max(over);
                    sum += over;
                    count += 1.0;
                }
            }
            if count == 0.0 {
                continue;
            }
            // On average the weapon then stands this far off.
            let stands = most - sum / count + degrees.abs() * TILT_COSTS;
            if best.is_none_or(|(least, ..)| stands < least) {
                best = Some((stands, most - SUNK_BY, turn));
            }
        }
        let (_, shift, turn) = best?;
        Some(Transform {
            translation: place.translation + self.out * shift.clamp(SHIFT.0, SHIFT.1),
            rotation: (turn * place.rotation).normalize(),
            ..place
        })
    }
}

/// The surface of a dressed body where it carries weapons.
#[derive(Debug, Clone, PartialEq)]
pub struct Rests {
    thighs: [Option<Rest>; 2],
    /// For a weapon over the right shoulder, over the left one, or in the
    /// middle.
    back: Option<Rest>,
    /// The clothes on the back, and on the right and the left hip, as they move
    /// with the body.
    backing: Option<Clothes>,
    hips: [Option<Clothes>; 2],
}

#[derive(Debug, Clone, PartialEq)]
struct Rest {
    heights: Heights,
    /// Takes the space of the node that carries the weapon into the space of
    /// the map.
    into: Mat4,
}

/// The places `worlds` of the nodes of `ir` in the rest pose, but with both legs
/// straight down, as in a person who stands. The rest pose has spread legs.
fn standing(ir: &ModelIr, worlds: &[Matrix]) -> Vec<Matrix> {
    let place = |node: usize| to_mat4(&worlds[node]).w_axis.truncate();
    let mut turns: Vec<Mat4> = vec![Mat4::IDENTITY; worlds.len()];
    for (node, own) in ir.nodes.iter().enumerate() {
        let thigh = Stow::Thigh
            .nodes()
            .contains(&own.name.to_ascii_lowercase().as_str());
        let mut below = (0..worlds.len()).filter(|&other| ir.nodes[other].parent == Some(node));
        if thigh && let Some(first) = below.next() {
            let far = |other: usize| place(other).distance(place(node));
            let knee = below.fold(first, |a, b| if far(b) > far(a) { b } else { a });
            let along = (place(knee) - place(node)).normalize_or(Vec3::NEG_Z);
            let turn = Quat::from_rotation_arc(along, Vec3::NEG_Z);
            turns[node] = Mat4::from_translation(place(node))
                * Mat4::from_quat(turn)
                * Mat4::from_translation(-place(node));
        } else if let Some(parent) = own.parent {
            turns[node] = turns[parent];
        }
    }
    (worlds.iter().zip(turns))
        .map(|(world, turn)| (turn * to_mat4(world)).transpose().to_cols_array_2d())
        .collect()
}

/// The bodies measured so far, by the names of their models. They stay for as
/// long as the game runs, as `hilt_stow::HipRig` does.
static KNOWN: Mutex<BTreeMap<String, &'static Rests>> = Mutex::new(BTreeMap::new());

impl Rests {
    /// The rests of the dressed body `ir`, measured once. None for any other
    /// body, which carries its weapons at the fixed places.
    pub fn cached(ir: &ModelIr) -> Option<&'static Self> {
        crate::remade::of(&ir.name)?;
        let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(rests) = known().get(&ir.name).copied() {
            return Some(rests);
        }
        let rests: &'static Self = Box::leak(Box::new(Self::of(ir)));
        Some(*known().entry(ir.name.clone()).or_insert(rests))
    }

    pub(crate) fn of(ir: &ModelIr) -> Self {
        let worlds: Vec<Matrix> = ir.nodes.iter().map(|node| node.world).collect();
        let body = BodySkin::new(ir);
        let poses = [worlds.clone(), standing(ir, &worlds)].map(|worlds| {
            let skin = body.surface(&worlds);
            (worlds, skin)
        });
        let rest = |stow: Stow, side: usize, (out, across), size| {
            let from = ir.node_index(stow.nodes()[side])?;
            let (on, _) = stow_nodes(ir, false, stow)[side]?;
            // The clothes at the hip stand out farther over a thigh that hangs
            // straight down, so a pistol lies on those of both poses.
            let count = if stow == Stow::Thigh { 2 } else { 1 };
            let triangles = poses[..count].iter().flat_map(|(worlds, skin)| {
                let to = to_mat4(&worlds[from]).inverse();
                (skin.triangles().iter())
                    .map(move |corners| corners.map(|corner| to.transform_point3(corner)))
            });
            let to = to_mat4(&worlds[from]).inverse();
            Some(Rest {
                heights: Heights::new(triangles, (out, across), size),
                into: to * to_mat4(&ir.nodes[on].world),
            })
        };
        let back = rest(Stow::Back, 0, (BACK_PART.out, BACK_PART.across), BACK);
        let (points, parents) = (body.bound(), ir.nodes.iter().map(|node| node.parent));
        let parents: Vec<_> = parents.collect();
        let backing = back.as_ref().and_then(|back| {
            let (on, _) = stow_nodes(ir, false, Stow::Back)[0]?;
            let to_map = back.into * to_mat4(&ir.nodes[on].world).inverse();
            Clothes::new(&parents, &points, on, (to_map, back.into), BACK_PART)
        });
        let rig = HipRig::cached(ir);
        let mut points = points;
        if rig.is_some() {
            points.extend(body.bound_inside(beside_hilt::CELL));
        }
        let hips = [0, 1].map(|side| {
            let rig = rig?;
            let pelvis = to_mat4(&ir.nodes[rig.pelvis].world);
            beside_hilt::clothes(rig, side, &parents, &points, pelvis)
        });
        Self {
            thighs: [
                rest(Stow::Thigh, 0, (Vec3::X, Vec3::Y), THIGH),
                rest(Stow::Thigh, 1, (Vec3::NEG_X, Vec3::Y), THIGH),
            ],
            back,
            backing,
            hips,
        }
    }

    /// The back of a body whose nodes are `nodes`, for `Follow`.
    pub fn mount(&'static self, nodes: &[Entity]) -> Option<ClothesMount> {
        ClothesMount::of(self.backing.as_ref()?, nodes)
    }

    /// The right or the left hip of a body whose nodes are `nodes`, for
    /// `StandOff`.
    pub fn hip(&'static self, side: usize, nodes: &[Entity]) -> Option<ClothesMount> {
        ClothesMount::of(self.hips[side].as_ref()?, nodes)
    }

    /// The place under its node of a weapon with the outline `points`, which
    /// the bodies of KOTOR carry at `place`. The weapon then lies on the
    /// clothes of this body.
    pub fn laid(&self, stow: Stow, side: usize, place: Transform, points: &[Vec3]) -> Transform {
        let rest = match stow {
            Stow::Hip => &None,
            Stow::Thigh => &self.thighs[side],
            Stow::Back | Stow::Staff => &self.back,
        };
        let Some(rest) = rest else {
            return place;
        };
        let at = Transform::from_matrix(rest.into * place.to_matrix());
        match rest.heights.laid(at, points) {
            Some(laid) => Transform {
                scale: place.scale,
                ..Transform::from_matrix(rest.into.inverse() * laid.to_matrix())
            },
            None => place,
        }
    }
}

/// Checks of how a weapon is laid against a surface, with a flat box as the
/// weapon and a wall as the clothes.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    // A wall that stands out by `far` metres at the height 0, and by `lean`
    // metres more for each metre up.
    let wall = |far: f32, lean: f32| {
        let corner = |x: f32, z: f32| Vec3::new(x, -(far + lean * z), z);
        let (a, b) = (corner(-0.5, -0.5), corner(0.5, -0.5));
        let (c, d) = (corner(0.5, 0.8), corner(-0.5, 0.8));
        Heights::new(
            [[a, b, c], [a, c, d]].into_iter(),
            (Vec3::NEG_Y, Vec3::X),
            BACK,
        )
    };
    let weapon: Vec<Vec3> = [-0.03, 0.03]
        .into_iter()
        .flat_map(|x| [-0.02, 0.02].map(|y| (x, y)))
        .flat_map(|(x, y)| [-0.25, 0.0, 0.25].map(|z| Vec3::new(x, y, z)))
        .collect();
    let start = Transform::from_xyz(0.0, -0.05, 0.0);
    // How far the box moved out, how far it tilted, and the least and the most
    // that its lower and its upper end stand off the wall.
    let lay = |far: f32, lean: f32| {
        let laid = wall(far, lean).laid(start, &weapon)?;
        let ends = [-0.25, 0.25].map(|z| {
            let at = laid.transform_point(Vec3::new(0.0, 0.02, z));
            -at.y - (far + lean * at.z)
        });
        let tilt = laid.rotation.angle_between(start.rotation).to_degrees();
        Some((start.translation.y - laid.translation.y, tilt, ends))
    };
    let flat = lay(0.10, 0.0);
    let leaning = lay(0.10, 0.14);
    let far = lay(0.50, 0.0);
    let aside = wall(0.10, 0.0).laid(Transform::from_xyz(3.0, 0.0, 0.0), &weapon);
    vec![
        (
            "a_weapon_moves_out_onto_the_clothes",
            check(
                flat.is_some_and(|(out, tilt, ends)| {
                    (out - 0.068).abs() < 1e-3
                        && tilt < 0.1
                        && ends.iter().all(|gap| (gap + SUNK_BY).abs() < 1e-3)
                }),
                format!("moved, degrees, gaps at the ends: {flat:?}"),
            ),
        ),
        (
            "a_weapon_leans_as_the_clothes_do",
            check(
                leaning.is_some_and(|(_, tilt, ends)| {
                    (tilt - 8.0).abs() < 0.1 && ends.iter().all(|gap| gap.abs() < 0.004)
                }),
                format!("on a wall that leans by 8 degrees: {leaning:?}"),
            ),
        ),
        (
            "a_weapon_moves_no_farther_than_it_may",
            check(
                far.is_some_and(|(out, ..)| (out - SHIFT.1).abs() < 1e-4) && aside.is_none(),
                format!("a wall 50 cm away: {far:?}, no wall: {aside:?}"),
            ),
        ),
        (
            "a_weapon_on_the_back_follows_the_hips",
            follow::follows_the_hips(),
        ),
        ("a_hilt_stands_off_the_clothes", stand_off::stands_off()),
    ]
}
