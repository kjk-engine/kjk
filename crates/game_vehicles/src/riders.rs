//! Characters in the seats of vehicles.
//!
//! The simulation carries a rider along with the craft, but a character of the
//! simulation always stands upright. This view leans the rider with the craft
//! and puts it on the seat as the craft is drawn in this frame. A passenger who
//! joined a game sees the craft and the own character at the same moment this
//! way. A creature that is ridden is put there too, so it stays under its rider.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use kjk_game::cast::BodyRoots;
use kjk_game::hud_api::{DrawnCrafts, PresentedSnapshot, SceneSwap};

/// The soles of a character are this far under its origin, in metres.
const SOLES_M: f32 = -sim::motion::SOLE_Z * collision::UNIT;

/// Puts everybody who sits in a craft on the seat, and a creature that carries
/// somebody under its riders.
pub fn sit(
    presented: Res<PresentedSnapshot>,
    crafts: Res<DrawnCrafts>,
    swap: Res<SceneSwap>,
    roots: Res<BodyRoots>,
    mut transforms: Query<&mut Transform>,
) {
    let catalog = swap.level.vehicles();
    for (id, state) in &presented.0.current().crafts {
        let (Some(seats), Some(craft)) = (&state.seats, crafts.0.get(id)) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let carries = seats.0.iter().any(|seat| seat.occupant.is_some());
        if carries
            && catalog.mount(craft.class).is_some()
            && let Some(mut creature) =
                (roots.0.get(id)).and_then(|root| transforms.get_mut(*root).ok())
        {
            creature.translation = craft.at;
            creature.rotation = craft.rot * Quat::from_rotation_z(-FRAC_PI_2);
        }
        for (seat, taken) in vehicle.seats.iter().zip(&seats.0) {
            let root = taken.occupant.and_then(|who| roots.0.get(&who));
            let Some(mut transform) = root.and_then(|root| transforms.get_mut(*root).ok()) else {
                continue;
            };
            let place = Vec3::from_array(seat.record.at) - Vec3::Z * SOLES_M;
            // KOTOR's characters look along their Y axis.
            let facing = seat.record.facing_deg.to_radians() - FRAC_PI_2;
            transform.translation = craft.at + craft.rot * place;
            transform.rotation = craft.rot * Quat::from_rotation_z(facing);
        }
    }
}
