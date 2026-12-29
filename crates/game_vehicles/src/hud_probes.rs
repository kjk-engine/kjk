//! Checks of the lines that name a key for a vehicle nearby. The simulation is the game's own, and
//! a project has changed its rules.

use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce;
use kjk_game::ship_inside::view_from_room;
use sim::probe::{Checks, check};
use sim::{Command, Presented, RuleBook, Seat, notice::Notice};
use vehicle_probes::Drive;
use vehicle_probes::docks::{GAP_M, Voyage};
use vehicle_probes::forced;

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

/// Somebody who came out of a boarding pod in a courier. The line at the port and the key lead
/// back into the pod while the character reaches the port, which is 1 m away.
fn pod_at_the_port() -> Result<String, String> {
    let there = forced::boarded()?;
    let (outside, room) = (Arc::new(there.outside), Arc::new(there.room));
    let at_port = |reach: f32| {
        let mut book = RuleBook::defaults();
        book.vehicles.seats.reach_m = reach;
        let mut world = World::new();
        world.insert_resource(PresentedSnapshot(
            Presented::shared(Arc::clone(&room)),
            Vec::new(),
        ));
        world.insert_resource(OwnSeat(there.boarder));
        world.insert_resource(ActiveRules(Arc::new(book)));
        let own = view_from_room(Arc::clone(&outside), Arc::clone(&room), there.ship);
        world.insert_resource(own.ok_or("the courier is gone")?);
        world.insert_resource(Outgoing::default());
        let mut keys = Actions::default();
        keys.set_pressed(KeyAction::Use);
        world.insert_resource(keys);
        world.insert_resource(scene(there.level.clone()));
        world.spawn(Screen);
        let done = world.run_system_once(enter);
        done.map_err(|error| error.to_string())?;
        let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
        let line = lines.iter(&world).next().map(|text| text.0.clone());
        let asked = std::mem::take(&mut world.resource_mut::<Outgoing>().0);
        Ok::<_, String>((line, asked))
    };
    let (near, asked) = at_port(3.0)?;
    let (far, not_asked) = at_port(0.5)?;
    let is_pod = matches!(
        asked[..],
        [Action::EnterSeat { vehicle, seat: 0 }] if vehicle == there.pod
    );
    check(
        near.is_some() && is_pod && far.is_none() && not_asked.is_empty(),
        format!(
            "with a reach of 3 m the line is {near:?}, and the key asks for {asked:?}. With a reach of 0.5 m the line is {far:?}"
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

/// The probe group `keys of vehicles nearby`.
pub fn probes() -> Checks {
    vec![
        ("the key for a seat follows the rule", seat_in_reach()),
        ("the key for docking follows the rule", port_in_reach()),
        ("a boarder gets back into the pod", pod_at_the_port()),
    ]
}
