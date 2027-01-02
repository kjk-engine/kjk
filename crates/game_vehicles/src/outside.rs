//! The look of a vehicle that the games have no model of. It is made from the shapes in the field
//! `outside` of its record.
//!
//! All shapes of one colour are one mesh, so a large ship takes only a few draw calls. A shape that
//! does not glow has a texture with plates of slightly different brightness, because a wall of
//! 400 m in one colour gives no idea of its size.

use std::collections::BTreeMap;

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::{TextureFacts, TextureIr};
use bevy::math::Vec3;
use vehicle_api::records::{OuterShape, ShapeAxis, ShapeKind};
use vehicle_api::{VehicleDef, turned};

use crate::boxes;

/// The colour of a mesh, and whether it glows.
type Paint = ([u8; 3], bool);

/// How many flat sides a cylinder has. A small one has fewer.
const ROUND: usize = 24;
const ROUND_SMALL: usize = 12;
/// A cylinder that is less wide than this is a small one, in metres.
const SMALL_M: f32 = 2.0;
/// How wide the hole of a ring is, as a share of the ring.
const HOLE: f32 = 0.8;

/// The length of the whole texture of plates on a vehicle, as a share of the longest side of the
/// vehicle, and its least and its greatest length in metres.
const PLATES_SHARE: f32 = 1.0 / 12.0;
const PLATES_M: [f32; 2] = [4.0, 60.0];
/// How many texels the texture of plates has on each side, and how many of them a row of plates.
const SIDE: usize = 128;
const ROW: usize = 16;
/// The lengths of plates in texels.
const LONG: [usize; 4] = [16, 24, 32, 40];
/// How bright the darkest and the brightest plate are, and a gap between two plates.
const BRIGHT: [f32; 2] = [0.88, 1.04];
const GAP: f32 = 0.68;

fn paint_of(shape: &OuterShape) -> Paint {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    (shape.color.map(byte), shape.glows)
}

fn texture_name((colour, glows): Paint) -> String {
    let [red, green, blue] = colour;
    match glows {
        true => boxes::paint_name(colour),
        false => format!("kjk_plates_{red:02x}{green:02x}{blue:02x}"),
    }
}

/// The meshes of the outside of `vehicle`. There are none when its record has no shapes.
pub fn meshes(vehicle: &VehicleDef) -> Vec<MeshIr> {
    let (least, most) = vehicle.bounds;
    let size = Vec3::from_array(most) - Vec3::from_array(least);
    let [short, long] = PLATES_M;
    let plates_m = (size.max_element() * PLATES_SHARE).clamp(short, long);
    let mut meshes: BTreeMap<Paint, MeshIr> = BTreeMap::new();
    for shape in &vehicle.record.outside {
        let paint = paint_of(shape);
        let mesh = meshes.entry(paint).or_insert_with(|| mesh_of(paint));
        for corners in faces(shape) {
            add(mesh, &corners, plates_m);
            if shape.both_sides {
                let other: Vec<Vec3> = (corners.iter().rev())
                    .map(|corner| *corner * Vec3::new(1.0, -1.0, 1.0))
                    .collect();
                add(mesh, &other, plates_m);
            }
        }
    }
    meshes.into_values().collect()
}

fn mesh_of(paint: Paint) -> MeshIr {
    let (colour, glows) = paint;
    let nothing = (Vec::new(), Vec::new(), Vec::new());
    let mesh = boxes::mesh_of(nothing, Vec::new(), texture_name(paint));
    if !glows {
        return MeshIr {
            shadow: true,
            ..mesh
        };
    }
    MeshIr {
        self_illum: colour.map(|part| f32::from(part) / 255.0),
        ambient: [0.0; 3],
        diffuse: [0.0; 3],
        ..mesh
    }
}

/// The textures of [`meshes`], by their names.
pub fn textures(vehicle: &VehicleDef) -> BTreeMap<String, TextureIr> {
    let paints = vehicle.record.outside.iter().map(paint_of);
    let texture = |paint: Paint| match paint {
        (colour, true) => boxes::paint(colour),
        (colour, false) => (texture_name(paint), plates(colour)),
    };
    paints.map(texture).collect()
}

/// The sides of `shape` in metres of the vehicle. The corners of a side go around it to the left,
/// as seen from outside.
fn faces(shape: &OuterShape) -> Vec<Vec<Vec3>> {
    let half = Vec3::from_array(shape.half);
    let turn = turned(shape.turn_deg);
    let [wide, high] = shape.front;
    // A place on the shape. Each number of `share` goes from -1 to 1.
    let place = |share: Vec3| {
        let ahead = (share.x + 1.0) * 0.5;
        let narrow = Vec3::new(1.0, 1.0 + (wide - 1.0) * ahead, 1.0 + (high - 1.0) * ahead);
        let own = share * half * narrow;
        Vec3::from_array(shape.at) + Vec3::from_array(turn.turn_f32(own.to_array()))
    };
    let mut faces = Vec::new();
    if shape.kind == ShapeKind::Box {
        for axis in 0..3 {
            let (one, other) = (Vec3::AXES[(axis + 1) % 3], Vec3::AXES[(axis + 2) % 3]);
            for side in [1.0, -1.0_f32] {
                let out = Vec3::AXES[axis] * side;
                let around = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
                // The other side is seen from behind, so its corners go around the other way.
                faces.push(
                    around
                        .map(|(a, b)| place(out + one * a * side + other * b))
                        .to_vec(),
                );
            }
        }
        return faces;
    }
    let axis = match shape.along {
        ShapeAxis::X => 0,
        ShapeAxis::Y => 1,
        ShapeAxis::Z => 2,
    };
    let (one, other) = ((axis + 1) % 3, (axis + 2) % 3);
    let sides = match half[one].max(half[other]) < SMALL_M {
        true => ROUND_SMALL,
        false => ROUND,
    };
    let edge = |nth: usize, end: f32, share: f32| {
        let angle = std::f32::consts::TAU * (nth % sides) as f32 / sides as f32;
        place(
            Vec3::AXES[axis] * end
                + (Vec3::AXES[one] * angle.cos() + Vec3::AXES[other] * angle.sin()) * share,
        )
    };
    for nth in 0..sides {
        let next = nth + 1;
        faces.push(vec![
            edge(nth, -1.0, 1.0),
            edge(next, -1.0, 1.0),
            edge(next, 1.0, 1.0),
            edge(nth, 1.0, 1.0),
        ]);
        if shape.kind == ShapeKind::Ring {
            // The inner side of the ring, and its two ends.
            faces.push(vec![
                edge(next, -1.0, HOLE),
                edge(nth, -1.0, HOLE),
                edge(nth, 1.0, HOLE),
                edge(next, 1.0, HOLE),
            ]);
            for (end, first, last) in [(1.0, HOLE, 1.0), (-1.0, 1.0, HOLE)] {
                faces.push(vec![
                    edge(nth, end, first),
                    edge(nth, end, last),
                    edge(next, end, last),
                    edge(next, end, first),
                ]);
            }
        }
    }
    if shape.kind == ShapeKind::Cylinder {
        faces.push((0..sides).map(|nth| edge(nth, 1.0, 1.0)).collect());
        faces.push((0..sides).rev().map(|nth| edge(nth, -1.0, 1.0)).collect());
    }
    faces
}

/// Adds one side to `mesh`. A side without an area is left out, such as the front of a wedge that
/// ends in an edge.
fn add(mesh: &mut MeshIr, corners: &[Vec3], plates_m: f32) {
    // Newell's way also works when two corners are at the same place.
    let next = corners.iter().cycle().skip(1);
    let normal: Vec3 = (corners.iter().zip(next))
        .map(|(own, next)| own.cross(*next))
        .sum();
    let Some(normal) = normal.try_normalize() else {
        return;
    };
    // The plates of two sides that lie in one plane fit together.
    let along = match normal.x.abs() < 0.9 {
        true => Vec3::X.reject_from_normalized(normal),
        false => Vec3::Y.reject_from_normalized(normal),
    };
    let along = along.normalize_or(Vec3::X);
    let up = normal.cross(along);
    let first = mesh.positions.len() as u32;
    for corner in corners {
        mesh.positions.push(corner.to_array());
        mesh.normals.push(normal.to_array());
        mesh.uv1
            .push([along, up].map(|axis| axis.dot(*corner) / plates_m));
    }
    for corner in 2..corners.len() as u32 {
        (mesh.indices).extend([first, first + corner - 1, first + corner]);
    }
}

/// A number from 0 to 1 that is always the same for `nth`.
fn chance(nth: usize) -> f32 {
    let mixed = (nth as u32 + 1)
        .wrapping_mul(0x9e37_79b9)
        .rotate_left(13)
        .wrapping_mul(0x85eb_ca6b);
    (mixed >> 24) as f32 / 255.0
}

/// The texture of a hull in `colour`: rows of plates with narrow dark gaps. It has all smaller
/// sizes too, so that the gaps do not flicker on a ship that is far away.
fn plates(colour: [u8; 3]) -> TextureIr {
    let mut bright = vec![0.0_f32; SIDE * SIDE];
    for row in 0..SIDE / ROW {
        let (mut from, mut nth) = (0, row * SIDE);
        while from < SIDE {
            let long = LONG[(chance(nth) * (LONG.len() - 1) as f32).round() as usize];
            // A last plate that would be very short belongs to the one before.
            let to = match from + long + LONG[0] > SIDE {
                true => SIDE,
                false => from + long,
            };
            let [dark, light] = BRIGHT;
            let own = dark + (light - dark) * chance(nth + 7);
            for y in row * ROW..(row + 1) * ROW {
                for x in from..to {
                    let is_gap = x == from || y == row * ROW;
                    bright[y * SIDE + x] = if is_gap { GAP } else { own };
                }
            }
            (from, nth) = (to, nth + 1);
        }
    }
    let texels = |bright: &[f32]| -> Vec<u8> {
        let of = |bright: &f32| {
            let [red, green, blue] =
                colour.map(|part| (f32::from(part) * bright).round().min(255.0) as u8);
            [red, green, blue, 255]
        };
        bright.iter().flat_map(of).collect()
    };
    let mut side = SIDE;
    let mut mips = vec![texels(&bright)];
    while side > 1 {
        let half = side / 2;
        bright = (0..half * half)
            .map(|nth| {
                let (x, y) = (nth % half * 2, nth / half * 2);
                let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
                four.iter().map(|(x, y)| bright[y * side + x]).sum::<f32>() / 4.0
            })
            .collect();
        side = half;
        mips.push(texels(&bright));
    }
    TextureIr {
        mips,
        ..boxes::texture_of([SIDE as u32; 2], Vec::new(), TextureFacts::default())
    }
}

/// Checks of the outside of ships (`kjk sim probes`, group "outside of ships").
#[cfg(feature = "probes")]
pub mod probes {
    use super::*;
    use sim::probe::{Checks, check};

    fn shape(kind: ShapeKind, front: [f32; 2]) -> OuterShape {
        OuterShape {
            at: [3.0, 2.0, 1.0],
            half: [2.0, 1.5, 1.0],
            kind,
            along: ShapeAxis::X,
            front,
            turn_deg: [30.0, 0.0, 0.0],
            color: [0.5; 3],
            glows: false,
            both_sides: false,
        }
    }

    /// Every side looks away from the middle of its shape, and a shape has no holes.
    fn closed() -> Result<String, String> {
        let mut said = Vec::new();
        for (name, kind, front) in [
            ("box", ShapeKind::Box, [1.0, 1.0]),
            ("wedge", ShapeKind::Box, [0.4, 0.0]),
            ("cone", ShapeKind::Cylinder, [0.2, 0.2]),
        ] {
            let shape = shape(kind, front);
            let mut mesh = mesh_of(paint_of(&shape));
            for corners in faces(&shape) {
                add(&mut mesh, &corners, 4.0);
            }
            let at = |corner: u32| Vec3::from_array(mesh.positions[corner as usize]);
            let middle = Vec3::from_array(shape.at);
            let triangles = mesh.indices.as_chunks::<3>().0;
            // The space inside of a closed mesh is the sum of the pyramids on its triangles.
            let pyramids = triangles.iter().map(|[a, b, c]| {
                let [a, b, c] = [a, b, c].map(|corner| at(*corner) - middle);
                a.cross(b).dot(c) / 6.0
            });
            let whole: f32 = pyramids.sum();
            // The same without the turn, cut into thin slices along the X axis.
            let slices = 1_000;
            let slice = |nth: usize| {
                let ahead = (nth as f32 + 0.5) / slices as f32;
                let part = |front: f32| 1.0 + (front - 1.0) * ahead;
                let area = 4.0 * shape.half[1] * shape.half[2] * part(front[0]) * part(front[1]);
                let round = match kind {
                    ShapeKind::Box => 1.0,
                    _ => std::f32::consts::FRAC_PI_4,
                };
                area * round * shape.half[0] * 2.0 / slices as f32
            };
            let wanted: f32 = (0..slices).map(slice).sum();
            // Twelve flat sides are a little less than a circle.
            if (whole - wanted).abs() > wanted * 0.06 {
                return Err(format!(
                    "the {name} holds {whole:.2} cubic metres and not {wanted:.2}"
                ));
            }
            said.push(format!("{name} {whole:.2}"));
        }
        check(
            true,
            format!("the shapes hold {} cubic metres", said.join(", ")),
        )
    }

    /// The outsides of the ships are about as large as their hulls, which are what shots meet.
    fn fits() -> Result<String, String> {
        let games = vehicle_fixtures::of_both_games()?;
        let (mut ships, mut largest) = (BTreeMap::new(), (0.0_f32, String::new()));
        let all = games.iter().flat_map(|catalog| catalog.vehicles());
        for vehicle in all.filter(|own| !own.record.outside.is_empty()) {
            let (least, most) = vehicle.bounds;
            let (least, most) = (Vec3::from_array(least), Vec3::from_array(most));
            let meshes = meshes(vehicle);
            let places = meshes.iter().flat_map(|mesh| &mesh.positions);
            let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
            for place in places.map(|place| Vec3::from_array(*place)) {
                (low, high) = (low.min(place), high.max(place));
            }
            let apart = (low - least).abs().max((high - most).abs());
            let share = (apart / (most - least)).max_element();
            ships.insert(vehicle.id, meshes.len());
            if share > largest.0 {
                largest = (share, vehicle.name.clone());
            }
        }
        check(
            ships.len() == 17 && largest.0 < 0.05 && ships.values().all(|meshes| *meshes <= 10),
            format!(
                "{} ships and stations have an outside of shapes, and each has at most {} meshes. The one that differs the most from its hull is {} with {:.1}% of its size",
                ships.len(),
                ships.values().max().unwrap_or(&0),
                largest.1,
                largest.0 * 100.0
            ),
        )
    }

    /// The probe group `outside of ships`.
    pub fn probes() -> Checks {
        vec![
            ("shapes without holes", closed()),
            ("ships look as large as they are", fits()),
        ]
    }
}
