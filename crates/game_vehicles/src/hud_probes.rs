//! Checks of the lines that name a key for a vehicle nearby. The simulation is the game's own, and
//! a project has changed its rules.

use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce;
use kjk_game::ship_inside::{view_from_room, view_in_area};
use sim::probe::{Checks, check};
use sim::{Command, CraftAtPort, Presented, RuleBook, Seat, notice::Notice};
use vehicle_probes::Drive;
use vehicle_probes::docks::{GAP_M, Voyage};
use vehicle_probes::{forced, port_crews};

use super::*;

fn scene(level: Level) -> SceneSwap {
    SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: false,
        resolver: None,
        step: None,
    }
}

/// The line at the bike that stands beside the player, and whether the simulation lets the player
/// get on it, when characters reach vehicles that are `reach` metres away.
fn at_the_bike(reach: f32) -> Result<(Option<String>, bool), String> {
    let mut drive = Drive::bike()?;
    let book = drive.change_rules(|book| book.vehicles.seats.reach_m = reach)?;
    drive.step(Command::default(), None);
    let now = Arc::new(drive.snapshot()?);

    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(Presented::shared(now), Vec::new()));
    world.insert_resource(OwnSeat(Seat(0)));
    world.insert_resource(ActiveRules(book));
    world.insert_resource(scene(drive.level().clone()));
    world.spawn(Screen);
    let done = world.run_system_once(enter);
    done.map_err(|error| error.to_string())?;
    let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
    let line = lines.iter(&world).next().map(|text| text.0.clone());

    let vehicle = drive.vehicle();
    drive.step(
        Command::default(),
        Some(Action::EnterSeat { vehicle, seat: 0 }),
    );
    let is_refused = drive.notices().contains(&Notice::OutOfReach);
    Ok((line, !is_refused))
}

/// The line is there when the character can get on the bike, and only then.
fn seat_in_reach() -> Result<String, String> {
    let (near, gets_on) = at_the_bike(3.0)?;
    let (far, still_gets_on) = at_the_bike(0.5)?;
    check(
        near.is_some() && gets_on && far.is_none() && !still_gets_on,
        format!(
            "with a reach of 3 m the line is {near:?}. With a reach of 0.5 m it is {far:?}, and the simulation refuses the bike"
        ),
    )
}

/// The line about a seat, and what the key asks for, in the game of `who`. `own` is what this game
/// has of the world, `here` is the snapshot of the cell with the character, and `level` is its level.
/// Characters reach seats that are `reach` metres away.
fn key_of(
    own: OwnView,
    (who, here): (Seat, &Arc<Snapshot>),
    level: &Level,
    reach: f32,
) -> Result<(Option<String>, Vec<Action>), String> {
    let mut book = RuleBook::defaults();
    book.vehicles.seats.reach_m = reach;
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(
        Presented::shared(Arc::clone(here)),
        Vec::new(),
    ));
    world.insert_resource(OwnSeat(who));
    world.insert_resource(ActiveRules(Arc::new(book)));
    world.insert_resource(own);
    world.insert_resource(Outgoing::default());
    let mut keys = Actions::default();
    keys.set_pressed(KeyAction::Use);
    world.insert_resource(keys);
    world.insert_resource(scene(level.clone()));
    world.spawn(Screen);
    let done = world.run_system_once(enter);
    done.map_err(|error| error.to_string())?;
    let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
    let line = lines.iter(&world).next().map(|text| text.0.clone());
    let asked = std::mem::take(&mut world.resource_mut::<Outgoing>().0);
    Ok((line, asked))
}

/// Whether the key asks for the seat `nth` of `craft` and for nothing else.
fn asks_for(asked: &[Action], craft: SimId, nth: u8) -> bool {
    matches!(asked, [Action::EnterSeat { vehicle, seat }] if (*vehicle, *seat) == (craft, nth))
}

/// Somebody who came out of a boarding pod in a courier. The line at the port and the key lead
/// back into the pod while the character reaches the port, which is 1 m away. When the port of the
/// pod leads into an area, nobody gets into the pod from a room. The host says so. The line and the
/// key leave out the pod then, and they may still offer a seat of the courier.
fn pod_at_the_port() -> Result<String, String> {
    let there = forced::boarded()?;
    let (outside, room) = (Arc::new(there.outside), Arc::new(there.room));
    let at_port = |reach: f32, ports: &[CraftAtPort]| {
        let own = view_from_room(Arc::clone(&outside), Arc::clone(&room), there.ship);
        let mut own = own.ok_or("the courier is gone")?;
        own.ports = ports.into();
        key_of(own, (there.boarder, &room), &there.level, reach)
    };
    let (near, asked) = at_port(3.0, &[])?;
    let (far, not_asked) = at_port(0.5, &[])?;
    let (craft, entry) = (there.pod, None);
    let told = CraftAtPort {
        craft,
        entry,
        hatch: None,
    };
    let (shut, not_open) = at_port(3.0, &[told])?;
    check(
        near.is_some()
            && asks_for(&asked, there.pod, 0)
            && far.is_none()
            && not_asked.is_empty()
            && shut != near
            && !asks_for(&not_open, there.pod, 0),
        format!(
            "with a reach of 3 m the line is {near:?}, and the key asks for {asked:?}. With a reach of 0.5 m the line is {far:?}. When the port leads into an area, the line is {shut:?}, and the key asks for {not_open:?}"
        ),
    )
}

/// Somebody who came out of a boarding pod into an area. The game knows the pod only from what the
/// host told it. The line and the key lead back into the pod.
fn pod_at_an_area() -> Result<String, String> {
    let there = port_crews::at_the_port()?;
    let area = Arc::new(there.area);
    let at_port = |reach: f32, ports: &[CraftAtPort]| {
        let own = view_in_area(Arc::clone(&area), ports.to_vec());
        key_of(own, (there.who, &area), &there.level, reach)
    };
    let (near, asked) = at_port(3.0, &there.ports)?;
    let (far, _) = at_port(0.5, &there.ports)?;
    let (untold, not_asked) = at_port(3.0, &[])?;
    check(
        near.is_some()
            && asks_for(&asked, there.pod, 0)
            && far.is_none()
            && untold.is_none()
            && not_asked.is_empty(),
        format!(
            "with a reach of 3 m the line is {near:?}, and the key asks for {asked:?}. With a reach of 0.5 m the line is {far:?}. Without word of the host it is {untold:?}"
        ),
    )
}

/// The line about docking comes when the ports are within four times the reach of a port.
fn port_in_reach() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 0.0)?;
    let (gap, now) = (voyage.gap()?, voyage.drive.snapshot()?);
    let own = voyage.drive.vehicle();
    let near = |reach: f32| {
        let mut book = RuleBook::defaults();
        book.vehicles.dock.reach_m = reach;
        let book = ActiveRules(Arc::new(book));
        port_near(&now, voyage.drive.catalog(), own, Some(&book)) == Some(Port::Near)
    };
    let (usual, short) = (near(3.0), near(1.0));
    check(
        usual && !short,
        format!(
            "the ports are {gap:.1} m apart. The line is there with a reach of 3 m, and it is not there with a reach of 1 m"
        ),
    )
}

/// The way to the port of the station that a dump of the game shows. The station is on the left
/// side of the ship, a little behind it and a little higher.
fn way_to_station() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 0.0)?;
    let now = voyage.drive.snapshot()?;
    let way = way_to_port(&now, voyage.drive.catalog(), voyage.drive.vehicle());
    let way = way.ok_or("there is no port nearby")?;
    let right = Vec3::new(-0.4, GAP_M as f32, 0.3);
    check(
        way.distance(right) < 0.3,
        format!("ahead, left and up it is {way:.2} m, and {right:.2} m is right"),
    )
}

/// The probe group `keys of vehicles nearby`.
pub fn probes() -> Checks {
    vec![
        ("the key for a seat follows the rule", seat_in_reach()),
        ("the key for docking follows the rule", port_in_reach()),
        (
            "the way to a port is along the axes of the ship",
            way_to_station(),
        ),
        ("a boarder gets back into the pod", pod_at_the_port()),
        ("the key for a pod at an area", pod_at_an_area()),
    ]
}
