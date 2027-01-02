//! What a cell knows of the ships in it that travel.
//!
//! The universe decides where they go (`universe_travel`). Here are the looks into a cell
//! that it needs, and the few things that it changes there.

use bevy_ecs::prelude::World;
use sim_core::math::Vec3;
use sim_core::quat::DVec3;
use sim_core::{CraftPos, DetQuat, InternId, Medium, SimId};
use sim_world::craft::{
    AttachSlot, Attached, ControlFrame, Course, CraftBody, CraftMissile, CraftPilot, CraftSystems,
    Helm, RigidState,
};
use sim_world::travel::Travel;
use sim_world::{Avatar, Fighting, Id};
use vehicle_api::SeatDef;

use super::scripts::Scripts;
use super::{RuleBookRes, Static, craft_stages, craft_systems};
use crate::input::Seat;
use crate::kept::KeepsQueries as _;

/// A ship as the universe sees it when it travels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ship {
    pub class: InternId,
    pub at: CraftPos,
    pub rot: DetQuat,
    pub vel: Vec3,
    pub travel: Option<Travel>,
    /// How many times as long as usual its jumps take. Without a number it can only go through
    /// gates.
    pub jump_time: Option<f32>,
    /// Whether it has a jump drive, also when the drive does not work.
    pub has_jump_drive: bool,
    /// Whether it can fly at all: it is in one piece and nothing holds it.
    pub is_free: bool,
    /// Whether it can move in air. A ship that cannot does not land anywhere.
    pub flies_in_air: bool,
    /// Whether it can move in space.
    pub flies_in_space: bool,
    /// How much of its speed the pilot wants, from 0 to 1.
    pub pace: f32,
    /// Whether an order for the helm points its nose.
    pub is_ordered: bool,
    /// Whether nobody steers it by hand, and its throttle is at zero.
    pub is_let_go: bool,
}

/// How much of the speed `control` asks for. The forward key and the throttle lever both
/// count, and the brakes stop the ship.
fn pace(control: &ControlFrame) -> f32 {
    use sim_world::craft::vehicle_buttons::BRAKE;
    let forward = f32::from(control.translate[0].max(0)) / f32::from(i8::MAX);
    let lever = f32::from(control.throttle) / f32::from(u8::MAX);
    match control.buttons & BRAKE != 0 {
        true => 0.0,
        false => sim_core::math::fmax(forward, lever),
    }
}

/// The controls that the handling model of a ship on its way gets. The ship rests in its
/// cell, and its pilot can only turn it.
pub(super) fn held(travel: &Travel, control: ControlFrame) -> ControlFrame {
    let rotate = match travel.turns() {
        true => control.rotate,
        false => [0; 3],
    };
    ControlFrame {
        translate: [0; 3],
        throttle: 0,
        rotate,
        buttons: 0,
        ..control
    }
}

/// All ships in the cell that travel, by rising number.
pub(crate) fn travelling(world: &mut World) -> Vec<(SimId, Travel)> {
    let mut all = world.kept::<(&Id, &Travel)>();
    let mut found: Vec<_> = (all.iter(world))
        .map(|(id, travel)| (id.0, *travel))
        .collect();
    found.sort_unstable_by_key(|(id, _)| *id);
    found
}

/// The ship in whose seat the player `seat` gives orders. Somebody who is knocked out gives none.
pub(crate) fn commanded(world: &mut World, seat: Seat) -> Option<SimId> {
    let mut all = commanding(world).into_iter();
    all.find_map(|(by, ship, is_able)| (by == seat && is_able).then_some(ship))
}

/// The players who give orders to `ship`, by rising number. Those who are knocked out are among
/// them, because they still hear what happens to the ship.
pub(crate) fn commanders(world: &mut World, ship: SimId) -> Vec<Seat> {
    let mut all: Vec<Seat> = (commanding(world).into_iter())
        .filter_map(|(by, own, _)| (own == ship).then_some(by))
        .collect();
    all.sort_unstable();
    all
}

/// Whether somebody who is attached at `on` sits where one gives orders to the craft. It does not
/// have to fly.
pub(super) fn is_in_command(world: &mut World, on: &Attached) -> bool {
    let AttachSlot::Seat(nth) = on.slot else {
        return false;
    };
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    (crafts.iter(world))
        .find(|(id, _)| id.0 == on.parent)
        .and_then(|(_, craft)| {
            level
                .vehicles()
                .vehicle(craft.class)?
                .seats
                .get(usize::from(nth))
        })
        .is_some_and(SeatDef::commands)
}

/// The players who sit where one gives orders to a ship that flies, each with the ship and whether
/// the character is awake.
fn commanding(world: &mut World) -> Vec<(Seat, SimId, bool)> {
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let mut people = world.kept::<(&Id, Option<&Avatar>, &Fighting, &Attached)>();
    let seated: Vec<(Seat, (SimId, u8), bool)> = (people.iter(world))
        .filter_map(|(id, avatar, fighting, on)| {
            let by = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)?;
            match on.slot {
                AttachSlot::Seat(nth) => Some((by, (on.parent, nth), fighting.0.alive())),
                _ => None,
            }
        })
        .collect();
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    (seated.into_iter())
        .filter_map(|(by, (ship, nth), is_able)| {
            let (_, craft) = (crafts.iter(world)).find(|(id, _)| id.0 == ship)?;
            let seat = (catalog.vehicle(craft.class)?.seats).get(usize::from(nth))?;
            (seat.commands() && catalog.flies(craft)).then_some((by, ship, is_able))
        })
        .collect()
}

pub(crate) fn ship(world: &mut World, id: SimId) -> Option<Ship> {
    let level = world.resource::<Static>().0.clone();
    let rules = craft_systems::part_rules(&world.resource::<RuleBookRes>().0);
    let catalog = level.vehicles();
    type Seen<'a> = (
        &'a Id,
        &'a CraftBody,
        Option<&'a CraftSystems>,
        Option<&'a Attached>,
        Option<&'a Helm>,
        Option<&'a Travel>,
    );
    let mut all = world.kept::<Seen<'_>>();
    let (_, craft, systems, on, helm, travel) = (all.iter(world)).find(|(own, ..)| own.0 == id)?;
    let vehicle = catalog.vehicle(craft.class)?;
    Some(Ship {
        class: craft.class,
        at: craft.body.pos,
        rot: craft.body.rot,
        vel: craft.body.vel,
        travel: travel.copied(),
        jump_time: systems.and_then(|systems| catalog.jump_time(systems, &rules)),
        has_jump_drive: systems.is_some_and(|systems| catalog.has_jump_drive(systems)),
        is_free: on.is_none() && craft.contact.craft().is_none() && !vehicle.is_disabled(systems),
        flies_in_air: vehicle.tuning(Medium::Air).is_some(),
        flies_in_space: vehicle.tuning(Medium::Vacuum).is_some(),
        // The helm wants full thrust as long as the ship rests in its cell.
        pace: match helm.filter(|helm| helm.is_let_go) {
            Some(helm) => f32::from(helm.speed) / f32::from(u8::MAX),
            None => pace(&craft.control),
        },
        is_ordered: helm.is_some(),
        is_let_go: !craft_stages::is_by_hand(&craft.control) && craft.control.throttle == 0,
    })
}

/// Puts the ship on its way, or ends its journey.
pub(crate) fn set(world: &mut World, id: SimId, travel: Option<Travel>) {
    let mut all = world.kept::<(bevy_ecs::entity::Entity, &Id)>();
    let Some(entity) = (all.iter(world)).find_map(|(entity, own)| (own.0 == id).then_some(entity))
    else {
        return;
    };
    let mut ship = world.entity_mut(entity);
    match travel {
        Some(travel) => {
            ship.insert(travel);
        }
        None => {
            ship.remove::<Travel>();
        }
    }
}

/// Points the nose of the ship along `way`, or lets go of the helm without one.
pub(crate) fn point(world: &mut World, id: SimId, way: Option<Vec3>) {
    let mut all = world.kept::<(bevy_ecs::entity::Entity, &Id, Option<&Helm>)>();
    let found = (all.iter(world)).find(|(_, own, _)| own.0 == id);
    let Some((entity, old)) = found.map(|(entity, _, helm)| (entity, helm.copied())) else {
        return;
    };
    let mut ship = world.entity_mut(entity);
    match way {
        Some(way) => {
            ship.insert(Helm {
                course: Course::Heading(along(way)),
                speed: old.map_or(u8::MAX, |helm| helm.speed),
                is_let_go: old.is_some_and(|helm| helm.is_let_go),
            });
        }
        None => {
            ship.remove::<Helm>();
        }
    }
}

/// The turn that points the nose along `way`, with the top of the ship up.
pub(crate) fn along(way: Vec3) -> DetQuat {
    let [x, y, z] = way.map(f64::from);
    let level = (x * x + y * y).sqrt();
    let yaw = half_turn(x, y);
    let pitch = half_turn(level, z);
    // The nose goes up with a turn to the right about the axis that points left.
    DetQuat::about([0.0, 0.0, 1.0], yaw[0], yaw[1]).after(DetQuat::about(
        [0.0, 1.0, 0.0],
        -pitch[0],
        pitch[1],
    ))
}

/// The sine and the cosine of half the angle from the first axis to the point `x`, `y`.
/// Without a direction it is no angle.
pub(crate) fn half_turn(x: f64, y: f64) -> [f64; 2] {
    let length = (x * x + y * y).sqrt();
    if !(length > 0.0 && length.is_finite()) {
        return [0.0, 1.0];
    }
    let cos = x / length;
    let share = |part: f64| if part > 0.0 { (part / 2.0).sqrt() } else { 0.0 };
    let [sin_half, cos_half] = [share(1.0 - cos), share(1.0 + cos)];
    [if y < 0.0 { -sin_half } else { sin_half }, cos_half]
}

/// Puts the ship where `body` is. It stands still there.
pub(crate) fn put_at(world: &mut World, id: SimId, body: RigidState) {
    let mut crafts = world.kept::<(&Id, &mut CraftBody)>();
    for (own, mut craft) in crafts.iter_mut(world) {
        if own.0 == id {
            craft.body = body;
        }
    }
}

/// Stops the ships in `all`.
pub(crate) fn halt(world: &mut World, all: &[SimId]) {
    let mut crafts = world.kept::<(&Id, &mut CraftBody)>();
    for (id, mut craft) in crafts.iter_mut(world) {
        if all.contains(&id.0) {
            craft.body.vel = [0.0; 3];
            craft.body.spin = [0.0; 3];
        }
    }
}

/// The ships that go where `lead` goes: its squad, as far as it is at most `near_m` metres
/// away and nothing holds it.
pub(crate) fn squad(world: &mut World, lead: SimId, near_m: f32) -> Vec<SimId> {
    let mut all = world.kept_filtered::<(&Id, &CraftBody, Option<&Attached>, Option<&CraftPilot>), bevy_ecs::prelude::Without<CraftMissile>>();
    let own = (all.iter(world)).find(|(id, ..)| id.0 == lead);
    let Some(at) = own.map(|(_, craft, ..)| craft.body.pos) else {
        return Vec::new();
    };
    let far = |other: CraftPos| -> f64 {
        let way: DVec3 = {
            let (a, b) = (other.metres(), at.metres());
            std::array::from_fn(|axis| a[axis] - b[axis])
        };
        way.iter().map(|part| part * part).sum::<f64>().sqrt()
    };
    let mut found: Vec<SimId> = (all.iter(world))
        .filter(|(_, craft, on, pilot)| {
            let follows = pilot.and_then(|pilot| pilot.wing);
            follows.is_some_and(|wing| wing.leader == lead)
                && on.is_none()
                && far(craft.body.pos) <= f64::from(near_m)
        })
        .map(|(id, ..)| id.0)
        .collect();
    found.sort_unstable();
    found
}
