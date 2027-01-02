//! Checks of crews who are knocked out in open space. There is nothing to fall onto, so they stay
//! in their seats. Until they get up, they give no orders, fire no guns and repair nothing.

use collision::BoxWorld;
use sim::action::{Action, Goal, HelmOrder, TravelOrder, WingOrder};
use sim::moves::view_angles;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{Command, Level};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, Order};
use sim_world::travel::Travel;
use universe_host::probes::rig::change_world;
use vehicle_api::apart;

use crate::crew_orders::{ION, credits, part};
use crate::docks::{GAP_M, Voyage};
use crate::guns::Fight;
use crate::parts::change_of;
use crate::repairs::{damage, freighter, sit_down, strengths, with_gunner};
use crate::squads::{ally, member, pilot};
use crate::travel::{DANTOOINE, DANTOOINE_KM, TATOO_SYSTEM, Trip, catalogs, id};
use crate::turrets::{TOP_GUN, aboard, aboard_of, aim, enemy, fired};
use crate::{CELL, Drive, TICKS_A_SECOND, vehicles};

/// The seats of the freighter.
const PILOT: u8 = 0;
const TOP: u8 = 2;
const ENGINEER: u8 = 4;

/// Knocks the character `who` out for so many seconds.
fn faints(drive: &mut Drive, who: SimId, seconds: f32) -> Result<(), String> {
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    match cell.sim_mut().knock_out(who, (seconds * 1_000.0) as u64) {
        true => Ok(()),
        false => Err("the character is gone".to_string()),
    }
}

/// A pilot who is knocked out orders neither the squad nor the helm. After that both obey.
fn orders_no_ships() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let (own, player) = (fight.drive.craft, fight.drive.player);
    let wing = member(&mut fight, [-100.0, 60.0, 0.0], 0.0, (own, 1), ally())?;
    let mut told = Vec::new();
    for is_out in [true, false] {
        match is_out {
            true => faints(&mut fight.drive, player, 1.0)?,
            false => fight.wait(1.5),
        }
        fight.drive.notices();
        let orders = [
            Action::OrderWing(WingOrder::Hold),
            Action::OrderHelm(HelmOrder::Course { speed: 200 }),
        ];
        for order in orders {
            fight.drive.step(Command::default(), Some(order));
        }
        let heard = fight.drive.notices();
        fight.wait(0.1);
        let holds = matches!(pilot(&mut fight, wing)?.order, Order::Hold(_));
        let has_course = fight.drive.state()?.helm.is_some();
        told.push((fight.drive.seat()?, heard, [holds, has_course]));
    }
    check(
        told == [
            (Some(PILOT), vec![Notice::CannotUse; 2], [false; 2]),
            (Some(PILOT), vec![], [true; 2]),
        ],
        format!(
            "the seat of the pilot, what the pilot heard, and whether the squad and the helm obeyed, first while the pilot was knocked out and then after that: {told:?}"
        ),
    )
}

/// A pilot who is knocked out does not send the ship on a journey, and a pilot who is awake does.
/// The order comes before the inside of the ship is there, because the pilot falls into it then.
fn begins_no_jump() -> Result<String, String> {
    let away_m = [(DANTOOINE_KM + 20_000.0) * 1_000.0, 0.0, 0.0];
    let mut told = Vec::new();
    for is_out in [true, false] {
        let level = |level: Level| level;
        let (drive, universe, ship) = Trip::begin_in_traffic(catalogs()?, away_m, level)?;
        let mut trip = Trip::over(drive, universe, (ship, DANTOOINE), true);
        trip.drive.enter(PILOT);
        trip.drive.seated(PILOT)?;
        if is_out {
            let player = trip.drive.player;
            faints(&mut trip.drive, player, 1.0)?;
        }
        trip.fly(Command::default(), 0.1)?;
        let refused = trip.order(TravelOrder::Go(Goal::Jump(id(TATOO_SYSTEM))))?;
        let charges = matches!(trip.travel()?, Some(Travel::Charging { .. }));
        told.push((trip.drive.seat()?, refused.is_some(), charges));
    }
    check(
        told == [(Some(PILOT), true, false), (Some(PILOT), false, true)],
        format!(
            "the seat of the pilot, whether the order was refused, and whether the ship charged for the jump, first for a pilot who was knocked out and then for one who was awake: {told:?}"
        ),
    )
}

/// A pilot who is knocked out buys no parts from a workshop.
fn buys_no_parts() -> Result<String, String> {
    let level = crate::scripts::level(BoxWorld::new(), vehicles()?, &[], Vec::new())?;
    let mut voyage = Voyage::from_drive(Drive::in_level(level, true)?, GAP_M, 0.0)?;
    voyage.dock()?;
    let drive = &mut voyage.drive;
    let give = |state: &mut sim::script::State| state.gold = 10_000;
    (drive.universe.with_cell_script_state_mut(CELL, give)).ok_or("no cell")?;
    let player = drive.player;
    faints(drive, player, 1.0)?;
    let mut told = Vec::new();
    for waits_s in [0.1, 1.5] {
        drive.run(Command::default(), waits_s);
        let heard = drive.tells(part("gun_left", Some(ION)));
        told.push((drive.seat()?, heard, credits(drive)?));
    }
    check(
        told == [
            (Some(PILOT), vec![Notice::CannotUse], 10_000),
            (Some(PILOT), vec![], 8_500),
        ],
        format!(
            "the seat of the pilot, what the pilot heard, and the credits that were left, first while the pilot was knocked out and then after that: {told:?}"
        ),
    )
}

/// The turret of a player who is knocked out does not follow the view.
fn turns_no_guns() -> Result<String, String> {
    let mut fight = aboard(TOP, 0.0)?;
    let player = fight.drive.player;
    fight.drive.run(Command::default(), 0.5);
    let front = aim(&mut fight, TOP)?;
    let left = Command {
        angles: view_angles(-10.0, 90.0),
        ..Command::default()
    };
    faints(&mut fight.drive, player, 1.0)?;
    fight.drive.run(left, 0.9);
    let during = apart(front, aim(&mut fight, TOP)?);
    fight.drive.run(left, 1.1);
    let after = apart(front, aim(&mut fight, TOP)?);
    let seat = fight.drive.seat()?;
    check(
        seat == Some(TOP) && during < 0.1 && after > 30.0,
        format!(
            "the turret turned {during:.1} degrees while the gunner was knocked out, and {after:.1} degrees in the second after that. The gunner had the seat {seat:?}"
        ),
    )
}

/// How many shots a companion in a turret fires in each of three parts of 4 seconds, and whether
/// the companion is still in the seat after that. With `faints_then` the companion is knocked out
/// for the second part. The enemy is still too far away in the first part.
fn shots_of_companion(faints_then: bool) -> Result<([usize; 3], bool), String> {
    const PART_S: u16 = 4;
    let mut fight = aboard_of(with_gunner()?, PILOT, 0.0)?;
    let who = sit_down(&mut fight, TOP)?;
    let foe = enemy(&mut fight, [1_200.0, 300.0, 400.0], 200.0)?;
    let ships = [foe, fight.drive.craft];
    let mut shots = [0; 3];
    for (part, count) in shots.iter_mut().enumerate() {
        if part == 1 && faints_then {
            faints(&mut fight.drive, who, f32::from(PART_S))?;
        }
        for tick in 0..u64::from(PART_S) * TICKS_A_SECOND {
            if tick % 50 == 0 {
                for craft in ships {
                    change_of(&mut fight, craft, |systems| systems.hull = 1_800)?;
                }
            }
            fight.drive.step(Command::default(), None);
            let of_top = fired(&mut fight)?.into_iter();
            *count += of_top.filter(|shot| shot.gun == TOP_GUN).count();
        }
    }
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    Ok((shots, seats.0[usize::from(TOP)].occupant == Some(who)))
}

/// A companion who is knocked out in a turret fires no guns. After that the companion fires again.
fn fires_no_guns() -> Result<String, String> {
    let (awake, _) = shots_of_companion(false)?;
    let (shots, stays) = shots_of_companion(true)?;
    check(
        stays && awake[1] > 0 && awake[2] > 0 && shots[1] == 0 && shots[2] > 0,
        format!(
            "a companion in the turret who was awake fired {awake:?} shots in three parts of 4 s. One who was knocked out in the second part fired {shots:?} and stayed in the seat: {stays}"
        ),
    )
}

/// An AI pilot flies for a stranger in the pilot's seat. It stops when the stranger is knocked
/// out.
fn nobody_flies_for_them() -> Result<String, String> {
    let mut fight = aboard_of(with_gunner()?, TOP, 0.0)?;
    let who = sit_down(&mut fight, PILOT)?;
    let own = fight.drive.craft;
    change_world(&mut fight.drive.universe, CELL, |world| {
        let ship = world.crafts.iter_mut().find(|(id, _)| *id == own);
        if let Some((_, ship)) = ship {
            ship.pilot = Some(CraftPilot {
                stands_in: true,
                ..CraftPilot::new(
                    InternId::of("kjk.vehicles:pilot/regular"),
                    factions::NEUTRAL,
                )
            });
        }
    });
    fight.wait(1.0);
    let before = fight.drive.state()?.pilot.is_some();
    faints(&mut fight.drive, who, 5.0)?;
    fight.wait(1.0);
    let during = fight.drive.state()?.pilot.is_some();
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    let stays = seats.0[usize::from(PILOT)].occupant == Some(who);
    check(
        before && !during && stays,
        format!(
            "an AI pilot flew for the stranger: {before}. It still did so 1 s after the stranger was knocked out: {during}. The stranger stayed in the seat: {stays}"
        ),
    )
}

/// An engineer who is knocked out repairs nothing.
fn repairs_nothing() -> Result<String, String> {
    let mut fight = freighter(vehicles()?, ENGINEER)?;
    let player = fight.drive.player;
    damage(&mut fight, &[("engine", 100)])?;
    faints(&mut fight.drive, player, 3.0)?;
    fight.wait(2.9);
    let [during] = strengths(&mut fight, ["engine"])?;
    fight.wait(3.1);
    let [after] = strengths(&mut fight, ["engine"])?;
    let seat = fight.drive.seat()?;
    check(
        seat == Some(ENGINEER) && during == 100 && after > 100,
        format!(
            "the engine had 100‰ of its strength, {during}‰ after 2.9 s with an engineer who was knocked out, and {after}‰ 3 s later. The engineer had the seat {seat:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "a pilot who is knocked out orders no ships",
            orders_no_ships(),
        ),
        (
            "a pilot who is knocked out begins no jump",
            begins_no_jump(),
        ),
        ("a pilot who is knocked out buys no parts", buys_no_parts()),
        ("a gunner who is knocked out turns no guns", turns_no_guns()),
        (
            "a companion who is knocked out fires no guns",
            fires_no_guns(),
        ),
        (
            "nobody flies for a stranger who is knocked out",
            nobody_flies_for_them(),
        ),
        (
            "an engineer who is knocked out repairs nothing",
            repairs_nothing(),
        ),
    ]
}
