//! Checks of what people feel inside of a ship that flies (`CellPhysics::pull_on_people`), and
//! of how deep the cells can lie inside of each other.

use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use net::codec::{CellRebuilt, Rebuilt};
use net::session::correct_probes::{Correction, Corrections};
use record::parse_record_toml;
use sim::action::{Action, HelmOrder};
use sim::combat::sheet::factions;
use sim::probe::{Checks, check};
use sim::{Command, Snapshot, TickInput, WorldConfig, buttons, cell_frame_bytes, read_cell_frame};
use sim_core::universe::{CellFrame, CellKind, FrameForces, GravityField, MOST_FRAMES_ABOVE};
use sim_core::{CellId, Medium};
use sim_world::craft::CellPhysics;
use sim_world::motion::MotionState;
use vehicle_api::VehicleCatalog;

use crate::docks::level_of;
use crate::squadron::board;
use crate::{CELL, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked, ground, vehicles};

const OWNER: &str = "probe.forces";

/// The courier with half of the gravity, and with people inside who feel its flight.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.inside]
gravity = 0.5
feels_flight = true
"#;

/// So many ticks of a jump are compared. The character does not reach the ceiling in them.
const IN_THE_AIR: usize = 10;

fn catalog() -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "forces.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[(OWNER.into(), ours)])?)
}

/// The gravity of the games in metres per second squared.
fn full() -> f32 {
    rules::movement::air::GRAVITY * UNIT
}

fn felt(physics: CellPhysics, place: [f64; 3], velocity: [f32; 3]) -> Option<[f32; 3]> {
    let most = rules::DEFAULTS.space.insides.most_push_m_s2;
    physics.pull_on_people((place, velocity), full(), most)
}

/// What somebody feels in cells that move in simple ways.
fn numbers() -> Result<String, String> {
    let most = rules::DEFAULTS.space.insides.most_push_m_s2;
    let physics = |gravity, forces: Option<[[f64; 3]; 2]>| CellPhysics {
        gravity,
        medium: Medium::Air,
        forces: forces.map(|[speeds_up, turns]| FrameForces::of(speeds_up, turns)),
        slows_people: true,
    };
    let (normal, still) = (GravityField::NORMAL, [0.0; 3]);
    let wheel = GravityField::Spin {
        thousandths: 1_000,
        radius_m: 50,
    };
    let speeds_up = physics(normal, Some([[5.0, 0.0, 0.0], [0.0; 3]]));
    let too_much = physics(normal, Some([[0.0, 1_000.0, 0.0], [0.0; 3]]));
    let turns = physics(normal, Some([[0.0; 3], [0.0, 0.0, 1.0]]));
    let half = physics(GravityField::Uniform { thousandths: 500 }, None);
    let on_rim = [0.0, 0.0, -50.0];
    // Who runs along the rim of a wheel gets heavier or lighter by twice the speed times the
    // rate at which the wheel turns.
    let heavier = 2.0 * 4.0 * (full() / 50.0).sqrt();
    let cases = [
        (
            "the ship speeds up",
            felt(speeds_up, [2.0, 0.0, 0.0], still),
            [-5.0, 0.0, 0.0],
        ),
        (
            "the ship speeds up very much",
            felt(too_much, [0.0; 3], still),
            [0.0, -most, 0.0],
        ),
        (
            "the ship turns, and the character runs with it",
            felt(turns, [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]),
            [8.0, 0.0, 0.0],
        ),
        (
            "the gravity is weak",
            felt(half, [0.0; 3], still),
            [0.0, 0.0, full() / 2.0],
        ),
        (
            "the character stands in a wheel",
            felt(physics(wheel, None), on_rim, still),
            [0.0; 3],
        ),
        (
            "the character runs in a wheel",
            felt(physics(wheel, Some([[0.0; 3]; 2])), on_rim, [0.0, 4.0, 0.0]),
            [0.0, 0.0, -heavier],
        ),
    ];
    let is_near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|axis| (a[axis] - b[axis]).abs() < 0.01);
    let wrong: Vec<String> = (cases.iter())
        .filter(|(_, is, wanted)| !is.is_some_and(|is| is_near(is, *wanted)))
        .map(|(name, is, wanted)| format!("{name}: {is:.2?} and not {wanted:.2?}"))
        .collect();
    let usual = felt(physics(normal, None), [3.0; 3], [1.0; 3]);
    check(
        wrong.is_empty() && usual.is_none(),
        format!(
            "{} cells pull as they should. Wrong: {wrong:?}. In a usual cell nothing else pulls: {}",
            cases.len() - wrong.len(),
            usual.is_none()
        ),
    )
}

/// The player walks about in a courier of `catalog`, which flies away by itself and gets
/// faster. The room is the cell that comes with it.
fn aboard(catalog: VehicleCatalog) -> Result<(Drive, CellId), String> {
    let level = level_of("void", BoxWorld::new(), &Arc::new(catalog));
    let mut frame = CellFrame::root(CELL).of_kind(CellKind::Space);
    (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    let mut drive = Drive::among_cells(8, level, frame, 1)?;
    drive.craft = board(&mut drive, PLAYER, 0.0)?;
    drive.universe.set_space_lives(true);
    drive.run(Command::default(), 3.0);
    let room = drive.universe.rooms().into_keys().next();
    let room = room.ok_or("the ship has no room")?;
    let course = Action::OrderHelm(HelmOrder::Course { speed: 255 });
    drive.step(Command::default(), Some(course));
    let stands_up = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(stands_up, None);
    for _ in 0..4 * TICKS_A_SECOND {
        if drive.universe.seat_cell(PLAYER) == Some(room) {
            return Ok((drive, room));
        }
        drive.step(Command::default(), None);
    }
    Err("the player did not stand up".into())
}

fn world_of(drive: &mut Drive, cell: CellId) -> Result<Snapshot, String> {
    let there = drive.universe.cell_mut(cell);
    Ok(there.ok_or(format!("{cell:?} does not run"))?.snapshot())
}

fn own(world: &Snapshot) -> Result<MotionState, String> {
    let body = world.body(PLAYER).and_then(|body| body.player);
    body.ok_or("the player is not in the room".into())
}

fn frame_of(drive: &Drive, cell: CellId) -> Result<CellFrame, String> {
    let frame = drive.universe.frames().get(&cell);
    frame.copied().ok_or(format!("{cell:?} has no frame"))
}

/// The player jumps. The character is in the air afterwards.
fn jumps(drive: &mut Drive, room: CellId) -> Result<(), String> {
    // It falls to the floor first.
    drive.run(Command::default(), 0.3);
    let jump = Command {
        up: 127,
        ..Command::default()
    };
    drive.step(jump, None);
    drive.run(Command::default(), 0.024);
    match own(&world_of(drive, room)?)?.ground {
        None => Ok(()),
        Some(ground) => Err(format!("the player stands on {ground:?} after a jump")),
    }
}

/// How much speed the character got in a part of a jump, and how much it had to get, in metres
/// per second.
fn in_the_air(drive: &mut Drive, room: CellId) -> Result<[[f32; 3]; 2], String> {
    jumps(drive, room)?;
    let begins = own(&world_of(drive, room)?)?.velocity;
    let mut wanted = [0.0_f32; 3];
    for _ in 0..IN_THE_AIR {
        let body = own(&world_of(drive, room)?)?;
        let physics = CellPhysics::of(&frame_of(drive, room)?);
        let place = body.origin.map(|units| f64::from(units * UNIT));
        let velocity = body.velocity.map(|units| units * UNIT);
        let pull = felt(physics, place, velocity).unwrap_or([0.0; 3]);
        let falls = [pull[0], pull[1], pull[2] - full()];
        for (sum, part) in wanted.iter_mut().zip(falls) {
            *sum += part * TICK_MS as f32 / 1_000.0;
        }
        drive.step(Command::default(), None);
    }
    let ends = own(&world_of(drive, room)?)?.velocity;
    let got = std::array::from_fn(|axis| (ends[axis] - begins[axis]) * UNIT);
    Ok([got, wanted])
}

/// A character jumps in a ship that gets faster. The ship flies on below it, so it comes down
/// further back. In a ship without the field it comes down where it jumped.
fn pushes_back() -> Result<String, String> {
    let (mut drive, room) = aboard(catalog()?)?;
    let [got, wanted] = in_the_air(&mut drive, room)?;
    let frame = frame_of(&drive, room)?;
    let read = read_cell_frame(&cell_frame_bytes(&frame)).map_err(|error| error.to_string())?;
    let (mut calm, its_room) = aboard(vehicles()?)?;
    let [usual, falls] = in_the_air(&mut calm, its_room)?;
    // A step rounds the fall to whole units, so it can be off by half a unit in each tick.
    let off = IN_THE_AIR as f32 * 0.6 * UNIT;
    let agrees = |a: [f32; 3], b: [f32; 3]| (0..3).all(|axis| (a[axis] - b[axis]).abs() < off);
    check(
        agrees(got, wanted)
            && agrees(usual, falls)
            && wanted[0] < -0.2
            && usual[..2] == [0.0; 2]
            && read == frame,
        format!(
            "in {IN_THE_AIR} ticks of a jump the character got {got:.2?} m/s, and it had to get {wanted:.2?} m/s. In a usual ship it got {usual:.2?} m/s of {falls:.2?} m/s. The frame has {:?}, and it is the same after it was sent: {}",
            frame.forces,
            read == frame
        ),
    )
}

/// The computer of a player moves the character ahead of the host. It pulls at the character
/// as the host does.
fn feels_the_same_ahead() -> Result<String, String> {
    let (mut drive, room) = aboard(catalog()?)?;
    jumps(&mut drive, room)?;
    let mut made = Vec::new();
    for cell in [room, CELL] {
        let world = Rebuilt::of(world_of(&mut drive, cell)?);
        let frame = frame_of(&drive, cell)?;
        let level = drive.universe.cell(cell).ok_or("a cell is gone")?;
        let level = level.sim().level().clone();
        made.push((CellRebuilt::adopted(&world, frame, None), level));
    }
    let [(here, inside), (there, space)] = made.as_slice() else {
        return Err("there are not two cells".into());
    };
    let mut without = here.clone();
    without.frame.forces = None;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    let ticks = vec![input; IN_THE_AIR];
    let ahead = |here: &CellRebuilt| {
        let plan = Correction {
            cells: [(here, inside), (there, space)],
            gate: None,
            seat: PLAYER,
            own: drive.player,
            ticks: &ticks,
        };
        let made = Corrections::default().make(&plan);
        let own = made.and_then(|made| made.own?.player);
        own.ok_or("the player's computer lost the character")
    };
    let [with, without] = [ahead(here)?, ahead(&without)?];
    drive.run(Command::default(), 0.08);
    let host = own(&world_of(&mut drive, room)?)?;
    let off = |guess: &MotionState| {
        let apart = |axis: usize| (guess.origin[axis] - host.origin[axis]).abs() * UNIT;
        (0..3).map(apart).fold(0.0, f32::max)
    };
    let [near, far] = [off(&with), off(&without)];
    check(
        near < 0.005 && far > 4.0 * near,
        format!(
            "after {IN_THE_AIR} ticks the character is {:.1} mm from where the host has it. Without the forces it would be {:.1} mm away",
            near * 1_000.0,
            far * 1_000.0
        ),
    )
}

/// A cell has at most four others around it.
fn nests() -> Result<String, String> {
    let level = level_of("void", BoxWorld::new(), &Arc::new(vehicles()?));
    let mut drive = Drive::among_cells(8, level.clone(), CellFrame::root(CELL), 1)?;
    let mut refused = None;
    let mut around = 0;
    for nth in 1..7 {
        let frame = CellFrame {
            parent: Some(CellId(nth - 1)),
            ..CellFrame::root(CellId(nth)).of_kind(CellKind::Interior)
        };
        let config = WorldConfig::one_seat();
        let made = (drive.universe).activate_cell(CellId(nth), frame, level.clone(), config);
        if let Err(why) = made {
            refused = Some(why);
            break;
        }
        around += 1;
    }
    check(
        around == MOST_FRAMES_ABOVE && refused.is_some(),
        format!("{around} cells lie inside of each other. The next one: {refused:?}"),
    )
}

/// So many people fall in a cell besides the player, from so many metres.
const PEOPLE: usize = 60;
const FALL_M: f32 = 3.0;

/// In how many ticks each of the people moved while they fell in a cell of the kind `kind`, and
/// in which tick each one came to the floor. Each one is a metre farther from the player than
/// the one before.
fn falls_in(kind: CellKind) -> Result<Vec<(u64, u64)>, String> {
    let level = level_of("hall", ground(), &Arc::new(vehicles()?));
    let frame = CellFrame::root(CELL).of_kind(kind);
    let mut drive = Drive::among_cells(3, level, frame, 1)?;
    drive.run(Command::default(), 0.2);
    let mut people = Vec::new();
    for nth in 0..PEOPLE {
        let side = if nth % 2 == 0 { -1.0 } else { 1.0 };
        let at = [2.0 + nth as f32, side, FALL_M].map(|metres| metres / UNIT);
        let made =
            (drive.universe).spawn_npc_in_cell(CELL, "CROWD", "n_crowd", at, 50, factions::NEUTRAL);
        people.push(made.ok_or("the cell has no number left")?);
    }
    let heights = |drive: &mut Drive| -> Result<Vec<f32>, String> {
        let world = world_of(drive, CELL)?;
        let height = |id| {
            let body = world.entities.iter().find(|entity| entity.id == id)?;
            Some(body.player?.origin[2] * UNIT)
        };
        let all: Option<Vec<f32>> = people.iter().map(|id| height(*id)).collect();
        all.ok_or("somebody is gone".to_string())
    };
    let mut falls = vec![(0, 0); PEOPLE];
    let mut before = heights(&mut drive)?;
    for tick in 1..=2 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        let now = heights(&mut drive)?;
        for (fall, (was, is)) in falls.iter_mut().zip(before.iter().zip(&now)) {
            if (was - is).abs() > 0.001 {
                *fall = (fall.0 + 1, tick);
            }
        }
        before = now;
    }
    Ok(falls)
}

/// Only the people nearest to the player move in every tick when too many are in a ship. The
/// others fall just as fast.
fn slow_people() -> Result<String, String> {
    let rules = &rules::DEFAULTS.space.cells;
    let [area, ship] = [CellKind::Module, CellKind::Interior].map(falls_in);
    let (area, ship) = (area?, ship?);
    // The character of the player is one of those who act in every tick.
    let lively = usize::try_from(rules.most_lively).map_err(|error| error.to_string())? - 1;
    let least = area.iter().map(|fall| fall.0).min().unwrap_or(0);
    let (near, far) = ship.split_at(lively.min(ship.len()));
    let is_same = near == &area[..near.len()];
    let are_slow = (far.iter().zip(&area[near.len()..])).all(|(slow, usual)| {
        slow.0.abs_diff(usual.0 / rules.slow_every) <= 2
            && slow.1.abs_diff(usual.1) <= rules.slow_every
    });
    check(
        least > 40 && is_same && !far.is_empty() && are_slow,
        format!(
            "in an area each one moved in at least {least} ticks of the fall. In a ship the nearest {} did the same: {is_same}. The others moved in so many ticks and were down in this one: {far:?}, and in the area it was {:?}",
            near.len(),
            &area[near.len()..]
        ),
    )
}

/// More checks of the probe group `rooms in ships`.
pub fn probes() -> Checks {
    vec![
        ("cells pull at people", numbers()),
        (
            "a ship that gets faster pushes a character back",
            pushes_back(),
        ),
        (
            "a player's computer pulls at the character too",
            feels_the_same_ahead(),
        ),
        ("cells lie at most five deep", nests()),
        ("only so many people act in every tick", slow_people()),
    ]
}
