//! Characters in the seats of vehicles.
//!
//! The simulation carries a rider along with the craft, but a character of the
//! simulation always stands upright. This view leans the rider with the craft
//! and puts it on the seat as the craft is drawn in this frame. A passenger who
//! joined a game sees the craft and the own character at the same moment this
//! way. A creature that is ridden is put there too, so it stays under its rider.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use kjk_game::cast::BodyRoots;
use kjk_game::hud_api::{DrawnCrafts, PresentedSnapshot, SceneSwap};
use kjk_game::scene::{RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};

/// The soles of a character are this far under its origin, in metres.
const SOLES_M: f32 = -sim::motion::SOLE_Z * collision::UNIT;

/// Bodies moved under a `RenderOrigin`-centered root while seated so riders
/// keep exact alignment with craft hulls far from the cell origin.
#[derive(Default)]
pub struct SeatedBodies {
    generation: u32,
    /// What seated bodies hang from when the render origin is shifted. It has
    /// the axes of the game, and its middle is the render origin (`looks.space`).
    space: Option<Entity>,
    /// Original parent (`SceneRoot`, or `None` if unparented) of each reparented body root.
    reparented: BTreeMap<Entity, Option<Entity>>,
}

/// Restores a reparented body to its original parent (or detaches it when it had none).
fn restore_parent(
    body: Entity,
    old_parent: Option<Entity>,
    transforms: &Query<&mut Transform>,
    commands: &mut Commands,
) {
    if !transforms.contains(body) {
        return;
    }
    match old_parent {
        Some(parent) if transforms.contains(parent) => {
            commands.entity(body).try_insert(ChildOf(parent));
        }
        Some(_) => {
            commands.entity(body).try_despawn();
        }
        None => {
            commands.entity(body).try_remove::<ChildOf>();
        }
    }
}

/// Ensures `body` is a child of the render-origin-centered `space`, remembering
/// its original parent so it can be restored when leaving the seat.
fn attach_to_space(
    body: Entity,
    state: &mut SeatedBodies,
    parents: &Query<&ChildOf>,
    kept: &mut BTreeSet<Entity>,
    commands: &mut Commands,
) {
    let space = *state.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });
    let current = parents.get(body).ok().map(ChildOf::parent);
    if current != Some(space) {
        state.reparented.entry(body).or_insert(current);
        commands.entity(body).try_insert(ChildOf(space));
    }
    kept.insert(body);
}

/// Puts everybody who sits in a craft on the seat, and a creature that carries
/// somebody under its riders.
#[allow(clippy::too_many_arguments)]
pub fn sit(
    presented: Res<PresentedSnapshot>,
    crafts: Res<DrawnCrafts>,
    swap: Res<SceneSwap>,
    roots: Res<BodyRoots>,
    origin: Option<Res<RenderOrigin>>,
    parents: Query<&ChildOf>,
    mut transforms: Query<&mut Transform>,
    mut state: Local<SeatedBodies>,
    mut commands: Commands,
) {
    if state.space.is_some_and(|space| !transforms.contains(space)) {
        state.space = None;
        state.reparented.clear();
    }
    if swap.generation != state.generation {
        state.generation = swap.generation;
        for (body, old_parent) in std::mem::take(&mut state.reparented) {
            restore_parent(body, old_parent, &transforms, &mut commands);
        }
        if let Some(space) = state.space.take() {
            commands.entity(space).try_despawn();
        }
    }
    let shifted = origin.as_deref().is_some_and(|o| o.origin_mm != [0, 0, 0]);
    let to_space = game_to_bevy().inverse();
    let mut kept = BTreeSet::new();
    let catalog = swap.level.vehicles();
    for (id, craft_state) in &presented.0.current().crafts {
        let (Some(seats), Some(craft)) = (&craft_state.seats, crafts.0.get(id)) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let at = if shifted {
            to_space * to_bevy_exact(craft.exact, origin.as_deref())
        } else {
            craft.exact.as_vec3()
        };
        let carries = seats.0.iter().any(|seat| seat.occupant.is_some());
        if carries
            && catalog.mount(craft.class).is_some()
            && let Some(&root) = roots.0.get(id)
            && let Ok(mut creature) = transforms.get_mut(root)
        {
            if shifted {
                attach_to_space(root, &mut state, &parents, &mut kept, &mut commands);
            }
            creature.translation = at;
            creature.rotation = craft.rot * Quat::from_rotation_z(-FRAC_PI_2);
        }
        for (seat, taken) in vehicle.seats.iter().zip(&seats.0) {
            let Some(&root) = taken.occupant.and_then(|who| roots.0.get(&who)) else {
                continue;
            };
            let Ok(mut transform) = transforms.get_mut(root) else {
                continue;
            };
            if shifted {
                attach_to_space(root, &mut state, &parents, &mut kept, &mut commands);
            }
            let place = Vec3::from_array(seat.record.at) - Vec3::Z * SOLES_M;
            // KOTOR's characters look along their Y axis.
            let facing = seat.record.facing_deg.to_radians() - FRAC_PI_2;
            transform.translation = at + craft.rot * place;
            transform.rotation = craft.rot * Quat::from_rotation_z(facing);
        }
    }
    let left: Vec<Entity> = state
        .reparented
        .keys()
        .copied()
        .filter(|body| !kept.contains(body))
        .collect();
    for body in left {
        let Some(old_parent) = state.reparented.remove(&body) else {
            continue;
        };
        restore_parent(body, old_parent, &transforms, &mut commands);
    }
}
