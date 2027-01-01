//! The rooms of a ship as a model: the walls, the furniture and the light of the lamps.
//!
//! The record of a ship becomes one list of boxes and shapes (`vehicle_api::Inside`). This
//! module makes the faces of a model from them. No face is made for the side of a wall that
//! looks out of the rooms.
//!
//! The lamps do not move, so their light is worked out once, when the model is made. Each face
//! has a small part of a lightmap. For each texel the module adds up the light of the lamps near
//! by that no wall and no piece of furniture is in front of. Corners get less of the light that
//! comes from everywhere. The colour of a face is in the lightmap too, so all walls share one
//! picture, and all furniture shares another one.

use std::collections::BTreeMap;

use asset_odyssey::model::{MeshIr, ModelIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::{Affine3A, Quat, Vec2, Vec3};
use bevy::prelude::Component;
use vehicle_api::records::{RoomBox, ShapeAxis, ShapeKind};
use vehicle_api::{Inside, Piece, PlacedShape};

use crate::course;

/// The picture of the walls, the floors and the ceilings. It shows plates of 1 by 1 metres.
const PLATES: &str = "kjk_ship_plates";
/// The picture of the furniture, which has one shade everywhere.
const PLAIN: &str = "kjk_ship_plain";
/// The width and the height of the picture with the plates in texels. It shows 2 by 2 plates.
const PLATES_SIDE: u32 = 128;
/// The width and the height of the plain picture.
const PLAIN_SIDE: u32 = 4;
/// How bright the pictures are, from 0 to 255.
const BRIGHT: u8 = 240;

/// The colour of a wall that has none in the record.
const WALL: [f32; 3] = [0.82, 0.84, 0.9];
/// The colour of a window that has none in the record.
const GLASS: [f32; 3] = [0.55, 0.7, 0.8];
/// How much of what is behind it a window hides.
const GLASS_HIDES: f32 = 0.08;
/// The name of the model with the shutters of all windows.
pub const SHUTTERS: &str = "ship_inside_shutters";
/// The root of a model with the name [`SHUTTERS`]. The shutters are open while it is hidden.
#[derive(Component)]
pub struct Shutters;
/// The colour of the shutters.
const SHUTTER: [f32; 3] = [0.3, 0.32, 0.36];
/// A shutter goes this far around the glass on each side, in metres.
const SHUTTER_OVER_M: f32 = 0.02;
/// The name of the model with one half of a door in front of another cell.
pub const DOOR_LEAF: &str = "ship_door_leaf";
/// The name of the model with the parts of a ship that are behind its ports.
const BEHIND_PORTS: &str = "ship_behind_ports";
/// A side of a wall is behind a port when a corner is more than this behind it, in metres.
const BEHIND_PORT_M: f32 = 0.001;
/// Half the thickness of such a door, in metres.
const DOOR_M: f32 = 0.05;
/// The edges of the door stick out of it on each side by so much, in metres.
const DOOR_EDGE_OUT_M: f32 = 0.02;
/// How wide the edges of the door are, in metres.
const DOOR_EDGE_M: f32 = 0.07;
/// The colour of such a door. The doors of the airlocks look like it.
const DOOR: [f32; 3] = [0.85, 0.5, 0.16];
/// The colour of the frames around the doorways.
const FRAME: [f32; 3] = [0.3, 0.31, 0.35];

/// The light that comes from everywhere, as a share of full light.
const EVEN: Vec3 = Vec3::new(0.3, 0.3, 0.32);
/// How bright a lamp of the usual size with `light = 1.0` is.
const LAMP: f32 = 2.6;
/// The size of the shining side of such a lamp, in square metres.
const LAMP_M2: f32 = 0.22;
/// A lamp lights nothing that is further away than this, in metres.
const LAMP_REACH_M: f32 = 14.0;
/// How far below the middle of the shining shape its light starts, in metres.
const BELOW_M: f32 = 0.05;
/// What is nearer than this to a face takes some of its even light, in metres.
const NEAR_M: f32 = 1.2;
/// How much of the even light is left in the deepest corner.
const IN_CORNER: f32 = 0.35;
/// How many texels a metre of a wall has.
const TEXELS_A_M: f32 = 4.0;
/// A side of a face that is shorter than this has only one texel, in metres.
const SHORT_M: f32 = 0.3;
/// The most texels along one side of a face.
const MOST_TEXELS: u32 = 510;
/// The width of the lightmap in texels, and its greatest height.
const MAP_SIDE: [u32; 2] = [1024, 4096];
/// How far from its face the light of a texel is measured, and how far from the edge of the
/// face, in metres. So a wall beside the face does not count as something in front of it.
const OFF_M: [f32; 2] = [0.02, 0.03];

/// The directions in which something near takes even light. The third number goes away from the
/// face.
const AROUND: [[f32; 3]; 9] = [
    [0.0, 0.0, 1.0],
    [0.64, 0.0, 0.77],
    [-0.64, 0.0, 0.77],
    [0.0, 0.64, 0.77],
    [0.0, -0.64, 0.77],
    [0.68, 0.68, 0.28],
    [-0.68, 0.68, 0.28],
    [0.68, -0.68, 0.28],
    [-0.68, -0.68, 0.28],
];

/// What a face is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    Plates,
    Plain,
    Glow,
}

/// One flat side of something.
struct Face {
    corners: Vec<Vec3>,
    normal: Vec3,
    paint: Paint,
    color: [f32; 3],
    /// The piece of furniture that it belongs to.
    piece: Option<usize>,
}

/// A box that keeps light away.
struct Blocks {
    from: Vec3,
    to: Vec3,
    piece: Option<usize>,
}

struct Lamp {
    at: Vec3,
    light: Vec3,
}

/// The part of the lightmap that belongs to a face.
#[derive(Debug, Clone, Copy, Default)]
struct Chart {
    at: [u32; 2],
    size: [u32; 2],
    /// The two directions along the face, from its first corner.
    axes: [Vec3; 2],
    /// Where the face starts and how long it is in these directions, in metres.
    start: Vec2,
    long: Vec2,
}

/// The rooms of the ship `name` as a model, with its pictures. Every ship has a lightmap of its
/// own.
pub fn model(name: &str, inside: &Inside) -> (ModelIr, BTreeMap<String, TextureIr>) {
    let ([rooms, _], pictures) = split_at_ports(name, inside, &[]);
    (rooms, pictures)
}

/// The same in two models. The second one has each side with a corner behind one of `ports`, such
/// as the walls of an airlock. A port leads from its opening to the ship, and its first axis goes
/// out of the ship. Only the second model has to be cut while a player looks through a port into
/// another ship (`doorway_cut::Walls`). It has no meshes when nothing is behind the ports.
pub fn split_at_ports(
    name: &str,
    inside: &Inside,
    ports: &[Affine3A],
) -> ([ModelIr; 2], BTreeMap<String, TextureIr>) {
    let to_ports: Vec<Affine3A> = ports.iter().map(Affine3A::inverse).collect();
    let is_behind = |corners: &[Vec3]| {
        let mut all = to_ports.iter().flat_map(|port| {
            let corners = corners.iter();
            corners.map(|corner| port.transform_point3(*corner).x)
        });
        all.any(|behind| behind > BEHIND_PORT_M)
    };
    let faces = faces(inside);
    let light = format!("kjk_ship_light_{name}");
    let lit: Vec<&Face> = (faces.iter())
        .filter(|face| face.paint != Paint::Glow)
        .collect();
    let (charts, height) = charts(&lit);
    let picture = lightmap(inside, &lit, &charts, height);
    let models = [("ship_inside", false), (BEHIND_PORTS, true)].map(|(name, behind)| {
        let mut meshes: Vec<MeshIr> = [(Paint::Plates, PLATES), (Paint::Plain, PLAIN)]
            .into_iter()
            .map(|(paint, texture)| {
                let mut mesh = MeshIr {
                    lightmap: Some(light.clone()),
                    ambient: [0.0; 3],
                    // The star shines in through the windows (`exterior_sun`).
                    diffuse: [1.0; 3],
                    shadow: true,
                    ..course::mesh(texture)
                };
                for (face, chart) in lit.iter().zip(&charts) {
                    if face.paint == paint && is_behind(&face.corners) == behind {
                        add(&mut mesh, face, Some((chart, height)));
                    }
                }
                mesh
            })
            .collect();
        let mut glows: BTreeMap<[u32; 3], MeshIr> = BTreeMap::new();
        for face in faces.iter().filter(|face| face.paint == Paint::Glow) {
            if is_behind(&face.corners) != behind {
                continue;
            }
            let mesh = glows.entry(face.color.map(f32::to_bits));
            let mesh = mesh.or_insert_with(|| MeshIr {
                self_illum: face.color,
                ambient: [0.0; 3],
                diffuse: [0.0; 3],
                ..course::mesh(PLAIN)
            });
            add(mesh, face, None);
        }
        meshes.extend(glows.into_values());
        let windows = inside.windows.iter().filter(|window| {
            let corners = [window.from, window.to].map(Vec3::from_array);
            is_behind(&corners) == behind
        });
        meshes.extend(windows.map(|window| {
            let color = window.color.unwrap_or(GLASS);
            let mut mesh = MeshIr {
                self_illum: color.map(|part| part * 0.5),
                ambient: [0.0; 3],
                diffuse: [0.0; 3],
                alpha: GLASS_HIDES,
                ..course::mesh(PLAIN)
            };
            for face in of_box(window, Paint::Plain, color) {
                add(&mut mesh, &face, None);
            }
            mesh
        }));
        if behind {
            meshes.retain(|mesh| !mesh.positions.is_empty());
        }
        course::model_of(name, meshes)
    });
    let pictures = [
        (PLATES.to_string(), plates()),
        (PLAIN.to_string(), plain()),
        (light, picture),
    ];
    (models, pictures.into_iter().collect())
}

/// The way from the port of a ship at `at` to the ship, in metres.
pub fn of_port(at: &sim::craft::RigidState) -> Affine3A {
    let turn = Quat::from_array(at.rot.unit().map(|part| part as f32));
    let middle = Vec3::from_array(at.pos.metres_f32());
    Affine3A::from_rotation_translation(turn.normalize(), middle)
}

/// The shutters of all windows, which are closed while the ship is on the ground.
pub fn shutters(inside: &Inside) -> ModelIr {
    let mut mesh = MeshIr {
        ambient: SHUTTER,
        diffuse: [0.0; 3],
        shadow: true,
        ..course::mesh(PLATES)
    };
    for window in &inside.windows {
        let shutter = RoomBox {
            from: window.from.map(|at| at - SHUTTER_OVER_M),
            to: window.to.map(|at| at + SHUTTER_OVER_M),
            color: None,
        };
        for face in of_box(&shutter, Paint::Plates, SHUTTER) {
            add(&mut mesh, &face, None);
        }
    }
    course::model_of(SHUTTERS, vec![mesh])
}

/// One half of a sliding door for an opening with half the width and half the height `half`, and
/// its pictures. The first axis goes through the opening. The door closes at the second
/// coordinate 0, and the side of the opening is at `half.x`.
pub fn door_leaf(half: Vec2) -> (ModelIr, BTreeMap<String, TextureIr>) {
    let part = |[from_y, to_y]: [f32; 2], [from_z, to_z]: [f32; 2], thick: f32| RoomBox {
        from: [-thick, from_y, from_z],
        to: [thick, to_y, to_z],
        color: None,
    };
    let edge = DOOR_EDGE_M.min(half.x * 0.5).min(half.y * 0.5);
    let out = DOOR_M + DOOR_EDGE_OUT_M;
    let whole = [-half.y, half.y];
    let edges = [
        part([0.0, edge], whole, out),
        part([edge, half.x], [half.y - edge, half.y], out),
        part([edge, half.x], [-edge * 0.5, edge * 0.5], out),
        part([edge, half.x], [-half.y, edge - half.y], out),
    ];
    let mesh_of = |boxes: &[RoomBox], color: [f32; 3]| {
        let mut mesh = MeshIr {
            ambient: color,
            diffuse: color,
            shadow: true,
            ..course::mesh(PLAIN)
        };
        let faces = boxes
            .iter()
            .flat_map(|part| of_box(part, Paint::Plain, color));
        for face in faces {
            add(&mut mesh, &face, None);
        }
        mesh
    };
    let plate = part([edge, half.x], whole, DOOR_M);
    let meshes = vec![mesh_of(&[plate], DOOR), mesh_of(&edges, FRAME)];
    (
        course::model_of(DOOR_LEAF, meshes),
        BTreeMap::from([(PLAIN.to_string(), plain())]),
    )
}

fn picture(side: [u32; 2], texels: Vec<u8>) -> TextureIr {
    TextureIr {
        width: side[0],
        height: side[1],
        encoding: Encoding::Rgba8,
        mips: vec![texels],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// Plates with a dark gap between them.
fn plates() -> TextureIr {
    let edge = |at: u32| {
        let at = at % (PLATES_SIDE / 2);
        at.min(PLATES_SIDE / 2 - 1 - at)
    };
    let texels = (0..PLATES_SIDE).flat_map(|y| (0..PLATES_SIDE).map(move |x| (x, y)));
    let texels = texels.flat_map(|(x, y)| {
        let grey = match edge(x).min(edge(y)) {
            0 => BRIGHT / 2,
            1 => BRIGHT - BRIGHT / 8,
            _ => BRIGHT,
        };
        [grey, grey, grey, 255]
    });
    picture([PLATES_SIDE; 2], texels.collect())
}

fn plain() -> TextureIr {
    let texel = [BRIGHT, BRIGHT, BRIGHT, 255];
    let count = (PLAIN_SIDE * PLAIN_SIDE) as usize;
    picture([PLAIN_SIDE; 2], texel.repeat(count))
}

/// Adds `face` to `mesh`. `chart` is its part of the lightmap, which is so many texels high.
fn add(mesh: &mut MeshIr, face: &Face, chart: Option<(&Chart, u32)>) {
    let base = mesh.positions.len() as u32;
    let away = face.normal.abs();
    let axes = if away.z >= away.x.max(away.y) {
        [0, 1]
    } else if away.x >= away.y {
        [1, 2]
    } else {
        [0, 2]
    };
    for corner in &face.corners {
        mesh.positions.push(corner.to_array());
        mesh.normals.push(face.normal.to_array());
        // The picture has 2 by 2 plates, so it repeats every 2 metres.
        mesh.uv1.push(axes.map(|axis| corner[axis] * 0.5));
        if let Some((chart, height)) = chart {
            mesh.uv2.push(chart.of(*corner, height));
        }
    }
    for nth in 1..face.corners.len() as u32 - 1 {
        mesh.indices.extend([base, base + nth, base + nth + 1]);
    }
}

/// Every side of the rooms and of the furniture that somebody can see.
fn faces(inside: &Inside) -> Vec<Face> {
    let mut faces = Vec::new();
    for wall in &inside.walls {
        let color = wall.color.unwrap_or(WALL);
        let sides = of_box(wall, Paint::Plates, color);
        faces.extend(sides.into_iter().filter(|side| is_seen(inside, side)));
    }
    for frame in &inside.frames {
        let frame = RoomBox {
            from: frame.from,
            to: frame.to,
            color: None,
        };
        let sides = of_box(&frame, Paint::Plain, FRAME);
        faces.extend(sides.into_iter().filter(|side| is_seen(inside, side)));
    }
    for (nth, piece) in inside.furniture.iter().enumerate() {
        for shape in &piece.shapes {
            of_shape(shape, nth, &mut faces);
        }
    }
    faces
}

/// Whether any part of `face` looks into a room.
fn is_seen(inside: &Inside, face: &Face) -> bool {
    if inside.air.is_empty() {
        return true;
    }
    let (low, high) = around(
        face.corners
            .iter()
            .map(|corner| *corner + face.normal * 0.01),
    );
    inside.air.iter().any(|air| {
        let (from, to) = (Vec3::from_array(air.from), Vec3::from_array(air.to));
        from.cmple(high - 0.001).all() && to.cmpge(low + 0.001).all()
    })
}

/// The corners of the box around `points`.
fn around(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::MAX, Vec3::MIN), |(low, high), point| {
        (low.min(point), high.max(point))
    })
}

/// The six sides of a box. The corners of a side go around it to the left, as seen from outside.
fn of_box(one: &RoomBox, paint: Paint, color: [f32; 3]) -> Vec<Face> {
    let (from, to) = (Vec3::from_array(one.from), Vec3::from_array(one.to));
    let mut faces = Vec::new();
    box_at(
        (from + to) / 2.0,
        (to - from) / 2.0,
        Quat::IDENTITY,
        |corners, normal| {
            faces.push(Face {
                corners,
                normal,
                paint,
                color,
                piece: None,
            });
        },
    );
    faces
}

/// The sides of a box with the middle `at`, half the size `half` and the turn `turn`.
fn box_at(at: Vec3, half: Vec3, turn: Quat, mut add: impl FnMut(Vec<Vec3>, Vec3)) {
    for axis in 0..3 {
        let (one, other) = ((axis + 1) % 3, (axis + 2) % 3);
        for side in [1.0, -1.0_f32] {
            let corner = |a: f32, b: f32| {
                let mut place = Vec3::ZERO;
                place[axis] = side * half[axis];
                place[one] = a * half[one];
                place[other] = b * half[other];
                at + turn * place
            };
            let mut corners = vec![
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            if side < 0.0 {
                corners.reverse();
            }
            let mut normal = Vec3::ZERO;
            normal[axis] = side;
            add(corners, turn * normal);
        }
    }
}

/// Adds the sides of `shape`, which belongs to the piece of furniture `piece`.
fn of_shape(shape: &PlacedShape, piece: usize, faces: &mut Vec<Face>) {
    let at = Vec3::from_array(shape.at);
    let half = Vec3::from_array(shape.half);
    let turn = Quat::from_rotation_z(shape.facing_deg.to_radians())
        * Quat::from_rotation_y(shape.pitch_deg.to_radians());
    let paint = if shape.glows {
        Paint::Glow
    } else {
        Paint::Plain
    };
    let mut add = |corners: Vec<Vec3>, normal: Vec3| {
        faces.push(Face {
            corners,
            normal,
            paint,
            color: shape.color,
            piece: Some(piece),
        });
    };
    if shape.kind == ShapeKind::Box {
        box_at(at, half, turn, add);
        return;
    }
    let axis = match shape.along {
        ShapeAxis::X => 0,
        ShapeAxis::Y => 1,
        ShapeAxis::Z => 2,
    };
    let (one, other) = ((axis + 1) % 3, (axis + 2) % 3);
    let sides = if half[one].max(half[other]) < 0.25 {
        10
    } else {
        20
    };
    // A place on the edge, as a share of the size of the shape.
    let edge = |nth: usize, end: f32, share: f32| {
        let angle = std::f32::consts::TAU * (nth % sides) as f32 / sides as f32;
        let mut place = Vec3::ZERO;
        place[axis] = end * half[axis];
        place[one] = angle.cos() * half[one] * share;
        place[other] = angle.sin() * half[other] * share;
        at + turn * place
    };
    let end_way = |end: f32| {
        let mut way = Vec3::ZERO;
        way[axis] = end;
        turn * way
    };
    for nth in 0..sides {
        let corners = vec![
            edge(nth, -1.0, 1.0),
            edge(nth + 1, -1.0, 1.0),
            edge(nth + 1, 1.0, 1.0),
            edge(nth, 1.0, 1.0),
        ];
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        add(corners, normal.normalize_or_zero());
    }
    for end in [1.0, -1.0_f32] {
        let mut cap = |mut corners: Vec<Vec3>| {
            if end < 0.0 {
                corners.reverse();
            }
            add(corners, end_way(end));
        };
        if shape.kind == ShapeKind::Cylinder {
            cap((0..sides).map(|nth| edge(nth, end, 1.0)).collect());
        } else {
            const HOLE: f32 = 0.93;
            for nth in 0..sides {
                cap(vec![
                    edge(nth, end, HOLE),
                    edge(nth, end, 1.0),
                    edge(nth + 1, end, 1.0),
                    edge(nth + 1, end, HOLE),
                ]);
            }
        }
    }
}

impl Chart {
    fn of_face(face: &Face, texels_a_m: f32) -> Self {
        let along = (face.corners[1] - face.corners[0]).normalize_or(Vec3::X);
        let axes = [along, face.normal.cross(along)];
        let first = face.corners[0];
        let (mut low, mut high) = (Vec2::ZERO, Vec2::ZERO);
        for corner in &face.corners {
            let at = Vec2::from_array(axes.map(|axis| axis.dot(*corner - first)));
            (low, high) = (low.min(at), high.max(at));
        }
        let long = high - low;
        let size = long.to_array().map(|long| match long < SHORT_M {
            true => 1,
            false => ((long * texels_a_m) as u32 + 2).min(MOST_TEXELS),
        });
        Self {
            at: [0; 2],
            size,
            axes,
            start: low + Vec2::from_array(axes.map(|axis| axis.dot(first))),
            long,
        }
    }

    /// Where `corner` is on the lightmap.
    fn of(&self, corner: Vec3, height: u32) -> [f32; 2] {
        let at = |axis: usize, side: u32| {
            let share =
                (self.axes[axis].dot(corner) - self.start[axis]) / self.long[axis].max(0.001);
            let texels = self.at[axis] as f32 + 0.5 + share * (self.size[axis] - 1) as f32;
            texels / side as f32
        };
        [at(0, MAP_SIDE[0]), at(1, height)]
    }

    /// The place on the face that the texel shows.
    fn place(&self, face: &Face, texel: [u32; 2]) -> Vec3 {
        let [off, edge] = OFF_M;
        let mut place = face.normal * (face.normal.dot(face.corners[0]) + off);
        for (axis, texel) in texel.into_iter().enumerate() {
            let (long, size) = (self.long[axis], self.size[axis]);
            let along = match size {
                1 => long / 2.0,
                _ => long * texel as f32 / (size - 1) as f32,
            };
            let edge = edge.min(long / 4.0);
            place += self.axes[axis] * (self.start[axis] + along.clamp(edge, long - edge));
        }
        place
    }
}

/// The part of the lightmap for each face, and the height of the lightmap. There is one free
/// texel around each part.
fn charts(faces: &[&Face]) -> (Vec<Chart>, u32) {
    let [width, most_height] = MAP_SIDE;
    let mut texels_a_m = TEXELS_A_M;
    loop {
        let mut charts: Vec<Chart> = (faces.iter())
            .map(|face| Chart::of_face(face, texels_a_m))
            .collect();
        let mut order: Vec<usize> = (0..charts.len()).collect();
        order.sort_by_key(|nth| std::cmp::Reverse(charts[*nth].size[1]));
        let (mut x, mut y, mut row) = (0, 0, 0);
        for nth in order {
            let [wide, high] = charts[nth].size.map(|size| size + 2);
            if x + wide > width {
                (x, y, row) = (0, y + row, 0);
            }
            charts[nth].at = [x + 1, y + 1];
            x += wide;
            row = row.max(high);
        }
        let height = (y + row).max(4).next_power_of_two();
        // With fewer than one texel for 4 metres every face has the smallest part it can have.
        if height <= most_height || texels_a_m < 0.25 {
            return (charts, height);
        }
        texels_a_m *= 0.7;
    }
}

/// The colour of each texel of `faces` in the light of the lamps.
fn lightmap(inside: &Inside, faces: &[&Face], charts: &[Chart], height: u32) -> TextureIr {
    let blocks: Vec<Blocks> = blocks(inside);
    let lamps: Vec<Lamp> = inside.furniture.iter().flat_map(lamps_of).collect();
    let width = MAP_SIDE[0];
    let mut texels = vec![0_u8; (width * height * 4) as usize];
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    let work: Vec<(&&Face, &Chart)> = faces.iter().zip(charts).collect();
    // Neighbours in the list are of the same size, so every thread takes every so many.
    let done: Vec<Vec<(usize, Vec<[u8; 4]>)>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads)
            .map(|first| {
                let (work, blocks, lamps) = (&work, &blocks, &lamps);
                scope.spawn(move || {
                    let own = work.iter().enumerate().skip(first).step_by(threads);
                    own.map(|(nth, (face, chart))| (nth, shine(face, chart, blocks, lamps)))
                        .collect()
                })
            })
            .collect();
        let results = threads.into_iter().map(|thread| thread.join());
        results.filter_map(Result::ok).collect()
    });
    for (nth, colors) in done.into_iter().flatten() {
        let Chart { at, size, .. } = charts[nth];
        // The free texels around the part have the colour of its edge.
        for y in 0..size[1] + 2 {
            for x in 0..size[0] + 2 {
                let own = [x, y].map(|at| at.saturating_sub(1));
                let from = own[1].min(size[1] - 1) * size[0] + own[0].min(size[0] - 1);
                let to = ((at[1] - 1 + y) * width + at[0] - 1 + x) as usize * 4;
                if let Some(texel) = texels.get_mut(to..to + 4) {
                    texel.copy_from_slice(&colors[from as usize]);
                }
            }
        }
    }
    picture([width, height], texels)
}

/// Everything that keeps light away. Windows let it through.
fn blocks(inside: &Inside) -> Vec<Blocks> {
    let walls = inside.walls.iter().map(|wall| Blocks {
        from: Vec3::from_array(wall.from),
        to: Vec3::from_array(wall.to),
        piece: None,
    });
    let pieces = inside.furniture.iter().enumerate();
    let furniture = pieces.flat_map(|(nth, piece)| {
        piece.solids.iter().map(move |one| Blocks {
            from: Vec3::from_array(one.from),
            to: Vec3::from_array(one.to),
            piece: Some(nth),
        })
    });
    walls.chain(furniture).collect()
}

/// The shapes of `piece` that light the room.
fn lamps_of(piece: &Piece) -> impl Iterator<Item = Lamp> + '_ {
    let shining = piece
        .shapes
        .iter()
        .filter(|shape| shape.glows && piece.light > 0.0);
    shining.map(|shape| {
        let half = Vec3::from_array(shape.half);
        let sides = [half.x * half.y, half.y * half.z, half.x * half.z];
        let largest = 4.0 * sides.into_iter().fold(0.0, f32::max);
        let strength = LAMP * piece.light * largest / LAMP_M2;
        Lamp {
            at: Vec3::from_array(shape.at) - Vec3::Z * BELOW_M,
            light: Vec3::from_array(shape.color.map(linear)) * strength,
        }
    })
}

fn linear(shown: f32) -> f32 {
    shown.powf(2.2)
}

/// The colours of the texels of one face, row by row.
fn shine(face: &Face, chart: &Chart, blocks: &[Blocks], lamps: &[Lamp]) -> Vec<[u8; 4]> {
    let (low, high) = around(face.corners.iter().copied());
    let own_color = Vec3::from_array(face.color.map(linear));
    let is_other = |block: &&Blocks| block.piece.is_none() || block.piece != face.piece;
    let between = |low: Vec3, high: Vec3| -> Vec<&Blocks> {
        let meets = |block: &&Blocks| block.from.cmplt(high).all() && block.to.cmpgt(low).all();
        blocks.iter().filter(is_other).filter(meets).collect()
    };
    let near = between(low - NEAR_M, high + NEAR_M);
    // The lamps that can light the face, each with what can be in front of it.
    let lamps: Vec<(&Lamp, Vec<&Blocks>)> = (lamps.iter())
        .filter(|lamp| {
            let closest = lamp.at.clamp(low, high);
            let is_in_front = face.normal.dot(lamp.at - face.corners[0]) > 0.0;
            is_in_front && closest.distance(lamp.at) < LAMP_REACH_M
        })
        .map(|lamp| (lamp, between(low.min(lamp.at), high.max(lamp.at))))
        .collect();
    let turn = Quat::from_rotation_arc(Vec3::Z, face.normal);
    let mut colors = Vec::with_capacity((chart.size[0] * chart.size[1]) as usize);
    for y in 0..chart.size[1] {
        for x in 0..chart.size[0] {
            let at = chart.place(face, [x, y]);
            let is_open = |way: &&[f32; 3]| {
                let way = turn * Vec3::from_array(**way);
                !near.iter().any(|block| block.is_hit(at, way * NEAR_M))
            };
            let open = AROUND.iter().filter(is_open).count() as f32 / AROUND.len() as f32;
            let mut light = EVEN * (IN_CORNER + (1.0 - IN_CORNER) * open);
            for (lamp, between) in &lamps {
                let way = lamp.at - at;
                let far = way.length_squared();
                let facing = face.normal.dot(way) / far.sqrt().max(0.01);
                if facing <= 0.0 || far > LAMP_REACH_M * LAMP_REACH_M {
                    continue;
                }
                if between.iter().any(|block| block.is_hit(at, way)) {
                    continue;
                }
                // The light ends softly where the lamp reaches no further.
                let fades = 1.0 - (far / (LAMP_REACH_M * LAMP_REACH_M)).powi(2);
                light += lamp.light * facing * fades / (0.6 + far);
            }
            let shown = (own_color * light).clamp(Vec3::ZERO, Vec3::ONE);
            let [red, green, blue] = (shown.powf(1.0 / 2.2) * 255.0).to_array();
            colors.push([red as u8, green as u8, blue as u8, 255]);
        }
    }
    colors
}

impl Blocks {
    /// Whether the box is in the way from `at` to `at + way`.
    fn is_hit(&self, at: Vec3, way: Vec3) -> bool {
        let way = Vec3::select(
            way.abs().cmplt(Vec3::splat(1.0e-6)),
            Vec3::splat(1.0e-6),
            way,
        );
        let (one, other) = ((self.from - at) / way, (self.to - at) / way);
        let enters = one.min(other).max_element().max(0.0);
        let leaves = one.max(other).min_element().min(1.0);
        enters < leaves
    }
}

/// The lamps light the rooms of every ship that kjk comes with, and each corner of a wall has a
/// place on the lightmap.
#[cfg(feature = "probes")]
fn lit_rooms() -> Result<String, String> {
    let drive = vehicle_fixtures::Drive::flying()?;
    let mut lines = Vec::new();
    let mut is_right = true;
    for vehicle in drive.catalog().vehicles() {
        let Some(inside) = &vehicle.inside else {
            continue;
        };
        let start = std::time::Instant::now();
        let (rooms, pictures) = model("probe", inside);
        let took = start.elapsed().as_secs_f64();
        let map = pictures
            .get("kjk_ship_light_probe")
            .ok_or("there is no lightmap")?;
        // How bright the texels with a face are, and how many of them are as bright as they can be.
        let (mut sum, mut full, mut count) = (0.0, 0, 0);
        let texels = map.mips[0].as_chunks::<4>().0;
        for texel in texels.iter().filter(|texel| texel[3] > 0) {
            let grey = texel[..3].iter().map(|part| f64::from(*part)).sum::<f64>() / 3.0;
            (sum, count) = (sum + grey, count + 1);
            full += usize::from(texel[..3].iter().all(|part| *part == 255));
        }
        let (grey, full) = (sum / f64::from(count), full as f64 / f64::from(count));
        let meshes = &rooms.meshes;
        let corners: usize = meshes.iter().map(|mesh| mesh.positions.len()).sum();
        let is_on_map = meshes
            .iter()
            .flat_map(|mesh| &mesh.uv2)
            .all(|place| place.iter().all(|share| (0.0..=1.0).contains(share)));
        let has_all = (meshes.iter().filter(|mesh| mesh.lightmap.is_some()))
            .all(|mesh| mesh.uv2.len() == mesh.positions.len());
        is_right &= is_on_map && has_all && (60.0..200.0).contains(&grey) && full < 0.05;
        lines.push(format!(
            "{} has {corners} corners in {} meshes, a lightmap of {} by {} texels with a mean of {grey:.0} of 255, and took {took:.2} s",
            vehicle.name,
            meshes.len(),
            map.width,
            map.height
        ));
    }
    sim::probe::check(is_right && lines.len() == 4, lines.join(". "))
}

/// Each side of the rooms is in one of the two models. The ones behind a port are in the second
/// one, and the first one has nothing there.
#[cfg(feature = "probes")]
fn split_rooms() -> Result<String, String> {
    let drive = vehicle_fixtures::Drive::flying()?;
    let mut lines = Vec::new();
    let mut is_right = true;
    for vehicle in drive.catalog().vehicles() {
        let Some(inside) = &vehicle.inside else {
            continue;
        };
        let ports: Vec<Affine3A> = vehicle.docks().map(|port| of_port(&port.at)).collect();
        let (whole, _) = model("probe", inside);
        let ([front, behind], _) = split_at_ports("probe", inside, &ports);
        let [whole, front, behind] = [whole, front, behind].map(|one| {
            let corners = one.meshes.iter().flat_map(|mesh| mesh.positions.clone());
            corners.map(Vec3::from_array).collect::<Vec<_>>()
        });
        let is_behind = |corner: &Vec3| {
            let mut all = ports.iter();
            all.any(|port| port.inverse().transform_point3(*corner).x > BEHIND_PORT_M)
        };
        is_right &= whole.len() == front.len() + behind.len()
            && !front.iter().any(is_behind)
            && behind.is_empty() != behind.iter().any(is_behind);
        lines.push(format!(
            "{} has {} ports and {} of {} corners behind them",
            vehicle.name,
            ports.len(),
            behind.len(),
            whole.len()
        ));
    }
    sim::probe::check(is_right && lines.len() == 4, lines.join(". "))
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        ("the lamps light the rooms of ships", lit_rooms()),
        ("the parts of ships behind their ports", split_rooms()),
    ]
}
