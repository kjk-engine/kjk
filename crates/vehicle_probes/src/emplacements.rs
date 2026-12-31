//! Checks of a gun that stands on the ground and of a droid that a character steers from a
//! distance.

use collision::BoxWorld;
use record::parse_record_toml;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, buttons};
use sim_core::SimId;
use sim_core::math::sub;
use sim_world::craft::AttachSlot;
use sim_world::notice::Notice;

use crate::guns::{Fight, put_as};
use crate::parts::change_of;
use crate::{Drive, checked, goes_on_from_here, ground, length, soles, vehicles};

const GUN: &str = "kjk.vehicles:vehicle/gun_emplacement";
const DROID: &str = "kjk.vehicles:vehicle/scout_droid";

/// How far away from its droid a character can be, in metres.
const RANGE_M: f32 = 80.0;

/// The points of the hull of `craft`.
fn hull(drive: &mut Drive, craft: SimId) -> Result<i32, String> {
    let state = drive.universe.craft(craft).ok_or("the craft is gone")?;
    Ok(state.systems.ok_or("the craft has no systems")?.hull)
}

/// The gunner turns the gun with the view and hits what is there. The gun stays where it is, also
/// when the gunner presses the keys for walking.
fn stands() -> Result<String, String> {
    let mut drive = Drive::with(GUN, [2.0, 0.0, 0.92], false, (ground(), vehicles()?))?;
    drive.enter(0);
    drive.seated(0)?;
    let middle = drive.body()?.body.pos.metres_f32();
    let at = [middle[0] + 50.0, middle[1] + 50.0, middle[2]];
    let target = put_as(&mut drive, GUN, at, (0.0, [0.0; 3]), |_| {})?;
    let whole = hull(&mut drive, target)?;
    let looks = Command {
        angles: view_angles(0.0, 45.0),
        forward: 127,
        right: 127,
        ..Command::default()
    };
    drive.run(looks, 1.5);
    let fires = Command {
        buttons: buttons::ATTACK,
        ..looks
    };
    drive.run(fires, 2.0);
    let lost = whole - hull(&mut drive, target)?;
    let moved = length(sub(drive.body()?.body.pos.metres_f32(), middle));
    let kept = goes_on_from_here(&mut drive, fires)?;
    check(
        lost > 0 && moved == 0.0,
        format!(
            "the gun took {lost} of {whole} points from a target 71 m away and moved by {moved} m. A loaded game is {kept}"
        ),
    )
}

/// A droid `from_m` metres ahead of the player, who does not have its seat yet.
pub fn beside(from_m: f64) -> Result<Drive, String> {
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    let mut drive = Drive::with(DROID, [from_m, 0.0, 1.4], false, (floor, vehicles()?))?;
    drive.step(Command::default(), None);
    Ok(drive)
}

/// A droid `from_m` metres ahead of the player, who has its seat.
pub fn steers(from_m: f64) -> Result<Drive, String> {
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    let mut drive = Drive::with(DROID, [from_m, 0.0, 1.4], false, (floor, vehicles()?))?;
    drive.enter(0);
    Ok(drive)
}

/// The seat that the player has, and whether the droid knows the same.
fn has_seat(drive: &mut Drive) -> Result<bool, String> {
    let player = drive.player();
    let on = drive.universe.craft(player).and_then(|own| own.attached);
    let seats = drive.state()?.seats.ok_or("the droid has no seat")?;
    let slot = on.map(|on| on.slot);
    match (slot, seats.0[0].occupant == Some(player)) {
        (Some(AttachSlot::Remote(0)), true) => Ok(true),
        (None, false) => Ok(false),
        other => Err(format!("the player and the droid disagree: {other:?}")),
    }
}

/// A character takes the seat of a droid 30 m away and stays where it stands. The use key ends
/// that, and the character is still at the same place.
fn from_a_distance() -> Result<String, String> {
    let mut drive = steers(30.0)?;
    let took = has_seat(&mut drive)?;
    let stood = soles(&drive.character()?);
    let start = drive.body()?.body.pos.metres_f32();
    drive.run(crate::ahead(1.0), 5.0);
    let went = length(sub(drive.body()?.body.pos.metres_f32(), start));
    let kept = goes_on_from_here(&mut drive, crate::ahead(-1.0))?;
    let stays = length(sub(soles(&drive.character()?), stood));
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.run(Command::default(), 0.1);
    drive.run(press, 0.1);
    let ended = !has_seat(&mut drive)?;
    let stands = length(sub(soles(&drive.character()?), stood));
    check(
        took && ended && went > 15.0 && stays < 0.01 && stands < 0.01,
        format!(
            "the droid flew {went:.0} m in 5 s while the character moved by {stays:.3} m. The use key ended it: {ended}. A loaded game is {kept}"
        ),
    )
}

/// Nobody takes the seat of a droid that is too far away. A droid that flies too far is lost, and
/// the player reads why.
fn too_far() -> Result<String, String> {
    let mut far = steers(f64::from(RANGE_M) + 5.0)?;
    let refused = !has_seat(&mut far)?;
    let told = far.notices().contains(&Notice::OutOfReach);
    let mut drive = steers(f64::from(RANGE_M) - 10.0)?;
    let took = has_seat(&mut drive)?;
    let mut lost_at = None;
    let mut heard = Vec::new();
    for _ in 0..6 * crate::TICKS_A_SECOND {
        drive.step(crate::ahead(1.0), None);
        heard.extend(drive.notices());
        if lost_at.is_none() && !has_seat(&mut drive)? {
            let droid = drive.body()?.body.pos.metres_f32();
            lost_at = Some(length(sub(droid, soles(&drive.character()?))));
        }
    }
    let speed = length(drive.body()?.body.vel);
    let count = heard
        .iter()
        .filter(|own| **own == Notice::OutOfReach)
        .count();
    let lost_at = lost_at.ok_or("the droid was never lost")?;
    check(
        refused && told && took && (RANGE_M - 2.0..RANGE_M + 2.0).contains(&lost_at) && count == 1,
        format!(
            "refused at {} m: {refused}. The droid was lost at {lost_at:.1} m and told so {count} times, and it now moves with {speed:.1} m/s",
            RANGE_M + 5.0
        ),
    )
}

/// The droid is destroyed. The character who steered it stands where it stood before, and nobody
/// can take the seat again.
fn is_lost() -> Result<String, String> {
    let mut drive = steers(20.0)?;
    let stood = soles(&drive.character()?);
    let droid = drive.craft;
    let mut fight = Fight { drive };
    change_of(&mut fight, droid, |systems| systems.hull = 0)?;
    let drive = &mut fight.drive;
    drive.run(crate::ahead(0.0), 0.1);
    let free = !has_seat(drive)?;
    let moved = length(sub(soles(&drive.character()?), stood));
    drive.enter(0);
    let again = has_seat(drive)?;
    drive.run(crate::ahead(1.0), 1.0);
    let walked = length(sub(soles(&drive.character()?), stood));
    check(
        free && !again && moved < 0.05 && walked > 1.0,
        format!(
            "the character is free {free}, moved by {moved:.3} m and got the seat again {again}. It walked {walked:.1} m after that"
        ),
    )
}

/// Seats from a distance that make no sense are refused with the field in the message.
fn refuses() -> Result<String, String> {
    let mut said = Vec::new();
    for (line, field) in [
        ("kind = \"pilot\"\nremote_m = 20.0", "seats.own.kind"),
        ("kind = \"operator\"\nremote_m = 0.0", "seats.own.remote_m"),
        (
            "kind = \"operator\"\nremote_m = 20.0\nenter_ms = 500",
            "seats.own.enter_ms",
        ),
        (
            "kind = \"operator\"\nremote_m = 20.0\nopen = true",
            "seats.own.open",
        ),
        (
            "kind = \"operator\"\nremote_m = 20.0\n[fields.inside.rooms.hall]\nfrom = [-2.0, -2.0, -1.0]\nto = [2.0, 2.0, 1.5]",
            "seats.own.remote_m",
        ),
    ] {
        let text = format!(
            "schema = 1\nrecord = \"probe.far:vehicle/toy\"\n[fields]\nname = \"Toy\"\nmass_kg = 5\n[fields.seats.own]\nat = [0.0, 0.0, 0.0]\n{line}\n"
        );
        let own = parse_record_toml(&text, "toy.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.far".to_string(), own)])?;
        match checked(&records) {
            Err(why) if why.contains(field) => said.push(field),
            Err(why) => return Err(format!("`{line}` does not name `{field}`: {why}")),
            Ok(_) => return Err(format!("`{line}` was not refused")),
        }
    }
    Ok(format!("refused in {}", said.join(", ")))
}

/// The probe group `fixed guns and droids`.
pub fn probes() -> Checks {
    vec![
        ("a gun on the ground fires and stays", stands()),
        ("a droid is steered from a distance", from_a_distance()),
        ("a droid that is too far away is lost", too_far()),
        ("the end of a droid frees its operator", is_lost()),
        ("wrong seats from a distance are refused", refuses()),
    ]
}
