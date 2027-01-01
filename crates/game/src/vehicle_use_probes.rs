//! Checks of the keys in a vehicle.
//!
//! A character sits in a vehicle of a real simulation. Every tick takes the
//! command that [`steer`] makes from the keys that are held and from where the
//! player looks, as the host's own ticks do.

use std::sync::Arc;

use bevy::math::{DVec3, Vec3};
use bevy::prelude::{Time, World};
use net::session::client::CellPicture;
use sim::action::{CraftOrder, TravelOrder};
use sim::probe::{Checks, check};
use sim::travel::Cruise;
use sim::{Command, RigidXform, UniverseStep, buttons};
use vehicle_fixtures::{Drive, TICK_MS};

use crate::ship_inside::{AtPort, view_from_room};
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};

use super::{
    Action, Actions, AskedCamera, Chase, Course, DetQuat, DrawnCraft, Helm, HelmOrder, HelmSide,
    Key, LEAVE_HELD_S, Look, Outgoing, Place, Quat, SeatCamera, SeatLook, Seated, Travel,
    VehicleCamera, VehicleUse, WING_KEYS, angles_of, between, chase, look_view_angles, looking,
    nearby, next_aim, seat_camera, seated, side_turn, steer, stopped_by_hulls, trips_of,
    turn_rates, turned_on_way,
};

/// How near to the player's view the nose has to be in the end, in degrees.
const NEAR_DEG: f32 = 1.0;
/// How far the nose may swing past the view, in degrees.
const PAST_DEG: f32 = 5.0;

/// The player at the keys of a vehicle.
struct Pilot {
    drive: Drive,
    used: VehicleUse,
    keys: Actions,
    look: Look,
}

impl Pilot {
    fn new(drive: Drive) -> Self {
        Self {
            drive,
            used: VehicleUse::default(),
            keys: Actions::default(),
            look: Look {
                pitch: 0.0,
                yaw: 0.0,
            },
        }
    }

    /// The command of this moment.
    fn command(&mut self) -> Result<Command, String> {
        let snapshot = self.drive.snapshot()?;
        let player = self.drive.player();
        self.used.seated = seated(&snapshot, self.drive.catalog(), player);
        let seated = self.used.seated.ok_or("the player sits in no vehicle")?;
        // `take_keys` turns the view with the keys for left and right.
        let side = side_turn(&seated, &self.keys) * TICK_MS as f32 / 1_000.0;
        self.look.yaw -= side.to_degrees();
        let command = Command::default();
        Ok(steer(
            Some(&self.used),
            &self.keys,
            (self.look, [0.0; 2]),
            command,
        ))
    }

    fn step(&mut self) -> Result<UniverseStep, String> {
        let command = self.command()?;
        Ok(self.drive.step(command, None))
    }

    /// Where the player looks from the vehicle, in degrees to the left of its
    /// nose and up from it, and how far the vehicle leans to its left.
    fn off(&mut self) -> Result<[f32; 3], String> {
        let rot: DetQuat = self.drive.body()?.body.rot;
        let view = look_view_angles(self.look, [0.0; 2]);
        let (forward, _, _) = sim::math::angle_vectors(view);
        let [x, y, z] = rot.inverse().turn_f32(forward);
        let left = rot.turn_f32([0.0, 1.0, 0.0]);
        let up = z.atan2(x.hypot(y));
        Ok([y.atan2(x), up, -left[2].asin()].map(f32::to_degrees))
    }

    /// Runs for `seconds` and returns the most that the vehicle was off to the
    /// other side of the view than at the start.
    fn settle(&mut self, seconds: f32) -> Result<f32, String> {
        let start = self.off()?[0];
        let mut past: f32 = 0.0;
        for _ in 0..(seconds * 1_000.0 / TICK_MS as f32) as u32 {
            self.step()?;
            past = past.max(-self.off()?[0] * start.signum());
        }
        Ok(past)
    }
}

fn follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    pilot.look.yaw += 90.0;
    let past = pilot.settle(3.0)?;
    let [left, ..] = pilot.off()?;
    check(
        left.abs() < NEAR_DEG && past < PAST_DEG,
        format!(
            "3 s after a look to the left by 90 degrees the nose is {left:.2} degrees off, and it swung {past:.2} degrees past"
        ),
    )
}

fn side_keys() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    let before = pilot.look.yaw;
    pilot.keys.set_held(Key::Left, true);
    let mut most: f32 = 0.0;
    for _ in 0..2_000 / TICK_MS {
        pilot.step()?;
        most = most.max(pilot.off()?[0].abs());
    }
    let turned = pilot.look.yaw - before;
    pilot.keys.set_held(Key::Left, false);
    pilot.settle(1.5)?;
    let [left, ..] = pilot.off()?;
    check(
        turned > 60.0 && most < 20.0 && left.abs() < NEAR_DEG,
        format!(
            "2 s of the key turned the view by {turned:.0} degrees, the nose was at most {most:.1} degrees behind, and it ended {left:.2} degrees off"
        ),
    )
}

fn ship_follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    // Up and away from the ground first.
    pilot.look.pitch = -30.0;
    pilot.settle(3.0)?;
    let mut worst = [0.0_f32; 3];
    // To the side, behind the ship, and steeply down and up.
    for (pitch, yaw) in [(-30.0, 90.0), (10.0, -170.0), (60.0, 0.0), (-80.0, 20.0)] {
        pilot.look.pitch = pitch;
        pilot.look.yaw += yaw;
        pilot.settle(8.0)?;
        for (worst, off) in worst.iter_mut().zip(pilot.off()?) {
            *worst = worst.max(off.abs());
        }
    }
    let [left, up, lean] = worst;
    check(
        left < NEAR_DEG && up < NEAR_DEG && lean < NEAR_DEG,
        format!(
            "8 s after each of four looks the nose is at most {left:.2} degrees to the side and {up:.2} degrees up or down of the view, and the ship leans by at most {lean:.2} degrees"
        ),
    )
}

/// The key goes through the parts of the ship that the missiles are locked on, and then back to the
/// whole ship. The game knows the lock only from the host. The state of the own ship that it
/// computes ahead of the host has none, and the key works all the same. An enemy with a jammer keeps the missiles from getting locked.
fn aims() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.command()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let mut snapshot = pilot.drive.snapshot()?;
    let catalog = pilot.drive.catalog();
    let own = (snapshot.crafts.iter())
        .find(|(id, _)| *id == seated.vehicle)
        .map(|(_, craft)| craft.clone())
        .ok_or("the ship is not in the snapshot")?;
    // Another ship of the same kind, which an enemy flies.
    let other = sim::SimId(seated.vehicle.0 + 1_000);
    let mut enemy = sim::craft::CraftState {
        pilot: Some(sim::craft::CraftPilot::new(
            sim::InternId::NONE,
            sim::combat::sheet::factions::HOSTILE_1,
        )),
        seats: None,
        ..own
    };
    let vehicle = catalog.vehicle(seated.class).ok_or("no such vehicle")?;
    let systems = enemy.systems.as_mut().ok_or("the ship has no parts")?;
    let mut whole: Vec<_> = vehicle.aims(systems).map(|place| place.id).collect();
    // One part is destroyed, and another one is a jammer that works.
    let gone = whole.remove(0);
    let jammer = sim::InternId::of("kjk.vehicles:part/jammer");
    let rest = (catalog.part(jammer).and_then(|part| part.active)).ok_or("no jammer")?;
    for part in &mut systems.parts {
        if part.hardpoint == gone {
            part.integrity = 0;
        } else if part.hardpoint == whole[0] {
            (part.part, part.wait_ms) = (jammer, rest.cooldown_ms + 1);
        }
    }
    snapshot.crafts.push((other, enemy));
    let seat = usize::from(seated.seat);
    fn seat_of(
        snapshot: &mut sim::Snapshot,
        own: sim::SimId,
        nth: usize,
    ) -> &mut sim::craft::SeatState {
        let craft = snapshot.crafts.iter_mut().find(|(id, _)| *id == own);
        let seats = craft.and_then(|(_, craft)| craft.seats.as_mut());
        &mut seats.expect("the player's ship has seats").0[nth]
    }
    let without = next_aim(&snapshot, catalog, &seated);
    seat_of(&mut snapshot, seated.vehicle, seat).lock = Some(other);
    let mut steps = Vec::new();
    for _ in 0..=whole.len() {
        let next = next_aim(&snapshot, catalog, &seated).ok_or("the key does nothing")?;
        seat_of(&mut snapshot, seated.vehicle, seat).part = next;
        steps.push(next);
    }
    let level = pilot.drive.level();
    let mut ahead = snapshot.clone();
    seat_of(&mut ahead, seated.vehicle, seat).lock = None;
    let mut world = in_the_seat(level, (snapshot.clone(), seated), &[super::AIM_KEY]);
    world.init_resource::<Outgoing>();
    world.init_resource::<Time>();
    world.insert_resource(own_view(sim::Presented::shared(Arc::new(ahead))));
    (world.run_system_cached(super::take_keys)).map_err(|error| error.to_string())?;
    let asked = std::mem::take(&mut world.resource_mut::<Outgoing>().0);
    let first = CraftOrder::Aim {
        hardpoint: Some(whole[0]),
    };
    let is_asked = asked == [Action::OrderCraft(first)];
    let jammed = |snapshot: &sim::Snapshot| {
        session::view_vehicles::is_jammed((snapshot, level), seated.vehicle, None)
    };
    let works = jammed(&snapshot);
    for part in snapshot
        .crafts
        .iter_mut()
        .flat_map(|(_, craft)| &mut craft.systems)
    {
        part.parts
            .iter_mut()
            .for_each(|part| part.wait_ms = part.wait_ms.saturating_sub(1));
    }
    let rests = jammed(&snapshot);
    let wanted: Vec<_> = whole.iter().copied().map(Some).chain([None]).collect();
    check(
        without.is_none() && steps == wanted && is_asked && works && !rests,
        format!(
            "without a lock the key does nothing: {}. With one it goes through {} parts and back to the whole ship: {}. The press of the key asks the host for {asked:?}. The missiles are jammed while the jammer works: {works}, and after that: {rests}",
            without.is_none(),
            whole.len(),
            steps == wanted
        ),
    )
}

/// A pilot reads why a jump was refused, and somebody on foot reads why a vehicle does not let them in.
/// The words are gone after some seconds. Somebody on foot who did not press the key at a vehicle reads
/// nothing here, because the list of messages has it.
fn refusals_are_read() -> Result<String, String> {
    use sim::notice::Notice;
    use sim::travel::Refusal;
    let jump = Notice::CannotTravel(Refusal::NoDrive);
    let door = Notice::NotAMember;
    let mut pilot = crate::loot::told_in(VehicleUse::piloting(), &jump)?;
    let read = pilot.says.words();
    pilot.says.pass(4.0);
    let stays = pilot.says.words() == read;
    pilot.says.pass(4.0);
    let gone = pilot.says.words().is_none();
    let mut asks = VehicleUse::default();
    asks.says.asks();
    let at_door = crate::loot::told_in(asks, &door)?.says.words();
    let walks = crate::loot::told_in(VehicleUse::default(), &door)?
        .says
        .words();
    let wanted = |notice| Some(crate::loot::words(notice, None));
    check(
        read == wanted(&jump) && stays && gone && at_door == wanted(&door) && walks.is_none(),
        format!(
            "the pilot reads {read:?}. The words are there after 4 s: {stays}, and gone after 8 s: {gone}. At a vehicle the player reads {at_door:?}, and elsewhere {walks:?}"
        ),
    )
}

/// The press of the use key that got the character into the seat does not get
/// it out again, and the next one does. The console's `seat leave` is such a press too.
fn use_key() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Use, true);
    let first = pilot.command()?.buttons & buttons::USE != 0;
    pilot.used.use_was_up = true;
    let next = pilot.command()?.buttons & buttons::USE != 0;
    pilot.keys.set_held(Key::Use, false);
    let none = pilot.command()?.buttons & buttons::USE != 0;
    pilot.used.leaves_s = LEAVE_HELD_S;
    let asked = pilot.command()?.buttons & buttons::USE != 0;
    check(
        !first && next && !none && asked,
        format!(
            "the first press leaves: {first}, the next press leaves: {next}, no press leaves: {none}, the console's command leaves: {asked}"
        ),
    )
}

/// The attack button and the walking keys do nothing for a passenger, and on
/// foot the command stays as it is.
fn others() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    let walks = Command {
        forward: 127,
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let view = (pilot.look, [0.0; 2]);
    let on_foot = steer(Some(&VehicleUse::default()), &pilot.keys, view, walks);
    pilot.command()?;
    let mut rides = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let rates = turn_rates(&rides, [0.0, 90.0, 0.0], 0.0);
    rides.steers = false;
    pilot.used.seated = Some(rides);
    let passenger = steer(Some(&pilot.used), &pilot.keys, view, walks);
    check(
        on_foot == walks
            && passenger.forward == 0
            && passenger.buttons == 0
            && passenger.vehicle_axes == Default::default()
            && rates == [0.0, 1.0, 0.0],
        format!(
            "a passenger sends {} forward and the buttons {:#x}, and a pilot who looks 90 degrees to the left asks for the turn {rates:?}",
            passenger.forward, passenger.buttons
        ),
    )
}

/// A ship with an order flies on by itself: neither the view nor a throttle that stays
/// where it is ends the order. A key that moves the ship ends it. The second key goes
/// through the sides of the ship.
fn helm() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(2.0)?;
    pilot.keys.set_held(Key::Forward, false);
    let command = pilot.command()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let order = seated.told(0);
    pilot.drive.step(command, Some(Action::OrderHelm(order)));
    let nose = |pilot: &mut Pilot| -> Result<Vec3, String> {
        let rot = pilot.drive.body()?.body.rot;
        Ok(Vec3::from_array(rot.turn_f32([1.0, 0.0, 0.0])))
    };
    let before = nose(&mut pilot)?;
    pilot.used.flight.throttle = Some(0.5);
    pilot.look.yaw += 90.0;
    // The ship would reach the wall of this level after 4 s.
    pilot.settle(3.0)?;
    let ordered = pilot.used.seated.and_then(|seated| seated.helm);
    let turned = nose(&mut pilot)?.angle_between(before).to_degrees();
    let speed = Vec3::from_array(pilot.drive.body()?.body.vel).length();
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(0.1)?;
    pilot.command()?;
    let after = pilot.used.seated.and_then(|seated| seated.helm);

    // The sides, in the order of the key.
    let mut seated = seated;
    let mut sides = Vec::new();
    for _ in 0..5 {
        let HelmOrder::Keep { side, speed, .. } = seated.told(1) else {
            return Err("the second key does not keep a side".into());
        };
        sides.push(side);
        let course = Course::Keep {
            to: seated.vehicle,
            side,
            far_m: 500,
        };
        seated.helm = Some(Helm {
            course,
            speed,
            is_let_go: true,
        });
    }
    let goes_round = sides[0] == HelmSide::Left
        && sides[4] == sides[0]
        && HelmSide::ALL.iter().all(|side| sides.contains(side));
    let ends = seated.told(0) == HelmOrder::End;
    check(
        ordered.is_some() && turned < NEAR_DEG && speed > 10.0 && after.is_none(),
        format!(
            "3 s after the player looked to the side the ship flies on with {speed:.0} m/s and has turned by {turned:.2} degrees. The key for forward ended the order: {}",
            after.is_none()
        ),
    )
    .and_then(|words| match goes_round && ends {
        true => Ok(format!("{words}. The second key goes through {sides:?}")),
        false => Err(format!("the keys give the sides {sides:?}, and the first one ends the order: {ends}")),
    })
}

/// In a fast flight to a place the view turns as far as the ship turns by itself. In another
/// cell, whose axes are different, and in a flight without a goal it stays.
fn turns_along() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.command()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let cruise = |target| {
        Some(Travel::Cruise(Cruise {
            system: sim::InternId::NONE,
            at_mm: [0; 3],
            vel_mm_s: [0; 3],
            target,
        }))
    };
    let half = |yaw: f32| (f64::from(yaw) / 2.0).to_radians();
    let looks = |yaw: f32, travel| Seated {
        helm: Some(Helm {
            course: Course::Heading(DetQuat::IDENTITY),
            speed: u8::MAX,
            is_let_go: true,
        }),
        travel,
        rot: DetQuat::about([0.0, 0.0, 1.0], half(yaw).sin(), half(yaw).cos()),
        ..seated
    };
    let goal = cruise(Some(sim::InternId::of("probe:body/goal")));
    let turned = |yaw, travel| turned_on_way(&looks(10.0, travel), &looks(yaw, travel));
    let (left, far, free) = (
        turned(13.0, goal),
        turned(120.0, goal),
        turned(13.0, cruise(None)),
    );
    let is_right = left.is_some_and(|left| (left.x + 3.0).abs() < 0.01 && left.y.abs() < 0.01);
    check(
        is_right && far.is_none() && free.is_none(),
        format!(
            "a turn of 3 degrees to the left turns the view by {left:?}, another cell by {far:?}, and a flight without a goal by {free:?}"
        ),
    )
}

/// A joystick flies a whole loop and a whole roll, which the view of the mouse
/// cannot do. The camera's angles show each of the ship's directions.
fn stick() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.used.by_stick = true;
    pilot.used.flight.throttle = Some(1.0);
    pilot.used.flight.turn = [0.0; 3];
    pilot.settle(2.0)?;
    let mut turned = [0.0_f32; 2];
    let mut wrong: f32 = 0.0;
    let speed = pilot.drive.body()?.body.vel[0];
    for (at, turn) in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate() {
        pilot.used.flight.turn = turn;
        let mut before = pilot.drive.body()?.body.rot;
        for _ in 0..8_000 / TICK_MS {
            pilot.step()?;
            let now = pilot.drive.body()?.body.rot;
            // How far the ship turned around the axis of this tick.
            let [_, y, z] = before.inverse().turn_f32(now.turn_f32(match at {
                0 => [1.0, 0.0, 0.0],
                _ => [0.0, 1.0, 0.0],
            }));
            turned[at] += if at == 0 { z.asin() } else { z.atan2(y) };
            before = now;
            let quat = Quat::from_array(now.unit().map(|part| part as f32));
            let (forward, right, up) = sim::math::angle_vectors(angles_of(quat));
            for (own, shown) in [
                ([1.0, 0.0, 0.0], forward),
                ([0.0, -1.0, 0.0], right),
                ([0.0, 0.0, 1.0], up),
            ] {
                for (own, shown) in now.turn_f32(own).into_iter().zip(shown) {
                    wrong = wrong.max((own - shown).abs());
                }
            }
        }
        pilot.used.flight.turn = [0.0; 3];
        pilot.settle(1.0)?;
    }
    let [up, right] = turned.map(f32::to_degrees);
    let view = angles_of(looking([20.0, -130.0, 0.0]));
    let same = (view[0] - 20.0).abs() < 0.01 && (view[1] + 130.0).abs() < 0.01;
    check(
        up > 360.0 && right > 360.0 && wrong < 0.01 && same && speed > 50.0,
        format!(
            "8 s with the stick pulled turned the ship up by {up:.0} degrees, and 8 s with the stick to the right rolled it by {right:.0} degrees to the right. The camera was at most {wrong:.4} off its directions"
        ),
    )
}

/// A ship far from the middle of its area stands still in the picture. The
/// camera's place next to the ship is compared with the one that 64-bit numbers
/// give, for each frame of a flight.
fn far() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    let (body, catalog) = (drive.body()?, drive.catalog());
    let vehicle = catalog.vehicle(body.class).ok_or("no such vehicle")?;
    let mut origin = crate::scene::RenderOrigin::default();
    let (mut moves, mut worst, mut plain) = (0, 0.0_f64, 0.0_f64);
    let mut home = 0;
    for frame in 0..20_000_u32 {
        // Out for the first half of the frames, and back for the second.
        let along = f64::from(frame.min(20_000 - frame)) * 11.713;
        let at = DVec3::new(along, -0.31 * along, 0.07 * along);
        let turn = frame as f32 * 0.003;
        let craft = DrawnCraft {
            class: body.class,
            at: at.as_vec3(),
            exact: at,
            rot: Quat::from_rotation_z(turn),
            vel: Vec3::X * 100.0,
            moving: catalog.moving(&body),
            aims: Vec::new(),
        };
        let chase = Chase::behind(
            vehicle,
            100.0,
            &craft,
            ([10.0, turn.to_degrees() % 360.0, 0.0], None, 1.0),
            60.0,
        );
        let stands = chase.stands(chase.at);
        let camera = crate::scene::to_bevy_exact(stands, Some(&origin));
        let drawn = crate::scene::to_bevy_exact(craft.exact, Some(&origin));
        let axes = crate::scene::game_to_bevy().inverse();
        let truth = at - stands;
        let off = |camera: Vec3, drawn: Vec3| {
            ((axes * (drawn - camera)).as_dvec3() - truth).length() * 1_000.0
        };
        worst = worst.max(off(camera, drawn));
        let plainly = |at: Vec3| crate::scene::to_bevy_world(at, None);
        plain = plain.max(off(plainly(Vec3::from_array(chase.at)), plainly(craft.at)));
        // The game moves the origin before the next frame.
        moves += u32::from(origin.follow_camera(camera).is_some());
        home = origin.origin_mm.into_iter().map(i64::abs).sum();
    }
    check(
        moves > 10 && worst < 1.0 && plain > 4.0 * worst && home == 0,
        format!(
            "on a flight of {:.0} km and back the origin moved {moves} times and returned to the middle. The ship was at most {worst:.2} mm off its place before the camera. Without this it was up to {plain:.0} mm off",
            10_000.0 * 11.713 * 1.05 / 1_000.0
        ),
    )
}

/// A character stands 2 m beside a vehicle, and the camera would be 4 m behind the character. The
/// camera stops outside of the hull of a ship that stands still. It goes on when the ship flies
/// past, when nothing is in the way, and when the vehicle is only a bike.
fn camera_beside_a_ship() -> Result<String, String> {
    let camera = |mut drive: Drive, speed: f32, side: f32| {
        let (body, catalog) = (drive.body()?, drive.catalog());
        let vehicle = catalog.vehicle(body.class).ok_or("no such vehicle")?;
        let at = DVec3::new(40.0, -70.0, 3.0);
        let craft = DrawnCraft {
            class: body.class,
            at: at.as_vec3(),
            exact: at,
            rot: Quat::from_rotation_z(1.0),
            vel: Vec3::X * speed,
            moving: catalog.moving(&body),
            aims: Vec::new(),
        };
        let place = |beside: f32| {
            let (mut far, step) = (0.0, 0.05);
            while vehicle.holds([0.0, far, 0.0], 0.1) {
                far += step;
            }
            (craft.at + craft.rot * Vec3::new(0.0, far + beside, 0.0)).to_array()
        };
        let (from, to) = (place(2.0), place(2.0 + side * 4.0));
        let crafts = [(sim::SimId(3), craft.clone())].into();
        let shown = Vec3::from_array(stopped_by_hulls(catalog, &crafts, from, to));
        let gone = shown.distance(Vec3::from_array(from));
        let seen = craft.rot.inverse() * (shown - craft.at);
        Ok::<_, String>((gone, vehicle.holds(seen.to_array(), 0.05)))
    };
    let beside = camera(Drive::flying()?, 0.0, -1.0)?;
    let past = camera(Drive::flying()?, 30.0, -1.0)?;
    let away = camera(Drive::flying()?, 0.0, 1.0)?;
    let bike = camera(Drive::bike()?, 0.0, -1.0)?;
    let whole = |(gone, _): (f32, bool)| (gone - 4.0).abs() < 0.01;
    check(
        (1.5..2.2).contains(&beside.0) && !beside.1 && whole(past) && whole(away) && whole(bike),
        format!(
            "how far the camera is from the character in metres, and whether it is in the hull: {beside:?} beside a ship, {past:?} when the ship flies past, {away:?} on the other side of the character, {bike:?} beside a bike"
        ),
    )
}

/// The origin of a cell moves by 50 km between two snapshots of a flight. The view moves the
/// snapshots that it keeps and the origin of the picture (`OwnView::moved`). The ship is drawn
/// where it would be without that.
fn origin_moves() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    let snapshot = drive.snapshot()?;
    let seat = seated(&snapshot, drive.catalog(), drive.player());
    let ship = seat.ok_or("the player sits in no vehicle")?.vehicle;
    let mut history = Vec::new();
    for _ in 0..8 {
        history.push(Arc::new(drive.snapshot()?));
        drive.step(Command::default(), None);
    }
    let ms = (history[3].time_ms + history[4].time_ms) as f64 / 2.0;
    let mut origin = crate::scene::RenderOrigin::default();
    let place = |history: &[Arc<sim::Snapshot>], origin: &crate::scene::RenderOrigin| {
        let crafts = super::drawn(drive.catalog(), (history, ms), None, None);
        let craft = crafts.get(&ship).ok_or("the ship is not drawn")?;
        Ok::<_, String>(crate::scene::to_bevy_exact(craft.exact, Some(origin)))
    };
    let before = place(&history, &origin)?;
    let way = RigidXform::by_mm([-50_800_000, 0, 3_048_000]);
    // The host sends the newer snapshots like this.
    crate::presented_universe::follow_origin(&mut history[4..], way);
    origin.follow_frame(way);
    let without = place(&history, &origin)?.distance(before);
    crate::presented_universe::follow_origin(&mut history[..4], way);
    let with = place(&history, &origin)?.distance(before) * 1_000.0;
    check(
        with < 5.0 && without > 1_000.0,
        format!(
            "the origin moved by 50.9 km, and the ship was drawn {with:.2} mm beside its place. It would have been {:.1} km beside it if the view had kept its older snapshots as they were",
            without / 1_000.0
        ),
    )
}

/// What the screen for a vehicle shows of a docked courier with a companion and a squad.
fn screen() -> Result<String, String> {
    let mut drive = vehicle_fixtures::crew_orders::at_the_station()?;
    let snapshot = drive.snapshot()?;
    let seat = seated(&snapshot, drive.catalog(), drive.player());
    let seat = seat.ok_or("the player sits in no vehicle")?;
    // Another companion stands in the room of the ship. Only the level of the room has the name.
    let (room, inside) = {
        // A library has its templates under small letters.
        let template = "mission";
        let record = sim::module::ObjectData {
            name: "Mission".into(),
            ..sim::module::ObjectData::creature(
                template,
                template,
                [0.0; 3],
                sim::combat::Sheet::commoner(),
            )
        };
        let body = drive.body()?;
        let room = (drive.level().inside_of(body.class)).ok_or("the ship has no room")?;
        let library = sim::probe::library_of([record], sim::inventory::Catalog::default());
        let room = room.with_scripts(library);
        let mut entities = snapshot.entities.iter();
        let companion = entities.find(|entity| snapshot.follows(entity, sim::Seat(0)));
        let mut companion = *companion.ok_or("nobody follows the player")?;
        companion.id = sim::SimId(u32::MAX);
        let number = room.placed().len() as u32;
        companion.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, number);
        let mut inside = snapshot.clone();
        (inside.crafts, inside.entities) = (Vec::new(), vec![companion]);
        inside.visitors = Default::default();
        inside.spawned = Arc::new(vec![sim::snapshot::Spawned {
            kind: sim::module::ObjectKind::Creature,
            template: template.into(),
            yaw: 0.0,
            holds: Vec::new(),
        }]);
        (room, inside)
    };
    let around = crate::vehicle_screen::Around {
        snapshot: &snapshot,
        others: &[(&room, &inside)],
        level: drive.level(),
        resolver: None,
        trade_in: 0.5,
        stands_m_s: 0.5,
    };
    let of = |player: u8| crate::vehicle_screen::view(&around, sim::Seat(player), &seat);
    let (own, other) = (
        of(0).ok_or("nothing to show")?,
        of(1).ok_or("nothing to show")?,
    );
    let text = |words: &[u8]| String::from_utf8_lossy(words).into_owned();
    let seats: Vec<(String, String)> = (own.seats.iter())
        .map(|seat| (text(&seat.name), text(&seat.taken_by)))
        .collect();
    let gun = own
        .places
        .iter()
        .find(|place| text(&place.part) == "Light laser cannon");
    let gun = gun.ok_or("there is no laser cannon")?;
    let other_gun = gun
        .choices
        .iter()
        .find(|part| text(&part.name) == "Light ion cannon");
    let price = other_gun.map(|part| (part.price, part.refused.is_empty()));
    let companions: Vec<(String, bool)> = (own.companions.iter())
        .map(|one| (text(&one.name), one.seat.is_some()))
        .collect();
    let ships: Vec<String> = own.squad.iter().map(|ship| text(&ship.does)).collect();
    let needed = own
        .places
        .iter()
        .filter(|place| place.worth.is_none() && !place.part.is_empty());
    let needed: Vec<String> = needed.map(|place| text(&place.name)).collect();
    check(
        seats.first().is_some_and(|(_, who)| who == "Player 1")
            && seats.iter().filter(|(_, who)| !who.is_empty()).count() == 2
            && companions == [("Somebody".into(), true), ("Mission".into(), false)]
            && other.companions.is_empty()
            && ships == ["Attacks freely"]
            && own.leads
            && own.workshop
            && own.credits == 10_000
            && gun.worth == Some(1_000)
            && price == Some((1_500, true))
            && !needed.is_empty()
            && own.places.iter().all(|place| !place.name.is_empty()),
        format!(
            "{} with the seats {seats:?}, the companions {companions:?} and a squad that {ships:?}. The gun in \"{}\" is worth {:?}, and an ion cannon costs {price:?}. The parts in {needed:?} have to stay. The player leads: {}, there is a workshop: {}, and the party has {} credits. Another player commands {} companions",
            text(&own.name),
            text(&gun.name),
            gun.worth,
            own.leads,
            own.workshop,
            own.credits,
            other.companions.len(),
        ),
    )
}

/// The first player in the seat `used` of a vehicle. The player presses `keys` in this frame, and no
/// screen is open.
fn in_the_seat(
    level: &sim::Level,
    (snapshot, used): (sim::Snapshot, Seated),
    keys: &[Key],
) -> World {
    let mut actions = Actions::default();
    for key in keys {
        actions.set_pressed(*key);
    }
    let mut world = World::new();
    let shown = sim::Presented::shared(Arc::new(snapshot));
    world.insert_resource(PresentedSnapshot(shown, Vec::new()));
    world.insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)));
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level: level.clone(),
        scene: true,
        resolver: None,
        step: None,
    });
    world.insert_resource(VehicleUse {
        seated: Some(used),
        ..VehicleUse::default()
    });
    world.insert_resource(actions);
    world.insert_resource(crate::ui_view::Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        true,
    ));
    world
}

/// What the game computes ahead of the host for the player's own character and vehicle.
fn own_view(presented: sim::Presented) -> OwnView {
    OwnView {
        presented,
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        ports: Arc::default(),
        others: Vec::new(),
        moved: None,
        walkers: None,
        has_flights: false,
    }
}

/// A companion flies a ship, and the player is the copilot. The simulation lets the copilot give
/// orders to the squad. The key for such an order gives one, and the screen lets the player give
/// one too. It also lets the copilot change the parts of the ship.
///
/// A character steers a droid from a distance. A workshop changes parts only for somebody inside
/// of the vehicle, and only somebody inside of it can go on a journey. So the game offers neither of
/// them here. The droid of kjk hovers, and only ships go on journeys. So the droid flies like the
/// courier in this check, as a vehicle of a mod can.
fn commanders() -> Result<String, String> {
    let mut drive = vehicle_fixtures::crew_orders::at_the_station()?;
    let mut now = drive.snapshot()?;
    let own = drive.vehicle();
    let craft = now.crafts.iter_mut().find(|(id, _)| *id == own);
    let seats = craft.and_then(|(_, craft)| craft.seats.as_mut());
    let seats = &mut seats.ok_or("the ship has no seats")?.0;
    let (pilot, copilot) = (seats[0].occupant, seats[1].occupant);
    (seats[0].occupant, seats[1].occupant) = (copilot, pilot);
    let used = seated(&now, drive.catalog(), drive.player());
    let used = used.ok_or("the player sits in no vehicle")?;

    // What the key for the squad asks for, and how many journeys the player can choose from above
    // Halvane Prime.
    let (.., place) = vehicle_fixtures::charts::above_halvane()?;
    let keys = |level: &sim::Level, now: &sim::Snapshot, used: Seated| {
        let mut world = in_the_seat(level, (now.clone(), used), &[WING_KEYS[0].0]);
        world.init_resource::<Outgoing>();
        world.init_resource::<Time>();
        world.insert_resource(OwnView {
            place: Some(crate::sim_host::PlaceTold {
                told: place,
                since_ms: now.time_ms,
            }),
            has_flights: true,
            ..own_view(world.resource::<PresentedSnapshot>().0.clone())
        });
        (world.run_system_cached(super::take_keys)).map_err(|error| error.to_string())?;
        let asked = std::mem::take(&mut world.resource_mut::<Outgoing>().0);
        Ok::<_, String>((asked, world.resource::<VehicleUse>().trips))
    };
    let (asked, trips) = keys(drive.level(), &now, used)?;

    let shows = |(snapshot, level): (&sim::Snapshot, &sim::Level), used: &Seated| {
        let around = crate::vehicle_screen::Around {
            snapshot,
            others: &[],
            level,
            resolver: None,
            trade_in: 0.5,
            stands_m_s: 0.5,
        };
        let screen = crate::vehicle_screen::view(&around, sim::Seat(0), used);
        screen.map(|screen| (screen.leads, screen.commands))
    };
    let copilot = shows((&now, drive.level()), &used).ok_or("nothing to show")?;
    let mut droid = vehicle_fixtures::emplacements::steers(10.0)?;
    let mut far = droid.snapshot()?;
    let flight = drive.body()?.tuning;
    let bodies = far
        .crafts
        .iter_mut()
        .filter_map(|(_, craft)| craft.body.as_mut());
    bodies.for_each(|body| body.tuning = flight);
    let held = seated(&far, droid.catalog(), droid.player());
    let held = held.ok_or("the player does not steer the droid")?;
    let (_, changes_parts) = shows((&far, droid.level()), &held).ok_or("nothing to show")?;
    let (_, far_trips) = keys(droid.level(), &far, held)?;
    check(
        !used.steers
            && asked == [Action::OrderWing(WING_KEYS[0].1)]
            && copilot == (true, true)
            && trips > 0
            && held.commands
            && !held.travels
            && !changes_parts
            && far_trips == 0,
        format!(
            "the copilot steers: {}. The key for an order asks for {asked:?}. The screen lets the copilot give orders to the squad and change parts: {copilot:?}. It lets somebody change the parts of a droid from a distance: {changes_parts}. The copilot can choose from {trips} journeys, and somebody at a distance from {far_trips}",
            used.steers
        ),
    )
}

/// The key of the screen for a vehicle closes it. While another screen or the console is open above
/// it, the key belongs to them, and the screen stays open.
fn closes() -> Result<String, String> {
    let mut drive = vehicle_fixtures::crew_orders::at_the_station()?;
    let now = drive.snapshot()?;
    let used = seated(&now, drive.catalog(), drive.player());
    let used = used.ok_or("the player sits in no vehicle")?;
    let mut stays = Vec::new();
    for above in ["", "options_in_game", "console"] {
        let keys = [crate::vehicle_screen::SCREEN_KEY];
        let mut world = in_the_seat(drive.level(), (now.clone(), used), &keys);
        let ui = &mut *world.resource_mut::<crate::ui_view::Ui>();
        ui.vm.vehicle = Some(ui::vm::VehicleView::default());
        ui.vm.console = (above == "console").then(ui::vm::ConsoleView::default);
        let above_it = Some(above).filter(|name| !name.is_empty() && *name != "console");
        for name in std::iter::once(ui::screens::vehicle::NAME).chain(above_it) {
            if !ui.stack.open(name, &ui.vm) {
                return Err(format!("the screen {name} does not open"));
            }
        }
        (world.run_system_cached(crate::vehicle_screen::show))
            .map_err(|error| error.to_string())?;
        let ui = world.resource::<crate::ui_view::Ui>();
        stays.push((above, ui.stack.has(ui::screens::vehicle::NAME)));
    }
    check(
        stays == [("", false), ("options_in_game", true), ("console", true)],
        format!("what is above the screen, and whether it stays open after the key: {stays:?}"),
    )
}

/// By default the same key opens the screen for a vehicle and refuses what the game asks. While
/// another group asks for a duel, or another player calls to a conversation, the key refuses, and no
/// screen opens in front of the question. A player with another key for refusing can open the
/// screen meanwhile.
fn refusal() -> Result<String, String> {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Asks {
        Nothing,
        Duel,
        Call,
    }
    let mut drive = vehicle_fixtures::crew_orders::at_the_station()?;
    let calm = drive.snapshot()?;
    let own = calm.body(sim::Seat(0)).ok_or("the player has no body")?.id;
    let used = seated(&calm, drive.catalog(), drive.player());
    let used = used.ok_or("the player sits in no vehicle")?;
    let opens = |asks: Asks, keys: &[Key]| -> Result<bool, String> {
        let mut snapshot = calm.clone();
        match asks {
            Asks::Nothing => {}
            Asks::Duel => {
                let question = sim::module::Question {
                    number: 1,
                    kind: sim_core::faction::AgreementKind::Duel,
                    sides: [own.0, own.0 + 1].map(|id| sim::module::Owner::Holder(sim::SimId(id))),
                    waits_for: vec![own.0],
                };
                let mut all = (snapshot.standing.allegiances.as_deref().cloned())
                    .unwrap_or_else(Default::default);
                all.asked = vec![question];
                Arc::make_mut(&mut snapshot.standing).allegiances = Some(Arc::new(all));
            }
            Asks::Call => {
                let call = sim::script::dialogue::Conversation {
                    asking: script_ncs::vm::ObjectId(own.0 + 1),
                    ..Default::default()
                };
                snapshot.talk.conversations = vec![call];
            }
        }
        let mut world = in_the_seat(drive.level(), (snapshot, used), keys);
        (world.run_system_cached(crate::vehicle_screen::show))
            .map_err(|error| error.to_string())?;
        let ui = world.resource::<crate::ui_view::Ui>();
        Ok(ui.stack.has(ui::screens::vehicle::NAME))
    };
    let mut seen = Vec::new();
    for asks in [Asks::Nothing, Asks::Duel, Asks::Call] {
        let screen = crate::vehicle_screen::SCREEN_KEY;
        let same = opens(asks, &[screen, Key::EndCall])?;
        seen.push((asks, same, opens(asks, &[screen])?));
    }
    let wanted = [
        (Asks::Nothing, true, true),
        (Asks::Duel, false, true),
        (Asks::Call, false, true),
    ];
    check(
        seen == wanted,
        format!(
            "what is asked, whether the screen opens with the key that also refuses, and whether it opens with a key of its own: {seen:?}"
        ),
    )
}

/// A mod writes its words in a file with any letter. The galaxy map, the screen for a vehicle and
/// the banner of a duel show each letter by its byte in the game's font. A line of the talk table
/// stays as it is.
fn words_of_mods() -> Result<String, String> {
    const WORDS: &str = "Caf\u{e9} \u{2013} \u{201c}Fuel\u{201d}";
    const BYTES: &[u8] = b"Caf\xe9 \x96 \x93Fuel\x94";
    let line = |_| Some(BYTES.to_vec());
    let own = vehicle_api::ShownText::Text(WORDS.into());
    let read = [
        crate::script_screens::words_or(&own, line),
        crate::script_screens::words_or(&vehicle_api::ShownText::Line(1), line),
        crate::vehicle_screen::words(WORDS),
        crate::vehicle_screen::words(&fmt_odyssey::code_page(BYTES)),
        ui::strings::bytes(&crate::party_calls::of_a_mod(WORDS)),
        ui::strings::bytes(&crate::party_calls::of_a_mod(&fmt_odyssey::code_page(
            BYTES,
        ))),
    ];
    let wrong: Vec<_> = read.iter().filter(|read| *read != BYTES).collect();
    check(
        wrong.is_empty(),
        format!(
            "{} texts of {WORDS:?} were read, and these are wrong: {wrong:?}",
            read.len()
        ),
    )
}

/// The camera of the player at `pilot`, who looks along `view` with the field of view of 60
/// degrees, and the vehicle as it is drawn.
fn camera(pilot: &mut Pilot, view: [f32; 3], first: bool) -> Result<(Chase, DrawnCraft), String> {
    let (camera, craft) = camera_with(Some(VehicleCamera(seat_camera)), pilot, view, first)?;
    Ok((camera.ok_or("the seat has no camera")?, craft))
}

/// The same with the camera that a program has, if it has one.
fn camera_with(
    has: Option<VehicleCamera>,
    pilot: &mut Pilot,
    view: [f32; 3],
    is_first: bool,
) -> Result<(Option<Chase>, DrawnCraft), String> {
    let snapshot = pilot.drive.snapshot()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let catalog = pilot.drive.catalog();
    let craft = between(catalog, (&snapshot, &snapshot, 1.0), seated.vehicle);
    let craft = craft.ok_or("the vehicle is not drawn")?;
    let crafts = [(seated.vehicle, craft.clone())].into();
    let look = SeatLook {
        view,
        fov: 60.0,
        is_first,
    };
    let level = pilot.drive.level();
    let camera = chase(has.as_ref(), Some(&pilot.used), &crafts, level, look);
    Ok((camera, craft))
}

/// A program of a project has a camera of its own, or it has none and the player keeps the camera
/// of a character on foot.
fn own_cameras() -> Result<String, String> {
    /// The camera looks down on the vehicle.
    fn from_above(
        used: &VehicleUse,
        craft: &DrawnCraft,
        _: &sim::Level,
        look: SeatLook,
    ) -> Option<Chase> {
        used.seated?;
        let over = (Vec3::ZERO, Vec3::Z * 30.0);
        Some(Chase::from_pivot(craft, over, [90.0, 0.0, 0.0], look.fov))
    }
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.command()?;
    let ahead = [0.0; 3];
    let (own, craft) = camera_with(Some(VehicleCamera(from_above)), &mut pilot, ahead, false)?;
    let own = own.ok_or("the program has no camera")?;
    let (none, _) = camera_with(None, &mut pilot, ahead, false)?;
    let (usual, _) = camera(&mut pilot, ahead, false)?;
    let above = own.at[2] - craft.at.z;
    check(
        (above - 30.0).abs() < 0.01
            && own.angles == [90.0, 0.0, 0.0]
            && none.is_none()
            && usual != own,
        format!(
            "the camera of the project is {above:.1} m above the vehicle. Without a camera there is {none:?}"
        ),
    )
}

fn asked(kind: SeatCamera, side: Option<[f32; 2]>) -> Option<AskedCamera> {
    Some(AskedCamera {
        kind,
        side,
        far: 1.0,
    })
}

/// The camera in the cockpit stands at the place in the record and leans with the vehicle. A
/// player with the camera in first person has the same one.
fn from_cockpit() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.command()?;
    let (behind, _) = camera(&mut pilot, [0.0; 3], false)?;
    let (first, _) = camera(&mut pilot, [0.0; 3], true)?;
    pilot.used.asked_camera = asked(SeatCamera::Cockpit, None);
    let (inside, mut craft) = camera(&mut pilot, [0.0; 3], false)?;
    let vehicle = pilot.drive.catalog().vehicle(craft.class);
    let seat = &vehicle.ok_or("no such vehicle")?.seats[0].record;
    let eyes = Vec3::from_array(seat.camera_at.ok_or("the seat has no `camera_at`")?);
    let off = (Vec3::from_array(inside.at) - craft.at).distance(craft.rot * eyes);
    // The vehicle leans to its right by 30 degrees, and the player looks along its nose.
    craft.rot = Quat::from_rotation_z(0.7) * Quat::from_rotation_x(30.0_f32.to_radians());
    let ahead = [0.0, 0.7_f32.to_degrees(), 0.0];
    let leaning = Chase::from_seat(seat, &craft, (ahead, None), 60.0);
    let turn = {
        let (forward, right, up) = sim::math::angle_vectors(leaning.angles);
        let [forward, right, up] = [forward, right, up].map(Vec3::from_array);
        let axes = [Vec3::X, Vec3::NEG_Y, Vec3::Z].map(|axis| craft.rot * axis);
        [forward - axes[0], right - axes[1], up - axes[2]]
            .map(Vec3::length)
            .into_iter()
            .fold(0.0, f32::max)
    };
    check(
        !behind.is_inside && inside.is_inside && first == inside && off < 0.001 && turn < 0.001,
        format!(
            "the camera is {:.1} mm off the eyes, and in a vehicle that leans by 30 degrees its axes are {turn:.4} off those of the vehicle. The camera in first person is the same: {}",
            off * 1_000.0,
            first == inside
        ),
    )
}

/// The camera around the vehicle is further away than the usual one, and only the keys steer.
fn around() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.command()?;
    let far = |camera: &Chase| Vec3::from_array(camera.at).distance(Vec3::from_array(camera.pivot));
    let (behind, _) = camera(&mut pilot, [10.0, 0.0, 0.0], false)?;
    pilot.used.asked_camera = asked(SeatCamera::Orbit, None);
    let (around, _) = camera(&mut pilot, [10.0, 0.0, 0.0], false)?;
    pilot.used.closer = 4.0;
    let (closer, _) = camera(&mut pilot, [10.0, 0.0, 0.0], false)?;
    pilot.used.asked_camera = asked(SeatCamera::Orbit, Some([90.0, 20.0]));
    let (left, craft) = camera(&mut pilot, [10.0, 0.0, 0.0], false)?;
    let to_left = (Vec3::from_array(left.at) - Vec3::from_array(left.pivot)).normalize();
    let stands = to_left.dot(craft.rot * Vec3::Y);

    pilot.used.looks_around = true;
    pilot.keys.set_held(Key::Forward, true);
    pilot.look.yaw += 90.0;
    let nose = |pilot: &mut Pilot| -> Result<f32, String> {
        let [x, y, _] = pilot.drive.body()?.body.rot.turn_f32([1.0, 0.0, 0.0]);
        Ok(y.atan2(x).to_degrees())
    };
    let before = nose(&mut pilot)?;
    pilot.settle(1.0)?;
    let looked = nose(&mut pilot)? - before;
    pilot.keys.set_held(Key::Left, true);
    pilot.settle(1.0)?;
    let turned = nose(&mut pilot)? - before;
    check(
        far(&around) > 1.5 * far(&behind)
            && far(&closer) < 0.7 * far(&around)
            && stands > 0.9
            && looked.abs() < NEAR_DEG
            && turned > 20.0,
        format!(
            "it is {:.1} m away, and {:.1} m after 4 notches of the wheel. The usual camera is {:.1} m away. A look to the side turns the bike by {looked:.1} degrees, and 1 s of the key by {turned:.0} degrees",
            far(&around),
            far(&closer),
            far(&behind)
        ),
    )
}

/// The camera on the path stays on it while the vehicle goes to the side, and sees the vehicle.
fn on_rail() -> Result<String, String> {
    let mut pilot = Pilot::new(vehicle_fixtures::rolling::racing()?);
    pilot.used.asked_camera = asked(SeatCamera::Rail, None);
    pilot.keys.set_held(Key::Forward, true);
    let (mut off, mut wide) = (0.0_f32, 0.0_f32);
    for _ in 0..6_000 / TICK_MS {
        pilot.step()?;
        let (camera, craft) = camera(&mut pilot, [0.0; 3], false)?;
        let catalog = pilot.drive.catalog();
        let vehicle = catalog.vehicle(craft.class).ok_or("no such vehicle")?;
        let path = catalog.path(vehicle).ok_or("it has no path")?;
        let at = Vec3::from_array(camera.at);
        let nearest = Vec3::from_array(path.at(path.nearest(camera.at)).at);
        // Before the start of the path the camera is behind it.
        if path.nearest(camera.at) > 0.1 {
            off = off.max((at - nearest).truncate().length());
        }
        let forward = Vec3::from_array(sim::math::angle_vectors(camera.angles).0);
        let to = (craft.at - at).try_normalize().ok_or("no way")?;
        wide = wide.max(forward.angle_between(to).to_degrees());
    }
    pilot.used.asked_camera = None;
    check(
        off < 0.05 && wide < 30.0,
        format!(
            "in 6 s the camera was at most {off:.3} m beside the path, and the vehicle at most {wide:.0} degrees off the middle of the picture"
        ),
    )
}

/// The console's `seat` command.
fn seat_command() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    let snapshot = drive.snapshot()?;
    let player = drive.player();
    let place = Place {
        crafts: nearby(&snapshot, None).collect(),
        ports: Vec::new(),
        catalog: drive.catalog(),
        at: Vec3::ZERO,
    };
    let mut used = VehicleUse {
        seated: seated(&snapshot, drive.catalog(), player),
        ..VehicleUse::default()
    };
    let mut run = |line: &str| {
        let words: Vec<String> = line.split(' ').map(str::to_string).collect();
        let done = used.carry_out(&words, &place);
        (done, used.asked_camera)
    };
    let (by_name, by_number) = (run("passenger").0, run("2").0);
    let to_seat = |done: &Result<Option<Action>, String>| {
        matches!(done, Ok(Some(Action::EnterSeat { seat: 1, .. })))
    };
    let wrong = [run("cellar").0.is_err(), run("camera moon").0.is_err()];
    // The pod is not among the vehicles of this place, because it is behind a port.
    let pod = sim::SimId(70);
    let at_port = Place {
        crafts: Vec::new(),
        ports: vec![AtPort {
            id: pod,
            class: sim::InternId::of("kjk.vehicles:vehicle/boarding_pod"),
            free: Some(0),
            port: Vec3::X,
        }],
        catalog: drive.catalog(),
        at: Vec3::ZERO,
    };
    let behind = ["pilot", "3"].map(|name| at_port.seat(None, name));
    let (_, camera) = run("camera orbit 90 10 2");
    let (_, none) = run("camera off");
    let is_camera = camera.is_some_and(|camera| {
        camera.kind == SeatCamera::Orbit && camera.side == Some([90.0, 10.0]) && camera.far == 2.0
    });
    check(
        to_seat(&by_name)
            && to_seat(&by_number)
            && wrong == [true; 2]
            && behind == [Some((pod, 0)), Some((pod, 2))]
            && is_camera
            && none.is_none(),
        format!(
            "the name gives {by_name:?} and the number gives {by_number:?}. The seats of a pod at a port are {behind:?}. The camera that was asked for is {camera:?}"
        ),
    )
}

/// A pilot above Halvane Prime chooses a goal. The view begins with the star systems of the
/// records, and it finds the generated ones around the ship in the snapshot.
fn generated_goals() -> Result<String, String> {
    let (snapshot, level, place) = vehicle_fixtures::charts::above_halvane()?;
    let mut world = World::new();
    let presented = sim::Presented::shared(snapshot);
    world.insert_resource(PresentedSnapshot(presented, Vec::new()));
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: true,
        resolver: None,
        step: None,
    });
    let jumps = |world: &World| {
        let level = &world.resource::<SceneSwap>().level;
        let goals = crate::space_trips::choices(level, &place, None);
        let is_jump =
            |order: &TravelOrder| matches!(order, TravelOrder::Go(sim::action::Goal::Jump(_)));
        let systems = level.universe().systems().count();
        (goals.iter().filter(|order| is_jump(order)).count(), systems)
    };
    let before = jumps(&world);
    world.clear_trackers();
    let mut run = || {
        (world.run_system_cached(crate::charts::follow)).map_err(|error| error.to_string())?;
        Ok::<_, String>((jumps(&world), world.is_resource_changed::<SceneSwap>()))
    };
    let (after, begins_anew) = run()?;
    let again = run()?;
    check(
        before == (1, 2) && after.0 == 20 && after.1 > 100 && !begins_anew && again.0 == after,
        format!(
            "the pilot could jump to {} of {} systems, and with the charts of the ship to the nearest {} of {}. The views begin anew: {begins_anew}",
            before.0, before.1, after.0, after.1
        ),
    )
}

/// The pilot of a courier on the pad of the space stage. The host has told no place in the galaxy
/// yet, because nobody has taken off. The ship can take off and stop again. It cannot do so in a
/// game without flights, and a vehicle that cannot fly in space never can.
fn first_take_off() -> Result<String, String> {
    use sim::action::Goal;
    let ports = crate::installs::stage_ports_of(crate::installs::engine())?;
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let ground = Arc::new(collision::BoxWorld::floor(100.0, 0.0, 1.0));
    let pad = sim::Level::new(crate::space_arena::NAME, ground, anims)
        .with_universe(Arc::clone(ports.stars()));
    let mut drive = Drive::flying()?;
    let snapshot = drive.snapshot()?;
    let pilot = seated(&snapshot, drive.catalog(), drive.player());
    let pilot = pilot.ok_or("the player sits in no vehicle")?;
    let own = |has_flights| OwnView {
        has_flights,
        ..crate::ship_inside::view_in_area(Arc::new(snapshot.clone()), Vec::new())
    };
    let ask = |now: Seated, has_flights| trips_of(&now, &own(has_flights), &pad, 0);
    let launch = TravelOrder::Go(Goal::Launch);
    let prepares = Seated {
        travel: Some(Travel::Charging {
            goal: Goal::Launch,
            since_ms: 0,
            until_ms: 1,
        }),
        ..pilot
    };
    let of_the_air = Seated {
        flies_in_space: false,
        ..pilot
    };
    let (before, stops) = (ask(pilot, true), ask(prepares, true));
    let (none, never) = (ask(pilot, false), ask(of_the_air, true));
    check(
        before == [launch] && stops == [TravelOrder::Stop] && none.is_empty() && never.is_empty(),
        format!(
            "before the first take-off the pilot can choose {before:?}, and {stops:?} while the ship prepares. In a game without flights it is {none:?}, and in a vehicle for the air {never:?}"
        ),
    )
}

/// The pilot stands up above Halvane Prime. The room has no ship with charts in it, and its
/// windows still show the generated systems around the ship. They stay while the client does not
/// have the cell around the room.
fn stars_of_a_room() -> Result<String, String> {
    let (snapshot, level, _) = vehicle_fixtures::charts::above_halvane()?;
    let mut bodies = snapshot.crafts.iter().filter_map(|(_, craft)| craft.body);
    let courier = bodies.find(|body| level.inside_of(body.class).is_some());
    let courier = courier.ok_or("no ship has a room")?;
    let level = level.inside_of(courier.class).ok_or("no room")?;
    let mut nobody = (*snapshot).clone();
    nobody.crafts.clear();
    let own = OwnView {
        presented: sim::Presented::shared(Arc::new(nobody)),
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        has_flights: false,
        ports: Arc::default(),
        others: vec![CellPicture {
            cell: sim::CellId(1),
            shown: sim::Presented::shared(snapshot),
            way: RigidXform::by_mm(courier.body.pos.to_mm().map(|mm| -mm)),
        }],
        moved: None,
        walkers: None,
    };
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(own.presented.clone(), Vec::new()));
    world.insert_resource(own);
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: true,
        resolver: None,
        step: None,
    });
    let mut systems = |has_ship: bool| {
        if !has_ship {
            world.resource_mut::<OwnView>().others.clear();
        }
        (world.run_system_cached(crate::charts::follow)).map_err(|error| error.to_string())?;
        let level = &world.resource::<SceneSwap>().level;
        Ok::<_, String>(level.universe().systems().count())
    };
    let (seen, kept) = (systems(true)?, systems(false)?);
    check(
        seen > 100 && kept == seen,
        format!("the room knows {seen} systems, and {kept} without the cell around it"),
    )
}

/// The room of the courier that the player of `drive` is in, and what somebody in the room has of
/// the world: an empty room and the cell in which the ship is.
struct Room {
    level: sim::Level,
    /// The snapshot of the room, in which nobody is.
    nobody: Arc<sim::Snapshot>,
    own: OwnView,
}

impl Room {
    fn of(drive: &mut Drive) -> Result<Self, String> {
        let body = drive.body()?;
        let outside = Arc::new(drive.snapshot()?);
        let level = drive.level().inside_of(body.class);
        let mut nobody = (*outside).clone();
        (nobody.crafts, nobody.entities) = (Vec::new(), Vec::new());
        let nobody = Arc::new(nobody);
        let own = view_from_room(outside, Arc::clone(&nobody), drive.vehicle());
        let own = own.ok_or("the ship is gone")?;
        Ok(Self {
            level: level.ok_or("the ship has no room")?,
            nobody,
            own,
        })
    }

    /// The room with the people in the seats of the ship, as it is drawn.
    fn shown(&self, crew: &mut crate::ship_inside::Crew, drive: &Drive) -> PresentedSnapshot {
        let fresh = vec![Arc::clone(&self.nobody)];
        let mut shown = PresentedSnapshot(sim::Presented::shared(Arc::clone(&self.nobody)), fresh);
        let level_of = |_| Some(drive.level());
        crew.seat(&mut shown, (&self.own, None), &self.level, level_of);
        shown
    }
}

/// The pilot of a courier in flight, as somebody in the room of the ship sees them. The pilot sits
/// in the seat, looks along the ship and cannot be chosen as a target. Each snapshot of the room
/// becomes one with the pilot only once.
fn crew_in_the_room() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.look.yaw += 40.0;
    pilot.settle(2.0)?;
    let (player, body) = (pilot.drive.player(), pilot.drive.body()?);
    let room = Room::of(&mut pilot.drive)?;
    let vehicle = room.level.vehicles().vehicle(body.class);
    let seat = &(vehicle.ok_or("no such ship")?).seats[0].record;
    let mut crew = crate::ship_inside::Crew::default();
    let [shown, again] = [(); 2].map(|()| room.shown(&mut crew, &pilot.drive));
    let guest = shown.0.current().get(player);
    let guest = guest.ok_or("the room has no pilot")?;
    let off = Vec3::from_array(guest.position).distance(Vec3::from_array(seat.at));
    let view = guest.player.ok_or("the pilot has no body")?.view;
    let nose = {
        let there = pilot.drive.snapshot()?;
        let there = there.get(player).and_then(|pilot| pilot.player);
        let [x, y, _] = body.body.rot.turn_f32([1.0, 0.0, 0.0]);
        let yaw = there.ok_or("the pilot has no body")?.view[1] - y.atan2(x).to_degrees();
        (view[1] - yaw + 540.0).rem_euclid(360.0) - 180.0
    };
    let is_once = Arc::ptr_eq(shown.0.current_shared(), again.0.current_shared())
        && Arc::ptr_eq(shown.0.current_shared(), &shown.1[0]);
    let guests = crate::ship_inside::guests(&room.own, &room.level);
    check(
        off < 0.01 && nose.abs() < 0.1 && is_once && guests == [player],
        format!(
            "the pilot is {:.1} mm off the seat and looks {nose:.2} degrees to the side of where they look in the ship. The snapshot was made once: {is_once}",
            off * 1_000.0
        ),
    )
}

/// A fast courier has just come into another cell, so only the later one of the two snapshots has
/// it. The room is where the ship is at each moment between the two, and somebody in the room
/// still finds the ship around it.
fn room_of_a_fast_ship() -> Result<String, String> {
    const SPEED: f32 = 600.0;
    const BETWEEN_MS: u64 = 16;
    let mut drive = Drive::flying()?;
    let (player, ship, class) = (drive.player(), drive.vehicle(), drive.body()?.class);
    let level = drive.level().inside_of(class);
    let level = level.ok_or("the ship has no room")?;
    let mut later = drive.snapshot()?;
    later.time_ms += BETWEEN_MS;
    let at = later.crafts.binary_search_by_key(&ship, |(id, _)| *id);
    let at = at.map_err(|_| "the ship is gone")?;
    let body = later.crafts[at].1.body.as_mut();
    let body = &mut body.ok_or("the ship has no body")?.body;
    body.vel = [SPEED, 0.0, 0.0];
    let end_m = body.pos.metres();
    let mut earlier = later.clone();
    earlier.crafts.remove(at);
    earlier.time_ms -= BETWEEN_MS;
    let [earlier, later] = [earlier, later].map(Arc::new);
    let is_found = |alpha: f32| {
        let left_m = f64::from(SPEED * (1.0 - alpha)) * BETWEEN_MS as f64 / 1_000.0;
        let to_room = [left_m - end_m[0], -end_m[1], -end_m[2]];
        let mut own = view_from_room(Arc::clone(&later), Arc::clone(&earlier), ship)?;
        own.others[0].way = RigidXform::by_mm(to_room.map(|m| (m * 1_000.0).round() as i64));
        own.others[0].shown =
            sim::Presented::between(Arc::clone(&earlier), Arc::clone(&later), alpha);
        Some(crate::ship_inside::guests(&own, &level) == [player])
    };
    let found = [0.0, 0.5, 1.0].map(is_found);
    check(
        found == [Some(true); 3],
        format!(
            "at {SPEED} m/s the ship was found at the beginning, in the middle and at the end between two snapshots: {found:?}"
        ),
    )
}

/// A companion in the seat beside the pilot, as somebody in the room of the ship sees them. The
/// room knows from which record the companion was made. Neither the target key nor the pointer of a
/// mod can choose the companion.
fn companion_in_the_room() -> Result<String, String> {
    let mut drive = vehicle_fixtures::crew_orders::at_the_station()?;
    let (player, body) = (drive.player(), drive.body()?);
    let outside = drive.snapshot()?;
    let room = Room::of(&mut drive)?;
    let shown = room.shown(&mut crate::ship_inside::Crew::default(), &drive);
    let inside = shown.0.current();
    let guests = crate::ship_inside::guests(&room.own, &room.level);
    let who = *(guests.iter().find(|who| **who != player)).ok_or("nobody sits beside the pilot")?;
    let companion = inside.get(who).ok_or("the room has no companion")?;
    let vehicle = room.level.vehicles().vehicle(body.class);
    let seats = &vehicle.ok_or("no such ship")?.seats;
    let at = Vec3::from_array(companion.position);
    let off = (seats.iter())
        .map(|seat| at.distance(Vec3::from_array(seat.record.at)))
        .fold(f32::INFINITY, f32::min);
    let template = |level: &sim::Level, snapshot: &sim::Snapshot| {
        let facts = sim::Instances::in_snapshot(level, snapshot);
        let facts = facts.of_entity(snapshot.get(who)?)?;
        Some(facts.template.clone())
    };
    let made = [
        template(drive.level(), &outside),
        template(&room.level, inside),
    ];
    let has = |all: &[sim::target::Candidate]| {
        let is_it = |one: &sim::target::Candidate| {
            sim::target::entity(inside, one.index).is_some_and(|entity| entity.id == who)
        };
        all.iter().any(is_it)
    };
    let (level, own) = (&room.level, &room.own);
    let without_rule = has(&sim::target::candidates(level, inside, None));
    let with_key = has(&crate::ship_inside::targets(
        (level, inside),
        player,
        Some(own),
    ));
    // The pointer of a mod in the middle of the window, two metres in front of the companion.
    let drawn = |guests: &[sim::SimId]| crate::target_view::DrawnTargets {
        guests: guests.iter().map(|who| who.0).collect(),
        ..Default::default()
    };
    let camera = session::view_rig::ViewCamera {
        pos: (at + Vec3::new(2.0, 0.0, 0.2)).to_array(),
        yaw_deg: 180.0,
        pitch_deg: 0.0,
        fov_deg: 60.0,
        viewport: [800.0, 600.0],
    };
    let points_at = |drawn: &crate::target_view::DrawnTargets| {
        let world = crate::view_mods::build_frame_world(crate::view_mods::FrameWorldArgs {
            current: inside,
            prev: inside,
            alpha: 1.0,
            level: None,
            own_seat: None,
            targeted_object: None,
            camera: Some(camera),
            drawn: Some(drawn),
            held_hover: None,
            build_ext: false,
        });
        world
            .pick_world(400.0, 300.0, 50.0)
            .is_some_and(|pick| pick.entity_id == who.0)
    };
    let with_pointer = points_at(&drawn(&guests));
    let without_guests = points_at(&drawn(&[]));
    check(
        guests.len() == 2
            && off < 0.01
            && made[0].is_some()
            && made[0] == made[1]
            && without_rule
            && !with_key
            && without_guests
            && !with_pointer,
        format!(
            "the companion is {:.1} mm off the seat and was made from {made:?}. Without the list of guests, the target key would find the companion: {without_rule}, and the pointer: {without_guests}. With it: {with_key} and {with_pointer}",
            off * 1_000.0
        ),
    )
}

/// Somebody who walks about in the room of a courier in flight, as the pilot with the camera
/// `cockpit` sees them. They stand at their place in the ship and look where they look in the room.
/// The target key does not choose them. With another camera they are not there.
fn walker_in_the_cockpit() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    let (player, body) = (drive.player(), drive.body()?);
    let room = Room::of(&mut drive)?;
    let outside = Arc::new(drive.snapshot()?);
    let pilots = |seats: &sim::craft::Seats| seats.0.iter().any(|s| s.occupant == Some(player));
    let ship = (outside.crafts.iter())
        .find(|(_, craft)| craft.seats.as_ref().is_some_and(pilots))
        .map(|(id, _)| *id)
        .ok_or("nobody flies the ship")?;
    let mut who = *outside.get(player).ok_or("there is no pilot")?;
    who.id = sim::SimId(u32::MAX);
    who.position = [2.0, 0.5, 0.6];
    who.player.as_mut().ok_or("the pilot has no body")?.view = [0.0, 90.0, 0.0];
    let mut inside = (*room.nobody).clone();
    inside.entities = vec![who];
    let mut own = OwnView {
        presented: sim::Presented::shared(Arc::clone(&outside)),
        others: vec![CellPicture {
            cell: sim::CellId(2),
            shown: sim::Presented::shared(Arc::new(inside)),
            way: RigidXform {
                from: body.body.rot,
                ..RigidXform::by_mm(body.body.pos.to_mm())
            },
        }],
        ..room.own
    };
    let seen = |own: &OwnView, camera: Option<sim::SimId>| {
        let mut shown = PresentedSnapshot(sim::Presented::shared(Arc::clone(&outside)), Vec::new());
        let mut crew = crate::ship_inside::Crew::default();
        let level_of = |_| Some(&room.level);
        let walkers = crew.seat(&mut shown, (own, camera), drive.level(), level_of);
        (shown, walkers)
    };
    let (without, nobody) = seen(&own, None);
    let (shown, walkers) = seen(&own, Some(ship));
    own.walkers = walkers;
    let there = own.walkers.as_ref().and_then(|all| all.at.get(&who.id));
    let place = *there.ok_or("the pilot sees nobody in the room")?;
    let guest = shown.0.current().get(who.id);
    let guest = guest.ok_or("the snapshot has nobody from the room")?;
    let off = place.distance(Vec3::from_array(who.position));
    let from_ship = DVec3::from_array(guest.position.map(f64::from))
        - DVec3::from_array(body.body.pos.metres());
    let beside = from_ship.distance(DVec3::from_array(who.position.map(f64::from)));
    let view = guest.player.ok_or("the guest has no body")?.view;
    let guests = crate::ship_inside::guests(&own, drive.level());
    let targets =
        crate::ship_inside::targets((drive.level(), shown.0.current()), player, Some(&own));
    let is_target = targets.iter().any(|one| {
        sim::target::entity(shown.0.current(), one.index).is_some_and(|it| it.id == who.id)
    });
    let is_hidden = nobody.is_none() && without.0.current().get(who.id).is_none();
    check(
        off < 0.001
            && beside < 0.01
            && (view[1] - 90.0).abs() < 0.1
            && guests == [who.id]
            && !is_target
            && is_hidden,
        format!(
            "the walker is {:.1} mm from the place in the ship and looks to {:.1} degrees. The target key can choose the walker: {is_target}. With another camera the walker is not there: {is_hidden}",
            off * 1_000.0,
            view[1]
        ),
    )
}

/// The probe group `vehicle keys`.
pub fn probes() -> Checks {
    vec![
        ("the bike turns to where the player looks", follows_view()),
        ("the keys for left and right turn the bike", side_keys()),
        (
            "the ship turns to where the player looks",
            ship_follows_view(),
        ),
        ("a joystick flies a loop and a roll", stick()),
        ("a ship with an order flies by itself", helm()),
        ("the view turns with a ship in a fast flight", turns_along()),
        ("a ship far away does not tremble", far()),
        (
            "a ship stays in its place when the origin of its cell moves",
            origin_moves(),
        ),
        (
            "the camera in a cockpit leans with the vehicle",
            from_cockpit(),
        ),
        (
            "the camera on foot stays out of the hull of a ship",
            camera_beside_a_ship(),
        ),
        (
            "the default camera and the cameras of mods stay out of the hull of a ship",
            crate::play_view::camera_at_a_hull(),
        ),
        ("the camera around a vehicle does not steer it", around()),
        ("the camera on a path stays on it", on_rail()),
        ("a program has a camera of its own", own_cameras()),
        ("the console finds a seat and a camera", seat_command()),
        ("the use key leaves on its second press", use_key()),
        ("a key goes through the parts of the target", aims()),
        (
            "the player reads why something was refused",
            refusals_are_read(),
        ),
        (
            "the screen shows the crew, the squad and the parts",
            screen(),
        ),
        ("the key that refuses a duel opens no screen", refusal()),
        ("the key closes the screen only when it is on top", closes()),
        (
            "everybody who commands a ship gives orders to its squad",
            commanders(),
        ),
        ("the words of mods keep their letters", words_of_mods()),
        (
            "the pilot can take off for the first time",
            first_take_off(),
        ),
        ("the pilot can jump to generated systems", generated_goals()),
        (
            "the room of a ship knows generated systems",
            stars_of_a_room(),
        ),
        (
            "the room of a ship shows who sits in the seats",
            crew_in_the_room(),
        ),
        (
            "the room of a fast ship finds the ship in a new cell",
            room_of_a_fast_ship(),
        ),
        (
            "nobody in the room can choose a companion in a seat",
            companion_in_the_room(),
        ),
        (
            "a pilot sees who walks about in the room",
            walker_in_the_cockpit(),
        ),
        ("a passenger and a character on foot do not steer", others()),
    ]
}
