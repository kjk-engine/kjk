//! The plain look of a vehicle without a model: the boxes of its hull.

use std::collections::BTreeMap;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::Vec3;
use vehicle_api::{VehicleDef, turned};

/// The colours of the boxes, one after the other, as red, green and blue. The
/// first box is the body.
const PAINTS: [[u8; 3]; 3] = [[126, 134, 148], [158, 92, 58], [82, 92, 108]];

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

/// The hull of `vehicle` as a model. It looks along its X axis.
pub fn of_hull(vehicle: &VehicleDef) -> ModelIr {
    let mut meshes = Vec::new();
    for (nth, part) in vehicle.record.hull.iter().enumerate() {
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
    model_of("hull", meshes)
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

/// The textures of [`of_hull`], by their names.
pub fn paints() -> BTreeMap<String, TextureIr> {
    let one = |colour: [u8; 3]| {
        let [red, green, blue] = colour;
        let texels = [red, green, blue, 255].repeat((SIDE * SIDE) as usize);
        let texture = texture_of([SIDE; 2], texels, TextureFacts::default());
        (paint_name(colour), texture)
    };
    PAINTS.into_iter().chain([FRONT.colour]).map(one).collect()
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
