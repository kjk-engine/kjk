//! The core's own systems in the stages of vehicles and space.
//!
//! The core seats characters, turns the keys of a pilot into the controls of the
//! craft, and lets the handling model of the craft move it. The models come from
//! the crates that plug into the engine (`vehicle_api::HandlingModel`), and the
//! vehicles come from records (`Level::vehicles`). A craft without a handling
//! model keeps its speed and its spin. Whoever is attached to a craft goes along
//! with it. Some of the systems here are empty. They hold the place of their
//! stage, so the order of the tick is the same in every build.

use bevy_ecs::prelude::{DetectChangesMut, Or, Query, Res, ResMut, With, Without, World};
use collision::Body;
use sim_core::{Medium, SimId};
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, ControlFrame, CraftBody, CraftShots, CraftStats,
    CraftSystems, RigidState, Seats, triggers, vehicle_buttons,
};
use sim_world::{Clock, Fighting, Id, Placed};
use vehicle_api::{HandlingStep, VehicleCatalog};

use super::craft_around::{Around, Hull};
use super::scripts::Scripts;
use super::{Avatar, Inputs, Object, Player, RuleBookRes, Static, StepReason, door_states};
use crate::input::{Command, Seat, buttons};
use crate::math;

/// How deep crafts can be docked in each other. A fighter in the hangar of a
/// frigate that is docked at a station with its pilot in the seat has a depth
/// of three.
pub(super) const MAX_DEPTH: usize = 8;

/// What makes a cell run the stages of vehicles.
type OfCraft = Or<(
    With<CraftBody>,
    With<Seats>,
    With<CraftSystems>,
    With<Attached>,
)>;

/// Whether the cell has a craft, a seat, somebody who rides in one or a shot of
/// one. Without any of them the stages of vehicles are left out.
pub(super) fn any_craft(crafts: Query<(), OfCraft>, shots: Res<CraftShots>) -> bool {
    !crafts.is_empty() || !shots.0.is_empty()
}

/// What a player in a seat asks of the craft.
fn control_of(command: &Command) -> ControlFrame {
    let throttle = i32::from(command.forward.max(0)) * i32::from(u8::MAX) / i32::from(i8::MAX);
    ControlFrame {
        translate: [command.forward, command.right, command.up],
        throttle: throttle as u8,
        rotate: command.vehicle_axes.rates(),
        look: [command.angles[0], command.angles[1]],
        // Bits 0 to 15 are the buttons of the vehicle.
        buttons: command.extra as u16,
    }
}

/// Which of its guns a player in a seat fires.
fn fires(command: &Command) -> u8 {
    [
        (buttons::ATTACK, triggers::FIRST),
        (buttons::ALT_ATTACK, triggers::SECOND),
    ]
    .into_iter()
    .filter(|(button, _)| command.buttons & button != 0)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// The key that docks. It works once for each time it goes down.
const DOCK: u64 = vehicle_buttons::DOCK as u64;

/// What a character in a seat does with its own body: nothing but look around.
/// The use key stays, because letting go of it and pressing it again leaves the
/// seat (`craft_seats::vehicle_seats`). The key that docks stays for the same
/// reason.
fn at_rest(command: &Command) -> Command {
    Command {
        buttons: command.buttons & buttons::USE,
        extra: command.extra & DOCK,
        ..command.idle()
    }
}

/// `Stage::InputVehicleControls`: the commands of seated players become the
/// controls of their crafts. Their characters only look around in the
/// meantime.
#[allow(clippy::type_complexity)]
pub(super) fn vehicle_controls(
    (level, scripts, clock, rulebook): (Res<Static>, Res<Scripts>, Res<Clock>, Res<RuleBookRes>),
    (mut inputs, mut seat_inputs): (ResMut<Inputs>, ResMut<sim_world::SeatInputs>),
    mut crafts: Query<(&mut CraftBody, &mut Seats, Option<&CraftSystems>)>,
    mut people: Query<(&Id, Option<&Avatar>, &mut Fighting, &mut Player, &Attached)>,
) {
    let lent = super::lent(&scripts.state.party);
    let mut asked: Vec<(SimId, Seat, Option<Command>)> = Vec::new();
    for (id, avatar, mut fighting, mut player, on) in &mut people {
        let AttachSlot::Seat(_) = on.slot else {
            continue;
        };
        let Some(seat) = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent) else {
            continue;
        };
        let mut command = inputs.0.get(seat).copied();
        let rest = command.as_ref().map(at_rest);
        if let Some(command) = &mut command {
            command.extra &= !(fighting.0.last_command.extra & DOCK);
        }
        asked.push((id.0, seat, command));
        if let (Some(command), Some(rest)) = (command, rest) {
            inputs.0.insert(seat, rest);
            seat_inputs.insert(seat, rest);
            fighting.0.last_command = rest;
            // The movement of the character, which does this for everybody on
            // foot, does not run.
            player.0.command_angles = command.angles;
            player.0.command_aim = command.aim;
            crate::motion::look_around(&mut player.0, command.angles, &rulebook.0);
        }
    }
    asked.sort_unstable_by_key(|(id, ..)| *id);
    let of = |id: SimId| {
        let at = asked.binary_search_by_key(&id, |(id, ..)| *id).ok()?;
        Some(&asked[at])
    };
    let predicting = clock.reason == StepReason::Predict;
    for (mut craft, mut seats, systems) in &mut crafts {
        let Some(vehicle) = level.0.vehicles().vehicle(craft.class) else {
            continue;
        };
        let is_disabled = vehicle.is_disabled(systems);
        let steering = vehicle.steering(&seats);
        let mut control = None;
        for (nth, state) in seats.0.iter_mut().enumerate() {
            let Some((_, _, command)) = state.occupant.and_then(of) else {
                state.fires = 0;
                continue;
            };
            let frame = command.as_ref().map(control_of);
            if command.is_some() || !predicting {
                state.fires = command.as_ref().map_or(0, fires);
            }
            let aims = (vehicle.seats.get(nth))
                .is_some_and(|seat| seat.controls("turret") || seat.controls("weapon"));
            if let Some(frame) = frame.filter(|_| aims) {
                state.aim = frame.look;
            }
            if steering == Some(nth) {
                control = Some(frame);
            }
        }
        match control {
            _ if is_disabled => craft.control = ControlFrame::default(),
            // A client has no commands of the other players. It keeps what the
            // host said last.
            Some(None) if predicting => {}
            // A player whose commands do not arrive lets go of everything.
            Some(frame) => craft.control = frame.unwrap_or(ControlFrame::default()),
            // Nobody steers, or a character without a player does. An AI pilot
            // writes its controls later in the tick (`craft_pilots::vehicle_steer`).
            None if predicting && steering.is_some() => {}
            None => craft.control = ControlFrame::default(),
        }
    }
}

/// `Stage::MoveSpaceFrames`: what depends on where the frame of the cell is.
pub(super) fn space_frames() {}

/// The hulls of all crafts, by rising number.
pub(super) fn hulls<'a>(
    catalog: &VehicleCatalog,
    crafts: impl Iterator<Item = (&'a Id, &'a CraftBody)>,
) -> Vec<Hull> {
    let mut hulls: Vec<Hull> = crafts
        .filter_map(|(id, craft)| {
            let vehicle = catalog.vehicle(craft.class)?;
            Some(Hull::of(id.0, vehicle, &craft.body))
        })
        .collect();
    hulls.sort_unstable_by_key(|hull| hull.id);
    hulls
}

/// The boxes of all crafts that a character on foot runs into.
pub(super) fn hull_bodies<'a>(
    catalog: &VehicleCatalog,
    crafts: impl Iterator<Item = (&'a Id, &'a CraftBody)>,
) -> Vec<Body> {
    hulls(catalog, crafts)
        .iter()
        .flat_map(Hull::bodies)
        .collect()
}

/// `Stage::MoveVehicles`: the handling model of each craft moves it. A craft
/// without one goes on as it did in the last tick, as a body does in a vacuum. A
/// craft that is held by another one is moved with it later (`attach`).
///
/// A client that runs ahead of the host moves only the crafts that a player
/// steers. For another player it has the last command that the host sent. The
/// other crafts stay where the host said.
#[allow(clippy::type_complexity)]
pub(super) fn vehicles(
    (clock, level, physics, rulebook): (
        Res<Clock>,
        Res<Static>,
        Res<CellPhysics>,
        Res<RuleBookRes>,
    ),
    objects: Query<&Object>,
    mut free: Query<
        (
            &Id,
            &mut CraftBody,
            Option<&CraftStats>,
            Option<&CraftSystems>,
            Option<&Seats>,
        ),
        Without<Attached>,
    >,
    held: Query<(&Id, &CraftBody), With<Attached>>,
    people: Query<(&Id, Option<&Avatar>), With<Attached>>,
    (inputs, scripts): (Res<Inputs>, Res<Scripts>),
) {
    if clock.msec == 0 {
        return;
    }
    let catalog = &**level.0.vehicles();
    let full = rulebook.0.movement.air.gravity * collision::UNIT;
    let mut all_hulls = hulls(
        catalog,
        free.iter().map(|(id, craft, ..)| (id, craft)).chain(&held),
    );
    let mut crafts: Vec<_> = free.iter_mut().collect();
    crafts.sort_unstable_by_key(|(id, ..)| id.0);
    let own: Option<Vec<SimId>> = (clock.reason == StepReason::Predict).then(|| {
        let lent = super::lent(&scripts.state.party);
        (people.iter())
            .filter(|(id, avatar)| {
                super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)
                    .is_some_and(|seat| inputs.0.get(seat).is_some())
            })
            .map(|(id, _)| id.0)
            .collect()
    });
    let states = door_states(&level.0, &objects);
    level.0.with(states.as_deref(), |world| {
        for (id, craft, stats, systems, seats) in &mut crafts {
            if craft.contact.craft().is_some() {
                continue;
            }
            let Some(vehicle) = catalog.vehicle(craft.class) else {
                go_on(craft, clock.msec);
                continue;
            };
            // Nothing slows a ship down whose engines are dead.
            if physics.medium == Medium::Vacuum && vehicle.is_disabled(*systems) {
                go_on(craft, clock.msec);
                continue;
            }
            if let Some(own) = &own {
                let pilot = seats.and_then(|seats| seats.0[vehicle.steering(seats)?].occupant);
                if pilot.is_none_or(|pilot| !own.contains(&pilot)) {
                    continue;
                }
            }
            // A ship that comes out of the air flies on with its numbers for a
            // vacuum.
            let wanted = vehicle.tuning(physics.medium);
            let changed = craft.tuning != wanted;
            if changed {
                craft.tuning = wanted;
                craft.model = [0; sim_world::craft::MODEL_BYTES];
            }
            let Some(tuning) = catalog.tuning(craft.tuning) else {
                go_on(craft, clock.msec);
                continue;
            };
            let known = stats.filter(|_| !changed).copied();
            let Some(stats) = known.or_else(|| catalog.stats_of(craft, *systems)) else {
                continue;
            };
            let step = HandlingStep {
                msec: clock.msec,
                numbers: &tuning.numbers,
                vehicle,
                stats: &stats,
                medium: physics.medium,
                gravity: physics.gravity.pull(craft.body.pos.metres(), full),
                around: &Around {
                    world,
                    hulls: &all_hulls,
                    own: id.0,
                },
            };
            tuning.model.step(craft, &step);
            if let Ok(at) = all_hulls.binary_search_by_key(&id.0, |hull| hull.id) {
                all_hulls[at] = Hull::of(id.0, vehicle, &craft.body);
            }
        }
    });
}

/// Moves a craft that has no handling model.
fn go_on(craft: &mut CraftBody, msec: u32) {
    let RigidState { vel, spin, .. } = craft.body;
    if vel != [0.0; 3] || spin != [0.0; 3] {
        drift(&mut craft.body, msec);
    }
}

/// Moves and turns a body for `msec` without any force on it. A body at the edge
/// of its cell stops there.
pub(super) fn drift(body: &mut RigidState, msec: u32) {
    match body.pos.moved(body.vel, msec) {
        Some(pos) => body.pos = pos,
        None => body.vel = [0.0; 3],
    }
    if body.spin != [0.0; 3] {
        let seconds = f64::from(msec) / 1_000.0;
        body.rot = body.rot.turned(body.spin.map(f64::from), seconds);
    }
}

/// `Stage::PostVehicleSystems`: the authority works out what each craft can do
/// now with its parts. Then crafts dock and leave their ports.
pub(super) fn vehicle_systems(world: &mut World) {
    if world.resource::<Clock>().reason != StepReason::Predict {
        stats(world);
    }
    super::craft_docks::docks(world);
}

fn stats(world: &mut World) {
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.query::<(&CraftBody, Option<&CraftSystems>, &mut CraftStats)>();
    for (craft, systems, mut stats) in crafts.iter_mut(world) {
        if let Some(now) = level.vehicles().stats_of(craft, systems) {
            stats.set_if_neq(now);
        }
    }
}

/// What has neither the body of a craft nor that of a character.
type NoBody = (Without<CraftBody>, Without<Player>);

/// `Stage::PostAttach`: everything that is attached to a craft goes where the
/// craft went. A fighter in a hangar goes before its own pilot.
pub(super) fn attach(
    mut crafts: Query<(&Id, &mut CraftBody, Option<&Attached>)>,
    mut riders: Query<(&Attached, &mut Player), Without<CraftBody>>,
    mut things: Query<(&Attached, &mut Placed), NoBody>,
) {
    if riders.is_empty() && things.is_empty() && !crafts.iter().any(|(.., on)| on.is_some()) {
        return;
    }
    let mut placed: Vec<(SimId, RigidState)> = (crafts.iter())
        .filter(|(.., on)| on.is_none())
        .map(|(id, craft, _)| (id.0, craft.body))
        .collect();
    placed.sort_unstable_by_key(|(id, _)| *id);
    let mut waiting: Vec<(SimId, Attached)> = (crafts.iter())
        .filter_map(|(id, _, on)| Some((id.0, *on?)))
        .collect();
    waiting.sort_unstable_by_key(|(id, _)| *id);
    let find = |placed: &[(SimId, RigidState)], id: SimId| {
        let at = placed.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        Some(placed[at].1)
    };
    for _ in 0..MAX_DEPTH {
        let mut found = Vec::new();
        waiting.retain(|(id, on)| {
            let body = find(&placed, on.parent).and_then(|parent| parent.carry(&on.local));
            found.extend(body.map(|body| (*id, body)));
            body.is_none()
        });
        if found.is_empty() {
            break;
        }
        placed.extend(found);
        placed.sort_unstable_by_key(|(id, _)| *id);
    }
    for (id, mut craft, on) in &mut crafts {
        if let (Some(_), Some(body)) = (on, find(&placed, id.0)) {
            craft.body = body;
        }
    }
    for (on, mut player) in &mut riders {
        if let Some(body) = find(&placed, on.parent).and_then(|parent| parent.carry(&on.local)) {
            player.0.origin = math::scale(body.pos.metres_f32(), 1.0 / collision::UNIT);
            player.0.velocity = math::scale(body.vel, 1.0 / collision::UNIT);
        }
    }
    for (on, mut thing) in &mut things {
        if let Some(body) = find(&placed, on.parent).and_then(|parent| parent.carry(&on.local)) {
            thing.0 = body.pos.metres_f32();
        }
    }
}

/// `Stage::PostSpaceCrossings`: who stands in a portal is noted for the
/// universe.
pub(super) fn space_crossings() {}

/// `Stage::StorySpaceTravel`: requests to travel and the checks before a jump.
pub(super) fn space_travel() {}
