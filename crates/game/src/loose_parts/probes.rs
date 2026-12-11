//! A held loose bone between the solver's frames (`Turned`): a hood the
//! solver swung far, on a body that then drops out of the cast's posing for
//! a frame, as a party member behind the camera does. The bone shows its
//! solved shape while the body is not posed, and it starts the next posed
//! frame from its clip's key, not from the solver's swing.

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use loose::Frame;

use super::Turned;
use crate::probe_kit::{Checks, check};

/// How far the solver swings the hood in the probe (degrees), about as far
/// as a hood swings in the first step after an area loads.
const SWING_DEG: f32 = 110.0;

pub fn probes() -> Checks {
    vec![(
        "a held bone starts from its clip",
        held_bone_starts_from_clip(),
    )]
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
