//! Checks of the way through the port of a station as one continuous way.
//!
//! The area behind the port is at another place than the station. People still come out where they
//! went in, as seen through the opening: as far to the side, with the same speed and in the same
//! direction. They shoot and fight through it, and a player's own computer expects all of this
//! before the host says so.

use std::collections::BTreeMap;
pub(crate) use vehicle_fixtures::passages::{ASIDE_M, LOUNGE, OFF_M, Through};

use collision::{Solid, UNIT};
use net::session::probes::conditions;
use sim::interest::AddedInterest;
use sim::module::Repute;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Snapshot, SnapshotHash, TickInput, Universe, WorldConfig, buttons};
use sim_core::math::{Vec3, dot, length, sub};
use sim_core::universe::CellFrame;
use sim_core::{CellId, SimId};
use sim_world::Missile;
use sim_world::combat::sheet::{Weapon, factions};
use universe_host::probes::player::Player;
use universe_host::probes::rig::{Begun, Rig};

use crate::boarding::stand_at;
use crate::docks::{ABOARD, FLOOR_M, frame_of, level_at};
use crate::openings::{axes, middle, seen};
use crate::ports::{SITE, STATION, TEXT, area_with};
use crate::travel::{GUEST, PILOT, Trip, level_for};
use crate::travellers::Planet;
use crate::{CELL as SPACE, COURIER, TICKS_A_SECOND, soles};

/// The inside of a second courier.
const SECOND: CellId = CellId(3);

/// The inside of a second courier with a higher number than the area. A fight at its port is
/// therefore in the area (`PortalSpec::band_owner`).
const LATER: CellId = CellId(30);

/// The rear airlock of the area with a closed hatch, and how far the hatch is behind the opening,
/// in metres. The four airlocks of the games have the same distance.
const HATCH_AT: [f32; 2] = [40.0, 12.0];
const HATCH_M: f32 = 0.95;

/// The second port of the station leads into the same area.
const REAR: &str = r#"
[[records]]
record = "probe.trade:port/rear"
[records.fields]
station = "kjk.space:station/halvane_waystation"
hardpoint = "dock_rear"
site = "probe.trade:site/hall"
door = "wp_rear"
"#;

const DOCK_REAR: u8 = 1;

/// How many shots a target gets until one of them has to hurt it.
const SHOTS: u32 = 12;

/// The level of `cell` in which people can fight.
fn armed(cell: CellId, space: &Level) -> Level {
    let level = match cell {
        // It is the inside of a courier too.
        LATER => level_for(ABOARD, space),
        _ => level_for(cell, space),
    };
    match cell {
        SPACE => level,
        _ => with_fights(level),
    }
}

/// `level` with two sides that are at war.
fn with_fights(level: Level) -> Level {
    // Only a level with the tables of a module knows who is an enemy.
    let own = level.module().map(|module| (**module).clone());
    let level = match own.map_or_else(crate::empty_module, Ok) {
        Ok(mut module) => {
            module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
            level.with_module(module)
        }
        Err(_) => level,
    };
    level.with_stage_plugins(combat_builtin::stage_plugins())
}

/// The same with a closed hatch behind the rear airlock of the area.
fn armed_with_hatch(cell: CellId, space: &Level) -> Level {
    if cell != LOUNGE {
        return armed(cell, space);
    }
    let [x, y] = HATCH_AT;
    let hatch = Solid::level(
        [x - 2.0, y + HATCH_M, 0.0],
        [x + 2.0, y + HATCH_M + 0.2, 3.0],
    );
    let airlocks = [
        ("wp_airlock", [10.0, 5.0], 35.0),
        ("wp_rear", HATCH_AT, -90.0),
    ];
    with_fights(area_with(space, ("hall", &[hatch]), &airlocks))
}

/// People go through a port at its side, in both directions.
fn at_the_side() -> Result<String, String> {
    let (mut trip, _) = Trip::at_lounge(TEXT)?;
    let [there, back] = trip.goes_there_and_back(&mut |_| Ok(()))?;
    let is_aside = |through: &Through| through.side_m[0].abs() > ASIDE_M - 0.05;
    let all = [there, back];
    check(
        all.iter().all(|one| one.is_smooth() && is_aside(one)),
        format!("into the area {there:.3?}, and back into the ship {back:.3?}"),
    )
}

/// The game is saved and loaded after every tick of the way.
fn saved_in_the_middle() -> Result<String, String> {
    let walk = |loads: bool| -> Result<(SnapshotHash, u32), String> {
        let (mut trip, _) = Trip::at_lounge(TEXT)?;
        let mut times = 0;
        trip.goes_there_and_back(&mut |trip| {
            if loads {
                times += 1;
                trip.reload()?;
            }
            Ok(())
        })?;
        Ok((trip.hash, times))
    };
    let ((plain, _), (loaded, times)) = (walk(false)?, walk(true)?);
    check(
        plain == loaded && times > 100,
        format!(
            "after {times} loads on the way the game is the same: {}",
            plain == loaded
        ),
    )
}

/// Where every bolt of the universe is, in metres.
fn bolts(universe: &mut Universe) -> Vec<(CellId, SimId, Vec3)> {
    let mut all = Vec::new();
    for cell in universe.active_cell_ids() {
        let Some(world) = universe.cell_mut(cell) else {
            continue;
        };
        let snapshot: Snapshot = world.snapshot();
        let flying = snapshot.entities.iter().filter(|one| one.missile.is_some());
        all.extend(flying.map(|one| (cell, one.id, one.position)));
    }
    all
}

fn hit_points(universe: &mut Universe, who: SimId) -> Option<i32> {
    let home = universe.entity_cell(who)?;
    Some(universe.cell_mut(home)?.entity(who)?.fighter?.hp)
}

/// Shots fly through a port in both directions, and hit somebody on the other side.
fn shots() -> Result<String, String> {
    let mut said = Vec::new();
    let mut is_right = true;
    for (from, to) in [(ABOARD, LOUNGE), (LOUNGE, ABOARD)] {
        let (mut trip, _) = Trip::at_lounge_with(TEXT, armed)?;
        let [here, there] = [(from, to), (to, from)].map(|(cell, other)| {
            let openings = seen(&trip.drive.universe, cell);
            openings.into_iter().find(|one| one.cell == other)
        });
        let (here, there) = here.zip(there).ok_or("there is no opening")?;
        let who = trip.drive.universe.seat_cell(GUEST).and_then(|cell| {
            let world = trip.drive.universe.cell_mut(cell)?;
            Some(world.snapshot().body(GUEST)?.id)
        });
        let who = who.ok_or("the second player is gone")?;
        // The target stands 1.8 m behind the opening and beside its middle.
        let floor = if to == LOUNGE { 0.0 } else { FLOOR_M };
        let [x, y, _] = there.at.apply_metres([-1.8, -ASIDE_M, 0.0]);
        let origin = [x / UNIT, y / UNIT, floor / UNIT - sim::motion::SOLE_Z];
        let universe = &mut trip.drive.universe;
        let target =
            universe.spawn_npc_in_cell(to, "ENEMY", "n_enemy", origin, 60, factions::HOSTILE_1);
        let target = target.ok_or("no number is left")?;
        // Each bolt begins 1.3 m in front of the opening and flies straight through.
        let start = here.at.apply_metres([-1.3, ASIDE_M, 0.0]);
        let along = axes(&here)[0];
        let before = hit_points(universe, target);
        let (mut shots, mut most_off, mut nearest) = (0, 0.0_f32, f32::INFINITY);
        let mut hits = false;
        // The dice decide whether a bolt that meets the target takes hit points from it.
        while !hits && shots < SHOTS {
            shots += 1;
            let universe = &mut trip.drive.universe;
            let bolt = Missile {
                owner: who,
                weapon: Weapon {
                    attack_bonus: 100,
                    ..Weapon::plain(12, 1, 6, (20, 2), 1, [0, 0, 0])
                },
                cadence_ms: 400,
                share: 1_000,
                base: start.map(|metres| metres / UNIT),
                from_ms: universe.campaign().clock.time_ms,
                velocity: along.map(|part| part * 2_300.0),
                half_size: 1.0,
                blockable: false,
                until_ms: u64::MAX,
                lob: None,
                held: None,
                scripted: false,
                power: false,
            };
            let bolt = (universe.spawn_bolt_in_cell(from, bolt)).ok_or("no number is left")?;
            let mut cells = Vec::new();
            let mut last = f32::INFINITY;
            for _ in 0..TICKS_A_SECOND / 2 {
                trip.tick(&TickInput::default())?;
                let now = bolts(&mut trip.drive.universe);
                let Some((cell, _, at)) = now.into_iter().find(|(_, id, _)| *id == bolt) else {
                    break;
                };
                // The line of the shot, as somebody in the other cell sees it.
                let (start, along, at) = match cell == from {
                    true => (start, along, at),
                    false => (there.way.apply_metres(start), there.way.turn(along), at),
                };
                let way = sub(at, start);
                let on = dot(way, along);
                let beside: Vec3 = std::array::from_fn(|axis| way[axis] - on * along[axis]);
                most_off = most_off.max(length(beside));
                last = 1.3 + 1.8 - on;
                if cells.last() != Some(&cell) {
                    cells.push(cell);
                }
            }
            nearest = nearest.min(last);
            is_right &= cells == [from, to];
            trip.fly(Command::default(), 0.1)?;
            let after = hit_points(&mut trip.drive.universe, target);
            hits = before
                .zip(after)
                .is_some_and(|(before, after)| after < before);
        }
        let after = hit_points(&mut trip.drive.universe, target);
        is_right &= hits && most_off < OFF_M;
        said.push(format!(
            "{shots} shots from the cell {} flew into the cell {}, at most {most_off:.3} m beside their line. The last tick saw them {nearest:.2} m in front of the target, which had {before:?} hit points before and {after:?} after them",
            from.0, to.0
        ));
    }
    check(is_right, said.join(". "))
}

/// An enemy on the other side of the port and the second player fight with their hands.
fn fight() -> Result<String, String> {
    let (mut trip, _) = Trip::at_lounge_with(TEXT, armed)?;
    trip.puts_before_opening((ABOARD, LOUNGE), [0.6, 0.0])?;
    let opening = seen(&trip.drive.universe, LOUNGE);
    let opening = *opening.first().ok_or("there is no opening")?;
    let [x, y, _] = opening.at.apply_metres([-0.7, 0.0, 0.0]);
    let origin = [x / UNIT, y / UNIT, -sim::motion::SOLE_Z];
    let universe = &mut trip.drive.universe;
    let enemy =
        universe.spawn_npc_in_cell(LOUNGE, "ENEMY", "n_enemy", origin, 60, factions::HOSTILE_1);
    let enemy = enemy.ok_or("no number is left")?;
    let before = hit_points(universe, enemy);
    let mut together = 0_u64;
    let mut least = before;
    for tick in 0..6 * TICKS_A_SECOND {
        let own = trip.guest_as(Command::default())?;
        let universe = &mut trip.drive.universe;
        let Some(home) = universe.entity_cell(enemy) else {
            break;
        };
        let at = universe
            .cell_mut(home)
            .and_then(|cell| cell.entity(enemy))
            .and_then(|state| state.player)
            .map(|state| soles(&state));
        let Some(mut at) = at else { break };
        if home != own.cell {
            let openings = seen(universe, own.cell);
            let here = openings.into_iter().find(|one| one.cell == home);
            at = here.ok_or("the opening is gone")?.way.apply_metres(at);
        }
        together += u64::from(home == own.cell);
        let way = sub(at, own.at);
        let mut angles = view_angles(0.0, sim::math::atan2_deg(way[1], way[0]));
        let offset = (own.looks / 360.0 * 65_536.0).round() as i32 as i16;
        angles[1] = angles[1].wrapping_sub(offset);
        let far = way[0].hypot(way[1]);
        let mut input = TickInput::default();
        input.insert(PILOT, Command::default());
        input.insert(
            GUEST,
            Command {
                angles,
                forward: if far > 1.0 { 64 } else { 0 },
                // A click every half a second.
                buttons: if far < 1.4 && tick % (TICKS_A_SECOND / 2) < 4 {
                    buttons::ATTACK
                } else {
                    0
                },
                ..Command::default()
            },
        );
        trip.tick(&input)?;
        least = hit_points(&mut trip.drive.universe, enemy).min(least);
    }
    check(
        least < before && together > 0,
        format!(
            "the enemy had {before:?} hit points and has {least:?}. The two were in the same cell for {together} ticks"
        ),
    )
}

/// A second courier at the other port of the station. The answer is its number. `inside` is the
/// cell of its inside.
fn docks_second(trip: &mut Trip, station: SimId, inside: CellId) -> Result<SimId, String> {
    let beside = trip.drive.universe.craft(trip.ship);
    let beside = beside.and_then(|craft| craft.body).ok_or("no ship")?;
    let mut at = beside.body.pos.metres_f32();
    at[1] -= 60.0;
    let still = (0.0, [0.0; 3]);
    let second = crate::guns::put_as(&mut trip.drive, COURIER, at, still, |_| {})?;
    let level = match inside {
        LATER => armed(LATER, &trip.drive.level),
        _ => level_at(ABOARD, &trip.drive.level, trip.drive.level.vehicles()),
    };
    let frame = frame_of(inside, second);
    (trip.drive.universe).activate_cell(inside, frame, level, WorldConfig::one_seat())?;
    // The first player goes over to the second ship and docks it.
    let mut input = TickInput::default();
    let leave = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    input.insert(PILOT, leave);
    trip.tick(&input)?;
    trip.fly(Command::default(), 0.2)?;
    stand_at(&mut trip.drive, PILOT, (inside, [6.0, 0.6, FLOOR_M]))?;
    let mut input = TickInput::default();
    let (vehicle, seat) = (second, 0);
    input.act(PILOT, sim::action::Action::EnterSeat { vehicle, seat });
    trip.tick(&input)?;
    trip.fly(Command::default(), 0.2)?;
    let airlock = crate::docks::AIRLOCK;
    trip.puts_before(second, (STATION, DOCK_REAR), (airlock, -90.0))?;
    trip.presses_dock()?;
    let docked = trip.contact(second);
    if docked != Some(sim_world::craft::Contact::Docked(station, DOCK_REAR)) {
        return Err(format!("the second ship is not at the port: {docked:?}"));
    }
    trip.until(Command::default(), 20.0, |trip| Ok(trip.doors() == 2))?;
    Ok(second)
}

/// Two ships at the two ports of a station, whose ports lead into the same area. The second player
/// walks out of one ship and into the other one, and each opening leads to its own ship.
fn two_ships() -> Result<String, String> {
    let text = [TEXT, REAR].concat();
    let (mut trip, station) = Trip::at_lounge(&text)?;
    docks_second(&mut trip, station, SECOND)?;
    let openings = seen(&trip.drive.universe, LOUNGE);
    let behind: Vec<CellId> = openings.iter().map(|one| one.cell).collect();
    let apart = match openings[..] {
        [one, other] => length(sub(middle(&one), middle(&other))),
        _ => return Err(format!("the area has the openings {behind:?}")),
    };
    let nothing = &mut |_: &mut Trip| Ok(());
    let out = trip.puts_before_opening((ABOARD, LOUNGE), [1.5, ASIDE_M])?;
    let first = trip.goes_straight(out, nothing)?;
    let out = trip.puts_before_opening((LOUNGE, SECOND), [1.5, -ASIDE_M])?;
    let second = trip.goes_straight(out, nothing)?;
    let arrived = trip.guest_as(Command::default())?.cell;
    // The same way back.
    let out = trip.puts_before_opening((SECOND, LOUNGE), [1.5, ASIDE_M])?;
    let third = trip.goes_straight(out, nothing)?;
    let out = trip.puts_before_opening((LOUNGE, ABOARD), [1.5, ASIDE_M])?;
    let fourth = trip.goes_straight(out, nothing)?;
    let home = trip.guest_as(Command::default())?.cell;
    let all = [first, second, third, fourth];
    check(
        behind == [ABOARD, SECOND] || behind == [SECOND, ABOARD],
        format!("the openings lead to {behind:?} and are {apart:.1} m apart"),
    )?;
    check(
        all.iter().all(Through::is_smooth) && [arrived, home] == [SECOND, ABOARD],
        format!(
            "the two openings of the area are {apart:.1} m apart. The second player came into the cells {} and {}. The four ways: {all:.3?}",
            arrived.0, home.0
        ),
    )
}

/// A fight at an airlock with a closed hatch. The cell of the area has the lower number, so the
/// fight is in the area. The hatch is close behind the opening, and nobody may be put into it. The
/// second player walks out of the ship to an enemy, hits it, and walks back into the ship while
/// the enemy is still near.
fn fight_before_a_hatch() -> Result<String, String> {
    let text = [TEXT, REAR].concat();
    let (mut trip, station) = Trip::at_lounge_with(&text, armed_with_hatch)?;
    docks_second(&mut trip, station, LATER)?;
    let out = trip.puts_before_opening((LATER, LOUNGE), [2.5, 0.0])?;
    let opening = seen(&trip.drive.universe, LOUNGE);
    let opening = opening.into_iter().find(|one| one.cell == LATER);
    let opening = opening.ok_or("there is no opening")?;
    let [x, y, _] = opening.at.apply_metres([-0.9, 0.0, 0.0]);
    let origin = [x / UNIT, y / UNIT, -sim::motion::SOLE_Z];
    let universe = &mut trip.drive.universe;
    let enemy =
        universe.spawn_npc_in_cell(LOUNGE, "ENEMY", "n_enemy", origin, 400, factions::HOSTILE_1);
    let enemy = enemy.ok_or("no number is left")?;
    let before = hit_points(universe, enemy);
    // How far each way through the opening put the player from where they had to come out, and how
    // far behind the opening they were in the area.
    let mut ways: Vec<(CellId, Through)> = Vec::new();
    let mut deepest = f32::NEG_INFINITY;
    let mut hurt_at = None;
    let mut home_at = None;
    for tick in 0..12 * TICKS_A_SECOND {
        let own = trip.guest_as(Command::default())?;
        if own.cell == LOUNGE {
            deepest = deepest.max(dot(sub(own.at, middle(&opening)), axes(&opening)[0]));
        }
        let is_hurt = hit_points(&mut trip.drive.universe, enemy) < before;
        if is_hurt && hurt_at.is_none() {
            hurt_at = Some(tick);
        }
        // They go on fighting for a second, and then they turn round and walk away.
        let flees = hurt_at.is_some_and(|at| tick > at + TICKS_A_SECOND);
        if flees && own.cell == LATER && home_at.is_none() {
            home_at = Some(tick);
        }
        if home_at.is_some_and(|at| tick > at + TICKS_A_SECOND / 2) {
            break;
        }
        let heading_out = if own.cell == LATER { out } else { -90.0 };
        let looks = if flees {
            heading_out + 180.0
        } else {
            heading_out
        };
        let mut angles = view_angles(0.0, looks);
        let offset = (own.looks / 360.0 * 65_536.0).round() as i32 as i16;
        angles[1] = angles[1].wrapping_sub(offset);
        let strikes = own.cell == LOUNGE && !flees && tick % (TICKS_A_SECOND / 2) < 4;
        let command = Command {
            angles,
            // They stop in front of the enemy, because the way past it leads beside the door.
            forward: if flees || own.cell == LATER { 127 } else { 0 },
            buttons: if strikes { buttons::ATTACK } else { 0 },
            ..Command::default()
        };
        let mut input = TickInput::default();
        input.insert(PILOT, Command::default());
        input.insert(GUEST, command);
        let start = trip.guest_as(command)?;
        trip.tick(&input)?;
        let now = trip.guest_as(command)?;
        if now.cell != start.cell {
            ways.push((now.cell, trip.compares(start, now)?));
        }
    }
    let after = hit_points(&mut trip.drive.universe, enemy);
    let is_smooth = ways.iter().all(|(_, way)| way.off_m < OFF_M);
    let cells: Vec<CellId> = ways.iter().map(|(cell, _)| *cell).collect();
    // A character is 0.76 m wide, so its middle stays so far in front of the hatch.
    let room_m = HATCH_M - 0.38;
    let said = format!(
        "the player went into the cells {cells:?} and came out at most {:.4} m beside the way. In the area they were at most {deepest:.2} m behind the opening, and the hatch leaves {room_m:.2} m. The enemy had {before:?} hit points and has {after:?}. The player was in the ship again {:?} ticks after the first hit",
        ways.iter().map(|(_, way)| way.off_m).fold(0.0, f32::max),
        home_at.zip(hurt_at).map(|(home, hurt)| home - hurt),
    );
    check(
        is_smooth
            && cells == [LOUNGE, LATER]
            && deepest < room_m + OFF_M
            && after < before
            && home_at.is_some(),
        said,
    )
}

/// How often the second player goes through the port in the session.
const WALKS: usize = 20;

/// The second player goes through the port again and again over a connection with a round trip of
/// 250 ms. The player's own computer expects each crossing before it hears of it. The answer has
/// the words about it and whether nothing was corrected.
fn expected() -> Result<String, String> {
    let (mut trip, _) = Trip::at_lounge(TEXT)?;
    let out = trip.puts_before_opening((ABOARD, LOUNGE), [1.5, ASIDE_M])?;
    let offset = (trip.guest_as(Command::default())?.looks / 360.0 * 65_536.0).round();
    let space = trip.drive.level.clone();
    let levels: BTreeMap<CellId, Level> = [SPACE, ABOARD, LOUNGE]
        .map(|cell| {
            (
                cell,
                if cell == SPACE {
                    space.clone()
                } else {
                    level_for(cell, &space)
                },
            )
        })
        .into();
    let frame = |cell| match cell {
        ABOARD => frame_of(ABOARD, trip.ship),
        _ => CellFrame::root(cell),
    };
    let cells = [ABOARD, LOUNGE].map(|cell| (cell, (frame(cell), levels[&cell].clone())));
    let cells = Planet::new(cells.into(), [(SITE, LOUNGE)]);
    let mut universe = trip.drive.universe;
    universe.set_portals_wait(true);
    let mut rig = Rig::begin(Begun {
        seats: 2,
        link: conditions(125, 10, 1, 1),
        universe,
        levels,
        cells,
        added: AddedInterest::default(),
    });
    rig.gather_players(2, &Player::config());
    rig.wait_for("the second player has the area", |rig| {
        rig.is_live(1, LOUNGE)
    });
    let mut angles = view_angles(0.0, out);
    angles[1] = angles[1].wrapping_sub(offset as i32 as i16);
    let count = |rig: &Rig| {
        let stats = rig.players[1].client.stats();
        (stats.corrections, stats.snapped)
    };
    rig.players[1].drawn.own = Default::default();
    let before = count(&rig);
    for walk in 0..WALKS {
        let to = if walk % 2 == 0 { LOUNGE } else { ABOARD };
        rig.players[1].steers = Some(Command {
            angles,
            forward: 127,
            ..Command::default()
        });
        if rig.until(4.0, |rig| rig.home(1) == Some(to)).is_none() {
            return Err(format!(
                "the second player does not get into {to:?} on the way {walk}: {:?}",
                rig.players[1].place()
            ));
        }
        rig.run(0.4);
        // The player stops and turns round.
        rig.players[1].steers = Some(Command {
            angles,
            ..Command::default()
        });
        rig.run(0.6);
        angles[1] = angles[1].wrapping_add(i16::MIN);
    }
    let after = count(&rig);
    let (corrections, jumps) = (after.0 - before.0, after.1 - before.1);
    let own = std::mem::take(&mut rig.players[1].drawn.own);
    let (doorways, off_m) = rig.players[1].drawn.doorways;
    let (crossings, plays) = (rig.crossings, rig.players[1].mismatches());
    let judged = rig.judge();
    check(
        judged.is_right()
            && crossings >= WALKS as u32
            && [corrections, jumps] == [0, 0]
            && doorways > 1_000
            && off_m < 0.005,
        format!(
            "{crossings} crossings with {corrections} corrections and {jumps} jumps, the largest correction is {:.4} m in {} frames. The doorway was at most {off_m:.4} m away from its place in the picture of the other cell, in {doorways} frames. Predictions that differ: {plays}. {judged}",
            own.correction_m, own.frames
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "people go through a port at its side and come out there",
            at_the_side(),
        ),
        (
            "a game that is saved in the middle of a port",
            saved_in_the_middle(),
        ),
        ("shots through the port of a station", shots()),
        ("a fight through the port of a station", fight()),
        (
            "a fight in front of the closed hatch of an airlock",
            fight_before_a_hatch(),
        ),
        (
            "two ships at two ports that lead into one area",
            two_ships(),
        ),
        (
            "a player's own computer expects the way through a port",
            expected(),
        ),
    ]
}
