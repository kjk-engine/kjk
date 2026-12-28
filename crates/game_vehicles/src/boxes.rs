//! The plain look of a vehicle without a model: the boxes of its hull, and a
//! round wheel for each wheel of its record.

use std::collections::BTreeMap;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::Vec3;
use vehicle_api::{VehicleDef, turned};

/// The colours of the boxes, one after the other, as red, green and blue. The
/// first box is the body.
const PAINTS: [[u8; 3]; 3] = [[126, 134, 148], [158, 92, 58], [82, 92, 108]];

/// The colour of a part.
const PART: [u8; 3] = [196, 158, 74];

/// The colours of a wheel and of its spokes.
const TYRE: [u8; 3] = [48, 50, 54];
const SPOKES: [u8; 3] = [170, 172, 178];
/// The colour of the inner sides of a hull that broke into pieces.
pub const SOOT: [u8; 3] = [34, 31, 29];
/// How many flat sides the tread of a wheel has.
const TREAD: u32 = 20;
/// How long, wide and thick the two spokes of a wheel are, as shares of its
/// radius and of its width. They stand out of the wheel a little.
const SPOKE: [f32; 3] = [0.72, 0.14, 1.04];

/// Where the front of the first box is painted, so that a player sees which way
/// the vehicle looks. It is a share of the box's size.
const FRONT: Front = Front {
    long: 0.12,
    wide: 0.7,
    high: 0.5,
    colour: [205, 220, 235],
};

struct Front {
    long: f32,
    wide: f32,
    high: f32,
    colour: [u8; 3],
}

/// The six sides of a box: which way each looks, and the two directions along
/// it. The three are right-handed.
const SIDES: [[[f32; 3]; 3]; 6] = [
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
    [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
    [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
    [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    [[0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
];

/// The name of the node of the wheel `nth` in [`of_hull`].
pub fn wheel_name(nth: usize) -> String {
    format!("kjk_wheel{nth}")
}

/// A wheel that rolls along the X axis and is `width` metres wide.
fn wheel(radius: f32, width: f32, node: usize) -> [MeshIr; 3] {
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    let half = width * 0.5;
    let mut face = |corners: &[(Vec3, Vec3)]| {
        let first = positions.len() as u32;
        for (at, normal) in corners {
            positions.push(at.to_array());
            normals.push(normal.to_array());
        }
        for corner in 2..corners.len() as u32 {
            indices.extend([first, first + corner - 1, first + corner]);
        }
    };
    let rim: Vec<Vec3> = (0..TREAD)
        .map(|nth| {
            let (up, ahead) = (std::f32::consts::TAU * nth as f32 / TREAD as f32).sin_cos();
            Vec3::new(ahead, 0.0, up)
        })
        .collect();
    let side = Vec3::Y * half;
    for (nth, a) in rim.iter().enumerate() {
        let b = &rim[(nth + 1) % rim.len()];
        let at = |rim: &Vec3, side: Vec3| (*rim * radius + side, *rim);
        face(&[at(a, side), at(b, side), at(b, -side), at(a, -side)]);
    }
    let left: Vec<_> = (rim.iter().rev())
        .map(|rim| (*rim * radius + side, Vec3::Y))
        .collect();
    let right: Vec<_> = (rim.iter())
        .map(|rim| (*rim * radius - side, -Vec3::Y))
        .collect();
    face(&left);
    face(&right);
    let uv = vec![[0.0; 2]; positions.len()];
    let tyre = MeshIr {
        shadow: true,
        ..mesh_of((positions, normals, uv), indices, paint_name(TYRE))
    };
    let [long, wide, thick] = SPOKE;
    let spoke = |x: f32, z: f32| {
        let half = Vec3::new(x * radius, thick * half, z * radius);
        cuboid(half, SPOKES, &|at| at.to_array(), &|normal| {
            normal.to_array()
        })
    };
    [tyre, spoke(long, wide), spoke(wide, long)].map(|mesh| MeshIr { node, ..mesh })
}

/// The hull and the wheels of `vehicle` as a model. It looks along its X axis.
pub fn of_hull(vehicle: &VehicleDef) -> ModelIr {
    let mut meshes = crate::outside::meshes(vehicle);
    let has_shapes = !meshes.is_empty();
    let boxes = (vehicle.record.hull.iter()).filter(|_| !has_shapes);
    for (nth, part) in boxes.enumerate() {
        let turn = turned(part.turn_deg);
        let place = |at: Vec3| {
            let at = turn.turn_f32(at.to_array());
            std::array::from_fn(|axis| part.at[axis] + at[axis])
        };
        let half = Vec3::from_array(part.half);
        let turn = |normal: Vec3| turn.turn_f32(normal.to_array());
        meshes.push(cuboid(half, PAINTS[nth % PAINTS.len()], &place, &turn));
        if nth == 0 {
            let front = half * Vec3::new(FRONT.long, FRONT.wide, FRONT.high);
            // It stands a little out of the box, so the two never flicker.
            let middle = Vec3::new(half.x - front.x + 0.02, 0.0, half.z - front.z + 0.02);
            meshes.push(cuboid(front, FRONT.colour, &|at| place(at + middle), &turn));
        }
    }
    let mut nodes = Vec::new();
    for (nth, own) in vehicle.wheels.iter().enumerate() {
        let mut world = IDENTITY;
        // The last number of each row is the place.
        for (row, at) in world.iter_mut().zip(own.at) {
            row[3] = at;
        }
        nodes.push(NodeIr {
            name: wheel_name(nth),
            parent: Some(0),
            translation: own.at,
            rotation: [0.0, 0.0, 0.0, 1.0],
            world,
            animated: true,
        });
        // The hull is the node 0.
        meshes.extend(wheel(own.radius, own.width, nth + 1));
    }
    let mut model = model_of("hull", meshes);
    model.nodes.extend(nodes);
    model
}

/// Half the thickness of the barrel of a turret, as a share of the turret's height.
const BARREL: f32 = 0.2;

/// A part without a model, in a hardpoint with a box of half the size `half`. It
/// is drawn only on a vehicle that has no model either. A turret has a barrel, so
/// that a player sees where it points.
pub fn of_part(half: [f32; 3], is_turret: bool) -> ModelIr {
    let own = |at: Vec3| at.to_array();
    // It is a little larger than its record says, so that a part whose side is also a
    // side of the hull can be seen.
    let half = Vec3::from_array(half) + Vec3::splat(0.02);
    let mut boxes = vec![cuboid(half, PART, &own, &own)];
    if is_turret {
        let thick = half.z * BARREL;
        let barrel = Vec3::new(half.x, thick, thick);
        let ahead = |at: Vec3| own(at + Vec3::X * half.x * 2.0);
        boxes.push(cuboid(barrel, SPOKES, &ahead, &own));
    }
    model_of("part", boxes)
}

/// A model with one node that has all of `meshes`.
pub fn model_of(name: &str, meshes: Vec<MeshIr>) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// A box of half the size `half`, in one colour.
fn cuboid(
    half: Vec3,
    colour: [u8; 3],
    place: &dyn Fn(Vec3) -> [f32; 3],
    turn: &dyn Fn(Vec3) -> [f32; 3],
) -> MeshIr {
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for side in SIDES {
        let [out, along, up] = side.map(Vec3::from_array);
        let first = positions.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            positions.push(place((out + along * a + up * b) * half));
            normals.push(turn(out));
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
    }
    let uv = vec![[0.0; 2]; positions.len()];
    MeshIr {
        shadow: true,
        ..mesh_of((positions, normals, uv), indices, paint_name(colour))
    }
}

/// A mesh from its corners: their places, their normals and their places in the
/// texture. It throws no shadow.
#[allow(clippy::type_complexity)]
pub fn mesh_of(
    (positions, normals, uv1): (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>),
    indices: Vec<u32>,
    texture: String,
) -> MeshIr {
    MeshIr {
        node: 0,
        uv1,
        uv2: Vec::new(),
        positions,
        normals,
        indices,
        texture: Some(texture),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

/// The name of the texture that is all `colour`.
pub fn paint_name([red, green, blue]: [u8; 3]) -> String {
    format!("kjk_paint_{red:02x}{green:02x}{blue:02x}")
}

/// The name and the texture of one colour.
pub fn paint(colour: [u8; 3]) -> (String, TextureIr) {
    let [red, green, blue] = colour;
    let texels = [red, green, blue, 255].repeat((SIDE * SIDE) as usize);
    let texture = texture_of([SIDE; 2], texels, TextureFacts::default());
    (paint_name(colour), texture)
}

/// The textures of [`of_hull`] and [`of_part`], by their names.
pub fn paints() -> BTreeMap<String, TextureIr> {
    (PAINTS.into_iter())
        .chain([FRONT.colour, PART, TYRE, SPOKES, SOOT])
        .map(paint)
        .collect()
}

/// A texture from its texels, each as red, green, blue and alpha.
pub fn texture_of([width, height]: [u32; 2], texels: Vec<u8>, facts: TextureFacts) -> TextureIr {
    TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips: vec![texels],
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The width and the height of such a texture.
const SIDE: u32 = 4;
