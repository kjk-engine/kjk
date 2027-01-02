//! Checks of ships that touch down: on the ground of a moon without air, and on the deck of
//! another craft, which then takes them along.

use std::sync::Arc;

use collision::BoxWorld;
use record::parse_record_toml;
use sim::Command;
use sim::probe::{Checks, check};
use sim_core::math::sub;
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{AttachSlot, Contact, CraftBody, RigidState, vehicle_buttons};
use vehicle_api::VehicleCatalog;

use crate::{CELL, COURIER, Drive, ahead, checked, holding, length, level_on, soles};

/// A flat ship that drifts on because its assist is off.
const BARGE: &str = "probe.decks:vehicle/barge";

const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.decks:vehicle/barge"
[records.fields]
name = "Barge"
mass_kg = 90000
hull = [{ at = [0.0, 0.0, 0.0], half = [20.0, 15.0, 1.0] }]
tuning = { vacuum = "probe.decks:handling/barge" }

[[records]]
record = "probe.decks:handling/barge"
[records.fields]
model = "space"
top_speed_m_s = 200.0
accel_m_s2 = 5.0
brake_m_s2 = 5.0
pitch_deg_s = 5.0
yaw_deg_s = 5.0
roll_deg_s = 5.0
assist = "off"
"#;

/// The height at which the courier floats with its landing gear out, in metres.
const FLOATS_M: f32 = 4.5;
/// How far the belly of the courier is under its middle, in metres.
const BELLY_M: f32 = 2.0;

fn catalog() -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(RECORDS, "decks.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.decks".to_string(), own)])?)
}

/// The pilot holds the landing gear out and moves up with 1, down with -1 or not at all.
fn gear(up: i8) -> Command {
    Command {
        up: up * 127,
        ..holding(Command::default(), vehicle_buttons::LANDING_GEAR)
    }
}

/// The player in the pilot's seat of a courier above the ground of a moon.
fn above_moon() -> Result<Drive, String> {
    let mut frame = CellFrame::root(CELL).of_kind(CellKind::Space);
    frame.gravity = GravityField::Uniform { thousandths: 160 };
    frame.medium = Medium::Vacuum;
    let level = level_on(BoxWorld::floor(1_000.0, 0.0, 1.0), catalog()?)?;
    let mut drive = Drive::in_frame(level, frame, 1)?.parked(COURIER, [-6.5, -0.6, 2.2], true)?;
    drive.enter(0);
    drive.seated(0)?;
    Ok(drive)
}

/// A ship over a moon floats at the height of its record while its gear is out. It touches
/// down when the pilot lets it sink, and it stays there without the gear.
fn moon() -> Result<String, String> {
    let mut drive = above_moon()?;
    // Higher than 11 m the ship would not find the ground below it.
    drive.run(gear(1), 0.4);
    drive.run(gear(0), 8.0);
    let floats = drive.body()?;
    let height = floats.body.pos.metres_f32()[2];
    drive.run(gear(-1), 5.0);
    let stands = drive.body()?;
    drive.run(gear(0), 3.0);
    let rests = drive.body()?;
    let low = rests.body.pos.metres_f32()[2];
    check(
        (height - FLOATS_M).abs() < 0.1
            && floats.contact == Contact::Free
            && stands.contact == Contact::Ground
            && rests.contact == Contact::Ground
            && low < BELLY_M + 0.25
            && length(rests.body.vel) < 0.1,
        format!(
            "it floats {height:.2} m high ({:?}), and it stands {low:.2} m high ({:?})",
            floats.contact, rests.contact
        ),
    )
}

/// A ship that sinks too fast has not touched down at the moment when it hits the ground.
fn too_fast() -> Result<String, String> {
    let mut drive = above_moon()?;
    drive.run(gear(1), 3.0);
    let down = [0.0, 0.0, -9.0];
    let own = drive.craft;
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(own, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.vel = down;
        }
    });
    let mut first = None;
    for _ in 0..1_000 {
        let before = drive.body()?.body.vel[2];
        drive.step(
            holding(Command::default(), vehicle_buttons::ASSIST_OFF),
            None,
        );
        let now = drive.body()?;
        // The ground takes the speed away.
        if now.body.vel[2] > before + 1.0 {
            first = Some((before, now.contact));
            break;
        }
    }
    let (speed, contact) = first.ok_or("the ship never reached the ground")?;
    check(
        speed < -4.0 && contact == Contact::Free,
        format!(
            "it hits the ground with {:.1} m/s and is {contact:?}",
            -speed
        ),
    )
}

/// The player in a courier 6 m above a barge that drifts with `drift`.
fn above_barge(drift: [f32; 3]) -> Result<(Drive, SimId), String> {
    let catalog = catalog()?;
    let mut drive = Drive::on_foot(BoxWorld::new(), catalog, true)?;
    let from = soles(&drive.character()?).map(f64::from);
    let vehicles = Arc::clone(drive.level.vehicles());
    let def = (vehicles.vehicle(InternId::of(BARGE))).ok_or("there is no barge")?;
    // The middle of the courier is 1 m above the player's soles.
    let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 1.0 - 6.0];
    let body = RigidState {
        vel: drift,
        ..RigidState::at(
            CraftPos::from_metres(at).ok_or("the place is out of reach")?,
            DetQuat::IDENTITY,
        )
    };
    let craft = vehicles.new_craft(def, body, Medium::Vacuum, PartInstanceId::default);
    let barge = (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number is left")?;
    let mut drive = drive.parked(COURIER, [-6.5, -0.6, 1.0], true)?;
    drive.enter(0);
    drive.seated(0)?;
    Ok((drive, barge))
}

fn body_of(drive: &mut Drive, craft: SimId) -> Result<CraftBody, String> {
    let state = drive.universe.craft(craft).ok_or("the craft is gone")?;
    state.body.ok_or("the craft has no body".into())
}

/// A ship lands on a deck that moves. The other craft takes it along and does not run into
/// it. The ship leaves with the speed of the deck.
fn deck() -> Result<String, String> {
    let drift = [3.0, 0.0, 0.0];
    let (mut drive, barge) = above_barge(drift)?;
    for _ in 0..1_500 {
        drive.step(gear(-1), None);
        if drive.body()?.contact != Contact::Free {
            break;
        }
    }
    let own = drive.craft;
    let on = drive.state()?.attached;
    let stands = drive.body()?.contact;
    if stands != Contact::TouchedDown(barge)
        || on.is_none_or(|on| (on.parent, on.slot) != (barge, AttachSlot::Deck))
    {
        return Err(format!("the ship is {stands:?} and held by {on:?}"));
    }
    let apart = |drive: &mut Drive| -> Result<[f32; 3], String> {
        let (ship, deck) = (body_of(drive, own)?, body_of(drive, barge)?);
        Ok(ship.body.pos.minus(deck.body.pos))
    };
    let before = apart(&mut drive)?;
    // The barge now rises towards the ship that stands on it.
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(barge, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.vel = [3.0, 0.0, 6.0];
        }
    });
    drive.run(Command::default(), 3.0);
    let (moved, risen) = (
        length(sub(apart(&mut drive)?, before)),
        body_of(&mut drive, barge)?.body.vel[2],
    );
    drive.step(gear(1), None);
    let off = drive.body()?;
    let up = off.body.vel[2];
    drive.run(gear(1), 1.0);
    let away = length(sub(apart(&mut drive)?, before));
    check(
        moved < 0.01
            && (risen - 6.0).abs() < 0.01
            && off.contact == Contact::Free
            && up > 7.0
            && away > 2.0,
        format!(
            "the ship moved {moved:.3} m on the deck, the barge kept {risen:.2} m/s, and the ship left it with {up:.1} m/s and was {away:.1} m further away after a second"
        ),
    )
}

/// Without its landing gear a ship in free space does not come to stand on another craft.
fn no_gear() -> Result<String, String> {
    let (mut drive, _) = above_barge([0.0; 3])?;
    let down = Command {
        up: -127,
        ..Command::default()
    };
    drive.run(down, 3.0);
    let near = drive.body()?.contact;
    drive.run(ahead(0.3), 1.0);
    let after = drive.body()?.contact;
    check(
        near == Contact::Free && after == Contact::Free,
        format!("it is {near:?} on the deck and {after:?} later"),
    )
}

/// The probe group `decks`.
pub fn probes() -> Checks {
    vec![
        ("a ship floats over a moon and touches down", moon()),
        ("a ship that falls has not touched down", too_fast()),
        ("a ship lands on a deck that moves", deck()),
        ("a ship without landing gear does not land", no_gear()),
    ]
}
