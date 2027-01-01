//! Checks of where characters are drawn on their way into a seat and out of it.
//!
//! The player gets on the bike and off it in a real simulation, and the view draws four frames in
//! each tick.

use std::sync::Arc;

use kjk_game::limbs::probes::Body;
use sim::action::Action;
use sim::probe::{Checks, check};
use sim::{Command, buttons};
use vehicle_fixtures::Drive;

use super::*;

/// How many frames the view draws in a tick.
const FRAMES: u8 = 4;

/// The longest time that a way takes in these checks, in ticks.
const MOST_TICKS: usize = 190;

/// A frame of somebody on the way.
struct Frame {
    way: Way,
    place: Stand,
}

/// A way as the view draws it.
struct Walk {
    frames: Vec<Frame>,
    /// Where the soles of the character were before the way and after it, seen from the bike.
    ends: [Vec3; 2],
    seat: Stand,
    /// The longest way from one frame to the next, in metres.
    step_m: f32,
}

/// The soles of `who`, seen from the bike that `now` has.
fn soles(now: &Snapshot, who: SimId, bike: &DrawnCraft) -> Option<Vec3> {
    let at = Vec3::from_array(now.get(who)?.position) - Vec3::Z * SOLES_M;
    Some(bike.rot.inverse() * (at.as_dvec3() - bike.exact).as_vec3())
}

/// What the view draws while the player gets on the bike, or off it when the player already rides
/// it. `first` is the first tick of the way.
fn watch(mut drive: Drive, first: impl FnOnce(&mut Drive, SimId)) -> Result<(Walk, Drive), String> {
    let who = drive.player();
    let mut before = Arc::new(drive.snapshot()?);
    // Somebody who rides is in the list too, without a body of a vehicle.
    let (id, body) = (before.crafts.iter())
        .find_map(|(id, craft)| Some((*id, craft.body?)))
        .ok_or("there is no bike")?;
    let bike = |now: &Snapshot| {
        let craft = now.crafts.iter().find(|(own, _)| *own == id)?;
        Some(DrawnCraft::around(&craft.1.body?))
    };
    let catalog = Arc::clone(drive.level().vehicles());
    let vehicle = catalog.vehicle(body.class).ok_or("no such vehicle")?;
    let record = &vehicle.seats[0].record;
    let start_at = soles(&before, who, &bike(&before).ok_or("no bike")?).ok_or("no player")?;
    first(&mut drive, id);
    let (mut frames, mut from) = (Vec::new(), None);
    for _ in 0..MOST_TICKS {
        let now = Arc::new(drive.snapshot()?);
        let drawn = bike(&now).ok_or("the bike is gone")?;
        let seat_of = |all: &Snapshot| {
            let craft = all.crafts.iter().find(|(own, _)| *own == id)?;
            craft.1.seats.as_ref()?.0.first().copied()
        };
        let taken = seat_of(&now).ok_or("the bike has no seat")?;
        let was = seat_of(&before).ok_or("the bike has no seat")?;
        let long_ms = now.time_ms.saturating_sub(before.time_ms) as f32;
        for frame in 1..=FRAMES {
            let alpha = f32::from(frame) / f32::from(FRAMES);
            let way = match (taken.occupant, was.leaving) {
                (Some(_), _) => Way::of(&taken, record, long_ms * (1.0 - alpha)),
                (None, Some(exit)) => Way::Out(1.0, exit),
                (None, None) => break,
            };
            if way == Way::Sits && frames.is_empty() {
                break;
            }
            let shown = Presented::between(Arc::clone(&before), Arc::clone(&now), alpha);
            from = from.or_else(|| start(&shown, who, &drawn, Quat::IDENTITY));
            let place = place((vehicle, 0), way, (&drawn, drive.level()), from);
            frames.push(Frame { way, place });
        }
        let is_over = taken.occupant.is_none() || frames.last().is_some_and(|f| f.way == Way::Sits);
        before = now;
        if is_over {
            break;
        }
        drive.step(Command::default(), None);
    }
    let end_at = soles(&before, who, &bike(&before).ok_or("no bike")?).ok_or("no player")?;
    let step_m = (frames.windows(2))
        .map(|pair| pair[1].place.at.distance(pair[0].place.at))
        .fold(0.0, f32::max);
    let walk = Walk {
        frames,
        ends: [start_at, end_at],
        seat: Stand::seat(record),
        step_m,
    };
    Ok((walk, drive))
}

fn get_on() -> Result<(Walk, Drive), String> {
    watch(Drive::bike()?, |drive, vehicle| {
        let enter = Action::EnterSeat { vehicle, seat: 0 };
        drive.step(Command::default(), Some(enter));
    })
}

/// The player goes from the ground to the seat without a jump. The hands and the feet let go of
/// everything at first and hold on at the end.
fn gets_on() -> Result<String, String> {
    let (walk, _) = get_on()?;
    let (first, last) = walk
        .frames
        .first()
        .zip(walk.frames.last())
        .ok_or("no way")?;
    let begins = first.place.at.distance(walk.ends[0]);
    let far = walk.ends[0].distance(walk.seat.at);
    // The way is a curve whose steepest part is one and a half times as steep as a line.
    let even = far / walk.frames.len() as f32;
    check(
        begins < 0.05
            && last.place == walk.seat
            && last.way == Way::Sits
            && first.way.holds() == 0.0
            && last.way.holds() == 1.0
            && far > 1.0
            && walk.step_m < even * 1.7,
        format!(
            "in {} frames over {far:.2} m, from {:.1} mm beside the place where the player stood, with steps of at most {:.1} mm",
            walk.frames.len(),
            begins * 1_000.0,
            walk.step_m * 1_000.0
        ),
    )
}

/// The player goes from the seat to the ground without a jump, and stands there in the end.
fn gets_off() -> Result<String, String> {
    let (_, mut drive) = get_on()?;
    for _ in 0..60 {
        drive.step(Command::default(), None);
    }
    let (walk, _) = watch(drive, |drive, _| {
        let press = Command {
            buttons: buttons::USE,
            ..Command::default()
        };
        drive.step(press, None);
    })?;
    let (first, last) = walk
        .frames
        .first()
        .zip(walk.frames.last())
        .ok_or("no way")?;
    let begins = first.place.at.distance(walk.seat.at);
    let flat = |at: Vec3| at.truncate();
    let ends = flat(last.place.at).distance(flat(walk.ends[1]));
    let falls = last.place.at.z - walk.ends[1].z;
    let far = walk.ends[1].distance(walk.seat.at);
    let even = far / walk.frames.len() as f32;
    check(
        begins < 0.05
            && ends < 0.1
            && falls.abs() < 0.3
            && first.way.holds() > 0.9
            && last.way.holds() == 0.0
            && walk.step_m < even * 1.7,
        format!(
            "in {} frames over {far:.2} m. The last one is {:.1} mm beside the place where the player then stands and {:.1} mm over it, and the steps are at most {:.1} mm",
            walk.frames.len(),
            ends * 1_000.0,
            falls * 1_000.0,
            walk.step_m * 1_000.0
        ),
    )
}

/// The hands and the feet of the passenger come to the places that the record of the bike names.
fn holds_on() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    let class = drive.body()?.class;
    let catalog = Arc::clone(drive.level().vehicles());
    let vehicle = catalog.vehicle(class).ok_or("no such vehicle")?;
    let record = &vehicle.seats.get(1).ok_or("no passenger")?.record;
    let stand = Stand::seat(record);
    let grips = &record.ik;
    let mut body = Body::new()?;
    // Somebody who sits has the hips lower than somebody who stands, and leans to the front.
    body.shift(Vec3::new(0.0, 0.15, -0.55));
    let offs = body.pose(|limbs, transforms| {
        let how = (stand, Vec3::ONE, 1.0);
        hold(limbs, grips, how, |_, _| None, transforms);
        let mut offs = Vec::new();
        let hands = (&limbs.hands, &grips.hands_at);
        let feet = (&limbs.feet, &grips.feet_at);
        for (limbs, places) in [hands, feet] {
            for (limb, place) in limbs.iter().zip(places) {
                let end = limb.as_ref().and_then(|limb| limb.end(transforms));
                let end = end.map(|end| stand.at + stand.turn * end);
                offs.push(end.map(|end| end.distance(Vec3::from_array(*place))));
            }
        }
        offs
    })?;
    let offs: Option<Vec<f32>> = offs.into_iter().collect();
    let offs = offs.ok_or("a limb is missing")?;
    check(
        offs.len() == 4 && offs.iter().all(|off| *off < 0.01),
        format!("the two hands and the two feet are {offs:.3?} m from their places"),
    )
}

/// Somebody who walks about in a ship that leans to its left side by 90 degrees and looks up. The
/// body stands on the floor of the ship, looks where it looks in the room and is as large as before.
fn walks() -> Result<String, String> {
    // KOTOR's characters look along their Y axis, so this one looks along the nose of the ship.
    let upright = Transform::from_translation(Vec3::new(900.0, 40.0, 7.0))
        .with_rotation(Quat::from_rotation_z(-FRAC_PI_2))
        .with_scale(Vec3::splat(1.1));
    let rot = Quat::from_rotation_y(-FRAC_PI_2) * Quat::from_rotation_x(-FRAC_PI_2);
    let ship = Vec3::new(100.0, 200.0, 300.0);
    let place = Vec3::new(4.0, 1.0, SOLES_M);
    let body = walk(upright, place, (ship, rot));
    let soles = body.translation - ship;
    let (ahead, up) = (body.rotation * Vec3::Y, body.rotation * Vec3::Z);
    let off = [
        soles.distance(rot * Vec3::new(4.0, 1.0, 0.0)),
        ahead.distance(Vec3::Z),
        up.distance(rot * Vec3::Z),
        body.scale.distance(upright.scale),
    ];
    check(
        off.iter().all(|off| *off < 0.001),
        format!("the place, the look, the head and the size are off by {off:.4?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the way onto a bike", gets_on()),
        ("the way off a bike", gets_off()),
        ("a passenger holds on", holds_on()),
        ("somebody walks about in a ship that leans", walks()),
    ]
}
