//! The half of a handling model that stays in kjk when the other half does not, as with the
//! handling models of WASM mods. The model says how the craft speeds up and turns, and this moves
//! the craft.

use rules::vehicles::limits;
use sim_core::Medium;
use sim_core::math::{Vec3, add, dot, scale};
use sim_world::craft::{Contact, CraftBody};
use vehicle_api::HandlingStep;

use crate::RADIANS;
use crate::slide::slide;

/// What a model asks for, along the axes that the craft has at the start of the tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Push {
    /// How the velocity changes, in metres per second squared, without the gravity.
    pub accel: Vec3,
    /// How the turning changes about the three axes, in radians per second squared.
    pub spin_accel: Vec3,
    /// The ground carries the craft.
    pub is_grounded: bool,
}

/// Moves `craft` for one tick. The gravity comes on top of `push`, and walls stop the craft. A
/// number that is not finite counts as 0, and too much of anything is cut down to the limits of
/// the rules. `flies` says which speed limit counts in air.
pub fn push(craft: &mut CraftBody, step: &HandlingStep<'_>, push: &Push, flies: bool) {
    let (dt, body) = (step.seconds(), &mut craft.body);
    let accel = cut(finite(push.accel), limits::PUSH_M_S2);
    let accel = add(body.rot.turn_f32(accel), step.gravity);
    let most = match (step.medium, flies) {
        (Medium::Vacuum, _) => limits::SPACE_M_S,
        (_, true) => limits::AIR_M_S,
        (_, false) => limits::HOVER_M_S,
    };
    body.vel = cut(add(body.vel, scale(accel, dt)), most);
    let spin = add(body.spin, scale(finite(push.spin_accel), dt));
    body.spin = cut(spin, limits::SPIN_DEG_S * RADIANS);
    body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));
    slide(body, step);
    craft.contact = match push.is_grounded && step.medium != Medium::Vacuum {
        true => Contact::Ground,
        false => Contact::Free,
    };
}

fn finite(v: Vec3) -> Vec3 {
    v.map(|part| if part.is_finite() { part } else { 0.0 })
}

/// `v` with a length of at most `most`.
fn cut(v: Vec3, most: f32) -> Vec3 {
    let length = dot(v, v).sqrt();
    if length > most {
        scale(v, most / length)
    } else {
        v
    }
}
