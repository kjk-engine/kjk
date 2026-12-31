//! The core's own systems in the stages of vehicles and space.
//!
//! The core seats characters, turns the keys of a pilot into the controls of the
//! craft, and lets the handling model of the craft move it. The models come from
//! the crates that plug into the engine (`vehicle_api::HandlingModel`), and the
//! vehicles come from records (`Level::vehicles`). A craft without a handling
//! model keeps its speed and its spin. Whoever is attached to a craft goes along
//! with it. Some of the systems here are empty. They hold the place of their
//! stage, so the order of the tick is the same in every build.

use bevy_ecs::prelude::{Commands, Entity, Or, Query, Res, ResMut, With, Without, World};
use collision::Body;
use sim_core::{InternId, SimId};
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, ControlFrame, CraftBody, CraftMissile, CraftPilot,
    CraftShots, CraftStats, CraftSystems, Helm, Load, Presence, RigidState, Seats, Tow, triggers,
    vehicle_buttons,
};
use sim_world::travel::Travel;
use sim_world::{Clock, Fighting, Id, Placed, in_party};
use vehicle_api::records::DisconnectPolicy;
use vehicle_api::{HandlingStep, VehicleCatalog, VehicleDef};

use super::craft_around::{Around, Carried, Hull};
use super::craft_detail::LastPressed;
use super::craft_hulls::Hulls;
use super::scripts::Scripts;
use super::{Avatar, Inputs, Object, Player, PlayerSheet, RuleBookRes, Static, StepReason};
use super::{craft_minds, craft_systems, craft_travel, craft_turrets, door_states, sheet_of};
use crate::action::Action;
use crate::components::ModComponentTables;
use crate::input::{Command, buttons};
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
/// one, or can have a creature that somebody rides. Without any of them the
/// stages of vehicles are left out.
pub(super) fn any_craft(
    crafts: Query<(), OfCraft>,
    shots: Res<CraftShots>,
    level: Res<Static>,
) -> bool {
    !crafts.is_empty() || !shots.0.is_empty() || level.0.vehicles().mounts().next().is_some()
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

/// Which of its guns a player in a seat fires, whether the player wants another
/// target for the missiles, and what gets power first.
fn fires(command: &Command) -> u8 {
    let is_down = |button: u16| command.buttons & button != 0;
    [
        (is_down(buttons::ATTACK), triggers::FIRST),
        (is_down(buttons::ALT_ATTACK), triggers::SECOND),
        (command.extra & NEXT_TARGET != 0, triggers::NEXT),
        (command.extra & TARGET_LOCK != 0, triggers::LOCK),
    ]
    .into_iter()
    .chain(
        (vehicle_buttons::POWER.iter().zip(triggers::POWER))
            .map(|(key, bit)| (command.extra & u64::from(*key) != 0, bit)),
    )
    .filter(|(is_down, _)| *is_down)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// The key that picks the next target.
const NEXT_TARGET: u64 = vehicle_buttons::NEXT_TARGET as u64;

/// The key that locks the missiles on the target at the crosshair.
const TARGET_LOCK: u64 = vehicle_buttons::TARGET_LOCK as u64;

/// The keys that work once for each time they go down: the one that docks, the one for the
/// escape pod, the one that uses an object, the two that choose a target, and those that share the
/// power.
const ONCE: u64 = {
    let [engines, shields, weapons, systems] = vehicle_buttons::POWER;
    let power = engines | shields | weapons | systems;
    let own = vehicle_buttons::DOCK | vehicle_buttons::EJECT | vehicle_buttons::USE_OBJECT;
    (own | power) as u64 | NEXT_TARGET | TARGET_LOCK
};

/// What a character in a seat does with its own body: nothing but look around.
/// The use key stays, because letting go of it and pressing it again leaves the
/// seat (`craft_seats::vehicle_seats`). The keys that work once stay for the same
/// reason.
fn at_rest(command: &Command) -> Command {
    Command {
        buttons: command.buttons & buttons::USE,
        extra: command.extra & ONCE,
        ..command.idle()
    }
}

/// A character in a seat.
struct Seated {
    id: SimId,
    party: bool,
    faction: Option<u8>,
    /// A player plays it.
    is_keyed: bool,
    /// It is awake. Somebody who is knocked out or dies in open space stays in the seat and does
    /// nothing there.
    is_able: bool,
    /// What the player asks for. There is none when the player has no connection, when the
    /// player's client does not have the cell yet, or on a client that does not know it.
    command: Option<Command>,
    /// The pitch and the yaw of the view, in degrees.
    view: [f32; 2],
}

/// Whether the player of a character in a seat is there after a tick of `msec`. `was`
/// says it for the tick before.
fn presence(who: &Seated, was: Presence, msec: u32) -> Presence {
    match (was, who.is_keyed, who.command.is_some()) {
        (_, true, true) => Presence::Here,
        (Presence::Away(for_ms), true, false) => Presence::Away(for_ms.saturating_add(msec)),
        (_, true, false) => Presence::Away(msec),
        (Presence::Never, false, _) => Presence::Never,
        // The player plays another character now, or the guest of a companion left.
        // Nobody can say that this one comes back, so no time goes by.
        (_, false, _) => Presence::Away(0),
    }
}

/// What a vehicle does about its pilot who is not there.
enum Takeover {
    /// The ship's own pilot flies.
    Pilot(CraftPilot),
    /// The player is back, somebody of the party took the ship, or nobody is on board any more.
    HandBack,
    /// The vehicle is removed.
    Remove,
}

/// What `vehicle` does now about its pilot with the policy `on_disconnect`
/// (`VehicleDef::on_disconnect`).
///
/// With the policy `ai` the ship's own pilot flies while the player of the pilot is
/// away. In space it also flies when the pilot's seat is empty and somebody is in
/// another seat, or when a player walks about inside of the ship (`is_walked`).
///
/// With the policy `despawn` the vehicle stays for some time and is then removed. Its
/// characters stay where they are. They could not stay in a vacuum, so a ship in space
/// waits for them. A vehicle with another player on board stays too, and so does a ship as long as
/// it has an inside (`has_inside`), because nobody would get out of there without the ship.
///
/// A ship that carries out an order goes on with it when its pilot gets up.
///
/// A ship whose controls a player or a companion takes has no pilot of another side any more.
/// An AI pilot who flies for a stranger in the pilot's seat stops when the stranger is knocked out
/// or dies.
fn takeover(
    (vehicle, on_disconnect): (&VehicleDef, DisconnectPolicy),
    (seats, crew): (&Seats, &[Option<&Seated>]),
    (body, floats): (&CraftBody, bool),
    (pilot, helm): (Option<&CraftPilot>, Option<&Helm>),
    (has_inside, is_walked): (bool, bool),
) -> Option<Takeover> {
    let player = |nth: usize| seats.0[nth].player;
    let steering = vehicle.steering(seats);
    let is_away = steering.is_some_and(|nth| matches!(player(nth), Presence::Away(_)));
    let record = &vehicle.record;
    match on_disconnect {
        DisconnectPolicy::Wait => {}
        DisconnectPolicy::Ai => {
            let is_adrift =
                steering.is_none() && floats && body.contact.craft().is_none() && helm.is_none();
            let first = (crew.iter().flatten().next())
                .map(|first| (first.party, first.faction))
                .or_else(|| is_walked.then_some((true, None)));
            if let Some((party, faction)) = first.filter(|_| is_away || is_adrift) {
                let skill = record.autopilot.as_deref().filter(|_| pilot.is_none())?;
                return Some(Takeover::Pilot(CraftPilot {
                    party,
                    stands_in: true,
                    ..CraftPilot::new(
                        InternId::of(skill),
                        super::craft_spawn::faction_or_neutral(faction),
                    )
                }));
            }
        }
        DisconnectPolicy::Despawn => {
            let most_ms = u64::from(record.despawn_after_s) * 1_000;
            let is_over = steering.is_some_and(|nth| match player(nth) {
                Presence::Away(for_ms) => for_ms > 0 && u64::from(for_ms) >= most_ms,
                _ => false,
            });
            let has_player = seats.0.iter().any(|seat| seat.player == Presence::Here);
            if is_over && !has_player && !has_inside && !floats {
                return Some(Takeover::Remove);
            }
        }
    }
    // A stranger in the pilot's seat keeps the AI pilot that flies for them
    // (`craft_minds::man_the_seats`). A player or a companion there has taken the ship from
    // the pilot of somebody else, who would fly for the other side again when they get up.
    let steers = steering.and_then(|nth| crew[nth]);
    let is_ours = steers.is_some_and(|who| who.is_keyed || who.party);
    let is_able = steers.is_some_and(|who| who.is_able);
    pilot
        .is_some_and(|pilot| match pilot.stands_in {
            true => !is_able || is_ours,
            false => is_ours && !pilot.party,
        })
        .then_some(Takeover::HandBack)
}

/// The crafts that people sit in.
type Manned = (
    &'static Id,
    Entity,
    &'static mut CraftBody,
    &'static mut Seats,
    Option<&'static CraftSystems>,
    Option<&'static CraftPilot>,
    Option<&'static Helm>,
    Option<&'static CraftStats>,
);

/// Whether a player steers by hand. An order for the helm ends when the player begins
/// to do so.
pub(super) fn is_by_hand(control: &ControlFrame) -> bool {
    control.translate != [0; 3]
        || control.rotate != [0; 3]
        || control.buttons & (vehicle_buttons::BOOST | vehicle_buttons::BRAKE) != 0
}

/// `Stage::InputVehicleControls`: the commands of seated players become the
/// controls of their crafts. Their characters only look around in the
/// meantime. In an open seat without guns a character also fires its pistol. A creature that
/// is ridden gets its pace and its direction here. When the player of a pilot is not there, the
/// vehicle does what its record or a mod says ([`takeover`]). An order for the helm ends when somebody
/// steers by hand.
#[allow(clippy::type_complexity)]
pub(super) fn vehicle_controls(
    (level, scripts, clock, rulebook, physics, components, (modes, held)): (
        Res<Static>,
        Res<Scripts>,
        Res<Clock>,
        Res<RuleBookRes>,
        Res<CellPhysics>,
        Option<Res<ModComponentTables>>,
        (Res<super::modes::ActiveSimModes>, Res<super::scene::Held>),
    ),
    (mut inputs, mut seat_inputs, mut last, late, insides): (
        ResMut<Inputs>,
        ResMut<sim_world::SeatInputs>,
        ResMut<LastPressed>,
        Res<super::craft_seats::Late>,
        Res<super::craft_seats::Insides>,
    ),
    (mut crafts, all, creatures): (
        Query<Manned>,
        Query<(), With<CraftBody>>,
        Query<(&Player, &Fighting), Without<Attached>>,
    ),
    mut people: Query<(
        &Id,
        Option<&Avatar>,
        (Option<&Object>, Option<&PlayerSheet>),
        &mut Fighting,
        &mut Player,
        &Attached,
    )>,
    mut commands: Commands,
) {
    let lent = super::lent(&scripts.state.party);
    let mut asked: Vec<Seated> = Vec::new();
    for (id, avatar, (object, sheet), mut fighting, mut player, on) in &mut people {
        let Some(nth) = on.slot.seat() else {
            continue;
        };
        let mut seated = Seated {
            id: id.0,
            party: in_party(avatar, &fighting.0),
            faction: fighting.0.faction,
            is_keyed: false,
            is_able: fighting.0.alive(),
            command: None,
            view: [player.0.view[0], player.0.view[1]],
        };
        let Some(seat) = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent) else {
            asked.push(seated);
            continue;
        };
        let mut command = inputs.0.get(seat).copied();
        let own_seat = crafts.iter().find(|(craft, ..)| craft.0 == on.parent);
        let has_free_hands = !scripts.state.party.restrict
            && own_seat.is_some_and(|(_, _, craft, seats, ..)| {
                let vehicle = level.0.vehicles().vehicle(craft.class);
                let seat = vehicle.and_then(|vehicle| vehicle.seats.get(usize::from(nth)));
                (seat.zip(seats.0.get(usize::from(nth))))
                    .is_some_and(|(seat, state)| craft_minds::frees_the_hands(seat, state))
            });
        let shoots = has_free_hands
            && seated.is_able
            && craft_minds::has_pistol(&sheet_of(sheet, object), &fighting.0, &rulebook.0);
        let rest = command.as_ref().map(|command| {
            let mut rest = match shoots {
                true => craft_minds::with_pistol(at_rest(command), command),
                false => at_rest(command),
            };
            // The keys of the vehicle work in every combat mode. The character has only
            // those that the mode leaves to it, as on foot (`movement::restrict_seats`).
            super::modes::strip_command(&mut rest, &modes, held.world);
            rest
        });
        if let Some(command) = &mut command {
            command.extra &= !(fighting.0.last_command.extra & ONCE);
        }
        if let (Some(command), Some(rest)) = (command, rest) {
            inputs.0.insert(seat, rest);
            seat_inputs.insert(seat, rest);
            fighting.0.last_command = rest;
            if shoots {
                let puts_away = inputs.0.actions().contains(&(seat, Action::Holster));
                craft_minds::draws(&mut fighting.0, puts_away);
            }
            // The movement of the character, which does this for everybody on
            // foot, does not run.
            player.0.command_angles = command.angles;
            player.0.command_aim = command.aim;
            crate::motion::look_around(&mut player.0, command.angles, &rulebook.0);
            seated.view = [player.0.view[0], player.0.view[1]];
        }
        let command = command.filter(|_| !late.0.contains(&seat));
        let command = match seated.is_able {
            true => command,
            false => command.as_ref().map(Command::idle),
        };
        (seated.is_keyed, seated.command) = (true, command);
        asked.push(seated);
    }
    asked.sort_unstable_by_key(|seated| seated.id);
    let of = |id: SimId| {
        let at = asked.binary_search_by_key(&id, |seated| seated.id).ok()?;
        Some(&asked[at])
    };
    let predicting = clock.reason == StepReason::Predict;
    let most = usize::try_from(rulebook.0.vehicles.detail.crafts).unwrap_or(usize::MAX);
    // A station counts too, although nobody can sit in it.
    let is_large = !predicting && all.iter().count() > most;
    last.clear();
    for (id, entity, mut craft, mut seats, systems, pilot, helm, stats) in &mut crafts {
        let Some(vehicle) = level.0.vehicles().vehicle(craft.class) else {
            continue;
        };
        let is_disabled = vehicle.is_disabled(systems);
        if is_large && !is_disabled {
            last.note(id.0, &craft.control, &seats);
        }
        let steering = vehicle.steering(&seats);
        let mut control = None;
        // What the seats besides that of the pilot press.
        let mut also = 0;
        for (nth, state) in seats.0.iter_mut().enumerate() {
            let who = state.occupant.and_then(of);
            // Who gets in or out does nothing else.
            let is_busy = state.is_busy();
            let msec = u16::try_from(clock.msec).unwrap_or(u16::MAX);
            state.busy_ms = state.busy_ms.saturating_sub(msec);
            // Only the host knows who is connected.
            if !predicting {
                state.player = who.map_or(Presence::Never, |who| {
                    presence(who, state.player, clock.msec)
                });
            }
            let Some(who) = who.filter(|who| who.is_keyed) else {
                state.fires = 0;
                continue;
            };
            let idle = || who.command.as_ref().map(Command::idle);
            let command = &if is_busy { idle() } else { who.command };
            let frame = command.as_ref().map(control_of);
            if command.is_some() || !predicting {
                state.fires = command.as_ref().map_or(0, fires);
            }
            // Nobody turns the guns of somebody who is knocked out.
            if command.is_some() && who.is_able {
                let view = (&craft.body, who.view);
                state.aim = craft_turrets::follow(vehicle, (nth, state.aim), view, clock.msec);
            }
            if steering == Some(nth) {
                control = Some(frame);
            } else if let Some(frame) = frame
                && (vehicle.seats.get(nth))
                    .is_some_and(|seat| seat.controls(craft_systems::SYSTEMS))
            {
                also |= frame.buttons & craft_systems::OF_SYSTEMS;
            }
        }
        let mount = level.0.vehicles().mount(craft.class);
        // A client leaves it to the host who steers the creatures of others.
        let steers = match control {
            Some(_) => true,
            None => predicting && super::craft_mounts::is_steered(&craft.model),
        };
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
        if !is_disabled {
            craft.control.buttons |= also;
        }
        if let (Some(helm), Some(Some(frame))) = (helm, &control) {
            match is_by_hand(frame) {
                true if helm.is_let_go => {
                    commands.entity(entity).remove::<Helm>();
                }
                false if !helm.is_let_go => {
                    let is_let_go = true;
                    commands.entity(entity).insert(Helm { is_let_go, ..*helm });
                }
                _ => {}
            }
        }
        if let Some(mount) = mount {
            let Ok((ps, fighting)) = creatures.get(entity) else {
                continue;
            };
            let book = &rulebook.0;
            let pace = super::craft_mounts::Pace::of(&ps.0, &fighting.0, clock.time_ms, book);
            let ridden = (mount, stats);
            super::craft_mounts::ride(&mut craft, ridden, (steers, pace), book, clock.msec);
        }
        if predicting {
            continue;
        }
        let crew: Vec<Option<&Seated>> = (seats.0.iter())
            .map(|seat| seat.occupant.and_then(of))
            .collect();
        let own = (&*craft, physics.is_open_space());
        let inside = (insides.has(id.0), insides.is_walked(id.0));
        let named = vehicle.record.disconnect_by.as_deref();
        let said = super::craft_docks::said_of(components.as_deref(), named, id.0);
        let policy = (vehicle, vehicle.on_disconnect(said));
        match takeover(policy, (&*seats, &crew), own, (pilot, helm), inside) {
            Some(Takeover::Pilot(pilot)) => {
                commands.entity(entity).insert(pilot);
            }
            Some(Takeover::HandBack) => {
                commands.entity(entity).remove::<CraftPilot>();
            }
            Some(Takeover::Remove) => {
                let craft = id.0;
                commands.queue(move |world: &mut World| {
                    super::craft_facts::forget(world, craft);
                    world.despawn(entity);
                });
            }
            None => {}
        }
    }
    last.sort();
}

/// `Stage::MoveSpaceFrames`: what depends on where the frame of the cell is.
pub(super) fn space_frames() {}

/// The hulls of all crafts that others run into, by rising number.
pub(super) fn hulls<'a, 'c>(
    catalog: &'c VehicleCatalog,
    crafts: impl Iterator<Item = (&'a Id, &'a CraftBody)>,
) -> Vec<Hull<'c>> {
    let mut hulls: Vec<Hull<'c>> = crafts
        .filter_map(|(id, craft)| {
            let vehicle = catalog
                .vehicle(craft.class)
                .filter(|vehicle| vehicle.is_solid())?;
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
/// craft that is held by another one is moved with it later (`attach`). One that is towed goes on
/// as it did, and the line pulls it later (`craft_tows`). A creature
/// that can be ridden has moved already, as every character does.
///
/// A client that runs ahead of the host moves only the crafts that a player
/// steers. For another player it has the last command that the host sent. The
/// other crafts stay where the host said. Missiles move later in the tick, when the
/// guns fire (`craft_guns::vehicle_weapons`).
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
            Option<&Player>,
            Option<&Travel>,
        ),
        (Without<Attached>, Without<CraftMissile>),
    >,
    held: Query<(&Id, &CraftBody, &Attached)>,
    (people, lines): (Query<(&Id, Option<&Avatar>), With<Attached>>, Query<&Tow>),
    (inputs, scripts): (Res<Inputs>, Res<Scripts>),
) {
    if clock.msec == 0 {
        return;
    }
    let catalog = &**level.0.vehicles();
    let full = rulebook.0.movement.air.gravity * collision::UNIT;
    let mut all_hulls = Hulls::new(hulls(
        catalog,
        (free.iter().map(|(id, craft, ..)| (id, craft)))
            .chain(held.iter().map(|(id, craft, _)| (id, craft))),
    ));
    let carried = Carried::of(held.iter().map(|(id, _, on)| (id.0, on.parent)));
    let towed: Vec<SimId> = lines.iter().map(|tow| tow.craft).collect();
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
    level.0.with_for_crafts(states.as_deref(), |world| {
        for (id, craft, stats, systems, seats, creature, travel) in &mut crafts {
            if let Some(creature) = creature {
                super::craft_mounts::follow(craft, &creature.0, clock.msec);
                continue;
            }
            if craft.contact.craft().is_some() {
                continue;
            }
            let Some(vehicle) = catalog.vehicle(craft.class) else {
                go_on(craft, clock.msec);
                continue;
            };
            // Nothing slows a ship down whose engines are dead, and a towed one does not use them.
            let is_towed = towed.contains(&id.0);
            if physics.is_open_space() && (is_towed || vehicle.is_disabled(*systems)) {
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
                craft.rails = None;
            }
            let Some(tuning) = catalog.tuning(craft.tuning) else {
                go_on(craft, clock.msec);
                continue;
            };
            let known = stats.filter(|_| !changed).copied();
            let load = stats.map_or_else(Load::default, |stats| stats.load);
            let rules = || craft_systems::part_rules(&rulebook.0);
            let anew = || catalog.stats(craft, *systems, load, &rules());
            let Some(mut stats) = known.or_else(anew) else {
                continue;
            };
            // Dead engines push nothing. The brakes still work.
            if vehicle.is_disabled(*systems) {
                let [_, brakes, ..] = stats.thrust;
                stats.thrust = [0.0, brakes, 0.0, 0.0, 0.0, 0.0];
                stats.turn = [0.0; 3];
                stats.pull = [0.0; 2];
            }
            let hull = Hull::of(id.0, vehicle, &craft.body);
            let flies = tuning.model.flies();
            let step = HandlingStep {
                msec: clock.msec,
                numbers: &tuning.numbers,
                vehicle,
                path: catalog.path(vehicle),
                stats: &stats,
                medium: physics.medium,
                gravity: physics.gravity.pull(craft.body.pos.metres(), full),
                around: &Around::new(world, (&all_hulls, &carried), &hull, flies, clock.msec),
                book: &rulebook.0,
            };
            match travel.filter(|travel| travel.is_on_way()) {
                Some(travel) => {
                    let control = craft.control;
                    craft.control = craft_travel::held(travel, control);
                    tuning.model.step(craft, &step);
                    craft.control = control;
                }
                None => tuning.model.step(craft, &step),
            }
            all_hulls.put(Hull::of(id.0, vehicle, &craft.body));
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

/// `Stage::PostVehicleSystems`: the parts of the crafts do their work, which changes
/// what each craft can do. Then crafts dock and leave their ports, tow lines pull, ships use objects
/// in space, and crafts that nobody needs any more break up.
pub(super) fn vehicle_systems(world: &mut World) {
    craft_systems::run(world);
    super::craft_docks::docks(world);
    super::craft_decks::run(world);
    super::craft_tows::run(world);
    if world.resource::<Clock>().reason != StepReason::Predict {
        super::craft_repairs::run(world);
        super::craft_objects::run(world);
        super::craft_pods::crews_leave(world);
        super::craft_pods::break_up(world);
    }
    super::ship_fight::step(world);
}

/// What has neither the body of a craft nor that of a character.
type NoBody = (Without<CraftBody>, Without<Player>);

/// `Stage::PostAttach`: everything that is attached to a craft goes where the
/// craft went. A fighter in a hangar goes before its own pilot. Who has a seat from a distance
/// stays where it is.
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
        if matches!(on.slot, AttachSlot::Remote(_)) {
            if player.0.velocity != [0.0; 3] {
                player.0.velocity = [0.0; 3];
            }
            continue;
        }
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
