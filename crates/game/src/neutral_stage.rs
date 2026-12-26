//! The light for a model, an item or a character that is shown without an
//! area: in kjk Studio's character window and in the pictures of
//! `kjk mod preview`.

use asset_odyssey::model::{IDENTITY, LightIr, ModelIr, NodeIr};

use crate::viewer::Placed;

/// The ambient light that goes with [`light_rig`].
pub const AMBIENT: [f32; 3] = [0.38, 0.38, 0.40];

/// How far the light of a rig of the size 1 reaches from its middle (metres).
pub const REACH: f32 = 22.0;

/// One lamp of the rig, for a character who stands in the middle and faces
/// +X.
struct Lamp {
    name: &'static str,
    at: [f32; 3],
    color: [f32; 3],
    radius: f32,
    multiplier: f32,
}

const LAMPS: [Lamp; 4] = [
    // The main light, from the front right and above, like warm daylight.
    Lamp {
        name: "key_light",
        at: [3.1, -1.7, 2.5],
        color: [1.0, 0.97, 0.93],
        radius: 18.0,
        multiplier: 1.55,
    },
    // A soft, cool light from the front left, so that no shadow is black.
    Lamp {
        name: "fill_light",
        at: [2.4, 2.6, 1.8],
        color: [0.84, 0.90, 1.0],
        radius: 18.0,
        multiplier: 0.95,
    },
    // A light from behind, which shows the outline of hair and shoulders.
    Lamp {
        name: "rim_light",
        at: [-2.6, 1.6, 2.4],
        color: [0.95, 0.98, 1.0],
        radius: 16.0,
        multiplier: 1.15,
    },
    // A weak light from the front and below, for the chin, the eye sockets
    // and the floor.
    Lamp {
        name: "bounce_light",
        at: [2.6, 0.0, 0.75],
        color: [0.94, 0.92, 0.90],
        radius: 14.0,
        multiplier: 0.45,
    },
];

/// Four lamps around the point `at`, turned by `yaw_deg` degrees about Z.
/// `scale` is 1 for a thing of a character's size. A larger thing needs a
/// larger rig, whose lamps are further away and reach further.
pub fn light_rig(yaw_deg: f32, at: [f32; 3], scale: f32) -> Placed {
    let (sin, cos) = yaw_deg.to_radians().sin_cos();
    let node = |name: &str, parent, at: [f32; 3]| {
        let mut world = IDENTITY;
        for (row, value) in world.iter_mut().zip(at) {
            row[3] = value;
        }
        NodeIr {
            name: name.into(),
            parent,
            translation: at,
            rotation: [0.0, 0.0, 0.0, 1.0],
            world,
            animated: false,
        }
    };
    let turned = |[x, y, z]: [f32; 3]| [x * cos - y * sin, x * sin + y * cos, z];
    let nodes = std::iter::once(node("rig_root", None, [0.0; 3]))
        .chain(LAMPS.iter().map(|lamp| {
            let at = turned(lamp.at).map(|metres| metres * scale);
            node(lamp.name, Some(0), at)
        }))
        .collect();
    let lights = (LAMPS.iter().enumerate())
        .map(|(n, lamp)| LightIr {
            node: n + 1,
            color: lamp.color,
            radius: lamp.radius * scale,
            multiplier: lamp.multiplier,
            ambient_only: false,
            dynamic_type: 1,
            shadow: n == 0,
        })
        .collect();
    let rig = ModelIr {
        face: None,
        id: 0,
        name: "kjk_light_rig".into(),
        supermodel: None,
        nodes,
        meshes: Vec::new(),
        lights,
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    Placed {
        is_static: true,
        ..Placed::at(rig, at)
    }
}
