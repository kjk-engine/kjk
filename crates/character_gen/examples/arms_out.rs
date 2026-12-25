//! Turns the arms in the poses that it reads, so that
//! `tools/equipment/arms_out.py` can compare its own bones with these.
//!
//! The input is JSON: `degrees`, `free` and `keeps_way` as in `Hold`, the
//! `nodes` of a body (name, parent, and the place and the rotation in the
//! model), and `poses`. A pose holds the place and the rotation (x, y, z, w)
//! of each node in the space of the node above it. The output holds the places
//! and the rotations in the space of the model after the turn.

use std::io::Read;

use asset_odyssey::model::NodeIr;
use character_gen::arms_out::{ArmsOut, Hold};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

#[derive(Deserialize)]
struct Asked {
    degrees: f32,
    free: [f32; 2],
    keeps_way: [f32; 2],
    nodes: Vec<Bone>,
    poses: Vec<Vec<Placed>>,
}

#[derive(Deserialize)]
struct Bone {
    name: String,
    parent: Option<usize>,
    place: [f32; 3],
    rotation: [f32; 4],
}

/// A place and a rotation.
type Placed = ([f32; 3], [f32; 4]);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let asked: Asked = serde_json::from_str(&text)?;
    let nodes: Vec<NodeIr> = (asked.nodes.into_iter())
        .map(|bone| NodeIr {
            name: bone.name,
            parent: bone.parent,
            translation: [0.0; 3],
            rotation: Quat::IDENTITY.to_array(),
            world: Mat4::from_rotation_translation(
                Quat::from_array(bone.rotation),
                Vec3::from(bone.place),
            )
            .transpose()
            .to_cols_array_2d(),
            animated: true,
        })
        .collect();
    let rule = ArmsOut::new(&nodes, asked.degrees).ok_or("no turn for these bones")?;
    let hold = Hold {
        free: asked.free,
        keeps_way: asked.keeps_way,
    };
    let turned: Vec<Vec<Placed>> = (asked.poses.into_iter())
        .map(|pose| {
            let mut pose: Vec<(Vec3, Quat)> = (pose.into_iter())
                .map(|(place, turn)| (Vec3::from(place), Quat::from_array(turn)))
                .collect();
            rule.apply(hold, &mut pose);
            let mut worlds: Vec<(Vec3, Quat)> = Vec::with_capacity(pose.len());
            for (node, (place, turn)) in nodes.iter().zip(pose) {
                worlds.push(match node.parent {
                    Some(above) => {
                        let (at, way) = worlds[above];
                        (at + way * place, (way * turn).normalize())
                    }
                    None => (place, turn),
                });
            }
            (worlds.into_iter())
                .map(|(place, turn)| (place.to_array(), turn.to_array()))
                .collect()
        })
        .collect();
    println!("{}", serde_json::to_string(&turned)?);
    Ok(())
}
