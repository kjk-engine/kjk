//! A held loose bone between the solver's frames (`Turned`): a hood the
//! solver swung far, on a body that then drops out of the cast's posing for
//! a frame, as a party member behind the camera does. The bone shows its
//! solved shape while the body is not posed, and it starts the next posed
//! frame from its clip's key, not from the solver's swing.
//!
//! The cape of a character who gets on a vehicle. The body is in the seat from one frame to the
//! next, and the cape hangs there as it did before.

use std::sync::Arc;

use asset_odyssey::model::{Matrix, MeshIr, ModelIr, NodeIr, SkinIr};
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use loose::{Frame, View};

use super::{Histories, Model, State, Turned, Wearer, Worn};
use crate::blasts::Blasts;
use crate::probe_kit::{Checks, check};
use crate::wind::Wind;

/// How far the solver swings the hood in the probe (degrees), about as far
/// as a hood swings in the first step after an area loads.
const SWING_DEG: f32 = 110.0;

pub fn probes() -> Checks {
    vec![
        (
            "a held bone starts from its clip",
            held_bone_starts_from_clip(),
        ),
        (
            "a cape hangs as before after its wearer got on a vehicle",
            cape_in_a_seat(),
        ),
    ]
}

/// The nodes of a body with a cape of three bones: the name, the parent and the place in the space
/// of the model, in metres.
const NODES: [(&str, Option<usize>, [f32; 3]); 26] = [
    ("caped", None, [0.0, 0.0, 0.0]),
    ("pelvis_g", Some(0), [0.0, 0.0, 1.05]),
    ("torso_g", Some(0), [0.0, 0.0, 1.14]),
    ("torsoupr_g", Some(2), [0.0, -0.05, 1.25]),
    ("neck_g", Some(3), [0.0, -0.03, 1.5]),
    ("head_g", Some(4), [0.0, -0.02, 1.62]),
    ("lthigh_g", Some(1), [-0.1, 0.0, 0.98]),
    ("lshin_g", Some(6), [-0.17, -0.03, 0.54]),
    ("lfoot_g", Some(7), [-0.2, -0.09, 0.14]),
    ("lfoott_g", Some(8), [-0.21, 0.03, 0.03]),
    ("rthigh_g", Some(1), [0.1, 0.0, 0.98]),
    ("rshin_g", Some(10), [0.17, -0.03, 0.54]),
    ("rfoot_g", Some(11), [0.2, -0.09, 0.14]),
    ("rfoott_g", Some(12), [0.21, 0.03, 0.03]),
    ("mrobe1_g", Some(2), [0.0, -0.2, 1.36]),
    ("mrobe2_g", Some(14), [0.0, -0.22, 0.85]),
    ("mrobe3_g", Some(15), [0.0, -0.24, 0.35]),
    ("lcollar_g", Some(3), [-0.1, 0.0, 1.45]),
    ("lbicep_g", Some(17), [-0.2, 0.0, 1.45]),
    ("lforearm_g", Some(18), [-0.4, 0.0, 1.45]),
    ("lhand_g", Some(19), [-0.6, 0.0, 1.45]),
    ("rcollar_g", Some(3), [0.1, 0.0, 1.45]),
    ("rbicep_g", Some(21), [0.2, 0.0, 1.45]),
    ("rforearm_g", Some(22), [0.4, 0.0, 1.45]),
    ("rhand_g", Some(23), [0.6, 0.0, 1.45]),
    ("cape", Some(0), [0.0, 0.0, 0.0]),
];
/// The bones of the cape in [`NODES`].
const CAPE: [usize; 3] = [14, 15, 16];

/// A model that is moved to `at`, but not turned.
fn moved(at: Vec3) -> Matrix {
    let [x, y, z] = at.to_array();
    [
        [1.0, 0.0, 0.0, x],
        [0.0, 1.0, 0.0, y],
        [0.0, 0.0, 1.0, z],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// A body with a cape on its back.
fn caped() -> ModelIr {
    let place = |node: usize| Vec3::from_array(NODES[node].2);
    let nodes = NODES.iter().enumerate().map(|(nth, &(name, parent, _))| {
        let from = parent.map_or(Vec3::ZERO, place);
        NodeIr {
            name: name.into(),
            parent,
            translation: (place(nth) - from).to_array(),
            rotation: Quat::IDENTITY.to_array(),
            world: moved(place(nth)),
            animated: true,
        }
    });
    let binds: Vec<Matrix> = CAPE.iter().map(|&bone| moved(-place(bone))).collect();
    let below = |&bone: &usize| (place(bone) - Vec3::Z * 0.15).to_array();
    let mesh = MeshIr {
        node: NODES.len() - 1,
        positions: CAPE.iter().map(below).collect(),
        normals: vec![[0.0, 1.0, 0.0]; CAPE.len()],
        uv1: vec![[0.0; 2]; CAPE.len()],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: true,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: Some(SkinIr {
            joints: CAPE.to_vec(),
            inverse_binds: binds.clone(),
            rest_inverse_binds: binds,
            vertex_joints: (0..3).map(|bone| [bone, 0, 0, 0]).collect(),
            vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]; CAPE.len()],
        }),
        dangly: None,
        referenced: false,
    };
    ModelIr {
        id: 0,
        name: NODES[0].0.into(),
        supermodel: None,
        nodes: nodes.collect(),
        meshes: vec![mesh],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// Where the points of the cape are in the world.
fn points(state: &State) -> Vec<Vec3> {
    let strands = state.wearing.solver.iter().flat_map(|solver| {
        let View {
            anchor, positions, ..
        } = solver.view();
        positions.into_iter().map(move |at| anchor.point(at))
    });
    let cloth = state.wearing.cloth.iter();
    strands
        .chain(cloth.flat_map(|cloth| cloth.particles().map(|(at, _)| at)))
        .collect()
}

/// How far the points of the cape get from where they hung on the standing body, in metres, in the
/// second after the body has moved 4 m from one frame to the next. `rides` is whether the character
/// has got on a vehicle. The snapshots tell this two frames earlier.
fn strays(rides: bool) -> Result<f32, String> {
    /// The frame in which the body moves.
    const MOVES: u64 = 120;
    const SEAT: Vec3 = Vec3::new(4.0, 0.0, 1.0);
    let ir = caped();
    let model = Model::new(&ir, None, &[], None).ok_or("the body has no cape")?;
    let mut world = World::new();
    let root = world.spawn(Transform::IDENTITY).id();
    let nodes = ir.nodes.iter().map(|node| {
        let at = Transform::from_translation(Vec3::from_array(node.translation));
        world.spawn(at).id()
    });
    let wearer = Wearer {
        nodes: nodes.collect(),
        model: Arc::new(model),
    };
    let mut bodies: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
    let (histories, wind, blasts) = (Histories::default(), Wind::default(), Blasts::default());
    let mut state = State::new(&wearer);
    let (mut hung, mut strayed) = (Vec::new(), 0.0f32);
    for frame in 1..=MOVES + 60 {
        let mut transforms = bodies.get_mut(&mut world).map_err(|e| e.to_string())?;
        let at = if frame < MOVES { Vec3::ZERO } else { SEAT };
        let mut body = transforms.get_mut(root).map_err(|e| e.to_string())?;
        body.translation = at;
        let ms = frame as f64 * 1000.0 / 60.0;
        let worn = Worn {
            root,
            wearer: wearer.clone(),
            ms,
            shared_ms: ms,
            floor: None,
            player: true,
            rides: rides && frame + 2 >= MOVES,
            id: sim::SimId(1),
        };
        let around = (&transforms, &histories, (&wind, None, &blasts));
        state.step(&worn, (frame, false), around);
        let now: Vec<Vec3> = points(&state).iter().map(|point| point - at).collect();
        if frame < MOVES - 2 {
            hung = now;
        } else if frame >= MOVES {
            let far = now.iter().zip(&hung).map(|(now, hung)| now.distance(*hung));
            strayed = far.fold(strayed, f32::max);
        }
    }
    match hung.is_empty() {
        true => Err("the cape has no points".into()),
        false => Ok(strayed),
    }
}

/// The cape of a character who gets on a vehicle does not fly. The same movement without a vehicle
/// shows that the cape would.
fn cape_in_a_seat() -> Result<String, String> {
    let (seated, thrown) = (strays(true)?, strays(false)?);
    check(
        seated < 0.01 && thrown > 0.03,
        format!(
            "the cape gets {seated:.2} m from where it hung, and {thrown:.2} m when its wearer moves as far without a vehicle"
        ),
    )
}

/// One hood bone on its clip's key (the identity), turned by the solver,
/// then a frame the body is not posed in, then a posed frame in which no
/// clip keys the bone (a held bone).
fn held_bone_starts_from_clip() -> Result<String, String> {
    let mut world = World::new();
    let bone = world.spawn(Transform::IDENTITY).id();
    let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
    let mut turned = Turned::default();
    let solved = Frame::new(Vec3::ZERO, Quat::from_rotation_x(SWING_DEG.to_radians()));
    // Runs `act` on the bones as a frame's system would, and measures how
    // far the bone is then turned from its clip's key (degrees).
    let mut frame = |act: &mut dyn FnMut(&mut Query<&mut Transform>)| {
        let mut transforms = state.get_mut(&mut world).map_err(|e| e.to_string())?;
        act(&mut transforms);
        let rotation = transforms.get(bone).map_err(|e| e.to_string())?.rotation;
        Ok::<f32, String>(rotation.angle_between(Quat::IDENTITY).to_degrees())
    };
    // The posed frame: the solver turns the bone.
    let drawn =
        frame(&mut |transforms| turned.turn([(bone, solved)].into_iter(), 1.0, transforms))?;
    // The frame out of posing: back on the clip's key, not stepped, kept.
    let kept = frame(&mut |transforms| {
        turned.undo(transforms);
        turned.keep(transforms);
    })?;
    // The next posed frame: back on the clip's key before the cast poses.
    let starts = frame(&mut |transforms| turned.undo(transforms))?;
    check(
        (drawn - SWING_DEG).abs() < 0.01 && (kept - SWING_DEG).abs() < 0.01 && starts < 0.01,
        format!(
            "the bone turned {drawn:.1}° from its clip's key when solved, {kept:.1}° in the frame out of posing, {starts:.2}° at the start of the next posed frame"
        ),
    )
}
